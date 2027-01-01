//! Shadow tiles. A tile is a small depth picture of one caster seen from
//! one light. The characters nearest the camera get a tile under each of
//! the lamps and the sun that light them most (`shadows::tile_lights`). The
//! placeables get kept tiles under the area's lamps and sun that light them
//! most (`shadows::kept_lights`). The surface shader reads a tile instead of
//! tracing a character's capsules or a placeable's box (`odyssey_shadows.wesl`'s
//! `tile_visibility`). A tile is drawn from the caster's own meshes, so a
//! character's shadow has hands, a weapon and a robe, and a plant's has
//! leaves.
//!
//! All tiles sit in one atlas, a depth texture of two layers of
//! `shadows::ATLAS_SIZE` texels a side. Layer 0 holds the characters'
//! tiles, each in a slot of `shadows::TILE_SIZE` texels a side, and is
//! drawn anew every frame, before the cameras draw. Layer 1 holds the placeables' kept tiles, sized
//! by the placeable. A placeable and a lamp do not move, so layer 1 is drawn
//! only when its plan changes: when a placeable appears, moves or goes.
//! The pass is its own, not a Bevy view, so it adds no view's work on the
//! CPU.
//!
//! A mesh is drawn once for all its tiles, one instance a tile, and
//! meshes alike share that draw. The vertex shader moves each instance
//! into its tile's rectangle of the atlas, and the fragment shader throws
//! away what falls outside it. A surface whose texture's alpha is its
//! coverage (leaves, a grate, hair) casts only where its texture is mostly
//! opaque.
//!
//! A character's model has many meshes, and each would be a draw call. So
//! each model of a character gets shadow meshes when it is spawned
//! (`bake`): its meshes that cast, joined into one mesh for each texture
//! that cuts them. A shadow mesh is drawn in the meshes' place while they
//! are all shown and as they were spawned. When one of them is hidden, cut
//! or swapped, the model's meshes are drawn one by one again, so the shadow
//! is the same either way.
//!
//! The draw calls are kept from frame to frame. The same characters under
//! the same lights make the same draw calls, so the render world makes them
//! anew only when the list of draws changes (`TileJobs::generation`). Every
//! frame it writes only the matrices, in one buffer: each tile's view, and
//! what places each mesh. A frame whose matrices are the same as the frame
//! before draws nothing, and the layer keeps its picture. That is so while
//! the game is paused.
//!
//! The pass reads the meshes from Bevy's own buffers. A character's
//! skinned meshes and shadow meshes are skinned in this pass's vertex
//! shader, once for each tile. With `KJK_SKIN_ONCE=on` a compute pass
//! places them in the world once a frame instead (`skin_once`), and each
//! of the character's tiles draws the placed vertices. A mesh that pass
//! cannot read is still skinned here. The joint matrices are made here
//! from the bones, as Bevy makes them for the main pass, so the shadow
//! matches the body. Bevy makes them only for a mesh a camera sees, and a
//! character behind the camera still throws its shadow into view. A
//! cloak's tile reads its vertices where they sway, from the sway list
//! (`dangly::SWAY`).
//!
//! A kept tile shows its placeable as it stood when the layer was drawn. A
//! placeable's own animation (a container's lid, a turning part) does not
//! draw it again. Its shadow keeps that pose until the layer is next drawn.
//! A skinned placeable's meshes are left out of its tiles.
//!
//! Under Shadows at Ultra, while the acceleration structures are traced
//! (`ray_structures`), the pass draws no tile. It lists the meshes of every
//! casting character instead, as its tiles would draw them. The skin-once
//! pass places them all, and their acceleration structures are built from
//! the placed vertices after this pass (`ray_structures::build`). A frame
//! whose matrices are the same as the frame before places nothing, and
//! builds none of them.

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use asset_odyssey::model::{MADE, MeshIr, ModelIr};

use bevy::asset::RenderAssetUsages;
use bevy::asset::uuid_handle;
use bevy::camera::primitives::Aabb;
use bevy::image::{
    ImageAddressMode, ImageCompareFunction, ImageFilterMode, ImageSampler, ImageSamplerDescriptor,
};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{
    Indices, MeshTag, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues,
    VertexBufferLayout,
};
use bevy::pbr::MeshMaterial3d;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::MainWorld;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::ExtractResourcePlugin;
use bevy::render::mesh::allocator::MeshAllocator;
use bevy::render::mesh::{RenderMesh, RenderMeshBufferInfo};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only_sized, texture_2d,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferId, BufferUsages, CachedRenderPipelineId, CompareFunction, DepthStencilState, Extent3d,
    FragmentState, LoadOp, MultisampleState, Operations, PipelineCache, PrimitiveState,
    RawBufferVec, RawRenderPipelineDescriptor, RawVertexState, RenderPassDepthStencilAttachment,
    RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, SamplerBindingType,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, TextureDimension, TextureFormat,
    TextureId, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, TextureViewId, VertexFormat, VertexState, VertexStepMode,
};
use bevy::render::renderer::{
    RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

use crate::material::OdysseyMaterial;
use crate::skin_once::{self, SkinOnce};
use kjk_game::asset_shelf::Shelf;
use kjk_game::scene::to_mat4;
use kjk_game::shadows::{
    CHARACTERS_LAYER, CasterSlots, HeldReach, KEPT_LAYER, KeptPlan, OWNER_TAG, PLACE_1, PLACE_2,
    PLACE_3, PlannedTile, ShadowAtlasConfig, TilePlan, slot_rect_for,
};
use kjk_game::surface::Surface;

mod joining;

use joining::Joining;
pub(crate) use joining::KeptModel;

const SHADER: Handle<Shader> = crate::shaders::SHADOW_TILES.handle();

/// The tiles' atlas, which every Odyssey material reads.
pub const ATLAS: Handle<Image> = uuid_handle!("e4a19c73-2b85-4f0d-9c6e-17d3a8b5f902");

pub(crate) fn dirty_cache_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KJK_TILE_DIRTY_CACHE").as_deref() != Ok("off"))
}

const CLEAR_SHADER: &str = "@vertex fn main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> { let x = f32(i32(i) & 1) * 4.0 - 1.0; let y = f32(i32(i) & 2) * 2.0 - 1.0; return vec4<f32>(x, y, 1.0, 1.0); }";

/// The format of the atlas. Each tile's depth range just holds its caster,
/// so 16 bits are enough.
const DEPTH: TextureFormat = TextureFormat::Depth16Unorm;

/// How many frames the kept layer waits for its meshes and pipelines to be
/// ready before it is drawn with what is ready. A pipeline is compiled a
/// few frames after it is first asked for.
const KEPT_WAIT: u32 = 120;

/// Where character tile `slot` lies in the default 2048 atlas.
pub fn slot_rect(slot: usize) -> UVec4 {
    slot_rect_for(slot, ShadowAtlasConfig::high_tier())
}

fn slot_index_of(rect: UVec4, cfg: ShadowAtlasConfig) -> Option<usize> {
    let across = (cfg.atlas_size / cfg.tile_size).max(1);
    let col = rect.x / cfg.tile_size.max(1);
    let row = rect.y / cfg.tile_size.max(1);
    let idx = (row * across + col) as usize;
    (idx < kjk_game::shadows::TILES).then_some(idx)
}

/// The CPU time one step of the tile pass took, added up since the dump
/// last read it, and how many times it ran. The render thread's steps
/// write theirs, and `gather` reads them all for the dump.
struct Clock {
    nanos: AtomicU64,
    runs: AtomicU64,
}

impl Clock {
    const fn new() -> Clock {
        Clock {
            nanos: AtomicU64::new(0),
            runs: AtomicU64::new(0),
        }
    }

    fn add(&self, since: Instant) {
        self.nanos
            .fetch_add(since.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.runs.fetch_add(1, Ordering::Relaxed);
    }

    /// The mean time a run took since the last read (microseconds).
    fn take(&self) -> Option<f64> {
        let nanos = self.nanos.swap(0, Ordering::Relaxed);
        let runs = self.runs.swap(0, Ordering::Relaxed);
        (runs > 0).then(|| nanos as f64 / runs as f64 / 1000.0)
    }
}

static GATHER: Clock = Clock::new();
static EXTRACT: Clock = Clock::new();
static PREPARE: Clock = Clock::new();
static DRAW: Clock = Clock::new();
/// The draw calls the characters' layer took since the dump last read
/// them, and the frames it was drawn in.
static CALLS: AtomicU64 = AtomicU64::new(0);
static CALL_FRAMES: AtomicU64 = AtomicU64::new(0);
/// How many times the characters' draw calls were made anew since the dump
/// last read it. It stays at 0 while the same characters stand under the
/// same lights.
static REMADE: AtomicU64 = AtomicU64::new(0);
/// How many frames drew no character tile because no matrix had changed,
/// since the dump last read it.
static STILL: AtomicU64 = AtomicU64::new(0);
/// Set when a kept draw call met a mesh whose vertex layout had changed.
/// The draw calls are then made anew.
static STALE: AtomicBool = AtomicBool::new(false);
/// How many times the kept layer was drawn since the game started.
static KEPT_DRAWN: AtomicU64 = AtomicU64::new(0);
/// The draw calls the kept layer took when last drawn.
static KEPT_CALLS: AtomicU64 = AtomicU64::new(0);
static L0_TILES_DRAWN: AtomicU64 = AtomicU64::new(0);
static L0_TILES_REUSED: AtomicU64 = AtomicU64::new(0);
static L0_PARTIAL_PASSES: AtomicU64 = AtomicU64::new(0);
static L0_FULL_PASSES: AtomicU64 = AtomicU64::new(0);

/// How a draw's vertices are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    /// By one matrix: where the mesh is placed.
    Rigid,
    /// By its skin's joint matrices, as the main pass skins it.
    Skinned,
    /// A shadow mesh (`bake`), by where its model's nodes are placed.
    Baked,
    /// Not placed by this pass: the skin-once pass placed its vertices in
    /// the world already (`skin_once`). The render world draws a skinned
    /// mesh or a shadow mesh so when that pass has a job for it.
    Posed,
}

/// One mesh drawn into one tile.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TileDraw {
    tile: u32,
    mesh: AssetId<Mesh>,
    kind: Kind,
    /// Its first matrix in the jobs' `matrices`. A mesh with no skin has
    /// one, where it is placed. A skinned mesh has one for each joint. A
    /// shadow mesh has one for each node of its model that places a vertex.
    first: u32,
    /// How many matrices in `matrices` belong to this draw.
    mat_count: u16,
    /// The texture whose alpha cuts the mesh's shadow (`casts`).
    cut: Option<AssetId<Image>>,
}

/// What the characters' layer draws this frame. Each tile is its rectangle
/// in the atlas (texels) and the light's view and projection. The main
/// world fills it, and the render world swaps it for its own each frame,
/// so its lists are never copied.
#[derive(Resource, Default)]
pub(crate) struct TileJobs {
    tiles: Vec<(UVec4, Mat4)>,
    draws: Vec<TileDraw>,
    /// Every matrix the pass's shaders read. First come two for each tile:
    /// the light's view and projection, and where the tile lies in the
    /// atlas (`tile_fit`). Then come the matrices the draws are placed by
    /// (`TileDraw::first`).
    matrices: Vec<Mat4>,
    /// Each casting character's meshes, for their acceleration structures
    /// (`ray_structures`). Empty unless the structures are traced.
    rays: Vec<RayDraw>,
    /// Counts how many times `draws` or `rays` differed from the frame
    /// before. While it stays, the render world keeps the draw calls it
    /// made.
    generation: u64,
}

impl TileJobs {
    /// The places among the casters, one bit for each, of the characters with
    /// hair on cards. A ray has to test each hit on them, because a card stops
    /// only a part of the light.
    pub(crate) fn haired(&self) -> u32 {
        (self.rays.iter())
            .filter(|ray| ray.number & crate::ray_structures::HAIR != 0)
            .fold(0, |found, ray| found | 1 << ((ray.number >> 10) & 31))
    }
}

/// One mesh of a casting character, for its acceleration structure
/// (`ray_structures`). `first` is its first matrix, as a `TileDraw`'s.
/// `number` is its instance's number: the owner's model in bits 0 to 9,
/// the character's place among the casters in bits 10 to 15, and
/// `ray_structures::HAIR` on hair cards.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RayDraw {
    model: u32,
    ordinal: u16,
    mesh: AssetId<Mesh>,
    kind: Kind,
    first: u32,
    mat_count: u16,
    cut: Option<AssetId<Image>>,
    number: u32,
}

/// What the kept layer draws, made when its plan (`shadows::KeptPlan`)
/// changes. `generation` counts the plans, and the render world takes the
/// lists only when it moves on.
#[derive(Resource, Default)]
struct KeptJobs {
    generation: u64,
    tiles: Vec<(UVec4, Mat4)>,
    draws: Vec<TileDraw>,
    matrices: Vec<Mat4>,
    /// How many draws the plan has, and how many of them are cut by
    /// alpha, for the dump: the render world takes the draws.
    counted: (usize, usize),
}

/// The mesh entities of each model whose meshes carry it in their tag
/// (`shadows::OWNER_TAG`), kept as meshes appear, are tagged anew or go.
/// `gather` visits only the meshes of the models with tiles, not every
/// tagged mesh of the area.
#[derive(Resource, Default)]
pub struct ModelMeshes {
    of: HashMap<u32, Vec<Entity>>,
    model_of: HashMap<Entity, u32>,
}

impl ModelMeshes {
    /// The mesh entities of `model`.
    pub fn of(&self, model: usize) -> &[Entity] {
        self.of.get(&(model as u32)).map_or(&[], Vec::as_slice)
    }

    fn forget(&mut self, entity: Entity) {
        if let Some(model) = self.model_of.remove(&entity)
            && let Some(meshes) = self.of.get_mut(&model)
        {
            meshes.retain(|&mesh| mesh != entity);
            if meshes.is_empty() {
                self.of.remove(&model);
            }
        }
    }
}

/// The meshes `gather` reads.
type TileMeshes<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static GlobalTransform,
        &'static InheritedVisibility,
        Option<&'static SkinnedMesh>,
        &'static MeshMaterial3d<OdysseyMaterial>,
        Option<&'static Baked>,
    ),
>;

/// The fewest meshes a shadow mesh is made of. One mesh alone is one draw
/// call either way.
const LEAST_BAKED: usize = 2;

/// On a character's model's root: its shadow meshes (`bake`).
#[derive(Component)]
pub struct ShadowMesh {
    /// The model's nodes that place the shadow meshes' vertices, in the
    /// order the vertices name them.
    nodes: Vec<Entity>,
    groups: Vec<ShadowGroup>,
}

/// One shadow mesh: the model's meshes that the texture `cut` cuts, or its
/// meshes that nothing cuts, joined. `parts` is how many meshes it holds.
struct ShadowGroup {
    mesh: Handle<Mesh>,
    cut: Option<AssetId<Image>>,
    parts: u32,
}

/// On a mesh that a shadow mesh of its model holds: the model's root and
/// which of its shadow meshes. The rest is the mesh as it was spawned: its
/// mesh, how many joints its skin has (0 with no skin) and the texture that
/// cuts it. The shadow mesh stands for the mesh only while these still
/// hold.
#[derive(Component)]
pub struct Baked {
    root: Entity,
    group: u32,
    mesh: AssetId<Mesh>,
    joints: u32,
    cut: Option<AssetId<Image>>,
}

/// One mesh of a model as the scene spawned it: its place in the drawn
/// meshes, its entity, its mesh, its material and whether it got a skin.
pub(crate) struct SpawnedPart {
    pub part: usize,
    pub entity: Entity,
    pub mesh: AssetId<Mesh>,
    pub material: Handle<OdysseyMaterial>,
    pub skinned: bool,
}

/// The meshes that a model is drawn with, and its name. A mod's replacement
/// has meshes of its own under the same name (`replacement`).
#[derive(Clone, Copy)]
pub(crate) struct Drawn<'a> {
    pub name: &'a str,
    pub meshes: &'a [MeshIr],
}

impl<'a> Drawn<'a> {
    /// The model `ir` with the meshes it was read with.
    pub fn whole(ir: &'a ModelIr) -> Self {
        Self {
            name: &ir.name,
            meshes: &ir.meshes,
        }
    }
}

/// Meshes of a model that one shadow mesh stands for: the number of the model
/// (`bake`), the texture that cuts them, and them.
struct Group {
    model: usize,
    cut: Option<AssetId<Image>>,
    parts: Vec<Piece>,
}

/// One mesh of a `Group`: `SpawnedPart` without its material.
#[derive(Clone, Copy)]
struct Piece {
    part: usize,
    entity: Entity,
    mesh: AssetId<Mesh>,
    /// How many joints its skin has, 0 with no skin.
    joints: usize,
}

/// Makes the shadow meshes of the model spawned at `root`, whose nodes are
/// `nodes`. `models` has the meshes it is drawn with, which are a mod's
/// meshes where a mod replaces the model, and the entities spawned for them.
/// A dressed body has several models on the same nodes, of which one is shown
/// at a time (`body_levels`), and each of them gets shadow meshes of its own.
/// The meshes that cast are grouped by the texture that cuts them, and each
/// group of `LEAST_BAKED` or more becomes one shadow mesh. A danglymesh is
/// left out, because its vertices move. So is a cut mesh with no texture
/// coordinates.
///
/// A dressed body has `shelf`, where the shadow meshes of the other characters
/// with the same body are. When `kept` has the same models for a thread, the
/// shadow meshes that are not there are made off the frame (`joining`).
pub(crate) fn bake(
    commands: &mut Commands,
    (meshes, materials): (&mut dyn Shelf<Mesh>, &dyn Shelf<OdysseyMaterial>),
    (nodes, root): (&[Entity], Entity),
    models: &[(Drawn, Vec<SpawnedPart>)],
    shelf: Option<&kjk_game::scene::MeshShelf<Vec<usize>>>,
    kept: Option<Vec<KeptModel>>,
) {
    let mut groups: Vec<Group> = Vec::new();
    for (number, (drawn, parts)) in models.iter().enumerate() {
        for part in parts {
            let Some(cut) = materials.get(part.material.id()).and_then(casts) else {
                continue;
            };
            let source = &drawn.meshes[part.part];
            if source.dangly.is_some()
                || (cut.is_some() && source.uv1.len() != source.positions.len())
            {
                continue;
            }
            let joints = (source.skin.as_ref())
                .filter(|_| part.skinned)
                .map_or(0, |skin| skin.joints.len());
            let piece = Piece {
                part: part.part,
                entity: part.entity,
                mesh: part.mesh,
                joints,
            };
            match (groups.iter_mut()).find(|group| (group.model, group.cut) == (number, cut)) {
                Some(group) => group.parts.push(piece),
                None => groups.push(Group {
                    model: number,
                    cut,
                    parts: vec![piece],
                }),
            }
        }
    }
    groups.retain(|group| group.parts.len() >= LEAST_BAKED);
    let mut groups = std::collections::VecDeque::from(groups);
    let mut palette: Vec<usize> = Vec::new();
    let mut done = Vec::new();
    while let Some(group) = groups.pop_front() {
        let drawn = models[group.model].0;
        let key = shelf.map(|_| shelf_key(drawn, &group, &palette));
        let found = (shelf.zip(key)).and_then(|(shelf, key)| shelf.find(&key, meshes));
        if let Some((mesh, nodes)) = found {
            palette = nodes;
            done.push((group, mesh));
            continue;
        }
        if let Some(kept) = kept {
            groups.push_front(group);
            let joining = Joining::start(nodes, kept, groups, (done, palette));
            commands.entity(root).insert(joining);
            return;
        }
        let Some(mesh) = shadow_mesh(drawn.meshes, &group, &mut palette) else {
            continue;
        };
        let mesh = meshes.add(mesh);
        if let Some((shelf, key)) = shelf.zip(key) {
            shelf.remember(key, (mesh.id(), palette.clone()), meshes);
        }
        done.push((group, mesh));
    }
    stand_in(commands, root, (nodes, &palette), done);
}

/// Lets the shadow meshes `done` stand for the meshes of their groups. They
/// name the nodes `palette` among `nodes`.
fn stand_in(
    commands: &mut Commands,
    root: Entity,
    (nodes, palette): (&[Entity], &[usize]),
    done: Vec<(Group, Handle<Mesh>)>,
) {
    let mut baked = Vec::new();
    for (group, mesh) in done {
        for part in &group.parts {
            // A blade may have cut the mesh since, and then it is gone.
            if let Ok(mut entity) = commands.get_entity(part.entity) {
                entity.try_insert(Baked {
                    root,
                    group: baked.len() as u32,
                    mesh: part.mesh,
                    joints: part.joints as u32,
                    cut: group.cut,
                });
            }
        }
        baked.push(ShadowGroup {
            mesh,
            cut: group.cut,
            parts: group.parts.len() as u32,
        });
    }
    if !baked.is_empty() {
        commands.entity(root).insert(ShadowMesh {
            nodes: palette.iter().map(|&node| nodes[node]).collect(),
            groups: baked,
        });
    }
}

/// What the shadow mesh of `group` depends on: the model, the places of the
/// points of its meshes, and the nodes that the shadow meshes before this one
/// named. The name of a dressed body says where its points are.
fn shelf_key(model: Drawn, group: &Group, palette: &[usize]) -> [u8; 32] {
    use std::hash::{BuildHasher, Hash, Hasher};

    use bevy::platform::hash::FixedHasher;

    let parts: Vec<_> = (group.parts.iter())
        .map(|part| {
            let mesh = &model.meshes[part.part];
            let mut places = FixedHasher.build_hasher();
            if !model.name.contains(MADE) {
                for place in &mesh.positions {
                    place.map(f32::to_bits).hash(&mut places);
                }
            }
            let places = (mesh.positions.len(), places.finish());
            (part.part, part.joints > 0, mesh.indices.len(), places)
        })
        .collect();
    let facts = format!("{} {:?} {parts:?} {palette:?}", model.name, group.cut);
    *blake3::hash(facts.as_bytes()).as_bytes()
}

/// The meshes of `group`, which are among the drawn meshes `draw` of its
/// model, joined into one shadow mesh. Each
/// vertex names up to four of the model's nodes by their places in
/// `palette`, which grows as nodes are first named, and has a weight for
/// each. It also has its place as each of the four nodes sees it: a
/// skinned vertex's place taken through that joint's inverse bind pose,
/// and a vertex with no skin as it is, under its mesh's node. The pass's
/// shader places a vertex by each node, and sums the results by their
/// weights. That is the sum the main pass makes for a skinned mesh, so the
/// shadow matches the body. None when a mesh's skin cannot be joined so: an
/// inverse bind pose that is not a plain placement, or a weighted joint the
/// skin does not have.
fn shadow_mesh(draw: &[MeshIr], group: &Group, palette: &mut Vec<usize>) -> Option<Mesh> {
    let cut = group.cut.is_some();
    let mut slot = |node: usize| -> u16 {
        let at = palette
            .iter()
            .position(|&held| held == node)
            .unwrap_or_else(|| {
                palette.push(node);
                palette.len() - 1
            });
        at as u16
    };
    let mut places: [Vec<[f32; 3]>; 4] = default();
    let mut slots: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for part in &group.parts {
        let source = &draw[part.part];
        let first = places[0].len() as u32;
        let count = source.positions.len() as u32;
        match source.skin.as_ref().filter(|_| part.joints > 0) {
            Some(skin) => {
                let binds: Vec<Mat4> = skin.inverse_binds.iter().map(to_mat4).collect();
                // The main pass gives a skin a matrix for each joint that
                // has an inverse bind pose.
                let bones = skin.joints.len().min(binds.len());
                if binds[..bones].iter().any(|bind| bind.row(3) != Vec4::W) {
                    return None;
                }
                let named: Vec<u16> = skin.joints[..bones]
                    .iter()
                    .map(|&node| slot(node))
                    .collect();
                let vertices = source
                    .positions
                    .iter()
                    .zip(&skin.vertex_joints)
                    .zip(&skin.vertex_weights);
                for ((position, joints), weight) in vertices {
                    let position = Vec3::from_array(*position);
                    let mut its = [0u16; 4];
                    for k in 0..4 {
                        let bone = joints[k] as usize;
                        if bone < bones {
                            places[k].push(binds[bone].transform_point3(position).to_array());
                            its[k] = named[bone];
                        } else if weight[k] == 0.0 {
                            places[k].push(position.to_array());
                        } else {
                            return None;
                        }
                    }
                    slots.push(its);
                    weights.push(*weight);
                }
            }
            None => {
                let its = slot(source.node);
                for position in &source.positions {
                    for place in &mut places {
                        place.push(*position);
                    }
                    slots.push([its; 4]);
                    weights.push([1.0, 0.0, 0.0, 0.0]);
                }
            }
        }
        if cut {
            uvs.extend_from_slice(&source.uv1);
        }
        for corners in source.indices.as_chunks::<3>().0 {
            if corners.iter().all(|&corner| corner < count) {
                indices.extend(corners.iter().map(|&corner| first + corner));
            }
        }
    }
    if indices.is_empty() {
        return None;
    }
    let [first, second, third, fourth] = places;
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, first);
    mesh.insert_attribute(PLACE_1, second);
    mesh.insert_attribute(PLACE_2, third);
    mesh.insert_attribute(PLACE_3, fourth);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(slots),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    if cut {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    }
    mesh.insert_indices(Indices::U32(indices));
    Some(mesh)
}

/// Fills `HeldReach` for the characters that may cast this frame.
#[allow(clippy::type_complexity)]
fn held_reach(
    casters: Res<kjk_game::shadows::Casters>,
    models: Res<ModelMeshes>,
    meshes: Query<
        (
            &Aabb,
            &GlobalTransform,
            &InheritedVisibility,
            &MeshMaterial3d<OdysseyMaterial>,
        ),
        Without<SkinnedMesh>,
    >,
    materials: Res<Assets<OdysseyMaterial>>,
    mut reach: ResMut<HeldReach>,
) {
    reach.0.clear();
    for caster in &casters.bodies {
        let mut sphere: Option<Vec4> = None;
        for &entity in models.of(caster.model) {
            let Ok((bounds, placed, shown, material)) = meshes.get(entity) else {
                continue;
            };
            if !shown.get() || materials.get(&material.0).and_then(casts).is_none() {
                continue;
            }
            let (scale, _, _) = placed.to_scale_rotation_translation();
            let centre = placed.transform_point(Vec3::from(bounds.center));
            let radius = (Vec3::from(bounds.half_extents) * scale.abs()).length();
            let one = centre.extend(radius);
            sphere =
                Some(sphere.map_or(one, |sphere| kjk_game::shadows::spheres_joined(sphere, one)));
        }
        if let Some(sphere) = sphere {
            reach.0.insert(caster.model, sphere);
        }
    }
}

/// Keeps `ModelMeshes` up to date.
#[allow(clippy::type_complexity)]
fn track_meshes(
    tagged: Query<(Entity, &MeshTag), (Changed<MeshTag>, With<Mesh3d>)>,
    mut removed: RemovedComponents<MeshTag>,
    mut models: ResMut<ModelMeshes>,
) {
    for entity in removed.read() {
        models.forget(entity);
    }
    for (entity, tag) in &tagged {
        models.forget(entity);
        if tag.value & OWNER_TAG != 0 {
            // The own body looked through also carries the near cut's bit
            // (`first_person::NEAR_CUT_TAG`), which is no part of the model.
            let model = tag.value & !(OWNER_TAG | kjk_game::first_person::NEAR_CUT_TAG);
            models.of.entry(model).or_default().push(entity);
            models.model_of.insert(entity, model);
        }
    }
}

pub struct ShadowTilesPlugin;

impl Plugin for ShadowTilesPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::SHADOW_TILES.load(app);
        skin_once::build(app);
        let cfg = ShadowAtlasConfig::from_env();
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&ATLAS, atlas_for(cfg));
        app.insert_resource(cfg)
            .add_plugins(ExtractResourcePlugin::<ShadowAtlasConfig>::default())
            .init_resource::<TileJobs>()
            .init_resource::<KeptJobs>()
            .init_resource::<ModelMeshes>()
            .init_resource::<HeldReach>()
            .add_systems(
                Update,
                joining::take_over.run_if(any_with_component::<Joining>),
            )
            .add_systems(
                PostUpdate,
                (
                    track_meshes.before(kjk_game::shadows::Uploaded),
                    held_reach
                        .after(track_meshes)
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(kjk_game::play_view::ShadowsCast)
                        .before(kjk_game::shadows::Uploaded),
                    (gather_kept, gather)
                        .after(bevy::transform::TransformSystems::Propagate)
                        .after(kjk_game::shadows::Uploaded),
                ),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<TileJobs>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(RenderStartup, (init, skin_once::init))
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
            // The GPU load meter's first timestamp is queued in `Begin`. The
            // atlas pass must be queued after it, or the meter leaves the pass
            // out of the frame's GPU time. The two systems share no data, so
            // only this explicit order keeps them in turn on Bevy 0.20.
            .add_systems(
                RenderGraph,
                draw.in_set(RenderGraphSystems::Render)
                    .after(RenderGraphSystems::Begin)
                    .before(bevy::core_pipeline::schedule::camera_driver),
            );
    }
}

/// The atlas: a depth texture of two layers that the pass draws into and
/// the surface shader reads through a comparison sampler. A texel left
/// clear is at depth 1, where nothing blocks the light.
fn atlas_for(cfg: ShadowAtlasConfig) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: cfg.atlas_size,
            height: cfg.atlas_size,
            depth_or_array_layers: 2,
        },
        TextureDimension::D2,
        DEPTH,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        label: Some("shadow_tiles"),
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        label: Some("shadow_tiles".into()),
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        compare: Some(ImageCompareFunction::LessEqual),
        ..default()
    });
    image
}

/// Whether a mesh drawn with `material` casts into a tile, and if so, the
/// texture whose alpha cuts its shadow. Opaque surfaces cast. Blended and
/// added ones (a blade's glow, an effect's card) do not. A surface whose
/// texture's alpha is its coverage casts only where the alpha is half or
/// more (`OdysseyMaterial::alpha_is_coverage`). Hair on cards
/// (`OdysseyMaterial::is_cut_hair`) casts strand by strand that way.
pub(crate) fn casts(material: &OdysseyMaterial) -> Option<Option<AssetId<Image>>> {
    let solid = ((material.is_cut_hair() && !crate::hair_show::never())
        || matches!(
            material.surface,
            Surface::Opaque | Surface::OpaqueAlpha | Surface::OpaqueEnvMasked
        ))
        && !material.motion_only
        && material.emitted.is_none()
        && material.particles.id() == kjk_game::lights::NO_PARTICLES.id();
    solid.then(|| {
        material
            .base
            .as_ref()
            .filter(|_| material.alpha_is_coverage())
            .map(Handle::id)
    })
}

/// Whether a character's mesh drawn with `material` casts for its
/// acceleration structure (`ray_structures`), and the texture that cuts it,
/// as `casts` says. A punch-through surface (`Surface::Cutout`) casts too,
/// whole. A head's face and hair are such surfaces in KOTOR 2, and without
/// them the player's head in the Peragus hangar cast no shadow. The tiles
/// still leave them out, so Shadows at High draws as it did.
fn casts_for_rays(material: &OdysseyMaterial) -> Option<Option<AssetId<Image>>> {
    casts(material).or_else(|| {
        (material.surface == Surface::Cutout
            && !material.motion_only
            && material.emitted.is_none()
            && material.particles.id() == kjk_game::lights::NO_PARTICLES.id())
        .then_some(None)
    })
}

/// The bit that marks hair cards in an instance's number.
fn hair_bit(hair: bool) -> u32 {
    if hair { crate::ray_structures::HAIR } else { 0 }
}

/// What listing a plan's draws reads.
#[derive(bevy::ecs::system::SystemParam)]
struct Sources<'w, 's> {
    models: Res<'w, ModelMeshes>,
    meshes: TileMeshes<'w, 's>,
    materials: Res<'w, Assets<OdysseyMaterial>>,
    bones: Query<'w, 's, &'static GlobalTransform>,
    binds: Res<'w, Assets<SkinnedMeshInverseBindposes>>,
    shadows: Query<'w, 's, &'static ShadowMesh>,
}

/// Lists the meshes of each tile's caster for the characters' layer. A
/// caster's meshes carry its model in their tag (`shadows::OWNER_TAG`).
#[allow(clippy::type_complexity)]
fn gather(
    (plan, kept_plan, kept): (Res<TilePlan>, Res<KeptPlan>, Res<KeptJobs>),
    (slots, rays, cfg): (
        Res<CasterSlots>,
        Option<Res<kjk_game::render_options::RayQueries>>,
        Res<ShadowAtlasConfig>,
    ),
    sources: Sources,
    mut jobs: ResMut<TileJobs>,
    (mut last, mut generation): (Local<(Vec<TileDraw>, Vec<RayDraw>)>, Local<u64>),
    mut facts: ResMut<console::DumpFacts>,
) {
    let started = Instant::now();
    let jobs = &mut *jobs;
    jobs.tiles.clear();
    jobs.draws.clear();
    jobs.matrices.clear();
    jobs.rays.clear();
    kjk_game::render_facts::note(
        kjk_game::render_facts::Fact::ShadowAtlasKib,
        (cfg.atlas_bytes() / 1024) as u32,
    );
    // While the structures are traced, every caster's meshes are listed
    // for its structure. No caster has tiles then.
    let casters: &[usize] = if rays.is_some_and(|rays| rays.traced) {
        &slots.0
    } else {
        &[]
    };
    if !plan.0.is_empty() || !casters.is_empty() {
        draws_of(
            &plan.0,
            &sources,
            (true, casters),
            (&mut jobs.tiles, &mut jobs.draws, &mut jobs.matrices),
            &mut jobs.rays,
            cfg.atlas_size,
        );
    }
    // The same draws as the frame before keep the render world's draw
    // calls.
    if last.0 != jobs.draws || last.1 != jobs.rays {
        last.0.clone_from(&jobs.draws);
        last.1.clone_from(&jobs.rays);
        *generation += 1;
    }
    jobs.generation = *generation;
    GATHER.add(started);
    if facts.wanted() {
        let of = |kind: Kind| jobs.draws.iter().filter(|draw| draw.kind == kind).count();
        let cut = jobs.draws.iter().filter(|draw| draw.cut.is_some()).count();
        let calls = CALLS.swap(0, Ordering::Relaxed) as f64
            / CALL_FRAMES.swap(0, Ordering::Relaxed).max(1) as f64;
        facts.0.insert(
            "shadow_tiles".into(),
            serde_json::json!({
                "atlas_size": cfg.atlas_size,
                "atlas_bytes": cfg.atlas_bytes(),
                "tiles": jobs.tiles.len(),
                "draws": jobs.draws.len(),
                "skinned_draws": of(Kind::Skinned),
                // The draws of shadow meshes, each in the place of two or
                // more meshes.
                "baked_draws": of(Kind::Baked),
                // The skin-once pass: the meshes it places in the world
                // once a frame for the draws above, and their vertices.
                "skin_once": {
                    "jobs": skin_once::JOBS.load(Ordering::Relaxed),
                    "vertices": skin_once::VERTICES.load(Ordering::Relaxed),
                },
                "cut_draws": cut,
                // The matrices that place the meshes, past the two of
                // each tile.
                "joints": jobs.matrices.len().saturating_sub(2 * jobs.tiles.len()),
                // Draw calls a frame, over the frames since the last dump.
                "calls": calls,
                // How many times the draw calls were made anew since the
                // last dump, and how many frames drew nothing because no
                // matrix had changed.
                "remade": REMADE.swap(0, Ordering::Relaxed),
                "still_frames": STILL.swap(0, Ordering::Relaxed),
                "l0_tiles_drawn": L0_TILES_DRAWN.swap(0, Ordering::Relaxed),
                "l0_tiles_reused": L0_TILES_REUSED.swap(0, Ordering::Relaxed),
                "l0_partial_passes": L0_PARTIAL_PASSES.swap(0, Ordering::Relaxed),
                "l0_full_passes": L0_FULL_PASSES.swap(0, Ordering::Relaxed),
                // Each step's mean CPU time since the last dump, in
                // microseconds: gather on the main thread, the rest on the
                // render thread.
                "cpu_us": {
                    "gather": GATHER.take(),
                    "extract": EXTRACT.take(),
                    "prepare": PREPARE.take(),
                    "draw": DRAW.take(),
                },
                // The placeables' kept tiles: how many, the meshes drawn
                // into them, the draw calls they took, how many plans were
                // made, and how many times the layer was drawn since the
                // game started. The last stays still while the placeables
                // do, whatever the camera does.
                "kept_tiles": kept_plan.0.len(),
                "kept_draws": kept.counted.0,
                "kept_cut_draws": kept.counted.1,
                "kept_calls": KEPT_CALLS.load(Ordering::Relaxed),
                "kept_plans": kept.generation,
                "kept_redraws": KEPT_DRAWN.load(Ordering::Relaxed),
            }),
        );
    }
}

/// Lists the kept tiles' meshes when their plan changes.
fn gather_kept(
    kept_plan: Res<KeptPlan>,
    cfg: Res<ShadowAtlasConfig>,
    sources: Sources,
    mut kept: ResMut<KeptJobs>,
) {
    if !kept_plan.is_changed() {
        return;
    }
    let kept = &mut *kept;
    kept.generation += 1;
    kept.tiles.clear();
    kept.draws.clear();
    kept.matrices.clear();
    draws_of(
        &kept_plan.0,
        &sources,
        (false, &[]),
        (&mut kept.tiles, &mut kept.draws, &mut kept.matrices),
        &mut Vec::new(),
        cfg.atlas_size,
    );
    let cut = kept.draws.iter().filter(|draw| draw.cut.is_some()).count();
    kept.counted = (kept.draws.len(), cut);
}

/// One mesh of a model that casts into its tiles now: its mesh, where it
/// is placed, its skin, the texture that cuts it, the shadow mesh that may
/// stand for it (the model's root and which of its shadow meshes), and
/// whether it is hair on cards.
struct Found<'a> {
    mesh: AssetId<Mesh>,
    placed: &'a GlobalTransform,
    skin: Option<&'a SkinnedMesh>,
    cut: Option<AssetId<Image>>,
    held: Option<(Entity, u32)>,
    hair: bool,
}

/// Lists `plan`'s tiles, the meshes of each one's caster and the matrices
/// the shaders read, into empty lists. The matrices are two for each tile,
/// then the ones that place the meshes. With `characters`, a shadow mesh is
/// drawn in the place of its meshes when every one of them casts now, as it
/// was spawned (`Baked`). Without, each mesh is drawn itself and a skinned
/// one is left out, as the kept tiles have it. `casters` are the casters'
/// models in their order (`shadows::CasterSlots`). Each one's meshes are
/// listed in `rays` too, whether it has tiles or not, as its tiles would
/// draw them.
fn draws_of(
    plan: &[PlannedTile],
    sources: &Sources,
    (characters, casters): (bool, &[usize]),
    (tiles, draws, joints): (&mut Vec<(UVec4, Mat4)>, &mut Vec<TileDraw>, &mut Vec<Mat4>),
    rays: &mut Vec<RayDraw>,
    atlas_size: u32,
) {
    tiles.extend(plan.iter().map(|tile| (tile.rect, tile.view_proj)));
    for tile in plan {
        joints.push(tile.view_proj);
        joints.push(tile_fit(tile.rect, atlas_size));
    }
    let mut found: Vec<Found> = Vec::new();
    // Each shadow mesh met, and how many of its meshes cast now. The count
    // is set to 0 when the shadow mesh cannot stand for them.
    let mut met: Vec<(Entity, u32, u32)> = Vec::new();
    // Each model root's first matrix in `joints`.
    let mut placed_at: Vec<(Entity, u32)> = Vec::new();
    // A model's tiles follow one another in a plan.
    let mut runs = Vec::new();
    let mut next_tile = 0u32;
    for run in plan.chunk_by(|a, b| a.model == b.model) {
        runs.push((run[0].model, next_tile..next_tile + run.len() as u32));
        next_tile += run.len() as u32;
    }
    // Each model visited: its model, its tiles, and its instance's number
    // when its meshes are listed in `rays`. The casters with tiles come
    // first among the casters, in the plan's order.
    let mut visits = Vec::with_capacity(runs.len().max(casters.len()));
    let mut runs = runs.into_iter().peekable();
    for (slot, &model) in casters.iter().enumerate() {
        let its_tiles = runs
            .next_if(|(of, _)| *of == model)
            .map_or(0..0, |(_, tiles)| tiles);
        let number = (model as u32 & 0x3ff) | ((slot as u32 & 0x3f) << 10);
        visits.push((model, its_tiles, Some(number)));
    }
    visits.extend(runs.map(|(model, tiles)| (model, tiles, None)));
    for (model, its_tiles, number) in visits {
        let mut ordinal = 0u16;
        found.clear();
        met.clear();
        placed_at.clear();
        for &entity in sources.models.of(model) {
            let Ok((mesh, placed, shown, skin, material, baked)) = sources.meshes.get(entity)
            else {
                continue;
            };
            if !shown.get() {
                continue;
            }
            // While the structures are traced, no tile is drawn, and the
            // meshes are listed for the structures alone.
            let listed = if casters.is_empty() {
                casts
            } else {
                casts_for_rays
            };
            let Some(material) = sources.materials.get(&material.0) else {
                continue;
            };
            let Some(cut) = listed(material) else {
                continue;
            };
            let held = baked
                .filter(|baked| {
                    characters
                        && baked.mesh == mesh.id()
                        && baked.cut == cut
                        && baked.joints == skin.map_or(0, |skin| skin.joints.len() as u32)
                })
                .map(|baked| (baked.root, baked.group));
            if let Some((root, group)) = held {
                match met.iter_mut().find(|met| (met.0, met.1) == (root, group)) {
                    Some(met) => met.2 += 1,
                    None => met.push((root, group, 1)),
                }
            }
            found.push(Found {
                mesh: mesh.id(),
                placed,
                skin,
                cut,
                held,
                hair: material.is_cut_hair(),
            });
        }
        for met in &mut met {
            let (root, group, count) = *met;
            let whole = sources.shadows.get(root).ok().and_then(|shadow| {
                let its = shadow.groups.get(group as usize)?;
                (its.parts == count).then_some((shadow, its))
            });
            let Some((shadow, its)) = whole else {
                met.2 = 0;
                continue;
            };
            let (first, mat_count) = match placed_at.iter().find(|placed| placed.0 == root) {
                Some(&(.., first)) => (first, shadow.nodes.len() as u16),
                None => {
                    let first = joints.len() as u32;
                    let mat_count = shadow.nodes.len() as u16;
                    joints.extend(shadow.nodes.iter().map(|&node| {
                        sources
                            .bones
                            .get(node)
                            .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix)
                    }));
                    placed_at.push((root, first));
                    (first, mat_count)
                }
            };
            draws.extend(its_tiles.clone().map(|tile| TileDraw {
                tile,
                mesh: its.mesh.id(),
                kind: Kind::Baked,
                first,
                mat_count,
                cut: its.cut,
            }));
            if let Some(number) = number {
                // The meshes of a group share the texture that cuts them.
                let hair = (found.iter()).any(|mesh| mesh.hair && mesh.held == Some((root, group)));
                rays.push(RayDraw {
                    model: model as u32,
                    ordinal,
                    mesh: its.mesh.id(),
                    kind: Kind::Baked,
                    first,
                    mat_count,
                    cut: its.cut,
                    number: number | hair_bit(hair),
                });
                ordinal = ordinal.wrapping_add(1);
            }
        }
        for mesh in &found {
            let stood_for = mesh.held.is_some_and(|(root, group)| {
                met.iter()
                    .any(|&(of, its, count)| (of, its) == (root, group) && count > 0)
            });
            if stood_for {
                continue;
            }
            let first = joints.len() as u32;
            let (kind, mat_count) = match mesh.skin {
                None => {
                    joints.push(mesh.placed.to_matrix());
                    (Kind::Rigid, 1u16)
                }
                Some(_) if !characters => continue,
                Some(skin) => {
                    let Some(inverse) = sources.binds.get(&skin.inverse_bindposes) else {
                        continue;
                    };
                    let count = skin.joints.len().min(inverse.len()) as u16;
                    for (&joint, inverse) in skin.joints.iter().zip(inverse.iter()) {
                        let placed = sources
                            .bones
                            .get(joint)
                            .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
                        joints.push(placed * *inverse);
                    }
                    (Kind::Skinned, count)
                }
            };
            draws.extend(its_tiles.clone().map(|tile| TileDraw {
                tile,
                mesh: mesh.mesh,
                kind,
                first,
                mat_count,
                cut: mesh.cut,
            }));
            if let Some(number) = number {
                rays.push(RayDraw {
                    model: model as u32,
                    ordinal,
                    mesh: mesh.mesh,
                    kind,
                    first,
                    mat_count,
                    cut: mesh.cut,
                    number: number | hair_bit(mesh.hair),
                });
                ordinal = ordinal.wrapping_add(1);
            }
        }
    }
}

/// Takes this frame's character jobs into the render world, and gives the
/// main world last frame's lists to fill again. Takes the kept jobs when
/// their plan has moved on.
fn extract(
    mut main: ResMut<MainWorld>,
    mut jobs: ResMut<TileJobs>,
    mut kept: Option<ResMut<Kept>>,
) {
    let started = Instant::now();
    if let Some(mut theirs) = main.get_resource_mut::<TileJobs>() {
        std::mem::swap(&mut *jobs, &mut *theirs);
    }
    if let Some(kept) = kept.as_deref_mut()
        && let Some(mut theirs) = main.get_resource_mut::<KeptJobs>()
        && theirs.generation != kept.generation
    {
        kept.generation = theirs.generation;
        kept.waiting = Some(KeptWaiting {
            draws: std::mem::take(&mut theirs.draws),
            matrices: std::mem::take(&mut theirs.matrices),
        });
        kept.waited = 0;
    }
    EXTRACT.add(started);
}

/// A draw as the shaders read it: its tile, and its first matrix among the
/// matrices.
type GpuDraw = [u32; 2];

/// Where the tile at `rect` (texels) lies in the atlas, as the pass's
/// shaders read it. The first column moves the tile's clip space into the
/// atlas's: xy scales it, and zw times w is added. The second is the
/// tile's rectangle in the atlas's texels: xy its first corner, zw its far
/// one. The other two are not read.
fn tile_fit(rect: UVec4, atlas_size: u32) -> Mat4 {
    let far = (rect.xy() + rect.zw()).as_vec2();
    Mat4::from_cols(
        place_of(rect, atlas_size),
        rect.xy().as_vec2().extend(far.x).extend(far.y),
        Vec4::ZERO,
        Vec4::ZERO,
    )
}

/// The move from a tile's clip space into the atlas's for the tile at
/// `rect` (texels): the tile's square of clip space becomes its
/// rectangle's.
fn place_of(rect: UVec4, atlas_size: u32) -> Vec4 {
    let atlas = atlas_size as f32;
    let rect = rect.as_vec4();
    Vec4::new(
        rect.z / atlas,
        rect.w / atlas,
        (2.0 * rect.x + rect.z) / atlas - 1.0,
        1.0 - (2.0 * rect.y + rect.w) / atlas,
    )
}

/// One draw call: a mesh drawn by a pipeline into the tiles of
/// `instances`, which are its draws' places in the draws' buffer. `cut` is
/// the texture whose alpha cuts it. `layout` is the mesh's vertex layout
/// when the call was made, which the pipeline was made for. `posed` is the
/// mesh's first vertex among the vertices the skin-once pass places, when
/// the call draws those.
struct Batch {
    pipeline: CachedRenderPipelineId,
    cut: Option<AssetId<Image>>,
    mesh: AssetId<Mesh>,
    layout: MeshVertexBufferLayoutRef,
    posed: Option<u32>,
    instances: std::ops::Range<u32>,
}

/// The pass's bindings and its pipelines, one for each vertex layout, each
/// way of placing its vertices (`Kind`), with and without an alpha cut, and
/// the bindings of each texture that cuts, with the view they were made of
/// (`refresh_cuts`).
#[derive(Resource)]
pub(crate) struct Pipelines {
    layout: BindGroupLayoutDescriptor,
    cut_layout: BindGroupLayoutDescriptor,
    clear_pipeline: RenderPipeline,
    ids: HashMap<(MeshVertexBufferLayoutRef, Kind, bool), Option<CachedRenderPipelineId>>,
    cuts: HashMap<AssetId<Image>, (TextureViewId, BindGroup)>,
}

/// What `refresh_cuts` does with one texture's bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutFate {
    Keep,
    /// The texture is another one now.
    Remake,
    /// The texture is gone, and no draw call uses it.
    Drop,
}

/// What becomes of bindings made of view `made`: the texture has view `now`,
/// `None` when it is unloaded, and `used` tells whether a draw call of either
/// layer still cuts by it.
fn cut_fate<T: PartialEq>(made: &T, now: Option<&T>, used: impl FnOnce() -> bool) -> CutFate {
    match now {
        Some(now) if now == made => CutFate::Keep,
        Some(_) => CutFate::Remake,
        None if used() => CutFate::Keep,
        None => CutFate::Drop,
    }
}

/// The bindings of a texture that cuts.
fn cut_bindings(
    gpu: &GpuImage,
    layout: &BindGroupLayoutDescriptor,
    (cache, device): (&PipelineCache, &RenderDevice),
) -> (TextureViewId, BindGroup) {
    let bindings = device.create_bind_group(
        "shadow_tiles_cut",
        &cache.get_bind_group_layout(layout),
        &BindGroupEntries::sequential((&gpu.texture_view, &gpu.sampler)),
    );
    (gpu.texture_view.id(), bindings)
}

/// Lets go of the bindings of the textures that are unloaded, so their
/// memory is freed, and makes them anew for those that were replaced, for
/// which both layers are drawn again. Draw calls are kept from frame to
/// frame, and one whose texture has no bindings is left out. So an unloaded
/// texture's bindings stay while a draw call uses them.
fn refresh_cuts(
    pipelines: &mut Pipelines,
    images: &RenderAssets<GpuImage>,
    (ready, kept): (&mut Ready, &mut Kept),
    on: (&PipelineCache, &RenderDevice),
) {
    let Pipelines {
        cuts, cut_layout, ..
    } = pipelines;
    let cuts_by = |layer: &Layer, id| layer.batches.iter().any(|batch| batch.cut == Some(id));
    cuts.retain(|&id, made| {
        let now = images.get(id);
        let view = now.map(|gpu| gpu.texture_view.id());
        let used = || cuts_by(&ready.layer, id) || cuts_by(&kept.layer, id);
        match cut_fate(&made.0, view.as_ref(), used) {
            CutFate::Keep => true,
            CutFate::Drop => false,
            CutFate::Remake => {
                if let Some(gpu) = now {
                    *made = cut_bindings(gpu, cut_layout, on);
                }
                ready.made_of = None;
                ready.slot_hashes = [None; kjk_game::shadows::TILES];
                kept.redraw |= cuts_by(&kept.layer, id);
                true
            }
        }
    });
}

/// One layer's draw calls, and what its shaders read on the GPU: the
/// draws and the matrices. `bindings` binds the two buffers and the sway
/// list, and is made again only when one of them is made again.
struct Layer {
    batches: Vec<Batch>,
    draws: RawBufferVec<GpuDraw>,
    matrices: RawBufferVec<Mat4>,
    bindings: Option<(BindGroup, [BufferId; 3])>,
}

impl Default for Layer {
    fn default() -> Layer {
        Layer {
            batches: Vec::new(),
            draws: RawBufferVec::new(BufferUsages::STORAGE),
            matrices: RawBufferVec::new(BufferUsages::STORAGE),
            bindings: None,
        }
    }
}

impl Layer {
    /// Takes new draw calls and their draws.
    fn take(&mut self, batches: Vec<Batch>, draws: Vec<GpuDraw>) {
        self.batches = batches;
        *self.draws.values_mut() = draws;
    }

    /// Takes `matrices`, and leaves its own list in their place, to be
    /// filled again.
    fn pose(&mut self, matrices: &mut Vec<Mat4>) {
        std::mem::swap(self.matrices.values_mut(), matrices);
        // A storage buffer may not be empty.
        if self.matrices.is_empty() {
            self.matrices.push(Mat4::IDENTITY);
        }
    }

    /// Writes the matrices to the GPU, and the draws with `draws`. Each
    /// buffer is made with room to spare, so it is not made again each time
    /// its list grows by one. Then binds them with the sway list `sway`.
    fn write(
        &mut self,
        (draws, sway): (bool, Option<&Buffer>),
        pipelines: &Pipelines,
        (cache, device, queue): (&PipelineCache, &RenderDevice, &RenderQueue),
    ) {
        if draws && !self.draws.is_empty() {
            let room = self.draws.len().next_power_of_two();
            self.draws.reserve(room, device);
            self.draws.write_buffer(device, queue);
        }
        let room = self.matrices.len().next_power_of_two();
        self.matrices.reserve(room, device);
        self.matrices.write_buffer(device, queue);
        let (Some(matrices), Some(draws), Some(sway)) =
            (self.matrices.buffer(), self.draws.buffer(), sway)
        else {
            self.bindings = None;
            return;
        };
        let made_of = [matrices.id(), draws.id(), sway.id()];
        if self.bindings.as_ref().is_some_and(|(_, of)| *of == made_of) {
            return;
        }
        let bindings = device.create_bind_group(
            "shadow_tiles",
            &cache.get_bind_group_layout(&pipelines.layout),
            &BindGroupEntries::sequential((
                matrices.as_entire_binding(),
                draws.as_entire_binding(),
                sway.as_entire_binding(),
            )),
        );
        self.bindings = Some((bindings, made_of));
    }

    /// Writes only `self.draws` and binds it against an existing `matrices`
    /// buffer (used by partial Layer 0 dirty redraws).
    fn write_draws_with_matrices(
        &mut self,
        matrices: Option<&Buffer>,
        sway: Option<&Buffer>,
        pipelines: &Pipelines,
        (cache, device, queue): (&PipelineCache, &RenderDevice, &RenderQueue),
    ) {
        if !self.draws.is_empty() {
            let room = self.draws.len().next_power_of_two();
            self.draws.reserve(room, device);
            self.draws.write_buffer(device, queue);
        }
        let (Some(matrices), Some(draws), Some(sway)) = (matrices, self.draws.buffer(), sway)
        else {
            self.bindings = None;
            return;
        };
        let made_of = [matrices.id(), draws.id(), sway.id()];
        if self.bindings.as_ref().is_some_and(|(_, of)| *of == made_of) {
            return;
        }
        let bindings = device.create_bind_group(
            "shadow_tiles_dirty",
            &cache.get_bind_group_layout(&pipelines.layout),
            &BindGroupEntries::sequential((
                matrices.as_entire_binding(),
                draws.as_entire_binding(),
                sway.as_entire_binding(),
            )),
        );
        self.bindings = Some((bindings, made_of));
    }
}

/// The characters' layer, ready for the pass. `made_of` is the generation
/// of the jobs its draw calls were made of (`TileJobs::generation`), once
/// every mesh, pipeline and texture of theirs was ready. While the jobs
/// stay at it, the draw calls are kept. `live` is whether this frame has
/// anything to draw. `still` is whether the frame's draws and matrices are
/// the same as the frame's before: the layer then holds its picture
/// already, and is not drawn again. `pieces` are the casting characters'
/// meshes for their acceleration structures, made with the draw calls.
/// `posed` is whether the skin-once pass places the vertices again this
/// frame, which it does when a matrix has changed.
#[derive(Resource)]
pub(crate) struct Ready {
    layer: Layer,
    dirty_layer: Layer,
    dirty_rects: Vec<UVec4>,
    slot_hashes: [Option<u64>; kjk_game::shadows::TILES],
    last_atlas_id: Option<TextureId>,
    sway_epoch: u64,
    full_clear: bool,
    made_of: Option<u64>,
    live: bool,
    still: bool,
    pieces: Vec<RayPiece>,
    ray_hashes: HashMap<(u32, AssetId<Mesh>, u16), u64>,
    posed: bool,
}

impl Default for Ready {
    fn default() -> Ready {
        Ready {
            layer: Layer::default(),
            dirty_layer: Layer::default(),
            dirty_rects: Vec::new(),
            slot_hashes: [None; kjk_game::shadows::TILES],
            last_atlas_id: None,
            sway_epoch: 0,
            full_clear: true,
            made_of: None,
            live: false,
            still: false,
            pieces: Vec::new(),
            ray_hashes: HashMap::new(),
            posed: false,
        }
    }
}

impl Ready {
    /// The casting characters' meshes for their acceleration structures.
    pub(crate) fn ray_pieces(&self) -> &[RayPiece] {
        &self.pieces
    }

    /// The matrices the pass's shaders read this frame. A rigid piece's
    /// matrix (`RayPlaced::Rigid`) is among them.
    pub(crate) fn matrices(&self) -> &[Mat4] {
        self.layer.matrices.values()
    }

    /// Whether the skin-once pass places the characters' vertices again
    /// this frame.
    pub(crate) fn moved(&self) -> bool {
        self.posed
    }
}

/// One mesh of a casting character, for its acceleration structure
/// (`ray_structures`). `number` is its instance's number (`RayDraw`). A
/// mesh cut by a texture is not `opaque`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RayPiece {
    pub key: (u32, AssetId<Mesh>, u16),
    pub mesh: AssetId<Mesh>,
    pub placed: RayPlaced,
    pub number: u32,
    pub dirty: bool,
    first_mat: u32,
    mat_count: u16,
}

/// Where a character's mesh is placed for its structure.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RayPlaced {
    /// Its vertices are placed in the world by the skin-once pass: its
    /// first vertex there, and how many it has.
    Posed {
        first: u32,
        count: u32,
    },
    /// It has no skin, and one matrix places it: its place among the
    /// matrices (`Ready::matrices`).
    Rigid(u32),
    Swayed {
        matrix: u32,
        first: u32,
        count: u32,
    },
}

/// The pieces of `rays`, each given to the skin-once pass when its vertices
/// are skinned. Also how many are not ready yet: a mesh not on the GPU, or
/// that pass's pipeline still compiling. A skinned mesh that pass cannot
/// read gets no structure.
fn pieces_of(
    rays: &[RayDraw],
    finder: &Finder,
    skin: &mut SkinOnce,
    sway: Option<&kjk_game::dangly::SwayWrites>,
) -> (Vec<RayPiece>, usize) {
    let state = skin.state(finder.cache);
    let mut waiting = 0;
    let mut pieces = Vec::with_capacity(rays.len());
    for draw in rays {
        let Some(mesh) = finder.meshes.get(draw.mesh) else {
            waiting += 1;
            continue;
        };
        let placed = match (draw.kind, state) {
            (Kind::Rigid, _) => match sway.and_then(|sway| sway.run_of(draw.mesh)) {
                Some((first, count)) => RayPlaced::Swayed {
                    matrix: draw.first,
                    first,
                    count,
                },
                None => RayPlaced::Rigid(draw.first),
            },
            (_, skin_once::State::Off) => continue,
            (_, skin_once::State::Compiling) => {
                waiting += 1;
                continue;
            }
            (kind, skin_once::State::Ready) => {
                let Some(first) = skin.job(
                    (draw.mesh, draw.first, kind == Kind::Baked),
                    (finder.meshes, finder.allocator),
                ) else {
                    continue;
                };
                RayPlaced::Posed {
                    first,
                    count: mesh.vertex_count,
                }
            }
        };
        pieces.push(RayPiece {
            key: (draw.model, draw.mesh, draw.ordinal),
            mesh: draw.mesh,
            placed,
            number: draw.number,
            dirty: true,
            first_mat: draw.first,
            mat_count: draw.mat_count,
        });
    }
    (pieces, waiting)
}

/// A new kept plan's draws and matrices, waiting to be drawn.
struct KeptWaiting {
    draws: Vec<TileDraw>,
    matrices: Vec<Mat4>,
}

/// The kept layer. `waiting` holds a new plan until its meshes and
/// pipelines are ready (`KEPT_WAIT`). `redraw` is set when the layer must
/// be drawn again: for a new plan, or a new atlas.
#[derive(Resource, Default)]
pub(crate) struct Kept {
    generation: u64,
    waiting: Option<KeptWaiting>,
    waited: u32,
    layer: Layer,
    redraw: bool,
}

/// A view of each of the atlas's layers, made once for its texture.
#[derive(Resource, Default)]
pub(crate) struct LayerViews {
    texture: Option<TextureId>,
    layers: Vec<TextureView>,
}

fn init(mut commands: Commands, device: Res<RenderDevice>) {
    // A binding may not be empty, so each buffer holds at least one entry.
    let layout = BindGroupLayoutDescriptor::new(
        "shadow_tiles",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX,
            (
                storage_buffer_read_only_sized(false, NonZero::new(size_of::<Mat4>() as u64)),
                storage_buffer_read_only_sized(false, NonZero::new(size_of::<GpuDraw>() as u64)),
                storage_buffer_read_only_sized(
                    false,
                    NonZero::new(kjk_game::dangly::SLOT_BYTES as u64),
                ),
            ),
        ),
    );
    let cut_layout = BindGroupLayoutDescriptor::new(
        "shadow_tiles_cut",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let clear_shader = device.create_and_validate_shader_module(ShaderModuleDescriptor {
        label: Some("shadow_tiles_clear"),
        source: ShaderSource::Wgsl(CLEAR_SHADER.into()),
    });
    let clear_pipeline = device.create_render_pipeline(&RawRenderPipelineDescriptor {
        label: Some("shadow_tiles_clear"),
        layout: None,
        vertex: RawVertexState {
            module: &clear_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..default()
        },
        depth_stencil: Some(DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Always),
            stencil: default(),
            bias: default(),
        }),
        multisample: MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    });
    commands.insert_resource(Pipelines {
        layout,
        cut_layout,
        clear_pipeline,
        ids: HashMap::new(),
        cuts: HashMap::new(),
    });
    commands.init_resource::<Ready>();
    commands.init_resource::<Kept>();
    commands.init_resource::<LayerViews>();
}

/// The pipeline drawing a mesh of `layout` into the atlas. It writes depth
/// alone, from both faces. Its fragment shader keeps each instance in its
/// tile, and with `cut` throws away where the texture's alpha is under
/// half. None when the mesh lacks what the pipeline reads.
fn pipeline(
    layout: &MeshVertexBufferLayoutRef,
    (kind, cut): (Kind, bool),
    pipelines: &Pipelines,
) -> Option<RenderPipelineDescriptor> {
    let mut attributes = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
    let mut shader_defs = Vec::new();
    if kind == Kind::Posed {
        // The placed vertices are the first vertex buffer. The mesh's own
        // is the second, read for its texture coordinates alone.
        attributes.clear();
        shader_defs.push("POSED".into());
    } else if kind != Kind::Rigid {
        attributes.push(Mesh::ATTRIBUTE_JOINT_INDEX.at_shader_location(1));
        attributes.push(Mesh::ATTRIBUTE_JOINT_WEIGHT.at_shader_location(2));
        shader_defs.push("SKINNED".into());
    }
    if kind == Kind::Rigid && layout.0.contains(kjk_game::dangly::SLOT) {
        attributes.push(kjk_game::dangly::SLOT.at_shader_location(7));
        shader_defs.push("DANGLY".into());
    }
    if kind == Kind::Skinned && layout.0.contains(kjk_game::dangly::SLOT) {
        attributes.push(kjk_game::dangly::SLOT.at_shader_location(7));
        shader_defs.push("CLOTH".into());
    }
    if kind == Kind::Baked {
        attributes.push(PLACE_1.at_shader_location(4));
        attributes.push(PLACE_2.at_shader_location(5));
        attributes.push(PLACE_3.at_shader_location(6));
        shader_defs.push("BAKED".into());
    }
    let mut bindings = vec![pipelines.layout.clone()];
    if cut {
        attributes.push(Mesh::ATTRIBUTE_UV_0.at_shader_location(3));
        shader_defs.push("CUT".into());
        bindings.push(pipelines.cut_layout.clone());
    }
    let mut buffers = Vec::new();
    if kind == Kind::Posed {
        buffers.push(VertexBufferLayout::from_vertex_formats(
            VertexStepMode::Vertex,
            [VertexFormat::Float32x4],
        ));
    }
    if !attributes.is_empty() {
        buffers.push(layout.0.get_layout(&attributes).ok()?);
    }
    Some(RenderPipelineDescriptor {
        label: Some("shadow_tiles".into()),
        layout: bindings,
        vertex: VertexState {
            shader: SHADER,
            shader_defs: shader_defs.clone(),
            buffers,
            ..default()
        },
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: SHADER,
            shader_defs,
            entry_point: None,
            targets: Vec::new(),
        }),
        primitive: PrimitiveState {
            cull_mode: None,
            ..default()
        },
        depth_stencil: Some(DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Less),
            stencil: default(),
            bias: default(),
        }),
        ..default()
    })
}

/// What finding the draws' meshes, pipelines and textures reads.
struct Finder<'a> {
    meshes: &'a RenderAssets<RenderMesh>,
    allocator: &'a MeshAllocator,
    images: &'a RenderAssets<GpuImage>,
    cache: &'a PipelineCache,
    device: &'a RenderDevice,
}

/// Finds each draw's mesh, pipeline and cutting texture, and makes one
/// draw call of each mesh's draws. Also how many draws are not ready yet:
/// a mesh not on the GPU, a pipeline still compiling or a texture still
/// loading. With `skin`, a skinned mesh or a shadow mesh is given to the
/// skin-once pass, whose jobs are made anew here, and is drawn from the
/// vertices that pass places. Such a mesh under two skins is two draw
/// calls. While that pass's pipeline is compiling, the mesh is skinned in
/// this pass's shader, and its draw counts as not ready.
fn batches_of(
    draws: &[TileDraw],
    pipelines: &mut Pipelines,
    finder: &Finder,
    mut skin: Option<&mut SkinOnce>,
) -> (Vec<Batch>, Vec<GpuDraw>, usize) {
    let mut waiting = 0;
    let mut sorted = Vec::with_capacity(draws.len());
    let skins = skin
        .as_deref()
        .map_or(skin_once::State::Off, |skin| skin.state(finder.cache));
    if let Some(skin) = skin.as_deref_mut() {
        skin.clear();
    }
    for draw in draws {
        let Some(mesh) = finder.meshes.get(draw.mesh) else {
            waiting += 1;
            continue;
        };
        let mut kind = draw.kind;
        let mut posed = None;
        if kind != Kind::Rigid {
            match skins {
                skin_once::State::Off => {}
                skin_once::State::Compiling => waiting += 1,
                skin_once::State::Ready => {
                    posed = skin.as_deref_mut().and_then(|skin| {
                        skin.job(
                            (draw.mesh, draw.first, kind == Kind::Baked),
                            (finder.meshes, finder.allocator),
                        )
                    });
                    if posed.is_some() {
                        kind = Kind::Posed;
                    }
                }
            }
        }
        // A cut needs the texture on the GPU and the mesh's UVs. A mesh
        // with none casts whole.
        let mut cut = draw.cut;
        let mut id = None;
        for with_cut in [cut.is_some(), false] {
            let key = (mesh.layout.clone(), kind, with_cut);
            let found = match pipelines.ids.get(&key) {
                Some(&found) => found,
                None => {
                    let found = pipeline(&mesh.layout, (kind, with_cut), pipelines)
                        .map(|descriptor| finder.cache.queue_render_pipeline(descriptor));
                    pipelines.ids.insert(key, found);
                    found
                }
            };
            if found.is_some() {
                id = found;
                if !with_cut {
                    cut = None;
                }
                break;
            }
        }
        let Some(id) = id else {
            continue;
        };
        if let Some(image) = cut
            && !pipelines.cuts.contains_key(&image)
        {
            let Some(gpu) = finder.images.get(image) else {
                waiting += 1;
                continue;
            };
            let on = (finder.cache, finder.device);
            let bindings = cut_bindings(gpu, &pipelines.cut_layout, on);
            pipelines.cuts.insert(image, bindings);
        }
        if finder.cache.get_render_pipeline(id).is_none() {
            waiting += 1;
        }
        sorted.push((id, cut, draw.mesh, posed, [draw.tile, draw.first]));
    }
    // A mesh's draws follow one another, so one call draws them all.
    sorted.sort_unstable_by_key(|&(id, cut, mesh, posed, _)| (id, cut, mesh, posed));
    let mut batches: Vec<Batch> = Vec::new();
    let mut gpu = Vec::with_capacity(sorted.len());
    for (id, cut, mesh, posed, draw) in sorted {
        let index = gpu.len() as u32;
        match batches.last_mut() {
            Some(batch)
                if (batch.pipeline, batch.cut, batch.mesh, batch.posed)
                    == (id, cut, mesh, posed) =>
            {
                batch.instances.end = index + 1;
            }
            _ => {
                // Its mesh was on the GPU a moment ago.
                let Some(layout) = finder.meshes.get(mesh).map(|mesh| mesh.layout.clone()) else {
                    continue;
                };
                batches.push(Batch {
                    pipeline: id,
                    cut,
                    mesh,
                    layout,
                    posed,
                    instances: index..index + 1,
                });
            }
        }
        gpu.push(draw);
    }
    (batches, gpu, waiting)
}

fn hash_u64(hash: &mut u64, v: u64) {
    *hash ^= v;
    *hash = hash.wrapping_mul(0x9e37_79b9_7f4a_7c15);
}

struct HashAcc(u64);

impl std::hash::Hasher for HashAcc {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            hash_u64(&mut self.0, u64::from(b));
        }
    }

    fn write_u64(&mut self, i: u64) {
        hash_u64(&mut self.0, i);
    }
}

fn hash_val<T: std::hash::Hash>(hash: &mut u64, v: &T) {
    let mut acc = HashAcc(*hash);
    v.hash(&mut acc);
    *hash = acc.0;
}

fn hash_mat4(hash: &mut u64, m: &Mat4) {
    for f in m.to_cols_array() {
        hash_u64(hash, u64::from(f.to_bits()));
    }
}

/// Makes the characters' draw calls when their draws have changed, and
/// writes the matrices for the shaders when any of them has. Makes and
/// writes the kept layer's when a new plan is ready.
#[allow(clippy::too_many_arguments)]
fn prepare(
    mut jobs: ResMut<TileJobs>,
    cfg: Res<ShadowAtlasConfig>,
    (meshes, allocator, images): (
        Res<RenderAssets<RenderMesh>>,
        Res<MeshAllocator>,
        Res<RenderAssets<GpuImage>>,
    ),
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<Pipelines>,
    (mut ready, mut kept, mut skin): (ResMut<Ready>, ResMut<Kept>, ResMut<SkinOnce>),
    (device, queue): (Res<RenderDevice>, Res<RenderQueue>),
    rays: Option<Res<kjk_game::render_options::RayQueries>>,
    (lists, sway): (
        Res<RenderAssets<GpuShaderBuffer>>,
        Option<Res<kjk_game::dangly::SwayWrites>>,
    ),
) {
    let started = Instant::now();
    refresh_cuts(
        &mut pipelines,
        &images,
        (&mut ready, &mut kept),
        (&cache, &device),
    );
    let list = lists
        .get(kjk_game::dangly::SWAY.id())
        .map(|list| &list.buffer);
    // The skin-once pass places the characters while the structures are
    // traced, and otherwise only when `KJK_SKIN_ONCE=on` asks for it.
    skin.set_used(rays.is_some_and(|rays| rays.traced));
    let finder = Finder {
        meshes: &meshes,
        allocator: &allocator,
        images: &images,
        cache: &cache,
        device: &device,
    };
    let gpu = (&*cache, &*device, &*queue);
    let ready = &mut *ready;
    let jobs = &mut *jobs;
    if sway.as_ref().is_some_and(|s| s.sent()) {
        ready.sway_epoch = ready.sway_epoch.wrapping_add(1);
    }
    let atlas_id = images.get(&ATLAS).map(|atlas| atlas.texture.id());
    let atlas_changed = atlas_id != ready.last_atlas_id;
    if atlas_changed {
        ready.last_atlas_id = atlas_id;
        ready.slot_hashes = [None; kjk_game::shadows::TILES];
    }
    if meshes.is_changed() {
        skin.stir();
    }
    if STALE.swap(false, Ordering::Relaxed) {
        ready.made_of = None;
        ready.slot_hashes = [None; kjk_game::shadows::TILES];
    }
    ready.live = false;
    ready.still = false;
    ready.posed = false;
    ready.full_clear = true;
    ready.dirty_rects.clear();
    if jobs.draws.is_empty() && jobs.rays.is_empty() {
        skin.rest();
        ready.pieces.clear();
        ready.ray_hashes.clear();
        ready.slot_hashes = [None; kjk_game::shadows::TILES];
        kjk_game::render_facts::note(kjk_game::render_facts::Fact::L0TilesDrawn, 0);
        kjk_game::render_facts::note(kjk_game::render_facts::Fact::L0TilesReused, 0);
    } else {
        let remade = ready.made_of != Some(jobs.generation);
        if remade {
            let (batches, draws, mut waiting) =
                batches_of(&jobs.draws, &mut pipelines, &finder, Some(&mut skin));
            // The casters' meshes for their structures share the tiles'
            // jobs where they have tiles.
            let (pieces, unready) = pieces_of(&jobs.rays, &finder, &mut skin, sway.as_deref());
            waiting += unready;
            ready.layer.take(batches, draws);
            ready.pieces = pieces;
            ready.made_of = (waiting == 0).then_some(jobs.generation);
            if waiting != 0 {
                ready.slot_hashes = [None; kjk_game::shadows::TILES];
            }
            REMADE.fetch_add(1, Ordering::Relaxed);
        }
        if !ready.layer.batches.is_empty() || !ready.pieces.is_empty() {
            ready.live = !ready.layer.batches.is_empty();
            // The same draws, matrices, and mesh buffers as the frame before:
            // the GPU has them, and the layer has their picture.
            // If Bevy mutated any mesh in-place (e.g. live morph sliders), force
            // re-skinning, shadow-tile refresh, and RT posed-BLAS rebuild.
            let meshes_stirred = skin.is_stirred();
            let matrices_same = !remade
                && !atlas_changed
                && !meshes_stirred
                && *ready.layer.matrices.values() == jobs.matrices;
            if matrices_same {
                ready.still = true;
                for piece in &mut ready.pieces {
                    piece.dirty = false;
                }
                STILL.fetch_add(1, Ordering::Relaxed);
                let reused = jobs.tiles.len() as u64;
                L0_TILES_REUSED.fetch_add(reused, Ordering::Relaxed);
                kjk_game::render_facts::note(kjk_game::render_facts::Fact::L0TilesDrawn, 0);
                kjk_game::render_facts::note(
                    kjk_game::render_facts::Fact::L0TilesReused,
                    reused as u32,
                );
            } else {
                ready.posed = true;
                if meshes_stirred {
                    ready.slot_hashes = [None; kjk_game::shadows::TILES];
                }
                ready.layer.pose(&mut jobs.matrices);
                ready.layer.write((remade, list), &pipelines, gpu);
                // A mesh written anew since its job was made: the draw
                // calls and the jobs are made anew for the next frame.
                let read = (ready.layer.matrices.buffer(), list);
                if !skin.refresh((&meshes, &allocator), read, gpu) {
                    ready.made_of = None;
                    ready.slot_hashes = [None; kjk_game::shadows::TILES];
                }
                if !ready.pieces.is_empty() {
                    let mats = ready.layer.matrices.values();
                    let mut next_hashes = HashMap::with_capacity(ready.pieces.len());
                    for piece in &mut ready.pieces {
                        let mut h = 0xcbf2_9ce4_8422_2325u64;
                        match piece.placed {
                            RayPlaced::Posed { first, count } => {
                                hash_u64(&mut h, u64::from(first));
                                hash_u64(&mut h, u64::from(count));
                            }
                            RayPlaced::Swayed { first, count, .. } => {
                                hash_u64(&mut h, u64::from(first));
                                hash_u64(&mut h, u64::from(count));
                                hash_u64(&mut h, ready.sway_epoch);
                            }
                            RayPlaced::Rigid(_) => {}
                        }
                        let start = piece.first_mat as usize;
                        let end = start.saturating_add(usize::from(piece.mat_count));
                        if let Some(slice) = mats.get(start..end) {
                            for m in slice {
                                hash_mat4(&mut h, m);
                            }
                        }
                        piece.dirty =
                            meshes_stirred || ready.ray_hashes.get(&piece.key) != Some(&h);
                        next_hashes.insert(piece.key, h);
                    }
                    ready.ray_hashes = next_hashes;
                }

                if dirty_cache_enabled()
                    && ready.made_of.is_some()
                    && !atlas_changed
                    && !jobs.tiles.is_empty()
                    && jobs.rays.is_empty()
                {
                    let mut tile_hashes: Vec<u64> = jobs
                        .tiles
                        .iter()
                        .map(|&(rect, view_proj)| {
                            let mut h = 0xcbf2_9ce4_8422_2325u64;
                            for c in rect.to_array() {
                                hash_u64(&mut h, u64::from(c));
                            }
                            hash_mat4(&mut h, &view_proj);
                            h
                        })
                        .collect();
                    let mats = ready.layer.matrices.values();
                    for draw in &jobs.draws {
                        let Some(h) = tile_hashes.get_mut(draw.tile as usize) else {
                            continue;
                        };
                        hash_val(h, &draw.mesh);
                        hash_u64(h, draw.kind as u64);
                        hash_u64(h, u64::from(draw.mat_count));
                        hash_u64(h, draw.cut.is_some() as u64);
                        if let Some(id) = draw.cut {
                            hash_val(h, &id);
                        }
                        if sway.as_ref().is_some_and(|s| s.run_of(draw.mesh).is_some()) {
                            hash_u64(h, ready.sway_epoch);
                        }
                        let start = draw.first as usize;
                        let end = start.saturating_add(usize::from(draw.mat_count));
                        if let Some(slice) = mats.get(start..end) {
                            for m in slice {
                                hash_mat4(h, m);
                            }
                        }
                    }

                    let mut dirty_flags = vec![false; jobs.tiles.len()];
                    let mut dirty_rects = Vec::new();
                    let mut next_hashes = [None; kjk_game::shadows::TILES];
                    let mut all_slots_valid = true;
                    for (t_idx, &(rect, _)) in jobs.tiles.iter().enumerate() {
                        let Some(atlas_slot) = slot_index_of(rect, *cfg) else {
                            all_slots_valid = false;
                            break;
                        };
                        let h = tile_hashes[t_idx];
                        next_hashes[atlas_slot] = Some(h);
                        if ready.slot_hashes[atlas_slot] != Some(h) {
                            dirty_flags[t_idx] = true;
                            dirty_rects.push(rect);
                        }
                    }

                    if all_slots_valid {
                        let dirty_count = dirty_rects.len();
                        let active_count = jobs.tiles.len();
                        ready.slot_hashes = next_hashes;
                        if dirty_count == 0 {
                            ready.still = true;
                            ready.full_clear = false;
                            STILL.fetch_add(1, Ordering::Relaxed);
                            L0_TILES_REUSED.fetch_add(active_count as u64, Ordering::Relaxed);
                            kjk_game::render_facts::note(
                                kjk_game::render_facts::Fact::L0TilesDrawn,
                                0,
                            );
                            kjk_game::render_facts::note(
                                kjk_game::render_facts::Fact::L0TilesReused,
                                active_count as u32,
                            );
                        } else if dirty_count * 4 >= active_count * 3 {
                            ready.full_clear = true;
                            L0_TILES_DRAWN.fetch_add(active_count as u64, Ordering::Relaxed);
                            L0_FULL_PASSES.fetch_add(1, Ordering::Relaxed);
                            kjk_game::render_facts::note(
                                kjk_game::render_facts::Fact::L0TilesDrawn,
                                active_count as u32,
                            );
                            kjk_game::render_facts::note(
                                kjk_game::render_facts::Fact::L0TilesReused,
                                0,
                            );
                        } else {
                            let all_draws = ready.layer.draws.values();
                            let mut dirty_draws = Vec::new();
                            let mut dirty_batches = Vec::new();
                            for batch in &ready.layer.batches {
                                let start = dirty_draws.len() as u32;
                                let range =
                                    batch.instances.start as usize..batch.instances.end as usize;
                                if let Some(slice) = all_draws.get(range) {
                                    for &[tile_idx, first_mat] in slice {
                                        if dirty_flags
                                            .get(tile_idx as usize)
                                            .copied()
                                            .unwrap_or(true)
                                        {
                                            dirty_draws.push([tile_idx, first_mat]);
                                        }
                                    }
                                }
                                let end = dirty_draws.len() as u32;
                                if end > start {
                                    dirty_batches.push(Batch {
                                        pipeline: batch.pipeline,
                                        cut: batch.cut,
                                        mesh: batch.mesh,
                                        layout: batch.layout.clone(),
                                        posed: batch.posed,
                                        instances: start..end,
                                    });
                                }
                            }
                            ready.dirty_layer.take(dirty_batches, dirty_draws);
                            ready.dirty_layer.write_draws_with_matrices(
                                ready.layer.matrices.buffer(),
                                list,
                                &pipelines,
                                gpu,
                            );
                            if ready.dirty_layer.bindings.is_some() {
                                ready.full_clear = false;
                                ready.dirty_rects = dirty_rects;
                                let reused = active_count - dirty_count;
                                L0_TILES_DRAWN.fetch_add(dirty_count as u64, Ordering::Relaxed);
                                L0_TILES_REUSED.fetch_add(reused as u64, Ordering::Relaxed);
                                L0_PARTIAL_PASSES.fetch_add(1, Ordering::Relaxed);
                                kjk_game::render_facts::note(
                                    kjk_game::render_facts::Fact::L0TilesDrawn,
                                    dirty_count as u32,
                                );
                                kjk_game::render_facts::note(
                                    kjk_game::render_facts::Fact::L0TilesReused,
                                    reused as u32,
                                );
                            }
                        }
                    } else {
                        ready.slot_hashes = [None; kjk_game::shadows::TILES];
                        L0_TILES_DRAWN.fetch_add(jobs.tiles.len() as u64, Ordering::Relaxed);
                        L0_FULL_PASSES.fetch_add(1, Ordering::Relaxed);
                        kjk_game::render_facts::note(
                            kjk_game::render_facts::Fact::L0TilesDrawn,
                            jobs.tiles.len() as u32,
                        );
                        kjk_game::render_facts::note(
                            kjk_game::render_facts::Fact::L0TilesReused,
                            0,
                        );
                    }
                } else {
                    ready.slot_hashes = [None; kjk_game::shadows::TILES];
                    let active = jobs.tiles.len();
                    L0_TILES_DRAWN.fetch_add(active as u64, Ordering::Relaxed);
                    if active > 0 {
                        L0_FULL_PASSES.fetch_add(1, Ordering::Relaxed);
                    }
                    kjk_game::render_facts::note(
                        kjk_game::render_facts::Fact::L0TilesDrawn,
                        active as u32,
                    );
                    kjk_game::render_facts::note(kjk_game::render_facts::Fact::L0TilesReused, 0);
                }
            }
        }
    }
    let kept = &mut *kept;
    if let Some(waiting) = &mut kept.waiting {
        let (batches, draws, unready) = batches_of(&waiting.draws, &mut pipelines, &finder, None);
        if unready == 0 || kept.waited >= KEPT_WAIT {
            kept.layer.take(batches, draws);
            kept.layer.pose(&mut waiting.matrices);
            kept.layer.write((true, list), &pipelines, gpu);
            kept.waiting = None;
            kept.redraw = true;
        } else {
            kept.waited += 1;
        }
    }
    PREPARE.add(started);
}

/// What drawing a layer's batches reads.
struct Drawer<'a> {
    pipelines: &'a Pipelines,
    cache: &'a PipelineCache,
    meshes: &'a RenderAssets<RenderMesh>,
    allocator: &'a MeshAllocator,
    /// The vertices the skin-once pass places.
    skinned: Option<&'a Buffer>,
}

/// Draws `layer`'s batches into the atlas's layer `view`, cleared first.
/// Returns the draw calls made.
fn draw_layer(ctx: &mut RenderContext, view: &TextureView, layer: &Layer, drawer: &Drawer) -> u64 {
    // The tracked pass skips a pipeline, binding or buffer already set.
    // Most meshes share a few of the allocator's buffers.
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("shadow_tiles"),
        color_attachments: &[],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(1.0),
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    draw_batches(&mut pass, layer, drawer)
}

fn draw_dirty_layer(
    ctx: &mut RenderContext,
    view: &TextureView,
    layer: &Layer,
    dirty_rects: &[UVec4],
    atlas_size: u32,
    drawer: &Drawer,
) -> u64 {
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("shadow_tiles_dirty"),
        color_attachments: &[],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: LoadOp::Load,
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_render_pipeline(&drawer.pipelines.clear_pipeline);
    for &rect in dirty_rects {
        pass.set_scissor_rect(rect.x, rect.y, rect.z, rect.w);
        pass.draw(0..3, 0..1);
    }
    pass.set_scissor_rect(0, 0, atlas_size, atlas_size);
    draw_batches(&mut pass, layer, drawer)
}

fn draw_batches<'a>(
    pass: &mut bevy::render::render_phase::TrackedRenderPass<'a>,
    layer: &'a Layer,
    drawer: &'a Drawer<'a>,
) -> u64 {
    let Some((bindings, _)) = &layer.bindings else {
        return 0;
    };
    if layer.batches.is_empty() {
        return 0;
    }
    pass.set_bind_group(0, bindings, &[]);
    let mut calls = 0u64;
    for batch in &layer.batches {
        let mesh_id = batch.mesh;
        let Some(render) = drawer.cache.get_render_pipeline(batch.pipeline) else {
            continue;
        };
        let (Some(mesh), Some(vertices)) = (
            drawer.meshes.get(mesh_id),
            drawer.allocator.mesh_vertex_slice(&mesh_id),
        ) else {
            continue;
        };
        // The pipeline was made for the layout the mesh had. A mesh
        // written anew with another layout is left out this frame, and the
        // draw calls are made anew for the next.
        if mesh.layout != batch.layout {
            STALE.store(true, Ordering::Relaxed);
            continue;
        }
        if let Some(image) = batch.cut {
            let Some((_, cut)) = drawer.pipelines.cuts.get(&image) else {
                continue;
            };
            pass.set_bind_group(1, cut, &[]);
        }
        pass.set_render_pipeline(render);
        // A mesh's first vertex is the draw's base vertex. A posed mesh
        // has two vertex buffers with a first vertex each, so each is
        // bound from the mesh's first vertex on, and the base is 0.
        let (base, plain) = match batch.posed {
            None => {
                pass.set_vertex_buffer(0, vertices.buffer.slice(..));
                (vertices.range.start, vertices.range.clone())
            }
            Some(first) => {
                let Some(skinned) = drawer.skinned else {
                    continue;
                };
                pass.set_vertex_buffer(0, skinned.slice(skin_once::PLACED * u64::from(first)..));
                if batch.cut.is_some() {
                    let stride = mesh.layout.0.layout().array_stride;
                    let from = stride * u64::from(vertices.range.start);
                    pass.set_vertex_buffer(1, vertices.buffer.slice(from..));
                }
                (0, 0..mesh.vertex_count)
            }
        };
        let instances = batch.instances.clone();
        match &mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                index_format,
                count,
            } => {
                let Some(indices) = drawer.allocator.mesh_index_slice(&mesh_id) else {
                    continue;
                };
                pass.set_index_buffer(indices.buffer.slice(..), *index_format);
                pass.draw_indexed(
                    indices.range.start..indices.range.start + count,
                    base as i32,
                    instances,
                );
            }
            RenderMeshBufferInfo::NonIndexed => {
                pass.draw(plain, instances);
            }
        }
        calls += 1;
    }
    calls
}

/// Draws the characters' tiles into layer 0, and the kept tiles into layer
/// 1 when they must be drawn again. Places the characters' vertices first,
/// for the tiles and for their acceleration structures
/// (`ray_structures::build`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    ready: Res<Ready>,
    mut kept: ResMut<Kept>,
    mut views: ResMut<LayerViews>,
    cfg: Res<ShadowAtlasConfig>,
    (pipelines, skin): (Res<Pipelines>, Res<SkinOnce>),
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    (meshes, allocator): (Res<RenderAssets<RenderMesh>>, Res<MeshAllocator>),
    mut ctx: RenderContext,
) {
    let started = Instant::now();
    let Some(atlas) = images.get(&ATLAS) else {
        DRAW.add(started);
        return;
    };
    // A new atlas holds no kept tiles, and no picture of the characters.
    let new_atlas = views.texture != Some(atlas.texture.id());
    if new_atlas {
        views.texture = Some(atlas.texture.id());
        views.layers = (0..2)
            .map(|layer| {
                atlas.texture.create_view(&TextureViewDescriptor {
                    label: Some("shadow_tiles_layer"),
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..default()
                })
            })
            .collect();
        kept.redraw = true;
    }
    let characters = ready.live && (!ready.still || new_atlas);
    if !characters && !ready.posed && !kept.redraw {
        DRAW.add(started);
        return;
    }
    let drawer = Drawer {
        pipelines: &pipelines,
        cache: &cache,
        meshes: &meshes,
        allocator: &allocator,
        skinned: skin.skinned(),
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "shadow_tiles");
    // The characters' vertices are placed before their tiles draw them.
    if characters || ready.posed {
        let skin_span = diagnostics.time_span(ctx.command_encoder(), "skin_once");
        skin.run(ctx.command_encoder(), &cache);
        skin_span.end(ctx.command_encoder());
    }
    if characters {
        let calls = if new_atlas || ready.full_clear {
            draw_layer(
                &mut ctx,
                &views.layers[CHARACTERS_LAYER as usize],
                &ready.layer,
                &drawer,
            )
        } else {
            draw_dirty_layer(
                &mut ctx,
                &views.layers[CHARACTERS_LAYER as usize],
                &ready.dirty_layer,
                &ready.dirty_rects,
                cfg.atlas_size,
                &drawer,
            )
        };
        CALLS.fetch_add(calls, Ordering::Relaxed);
        CALL_FRAMES.fetch_add(1, Ordering::Relaxed);
    }
    if kept.redraw {
        let calls = draw_layer(
            &mut ctx,
            &views.layers[KEPT_LAYER as usize],
            &kept.layer,
            &drawer,
        );
        KEPT_CALLS.store(calls, Ordering::Relaxed);
        KEPT_DRAWN.fetch_add(1, Ordering::Relaxed);
        kept.redraw = false;
    }
    time_span.end(ctx.command_encoder());
    DRAW.add(started);
}

/// The probe of the bindings of the textures that cut (`kjk sim probes`,
/// group "shadow cutouts"): what becomes of them when a texture stays, is
/// replaced or is unloaded.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let cases = [
        ("a texture that stays", Some(1), true, CutFate::Keep),
        ("a texture replaced", Some(2), true, CutFate::Remake),
        (
            "a texture unloaded that a kept draw call still cuts by",
            None,
            true,
            CutFate::Keep,
        ),
        ("a texture unloaded", None, false, CutFate::Drop),
    ];
    cases
        .into_iter()
        .map(|(name, now, used, want)| {
            let fate = cut_fate(&1, now.as_ref(), || used);
            (
                name,
                sim::probe::check(fate == want, format!("{fate:?}, {want:?} wanted")),
            )
        })
        .collect()
}
