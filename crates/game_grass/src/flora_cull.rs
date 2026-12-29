//! The flora's cull on the graphics card, and its draws per shape.
//!
//! The shaped grass (`grass_blades`) is one entity per room patch and per
//! group of kinds, as before, each with its own material (its room's
//! lightmap and origin). Bevy culls the entities and queues them in the
//! prepass, the main pass and the sun's shadow cascades. What changes is
//! the last command of their draws (`DrawFloraLists`), and what it draws.
//!
//! - At spawn, each patch's plants are sorted by 16 m square
//!   (`SQUARE_M`), and each plant gets a sphere round everything its
//!   shape, its lean, its sway and its fronds can reach (`CullBlock`).
//! - Each frame, before the cameras draw, one compute pass
//!   (`flora_cull.wesl`) tests every plant of every shown patch for the
//!   scene camera and for each of the sun's shadow cascades. A plant is
//!   kept when its square's box and its sphere are in the view, and it is
//!   nearer the camera than its kind's distance of fading out, which the
//!   shader faded it to nothing at. Each kept plant goes into the list of
//!   its shape, or into the list of far flat cards of its patch when its
//!   kind turns flat at its distance, and the pass counts the list's
//!   plants in the list's indirect draw.
//! - A plant made of blades has a simple form with fewer, wider blades
//!   (`grass_blades`'s `simple`). It changes to it as its blades get thin
//!   on the screen: from `simple_px` pixels on, over `FORM_CHANGE` times
//!   the distance, each plant from a distance of its own (`FORM_SPREAD`).
//!   A changed plant goes into its patch's one list of simple forms, which
//!   all its shapes share. The two forms look the same at that point.
//! - A list that can hold no plant, because the patch is too near or too
//!   far for it (`ListReach`), is not drawn.
//! - Each list is drawn with one indexed indirect draw of its shape's own
//!   triangles, whose corners are shared between them (`Shapes::indices`),
//!   so the vertex shader runs once a corner and not three times a
//!   triangle. The far cards are drawn without an index, 6 vertices each. The shapes are no longer drawn at
//!   the length of the longest shape of their group (`Shapes::lengths`).
//!   The list is bound as a vertex buffer stepped per plant, from the
//!   list's start, so every draw starts at plant 0 and needs no
//!   `INDIRECT_FIRST_INSTANCE`.
//!
//! The leaves of the hanging plants (`hanging_strands`) use the same cull
//! and the same buffers. All leaves of one room, lightmap and kind are one
//! patch, and each of their chunks is a square. A leaf's sphere takes the
//! place of a plant's, its entry is a third as large (`Leaf`), and one call draws all lists of a patch where the
//! device allows it (`GpuSet::joined`). A cluster whose leaves are small on
//! the screen is drawn in its simple form (`leaf_sheets`, `LEAF_SIMPLE_PX`).
//!
//! The plants kept are drawn by the same shader as before, so the picture
//! does not change. A view that is not the scene camera nor one of its
//! sun's cascades draws no shaped grass. Classic lighting and KOTOR's own
//! grass draw as they did: only the shaped grass's materials take the new
//! draw command (`swap_draws`).

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use asset_odyssey::grass::Tuft;
use bevy::camera::primitives::Frustum;
use bevy::core_pipeline::core_3d::AlphaMask3d;
use bevy::core_pipeline::prepass::AlphaMask3dPrepass;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::pbr::{
    ExtractedDirectionalLight, LightEntity, MainPassAlphaMaskDrawFunction, MeshMaterial3d,
    PreparedMaterial, PrepassAlphaMaskDrawFunction, SetMaterialBindGroup, SetMeshBindGroup,
    SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup, SetPrepassViewBindGroup,
    SetPrepassViewEmptyBindGroup, Shadow, ShadowsDrawFunction, ViewLightEntities,
};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::erased_render_asset::{ErasedRenderAssets, prepare_erased_assets};
use bevy::render::render_phase::{
    AddRenderCommand, DrawFunctionId, DrawFunctions, PhaseItem, RenderCommand, RenderCommandResult,
    SetItemPipeline, TrackedRenderPass,
};
use bevy::render::render_resource::binding_types::{
    storage_buffer_read_only_sized, storage_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntries, Buffer, BufferDescriptor, BufferInitDescriptor, BufferUsages,
    CachedComputePipelineId, ComputePassDescriptor, ComputePipelineDescriptor, IndexFormat,
    PipelineCache, ShaderStages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
use bevy::render::sync_world::{MainEntity, RenderEntity};
use bevy::render::view::ExtractedView;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

use crate::GrassMaterial;

pub(crate) mod log;

/// The side of the squares (metres) each patch's plants are sorted by, as
/// KOTOR's own grass is cut under Enhanced lighting (`CHUNK_M`).
pub const SQUARE_M: f32 = 16.0;
/// A list's number within its patch when the patch has no far list.
const NO_LIST: u32 = 0xffff;
/// The vertices of a far flat card: the first six of its shape
/// (`grass.wesl`'s `flat_corner`).
const FAR_CARD_VERTICES: u32 = 6;
/// The most views the cull runs for: the scene camera and its sun's two
/// cascades, with room for more cameras.
const MOST_VIEWS: usize = 8;
/// A plane's distance in place of the infinite one Bevy gives a cascade's
/// near plane: the shaders' fast maths need not handle infinities.
const FAR_PLANE: f32 = 1.0e30;
/// The most workgroups along one side of a dispatch.
const MOST_GROUPS: u32 = 65_535;

/// The bytes of one list's indirect draw (`flora_cull.wesl`'s `DrawArgs`):
/// the five words of an indexed draw, of which a far card's draw, which
/// has no index, reads the first four.
pub(crate) const ARGS_BYTES: u64 = 20;
/// A list's `first` when it is drawn without an index.
const NO_INDEX: u32 = u32::MAX;

/// The bytes of one `View` (`flora_cull.wesl`): six planes, the eye, the
/// camera's depth, a cascade's band of depths and the change to the simple
/// forms.
const VIEW_BYTES: usize = 10 * 16;
/// A plant starts to change to its simple form where its blades are this
/// many pixels wide on average. `KJK_FLORA_SIMPLE_PX` sets another width,
/// and 0 keeps every plant in its full form.
const SIMPLE_PX: f32 = 0.3;
/// The change to the simple form ends this many times as far from the
/// camera as it starts.
const FORM_CHANGE: f32 = 1.3;
/// Each plant starts to change up to this share nearer or farther than the
/// others of its size, so no line shows on the ground.
const FORM_SPREAD: f32 = 0.2;
/// The most plants of one patch: their numbers share a word with the
/// change to the simple form (`flora_cull.wesl`'s `FORM_SHIFT`).
const MOST_PLANTS: usize = 1 << 23;
/// A list is kept when its plants are this close (metres) to being in
/// reach, for the rounding between this side and the shader's.
const LIST_MARGIN_M: f32 = 0.1;
/// A plant's shadow is drawn while its fade (`grass.wesl`'s `fade_at`)
/// is above one half (`kept`). The cull keeps it to a fade a little
/// below, so no plant whose shadow is drawn is left out.
const SHADOW_FADE_KEPT: f32 = 0.499;
/// A plant's shadow may fall on ground as low as the lowest plant of the
/// area's flora, and this many metres lower, for the cull's test of where
/// the shadow can be seen.
const SHADOW_DROP_M: f32 = 4.0;
/// Bevy's shadow filter reads the map a few texels about each pixel's
/// place, moved along its normal, so a pixel just inside a cascade's band
/// may read a caster just outside it. The band is widened by this many
/// metres each way.
const SHADOW_FILTER_M: f32 = 1.0;
/// Below this height of the sun over the horizon (the sine of its angle)
/// a shadow is taken to reach anywhere.
const SHADOW_LOWEST_SUN: f32 = 0.05;
/// The bytes of `Frame` (`flora_cull.wesl`): the transform, the counts and
/// `MOST_VIEWS` views.
const FRAME_BYTES: usize = 64 + 16 + MOST_VIEWS * VIEW_BYTES;

/// One patch's plants as the cull reads them, in the order of the patch's
/// tuft list, which is sorted by 16 m square (`order`).
pub struct CullBlock {
    /// Per plant, as `flora_cull.wesl`'s `Plant`.
    plants: Vec<[f32; 12]>,
    squares: Vec<Square>,
    lists: Vec<List>,
    /// Where the plants of each list stand and when it can hold any.
    reaches: Vec<ListReach>,
    /// The longest shape's vertices, which every shape was padded to
    /// before (the test's count, `log`).
    longest: u32,
    /// Its shapes' triangles as numbers of their own corners
    /// (`Shapes::indices`), shared by every patch of the same shapes.
    indices: Arc<Vec<u32>>,
    /// Its plants are hanging leaves (`CullBlock::of_leaves`).
    hangs: bool,
    /// The hanging leaves in place of `plants`, and what the leaves of each list
    /// share, both as `flora_cull.wesl` reads them.
    leaves: Vec<[u32; 4]>,
    leaf_shapes: Vec<[u32; 4]>,
}

/// A 16 m square of one patch: its plants' box round their spheres (game
/// space), the largest distance² at which one of them is drawn, and its
/// plants' range.
#[derive(Clone, Copy)]
struct Square {
    low: Vec3,
    high: Vec3,
    far2: f32,
    first: u32,
    count: u32,
}

/// One list of a patch: its draw's vertices (the indices of an indexed
/// draw), the most plants it can hold, its first index among its shapes'
/// indices (`NO_INDEX` for a far card's list, drawn without one), and the
/// most corners the vertex shader runs for per plant.
#[derive(Clone, Copy, Debug)]
pub struct List {
    pub vertices: u32,
    pub capacity: u32,
    pub first: u32,
    pub corners: u32,
}

/// Where the plants of a list stand (the box of their points, game space),
/// their largest distance of fading out, and the range of the widths of
/// their blades (metres, times their own dice) when the list holds full
/// forms that turn simple (`until`) or the simple forms (`from`).
#[derive(Clone, Copy, Debug)]
struct ListReach {
    low: Vec3,
    high: Vec3,
    far: f32,
    until: f32,
    from: f32,
}

impl ListReach {
    const NONE: ListReach = ListReach {
        low: Vec3::MAX,
        high: Vec3::MIN,
        far: 0.0,
        until: 0.0,
        from: 0.0,
    };

    /// Whether a plant of the list can be drawn from it, seen from `eye`
    /// (game space), when a blade one metre wide changes at `form` metres.
    fn holds_any(&self, eye: Vec3, form: f32, flat: bool) -> bool {
        if self.low.x > self.high.x {
            return false;
        }
        let near = eye.distance(eye.clamp(self.low, self.high));
        let most = (eye - self.low).abs().max((eye - self.high).abs()).length();
        let far = if flat { f32::INFINITY } else { self.far };
        near <= far.min(self.until * form * FORM_CHANGE) + LIST_MARGIN_M
            && most >= self.from * form * FORM_CHANGE - LIST_MARGIN_M
    }
}

/// How many pixels wide a plant's blades are where it starts to change to
/// its simple form (`SIMPLE_PX`), or `None` when none changes.
fn simple_px() -> Option<f32> {
    static PX: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *PX.get_or_init(|| {
        let asked = std::env::var("KJK_FLORA_SIMPLE_PX")
            .ok()
            .and_then(|px| px.trim().parse::<f32>().ok());
        Some(asked.unwrap_or(SIMPLE_PX)).filter(|px| *px > 0.0)
    })
}

/// A number from 0 to 1 that stays with the plant at `at`.
fn dice(at: [f32; 3]) -> f32 {
    let mut h = 0x9e37_79b9u32;
    for c in at {
        h = (h ^ c.to_bits()).wrapping_mul(0x85eb_ca6b);
        h ^= h >> 15;
    }
    (h >> 8) as f32 / 16_777_216.0
}

/// A hanging leaf cluster is drawn in its simple form where its leaves are
/// fewer pixels wide than this. The width stands for the detail the simple form
/// loses, which is then half a pixel large (`leaf_sheets`'s `LOST_PX`). `KJK_HANG_SIMPLE_PX` sets another width, and 0
/// keeps the full forms.
const LEAF_SIMPLE_PX: f32 = 4.0;
/// Where the leaves are fewer pixels wide than this, only a share of the
/// clusters is drawn, each one larger. It is a trial and off, because far
/// strands look dotted with it. `KJK_HANG_THIN_PX=2` turns it on.
const LEAF_THIN_PX: f32 = 0.0;
/// A leaf cluster's scale is kept in 16 bits, as a number of these shares of 1.
const LEAF_SCALES: f32 = 2048.0;
/// A leaf cluster's swing is kept in 6 bits, as a number of these metres.
pub const LEAF_SWINGS: f32 = 0.02;
/// The largest swing the cull knows.
pub const LEAF_SWING_MOST: f32 = 63.0 * LEAF_SWINGS;
/// Set in `LeafShape`'s bits for the shader when the leaves are strips.
const STRIPS: u32 = 0x10000;
/// How many times its radius a thinned cluster can reach from its middle:
/// it is drawn up to twice as large, about its anchor.
const LEAF_GROWN: f32 = 3.0;

/// A width in pixels from the environment variable `name`.
fn asked_px(name: &str, usual: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|px| px.trim().parse().ok())
        .unwrap_or(usual)
}

fn leaf_simple_px() -> f32 {
    static PX: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *PX.get_or_init(|| asked_px("KJK_HANG_SIMPLE_PX", LEAF_SIMPLE_PX))
}

fn leaf_thin_px() -> f32 {
    static PX: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *PX.get_or_init(|| asked_px("KJK_HANG_THIN_PX", LEAF_THIN_PX))
}

/// A hanging leaf cluster: the middle of the sphere round it, its scale and its
/// shape's number.
pub struct Leaf {
    pub middle: Vec3,
    pub scale: f32,
    pub shape: u32,
    /// How far (metres) the wind can move it.
    pub swing: f32,
}

/// What the leaf clusters of one shape share, at a scale of 1: the radius of the
/// sphere round them and the width of their leaves (metres).
#[derive(Clone, Copy)]
pub struct LeafShape {
    pub radius: f32,
    pub wide: f32,
    /// Its leaves are strips, which turn simple as the ground's blades do
    /// (`SIMPLE_PX`).
    pub strips: bool,
}

/// A shaped patch's plants for the cull (`CullBlock`).
#[derive(Component, Clone)]
pub struct FloraCull(pub Arc<CullBlock>);

/// The two sets of plants the cull keeps in buffers of their own, so that new
/// grass on the ground does not build the hanging leaves' again.
pub const GROUND: usize = 0;
pub const HANGING: usize = 1;

/// Counts the spawns of the plants of each set, so the render world builds
/// the set's buffers again once after each.
#[derive(Resource, Default)]
pub struct FloraCullGeneration(pub [u64; 2]);

/// What the cull takes from the main world each frame: the place the
/// plants are judged from in the sun's shadow (`grass::CLOCK`'s eye), the
/// flora's transform, and whether a flat colour view is on.
#[derive(Resource, Default, Clone, Copy)]
pub struct FloraCullFrame {
    pub eye: Option<Vec3>,
    pub world_from_local: Mat4,
    pub flat: bool,
}

/// The order of `tufts` sorted by the 16 m square each stands in, and by
/// their place in `tufts` within one square.
pub fn order(tufts: &[Tuft]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tufts.len()).collect();
    order.sort_by_key(|&i| (crate::square_of(&tufts[i], SQUARE_M), i));
    order
}

/// The bytes of a tuft list (`Shapes::tuft_bytes`, 80 bytes a tuft) put in
/// the order `order`.
pub fn reordered(bytes: &[u8], order: &[usize]) -> Vec<u8> {
    const TUFT_BYTES: usize = 80;
    let mut out = Vec::with_capacity(bytes.len());
    for &i in order {
        out.extend_from_slice(&bytes[i * TUFT_BYTES..(i + 1) * TUFT_BYTES]);
    }
    out
}

/// The kind and the shape of each tuft of a tuft list, as `grass.wesl`
/// reads them from its bits.
fn tuft_bits(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<80>()
        .0
        .iter()
        .map(|tuft| u32::from_le_bytes([tuft[28], tuft[29], tuft[30], tuft[31]]))
        .collect()
}

/// A tuft's ground slope as `grass.wesl` takes it from the tuft list: the
/// normal's across parts, rounded to 16 bits each.
fn slope_of(normal: [f32; 3]) -> Vec2 {
    let half = |c: f32| f32::from((c.clamp(-1.0, 1.0) * 32767.0).round() as i16) / 32767.0;
    Vec2::new(half(normal[0]), half(normal[1]))
}

impl CullBlock {
    /// The cull's view of a patch's `tufts`, in the order of its tuft list
    /// `bytes` (already sorted by square), drawn with `shapes` at quads of
    /// `quad` metres in a wind of strength `wind`.
    pub fn new(
        shapes: &kjk_game::grass_blades::Shapes,
        tufts: &[Tuft],
        bytes: &[u8],
        quad: f32,
        wind: f32,
    ) -> CullBlock {
        let lengths = shapes.drawn();
        let reaches = shapes.reaches();
        let templates = lengths.len().max(1);
        let bits = tuft_bits(bytes);
        let mut kinds = HashMap::new();
        let mut capacity = vec![0u32; templates];
        let mut far_capacity = 0u32;
        // A simple form's list takes the place of the far cards' list, as
        // only a mesh made of blades has the one and only a card or a piece
        // that lies on the ground has the other.
        let simple = shapes
            .simple()
            .filter(|_| simple_px().is_some() && tufts.len() <= MOST_PLANTS);
        let mut reaches_of = vec![ListReach::NONE; templates + 1];
        let mut plants = Vec::with_capacity(tufts.len());
        for (tuft, bits) in tufts.iter().zip(&bits) {
            let kind = (bits & 31) as usize;
            let shape = ((bits >> 5) as usize).min(templates - 1);
            let cull = *kinds.entry(kind).or_insert_with(|| shapes.kind_cull(kind));
            let reach = reaches
                .get(shape)
                .copied()
                .unwrap_or(kjk_game::grass_blades::ShapeReach {
                    across: 0.0,
                    low: 0.0,
                    high: 0.0,
                    stiff: false,
                });
            let (lift, radius) = sphere(&cull, reach, tuft, quad, wind);
            capacity[shape] += 1;
            let blade = if simple.is_some() {
                let own = 1.0 + FORM_SPREAD * (2.0 * dice(tuft.position) - 1.0);
                let blade = shapes.blades().get(shape).copied().unwrap_or(0.0);
                quad * tuft.size * cull.width * blade * own
            } else {
                0.0
            };
            let far = if cull.flat2 > 0.0 || blade > 0.0 {
                far_capacity += 1;
                templates as u32
            } else {
                NO_LIST
            };
            let lists = shape as u32 | (far << 16);
            let [x, y, z] = tuft.position;
            let mut stands = |list: usize, until: f32, from: f32| {
                let reach: &mut ListReach = &mut reaches_of[list];
                let at = Vec3::new(x, y, z);
                reach.from = if reach.low.x > reach.high.x {
                    from
                } else {
                    reach.from.min(from)
                };
                reach.low = reach.low.min(at);
                reach.high = reach.high.max(at);
                reach.far = reach.far.max(cull.far2.sqrt());
                reach.until = reach.until.max(until);
            };
            stands(shape, if blade > 0.0 { blade } else { f32::INFINITY }, 0.0);
            if far != NO_LIST {
                stands(templates, f32::INFINITY, blade);
            }
            let shadow2 = if cull.far2 > cull.near2 {
                cull.near2 + (cull.far2 - cull.near2) * (1.0 - SHADOW_FADE_KEPT)
            } else {
                cull.far2
            };
            plants.push([
                x,
                y,
                z,
                cull.far2,
                lift,
                radius,
                cull.flat2,
                f32::from_bits(lists),
                shadow2,
                0.0,
                cull.flat_end2,
                blade,
            ]);
        }
        let longest = shapes.vertices as u32;
        let (indices, firsts) = shapes.indices();
        let corners = shapes.corners();
        let mut lists: Vec<List> = (0..templates)
            .map(|shape| {
                let vertices = lengths.get(shape).copied().unwrap_or(longest);
                List {
                    vertices,
                    capacity: capacity[shape],
                    first: firsts.get(shape).copied().unwrap_or(NO_INDEX),
                    corners: corners.get(shape).copied().unwrap_or(vertices),
                }
            })
            .collect();
        if let (Some(simple), true) = (simple, far_capacity > 0) {
            lists.push(List {
                vertices: simple.drawn,
                capacity: far_capacity,
                first: simple.first,
                corners: simple.corners,
            });
        } else if far_capacity > 0 {
            let vertices = FAR_CARD_VERTICES.min(longest);
            lists.push(List {
                vertices,
                capacity: far_capacity,
                first: NO_INDEX,
                corners: vertices,
            });
        }
        let mut squares: Vec<Square> = Vec::new();
        let mut last = None;
        for (index, (tuft, plant)) in tufts.iter().zip(&plants).enumerate() {
            let cell = crate::square_of(tuft, SQUARE_M);
            let middle = Vec3::new(plant[0], plant[1], plant[2] + plant[4]);
            let (low, high) = (
                middle - Vec3::splat(plant[5]),
                middle + Vec3::splat(plant[5]),
            );
            match squares.last_mut() {
                Some(square) if last == Some(cell) => {
                    square.low = square.low.min(low);
                    square.high = square.high.max(high);
                    square.far2 = square.far2.max(plant[3]);
                    square.count += 1;
                }
                _ => {
                    squares.push(Square {
                        low,
                        high,
                        far2: plant[3],
                        first: index as u32,
                        count: 1,
                    });
                    last = Some(cell);
                }
            }
        }
        CullBlock {
            plants,
            squares,
            reaches: reaches_of[..lists.len()].to_vec(),
            lists,
            longest,
            indices,
            hangs: false,
            leaves: Vec::new(),
            leaf_shapes: Vec::new(),
        }
    }

    /// The cull's view of hanging leaves, drawn within `far` metres and
    /// sorted by square. `squares` holds the number of leaves of each.
    /// `lists` are the shapes' in `indices`, then their simple forms', which
    /// have no vertices for a shape without one.
    pub fn of_leaves(
        leaves: &[Leaf],
        shapes: &[LeafShape],
        squares: &[u32],
        mut lists: Vec<List>,
        indices: Arc<Vec<u32>>,
        longest: u32,
        far: f32,
    ) -> CullBlock {
        let mut reaches = vec![ListReach::NONE; lists.len()];
        for list in &mut lists {
            list.capacity = 0;
        }
        // Each shape's simple form, when it turns to it.
        let simple: Vec<Option<usize>> = shapes
            .iter()
            .enumerate()
            .map(|(shape, own)| {
                let simple = shape + shapes.len();
                (leaf_simple_px() > 0.0
                    && lists[simple].vertices > 0
                    && (!own.strips || simple_px().is_some()))
                .then_some(simple)
            })
            .collect();
        // The sphere of a leaf as the shader works it out from its kept scale.
        let kept = |scale: f32| (scale.abs() * LEAF_SCALES).ceil().min(65_535.0);
        let swings = |leaf: &Leaf| (leaf.swing / LEAF_SWINGS).ceil().clamp(0.0, 63.0);
        let radius_of = |leaf: &Leaf| {
            shapes[leaf.shape as usize].radius * kept(leaf.scale) / LEAF_SCALES
                + swings(leaf) * LEAF_SWINGS
        };
        let mut entries = Vec::with_capacity(leaves.len());
        let grown = if leaf_thin_px() > 0.0 {
            LEAF_GROWN
        } else {
            1.0
        };
        for leaf in leaves {
            let middle = leaf.middle;
            let far = far + radius_of(leaf);
            let shape = leaf.shape as usize;
            for list in std::iter::once(shape).chain(simple[shape]) {
                lists[list].capacity += 1;
                let reach = &mut reaches[list];
                reach.low = reach.low.min(middle);
                reach.high = reach.high.max(middle);
                reach.far = reach.far.max(far);
                reach.until = f32::INFINITY;
            }
            let dice = (dice(middle.to_array()) * 32.0) as u32;
            let [x, y, z] = middle.to_array().map(f32::to_bits);
            entries.push([
                x,
                y,
                z,
                kept(leaf.scale) as u32
                    | (leaf.shape << 16)
                    | (dice.min(31) << 21)
                    | ((swings(leaf) as u32) << 26),
            ]);
        }
        let mut leaf_shapes: Vec<[u32; 4]> = shapes
            .iter()
            .zip(&simple)
            .map(|(shape, simple)| {
                [
                    shape.radius.to_bits(),
                    shape.wide.to_bits(),
                    far.to_bits(),
                    simple.map_or(NO_LIST, |list| list as u32)
                        | if shape.strips { STRIPS } else { 0 },
                ]
            })
            .collect();
        leaf_shapes.resize(lists.len(), [0; 4]);
        let mut first = 0;
        let squares = squares
            .iter()
            .map(|&count| {
                let mut square = Square {
                    low: Vec3::MAX,
                    high: Vec3::MIN,
                    far2: 0.0,
                    first,
                    count,
                };
                for leaf in &leaves[first as usize..(first + count) as usize] {
                    let (middle, radius) = (leaf.middle, radius_of(leaf));
                    square.low = square.low.min(middle - grown * radius);
                    square.high = square.high.max(middle + grown * radius);
                    square.far2 = square.far2.max((far + radius).powi(2));
                }
                first += count;
                square
            })
            .collect();
        CullBlock {
            plants: Vec::new(),
            squares,
            lists,
            reaches,
            longest,
            indices,
            hangs: true,
            leaves: entries,
            leaf_shapes,
        }
    }

    /// The number of its plants.
    fn count(&self) -> u32 {
        (self.plants.len() + self.leaves.len()) as u32
    }

    /// Whether a camera at `eye` with `frustum`, both in Bevy's space, may
    /// see one of its squares.
    fn seen(&self, frustum: &Frustum, eye: Vec3, world_from_local: &Mat4) -> bool {
        let turn = Mat3::from_mat4(*world_from_local).abs();
        self.squares.iter().any(|square| {
            let middle = world_from_local.transform_point3(0.5 * (square.low + square.high));
            let half = turn * (0.5 * (square.high - square.low));
            let nearest = eye.clamp(middle - half, middle + half);
            nearest.distance_squared(eye) < square.far2
                && frustum.half_spaces.iter().all(|plane| {
                    let plane = plane.normal_d();
                    plane.truncate().dot(middle) + plane.w + plane.truncate().abs().dot(half) > 0.0
                })
        })
    }

    /// The patch's lists: one per shape, then its simple forms', or its far
    /// cards' when it has a kind that turns flat.
    pub fn lists(&self) -> &[List] {
        &self.lists
    }

    /// The number of squares, and whether each square holds every plant
    /// of its range once, in order, with its point inside the square's
    /// box (the probes' `flora_cull_lists_hold_every_plant`).
    #[cfg(feature = "probes")]
    pub fn squares_hold(&self, tufts: &[Tuft]) -> (usize, bool) {
        let mut next = 0;
        let mut held = true;
        for square in &self.squares {
            held &= square.first == next;
            next = square.first + square.count;
            for tuft in &tufts[square.first as usize..next as usize] {
                let at = Vec3::from_array(tuft.position);
                held &= at.cmpge(square.low).all() && at.cmple(square.high).all();
            }
        }
        (self.squares.len(), held && next as usize == tufts.len())
    }
}

/// The middle (metres above the tuft's point) and the radius of a sphere
/// round everything a tuft of kind `cull` and shape `reach` can cover, as
/// `grass.wesl`'s `vertex_of`, `pushed` and `frond_turn` place it: its
/// shape at the tallest the tuft's dice make it, its lean, the shear that
/// follows its ground's slope, its far flat card, its fronds' turns and
/// flutter, and the wind's push.
fn sphere(
    cull: &kjk_game::grass_blades::KindCull,
    reach: kjk_game::grass_blades::ShapeReach,
    tuft: &Tuft,
    quad: f32,
    wind: f32,
) -> (f32, f32) {
    // `TUFT_TALLER`, `TUFT_LEAN`, `TUFT_SINK` and `MESH_SINK_M` of
    // `grass.wesl`.
    const TALLER: f32 = 1.22;
    const LEAN: f32 = 0.18;
    const SINK: f32 = 0.12;
    const MESH_SINK_M: f32 = 0.02;
    const CARPET_LIFT: f32 = 0.03;
    let tall = quad * tuft.size * cull.height * TALLER;
    let mut wide = quad * cull.width;
    if cull.widen {
        wide *= tuft.size;
    }
    let slope = slope_of(tuft.normal);
    let level = (1.0 - slope.length_squared()).max(0.05).sqrt();
    let mut across = reach.across * wide;
    if cull.flat2 > 0.0 {
        across = across.max(0.5 * wide);
    }
    let shear = across * slope.length() / level;
    let high = reach.high.max(1.0) * tall;
    let low = (reach.low.min(0.0) - SINK) * tall - MESH_SINK_M;
    let lean = LEAN * high;
    let (lift, geometry) = if cull.lies {
        let up = high.max(low.abs()) + MESH_SINK_M + CARPET_LIFT;
        (0.0, (across * across + up * up).sqrt())
    } else {
        let (bottom, top) = (low - shear, high + shear + CARPET_LIFT);
        let half = 0.5 * (top - bottom);
        (
            0.5 * (top + bottom),
            ((across + lean).powi(2) + half * half).sqrt(),
        )
    };
    // A frond's vertex moves by its turn, at most `turns` radians and a
    // share `FROND_STRONGEST` more in a strong wind, times its distance
    // from its frond's root, which can be the sphere's whole width. A
    // stiff blade moves by such a turn twice, with its stem and about its
    // stalk. Its leaflets also flutter by `flutter` of the plant's height
    // (`frond_turn`).
    let turns = if reach.stiff { 2.0 } else { 1.0 } * cull.turns * 1.3;
    let fronds = turns * 2.0 * geometry + cull.flutter * tall * 1.3;
    // `pushed`: along the wind at most 1.375 and across it 0.375 of its
    // strength, in quads. Far away only the push in the gusts is left, at
    // most 1 of its strength times `far_lean`.
    let push = 1.43f32.max(1.05 * cull.far_lean) * wind.abs() * quad;
    (lift, (geometry + fronds + push) * 1.05 + 0.05)
}

/// The cull's plugin: the draw commands, the compute pass and the
/// swapping of the shaped grass's draws.
pub struct FloraCullPlugin;

impl Plugin for FloraCullPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FloraCullGeneration>()
            .init_resource::<FloraCullFrame>();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<CullCpu>()
            .init_resource::<CullGpu>()
            .add_systems(RenderStartup, init)
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                (
                    swap_draws
                        .in_set(RenderSystems::PrepareAssets)
                        .after(prepare_erased_assets::<MeshMaterial3d<GrassMaterial>>),
                    // After the flush that puts this frame's cascades on
                    // their views (`prepare_lights`).
                    prepare.in_set(RenderSystems::PrepareBindGroups),
                ),
            )
            .add_systems(
                bevy::render::renderer::RenderGraph,
                cull.in_set(bevy::render::renderer::RenderGraphSystems::Render)
                    .before(bevy::core_pipeline::schedule::camera_driver),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_render_command::<AlphaMask3d, DrawFlora>()
            .add_render_command::<AlphaMask3dPrepass, DrawFloraPrepass>()
            .add_render_command::<Shadow, DrawFloraPrepass>();
    }
}

/// The main pass's draw of a shaped patch: Bevy's `DrawMaterial` with the
/// cull's lists in place of the mesh.
type DrawFlora = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetMeshBindGroup<2>,
    SetMaterialBindGroup<3>,
    DrawFloraLists,
);

/// The prepass's and the shadow cascades' draw of a shaped patch: Bevy's
/// `DrawPrepass` with the cull's lists in place of the mesh.
type DrawFloraPrepass = (
    SetItemPipeline,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetMeshBindGroup<2>,
    SetMaterialBindGroup<3>,
    DrawFloraLists,
);

/// The render world's copy of the shaped patches and of this frame's
/// views and choices.
#[derive(Resource, Default)]
struct CullCpu {
    sets: [CpuSet; 2],
    frame: FloraCullFrame,
    /// The render world's scene cameras this frame.
    cameras: Vec<Entity>,
}

/// The patches of one set of plants.
#[derive(Default)]
struct CpuSet {
    generation: Option<u64>,
    /// Set when the patches changed since the buffers were built.
    changed: bool,
    patches: Vec<(MainEntity, Arc<CullBlock>)>,
    /// Each patch's shaped material, whose draws `swap_draws` swaps.
    materials: Vec<AssetId<GrassMaterial>>,
    /// For each patch of `patches`: 1 when it is shown this frame, and 2
    /// when it casts a shadow (it is not `NotShadowCaster`).
    shown: Vec<u32>,
}

/// One patch's lists in the buffers.
#[derive(Clone, Copy)]
struct PatchLists {
    /// Its first list among all.
    first: u32,
    count: u32,
    /// Its place among the patches.
    index: u32,
    /// Its lists are drawn by one call (`GpuSet::joined`).
    joined: bool,
}

/// The cull's buffers and what the draws need to read them.
#[derive(Resource, Default)]
struct CullGpu {
    sets: [GpuSet; 2],
}

/// The buffers of one set of plants.
#[derive(Default)]
struct GpuSet {
    /// Each patch's place among the patches, and its lists.
    patch_of: HashMap<MainEntity, PatchLists>,
    /// Every list, in the order of the patches.
    lists: Vec<List>,
    /// Each list's start within one view's part of `visible`.
    starts: Vec<u32>,
    /// The entries of one view's part of `visible`.
    region: u32,
    squares: u32,
    /// The views this frame: each one's place in the buffers.
    view_of: HashMap<Entity, u32>,
    views: u32,
    /// Each list's `ListReach`, and for each view and list whether it can
    /// hold a plant this frame.
    reaches: Vec<ListReach>,
    drawn: Vec<bool>,
    /// For each view and patch of hanging leaves whether it can hold a leaf
    /// this frame. Empty for the ground's plants.
    seen: Vec<bool>,
    /// The device can start a draw at any plant of the bound list, so all
    /// lists of a patch of hanging leaves are drawn by one call.
    joined: bool,
    /// The views the dynamic buffers hold room for.
    room: u32,
    statics: Option<Statics>,
    dynamics: Option<Dynamics>,
    /// Every list's first index in `Statics::indices`, or `NO_INDEX`.
    firsts: Vec<u32>,
    /// Every list's first plant in the list its patch binds.
    first_plants: Vec<u32>,
    /// How far below a 16 m square's box its plants' shadows can fall: the
    /// area's plants' range of heights and `SHADOW_DROP_M`.
    fall: f32,
    bind_group: Option<BindGroup>,
    /// A test (`log`): each view's name this frame, and the draws issued.
    view_names: Vec<&'static str>,
    issued: log::Issued,
}

/// The buffers made once per spawn of the patches.
struct Statics {
    /// Every patch's shapes' indices, each set of shapes once.
    indices: Buffer,
    squares: Buffer,
    plants: Buffer,
    starts: Buffer,
    shown: Buffer,
    leaf_shapes: Buffer,
}

/// The buffers made again when there are more views than they hold.
struct Dynamics {
    frame: Buffer,
    template: Buffer,
    args: Buffer,
    visible: Buffer,
}

#[derive(Resource)]
struct CullPipeline {
    layout: BindGroupLayoutDescriptor,
    /// The ground's and the hanging leaves'.
    ids: [CachedComputePipelineId; 2],
}

fn init(mut commands: Commands, cache: Res<PipelineCache>) {
    let layout = BindGroupLayoutDescriptor::new(
        "flora_cull",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_read_only_sized(false, NonZeroU64::new(FRAME_BYTES as u64)),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_sized(false, None),
                storage_buffer_sized(false, None),
                storage_buffer_read_only_sized(false, None),
            ),
        ),
    );
    let ids = ["cull", "cull_leaves"].map(|entry| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("flora_{entry}").into()),
            layout: vec![layout.clone()],
            shader: crate::SHADERS[1].handle(),
            entry_point: Some(entry.into()),
            ..default()
        })
    });
    commands.insert_resource(CullPipeline { layout, ids });
}

/// The shaped patches when they were spawned again, which of them are shown,
/// the frame's choices and the scene cameras.
#[allow(clippy::type_complexity)]
fn extract(
    mut cpu: ResMut<CullCpu>,
    generation: Extract<Res<FloraCullGeneration>>,
    frame: Extract<Res<FloraCullFrame>>,
    patches: Extract<
        Query<(
            Entity,
            &FloraCull,
            &InheritedVisibility,
            &MeshMaterial3d<GrassMaterial>,
            Has<bevy::light::NotShadowCaster>,
        )>,
    >,
    cameras: Extract<Query<(&RenderEntity, &Camera), kjk_game::scene_view::SceneCamera>>,
) {
    for (kind, set) in cpu.sets.iter_mut().enumerate() {
        let own = || (patches.iter()).filter(|patch| usize::from(patch.1.0.hangs) == kind);
        let generation = generation.0[kind];
        if set.generation != Some(generation) || set.patches.len() != own().count() {
            let mut listed: Vec<_> = own()
                .map(|(entity, cull, _, material, _)| (entity, cull.0.clone(), material.0.id()))
                .collect();
            listed.sort_by_key(|(entity, ..)| *entity);
            set.materials = listed.iter().map(|(_, _, material)| *material).collect();
            set.patches = listed
                .into_iter()
                .map(|(entity, cull, _)| (MainEntity::from(entity), cull))
                .collect();
            set.generation = Some(generation);
            set.changed = true;
        }
        let mut shown = vec![0u32; set.patches.len()];
        let place: HashMap<MainEntity, usize> = set
            .patches
            .iter()
            .enumerate()
            .map(|(index, (entity, _))| (*entity, index))
            .collect();
        for (entity, _, visibility, _, no_shadow) in own() {
            if let Some(&index) = place.get(&MainEntity::from(entity)) {
                shown[index] = u32::from(visibility.get()) | (u32::from(!no_shadow) << 1);
            }
        }
        set.shown = shown;
    }
    cpu.frame = **frame;
    cpu.cameras = cameras
        .iter()
        .filter(|(_, camera)| camera.is_active)
        .map(|(render, _)| render.id())
        .collect();
}

/// The shaped patches' materials drawn by the cull's lists in their main
/// pass, their prepass and their shadow cascades, each time Bevy prepares
/// them again.
fn swap_draws(
    cpu: Res<CullCpu>,
    mut prepared: ResMut<ErasedRenderAssets<PreparedMaterial>>,
    main: Res<DrawFunctions<AlphaMask3d>>,
    prepass: Res<DrawFunctions<AlphaMask3dPrepass>>,
    shadow: Res<DrawFunctions<Shadow>>,
) {
    if cpu.sets.iter().all(|set| set.materials.is_empty()) {
        return;
    }
    let (Some(main), Some(prepass), Some(shadow)) = (
        main.read().get_id::<DrawFlora>(),
        prepass.read().get_id::<DrawFloraPrepass>(),
        shadow.read().get_id::<DrawFloraPrepass>(),
    ) else {
        return;
    };
    for id in cpu.sets.iter().flat_map(|set| &set.materials) {
        let Some(material) = prepared.get_mut(*id) else {
            continue;
        };
        if material
            .properties
            .get_draw_function(MainPassAlphaMaskDrawFunction)
            == Some(main)
        {
            continue;
        }
        let mut properties = clone_properties(&material.properties);
        set_draw(&mut properties, MainPassAlphaMaskDrawFunction, main);
        set_draw(&mut properties, PrepassAlphaMaskDrawFunction, prepass);
        set_draw(&mut properties, ShadowsDrawFunction, shadow);
        material.properties = Arc::new(properties);
    }
}

/// `label`'s draw function in `properties` set to `id`.
fn set_draw(
    properties: &mut bevy::material::MaterialProperties,
    label: impl bevy::material::labels::DrawFunctionLabel,
    id: DrawFunctionId,
) {
    let label = label.intern();
    for (own, function) in properties.draw_functions.iter_mut() {
        if *own == label {
            *function = id;
            return;
        }
    }
    properties.draw_functions.push((label, id));
}

/// A copy of a prepared material's properties (`MaterialProperties` is not
/// `Clone`).
fn clone_properties(
    from: &bevy::material::MaterialProperties,
) -> bevy::material::MaterialProperties {
    bevy::material::MaterialProperties {
        render_method: from.render_method,
        alpha_mode: from.alpha_mode,
        mesh_pipeline_key_bits: from.mesh_pipeline_key_bits,
        depth_bias: from.depth_bias,
        reads_view_transmission_texture: from.reads_view_transmission_texture,
        render_phase_type: from.render_phase_type,
        material_layout: from.material_layout.clone(),
        draw_functions: from.draw_functions.clone(),
        shaders: from.shaders.clone(),
        bindless: from.bindless,
        base_specialize: from.base_specialize,
        prepass_specialize: from.prepass_specialize,
        user_specialize: from.user_specialize,
        material_key: from.material_key.clone(),
        shadows_enabled: from.shadows_enabled,
        prepass_enabled: from.prepass_enabled,
        oit_enabled: from.oit_enabled,
    }
}

/// Where a shadow cascade's shadow is seen (`flora_cull.wesl`'s `View`):
/// the scene camera's forward way and its depth at the world's origin, the
/// band of depths whose pixels read the cascade, and how much a shadow's
/// depth changes per metre it falls (0 with `reach_all`, when the sun is
/// so low that a shadow may reach anywhere).
#[derive(Clone, Copy)]
struct Band {
    forward: Vec3,
    origin_depth: f32,
    near: f32,
    far: f32,
    per_metre: f32,
    reach_all: bool,
}

/// The band of a cascade `index` of the light `light` for the scene camera
/// at `world_from_view`. Bevy's shaders read cascade 0 for every pixel
/// nearer than its far bound, and each later cascade from the overlap
/// before its near neighbour's far bound to its own far bound
/// (`fetch_directional_shadow`).
fn band_of(
    light: &ExtractedDirectionalLight,
    index: usize,
    world_from_view: &GlobalTransform,
) -> Option<Band> {
    let config = &light.cascade_shadow_config;
    let far = *config.bounds.get(index)?;
    let near = match index {
        0 => f32::MIN,
        _ => (1.0 - config.overlap_proportion) * config.bounds[index - 1],
    };
    let forward = world_from_view.forward().as_vec3();
    // The light shines along its own forward way.
    let shine = light.transform.forward().as_vec3();
    let down = -shine.y;
    Some(Band {
        forward,
        origin_depth: forward.dot(world_from_view.translation()),
        near,
        far,
        per_metre: if down > SHADOW_LOWEST_SUN {
            shine.dot(forward) / down
        } else {
            0.0
        },
        reach_all: down <= SHADOW_LOWEST_SUN,
    })
}

/// A view's frustum planes and eye as `flora_cull.wesl`'s `View`, the eye's
/// w 1 for a shadow cascade, and a cascade's `band`, below whose 16 m
/// squares a shadow can fall `fall` metres. `form` is how far a blade one
/// metre wide is when its plant starts to change to its simple form. `leaf`
/// is how far a hanging leaf one metre wide is when its cluster turns to its
/// simple form, and when clusters start to be left out (0: never).
#[allow(clippy::too_many_arguments)]
fn view_bytes(
    frustum: &Frustum,
    eye: Vec3,
    shadow: bool,
    band: Option<Band>,
    fall: f32,
    form: f32,
    leaf: Vec2,
    out: &mut Vec<u8>,
) {
    for half in &frustum.half_spaces {
        let plane = half.normal_d();
        let d = if plane.w.is_finite() {
            plane.w
        } else {
            FAR_PLANE * plane.w.signum()
        };
        for value in [plane.x, plane.y, plane.z, d] {
            out.extend(value.to_le_bytes());
        }
    }
    for value in [eye.x, eye.y, eye.z, if shadow { 1.0 } else { 0.0 }] {
        out.extend(value.to_le_bytes());
    }
    // No band: every depth reads the view.
    let band = band.filter(|band| !band.reach_all);
    let (forward, depth) = band.map_or((Vec3::ZERO, 0.0), |b| (b.forward, b.origin_depth));
    let (near, far, per_metre, fall) = band.map_or((0.0, 0.0, 0.0, 0.0), |b| {
        (
            (b.near - SHADOW_FILTER_M).max(-FAR_PLANE),
            b.far + SHADOW_FILTER_M,
            b.per_metre,
            fall,
        )
    });
    for value in [forward.x, forward.y, forward.z, depth] {
        out.extend(value.to_le_bytes());
    }
    for value in [near, far, per_metre, fall] {
        out.extend(value.to_le_bytes());
    }
    for value in [form, FORM_CHANGE, leaf.x, leaf.y] {
        out.extend(value.to_le_bytes());
    }
}

/// A view the cull runs for: the scene camera, or one of its sun's cascades.
struct Placed {
    view: Entity,
    name: &'static str,
    /// Its `View` (`flora_cull.wesl`).
    bytes: Vec<u8>,
    /// The place its plants are judged from, and its `form`.
    eye: Vec3,
    form: f32,
    /// A camera's.
    frustum: Option<Frustum>,
}

/// The buffers built again after a spawn, this frame's views placed, and
/// the frame's numbers written.
#[allow(clippy::too_many_arguments)]
fn prepare(
    mut cpu: ResMut<CullCpu>,
    mut gpu: ResMut<CullGpu>,
    pipeline: Option<Res<CullPipeline>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    views: Query<(&ExtractedView, &Frustum)>,
    lights: Query<&ViewLightEntities>,
    light_kinds: Query<&LightEntity>,
    suns: Query<&ExtractedDirectionalLight>,
) {
    let Some(pipeline) = pipeline else { return };
    for (own, set) in cpu.sets.iter_mut().zip(&mut gpu.sets) {
        if std::mem::take(&mut own.changed) {
            build_statics(own, set, &device);
        }
        set.view_of.clear();
        set.views = 0;
    }
    if cpu.sets.iter().all(|set| set.patches.is_empty()) {
        return;
    }
    // The scene cameras, each followed by its sun's cascades.
    let mut placed: Vec<Placed> = Vec::new();
    for &camera in &cpu.cameras {
        let Ok((view, frustum)) = views.get(camera) else {
            continue;
        };
        // The pixels a metre covers one metre away, over the pixels a blade
        // covers where the change starts.
        let form = simple_px().map_or(0.0, |px| {
            0.5 * view.viewport.w as f32 * view.clip_from_view.y_axis.y / px
        });
        let pixels = 0.5 * view.viewport.w as f32 * view.clip_from_view.y_axis.y;
        let reach = |px: f32| if px > 0.0 { pixels / px } else { 0.0 };
        let leaf = Vec2::new(reach(leaf_simple_px()), reach(leaf_thin_px()));
        let mut bytes = Vec::with_capacity(VIEW_BYTES);
        view_bytes(
            frustum,
            view.world_from_view.translation(),
            false,
            None,
            0.0,
            form,
            leaf,
            &mut bytes,
        );
        let world_from_view = view.world_from_view;
        placed.push(Placed {
            view: camera,
            name: "camera",
            bytes,
            eye: view.world_from_view.translation(),
            form,
            frustum: Some(*frustum),
        });
        let Ok(cascades) = lights.get(camera) else {
            continue;
        };
        for &cascade in &cascades.lights {
            let Ok(&LightEntity::Directional {
                light_entity,
                cascade_index,
            }) = light_kinds.get(cascade)
            else {
                continue;
            };
            let band = suns
                .get(light_entity)
                .ok()
                .and_then(|light| band_of(light, cascade_index, &world_from_view));
            let Ok((view, frustum)) = views.get(cascade) else {
                continue;
            };
            // `grass.wesl`'s `judged_from`: the shadow judges the plants
            // from the scene camera.
            let eye = cpu
                .frame
                .eye
                .unwrap_or_else(|| view.world_from_view.translation());
            let mut bytes = Vec::with_capacity(VIEW_BYTES);
            view_bytes(
                frustum,
                eye,
                true,
                band,
                gpu.sets[GROUND].fall.max(SHADOW_DROP_M),
                form,
                leaf,
                &mut bytes,
            );
            placed.push(Placed {
                view: cascade,
                name: "cascade",
                bytes,
                eye,
                form,
                frustum: None,
            });
        }
    }
    placed.truncate(MOST_VIEWS);
    let layout = cache.get_bind_group_layout(&pipeline.layout);
    for (kind, (own, set)) in cpu.sets.iter().zip(&mut gpu.sets).enumerate() {
        // The hanging leaves cast no shadow.
        let views: Vec<&Placed> = placed
            .iter()
            .filter(|view| kind == GROUND || view.frustum.is_some())
            .collect();
        prepare_set(own, set, &cpu.frame, &views, &layout, &device, &queue);
    }
}

/// The buffers of one set of plants made ready for this frame's views.
fn prepare_set(
    cpu: &CpuSet,
    gpu: &mut GpuSet,
    now: &FloraCullFrame,
    placed: &[&Placed],
    layout: &BindGroupLayout,
    device: &RenderDevice,
    queue: &RenderQueue,
) {
    if placed.is_empty() || cpu.patches.is_empty() || gpu.statics.is_none() {
        return;
    }
    let views_now = placed.len() as u32;
    if gpu.dynamics.is_none() || gpu.room < views_now {
        // Room for the camera and its sun's two cascades from the start.
        let least = if cpu.patches[0].1.hangs { 1 } else { 3 };
        build_dynamics(gpu, device, views_now.max(least));
        gpu.bind_group = None;
    }
    let (Some(statics), Some(dynamics)) = (&gpu.statics, &gpu.dynamics) else {
        return;
    };
    let mut frame = Vec::with_capacity(FRAME_BYTES);
    for value in now.world_from_local.to_cols_array() {
        frame.extend(value.to_le_bytes());
    }
    for value in [
        gpu.lists.len() as u32,
        gpu.region,
        views_now,
        u32::from(now.flat),
    ] {
        frame.extend(value.to_le_bytes());
    }
    for view in placed {
        frame.extend_from_slice(&view.bytes);
    }
    frame.resize(FRAME_BYTES, 0);
    queue.write_buffer(&dynamics.frame, 0, &frame);
    let shown: Vec<u8> = cpu.shown.iter().flat_map(|s| s.to_le_bytes()).collect();
    if !shown.is_empty() {
        queue.write_buffer(&statics.shown, 0, &shown);
    }
    if gpu.bind_group.is_none() {
        gpu.bind_group = Some(device.create_bind_group(
            "flora_cull",
            layout,
            &BindGroupEntries::sequential((
                dynamics.frame.as_entire_binding(),
                statics.squares.as_entire_binding(),
                statics.plants.as_entire_binding(),
                statics.starts.as_entire_binding(),
                statics.shown.as_entire_binding(),
                dynamics.args.as_entire_binding(),
                dynamics.visible.as_entire_binding(),
                statics.leaf_shapes.as_entire_binding(),
            )),
        ));
    }
    let local_from_world = now.world_from_local.inverse();
    gpu.drawn.clear();
    gpu.seen.clear();
    for (index, view) in placed.iter().enumerate() {
        gpu.view_of.insert(view.view, index as u32);
        let eye = local_from_world.transform_point3(view.eye);
        gpu.drawn.extend(
            gpu.reaches
                .iter()
                .map(|reach| reach.holds_any(eye, view.form, now.flat)),
        );
        if let Some(frustum) = &view.frustum
            && cpu.patches.iter().any(|(_, block)| block.hangs)
        {
            let seen = |block: &CullBlock| block.seen(frustum, view.eye, &now.world_from_local);
            gpu.seen
                .extend(cpu.patches.iter().map(|(_, block)| seen(block)));
        }
    }
    gpu.view_names = placed.iter().map(|view| view.name).collect();
    gpu.views = views_now;
}

/// The patches' plants, squares and lists put in the buffers that stay
/// until the next spawn.
fn build_statics(cpu: &CpuSet, gpu: &mut GpuSet, device: &RenderDevice) {
    gpu.patch_of.clear();
    gpu.lists.clear();
    gpu.reaches.clear();
    gpu.starts.clear();
    gpu.firsts.clear();
    gpu.first_plants.clear();
    gpu.statics = None;
    gpu.dynamics = None;
    gpu.bind_group = None;
    gpu.region = 0;
    gpu.squares = 0;
    gpu.issued = log::Issued::new(cpu.patches.len());
    gpu.joined = device
        .features()
        .contains(bevy::render::settings::WgpuFeatures::INDIRECT_FIRST_INSTANCE);
    if cpu.patches.is_empty() {
        return;
    }
    let mut squares: Vec<u8> = Vec::new();
    let mut plants: Vec<u8> = Vec::new();
    let mut leaf_shapes: Vec<u8> = Vec::new();
    let mut indices: Vec<u8> = Vec::new();
    let mut index_of: HashMap<*const Vec<u32>, u32> = HashMap::new();
    let mut first_plant = 0u32;
    // The lowest and highest plants of the area (game space), for how far
    // their shadows can fall.
    let (lowest, highest) = cpu
        .patches
        .iter()
        .flat_map(|(_, block)| block.plants.iter().map(|plant| plant[2]))
        .fold((f32::MAX, f32::MIN), |(low, high), z| {
            (low.min(z), high.max(z))
        });
    let (lowest, highest) = if lowest <= highest {
        (lowest, highest)
    } else {
        (0.0, 0.0)
    };
    gpu.fall = highest - lowest + SHADOW_DROP_M;
    for (patch, (entity, block)) in cpu.patches.iter().enumerate() {
        let first_list = gpu.lists.len() as u32;
        gpu.patch_of.insert(
            *entity,
            PatchLists {
                first: first_list,
                count: block.lists.len() as u32,
                index: patch as u32,
                joined: gpu.joined && block.hangs,
            },
        );
        let own = *index_of
            .entry(Arc::as_ptr(&block.indices))
            .or_insert_with(|| {
                let at = (indices.len() / 4) as u32;
                for index in block.indices.iter() {
                    indices.extend(index.to_le_bytes());
                }
                at
            });
        gpu.reaches.extend_from_slice(&block.reaches);
        let first_start = gpu.region;
        for list in &block.lists {
            gpu.starts.push(gpu.region);
            gpu.first_plants.push(if gpu.joined && block.hangs {
                gpu.region - first_start
            } else {
                0
            });
            gpu.region += list.capacity;
            gpu.lists.push(*list);
            gpu.firsts.push(if list.first == NO_INDEX {
                NO_INDEX
            } else {
                own + list.first
            });
        }
        for square in &block.squares {
            for value in [square.low.x, square.low.y, square.low.z, square.far2] {
                squares.extend(value.to_le_bytes());
            }
            for value in [
                square.high.x,
                square.high.y,
                square.high.z,
                f32::from_bits(first_plant),
            ] {
                squares.extend(value.to_le_bytes());
            }
            for value in [
                first_plant + square.first,
                square.count,
                first_list,
                patch as u32,
            ] {
                squares.extend(value.to_le_bytes());
            }
        }
        for plant in &block.plants {
            let mut plant = *plant;
            // How far below its point its shadow can fall.
            plant[9] = plant[2] - lowest + SHADOW_DROP_M;
            for value in plant {
                plants.extend(value.to_le_bytes());
            }
        }
        let words = |of: &[[u32; 4]], to: &mut Vec<u8>| {
            to.extend(of.iter().flatten().flat_map(|word| word.to_le_bytes()));
        };
        words(&block.leaves, &mut plants);
        words(&block.leaf_shapes, &mut leaf_shapes);
        gpu.squares += block.squares.len() as u32;
        first_plant += block.count();
    }
    let buffer = |label: &'static str, contents: &[u8]| {
        device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        })
    };
    let starts: Vec<u8> = gpu.starts.iter().flat_map(|s| s.to_le_bytes()).collect();
    let shown = vec![0u8; cpu.patches.len() * 4];
    // A buffer may not be empty.
    if indices.is_empty() {
        indices.resize(4, 0);
    }
    if leaf_shapes.is_empty() {
        leaf_shapes.resize(16, 0);
    }
    if log::on() {
        let bytes = indices.len() + squares.len() + plants.len() + starts.len() + leaf_shapes.len();
        info!(
            "{} cull: buffers built again, {} patches, {:.1} MB",
            if (cpu.patches.first()).is_some_and(|patch| patch.1.hangs) {
                "leaf"
            } else {
                "flora"
            },
            cpu.patches.len(),
            bytes as f64 / 1e6
        );
    }
    gpu.statics = Some(Statics {
        indices: device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("flora_cull_indices"),
            contents: &indices,
            usage: BufferUsages::INDEX,
        }),
        squares: buffer("flora_cull_squares", &squares),
        plants: buffer("flora_cull_plants", &plants),
        starts: buffer("flora_cull_starts", &starts),
        shown: buffer("flora_cull_shown", &shown),
        leaf_shapes: buffer("flora_cull_leaf_shapes", &leaf_shapes),
    });
}

/// The buffers that hold `views` views: the frame's numbers, the draws'
/// arguments and the template they start from each frame, and the lists.
fn build_dynamics(gpu: &mut GpuSet, device: &RenderDevice, views: u32) {
    let mut template = Vec::with_capacity(views as usize * gpu.lists.len() * ARGS_BYTES as usize);
    for _ in 0..views {
        for ((list, &first), &plant) in gpu.lists.iter().zip(&gpu.firsts).zip(&gpu.first_plants) {
            // An indexed draw's indices, plants, first index, base vertex
            // and first plant; a draw without an index reads the first
            // four as its vertices, plants, first vertex and first plant.
            let first = if first == NO_INDEX { 0 } else { first };
            for value in [list.vertices, 0, first, 0, plant] {
                template.extend(value.to_le_bytes());
            }
        }
    }
    // A buffer may not be empty.
    if template.is_empty() {
        template.resize(ARGS_BYTES as usize, 0);
    }
    let args_bytes = template.len() as u64;
    gpu.dynamics = Some(Dynamics {
        frame: device.create_buffer(&BufferDescriptor {
            label: Some("flora_cull_frame"),
            size: FRAME_BYTES as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
        template: device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("flora_cull_template"),
            contents: &template,
            usage: BufferUsages::COPY_SRC,
        }),
        args: device.create_buffer(&BufferDescriptor {
            label: Some("flora_cull_args"),
            size: args_bytes,
            // `COPY_SRC` for the test's count (`log`).
            usage: BufferUsages::STORAGE
                | BufferUsages::INDIRECT
                | BufferUsages::COPY_DST
                | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
        visible: device.create_buffer(&BufferDescriptor {
            label: Some("flora_cull_visible"),
            size: (u64::from(views) * u64::from(gpu.region.max(1)) * 4).max(16),
            usage: BufferUsages::STORAGE | BufferUsages::VERTEX,
            mapped_at_creation: false,
        }),
    });
    gpu.room = views;
}

/// The cull of this frame, before the cameras draw: the draws' arguments
/// set back to no plants, then every square of every view tested.
#[allow(clippy::too_many_arguments)]
fn cull(
    gpu: Res<CullGpu>,
    pipeline: Option<Res<CullPipeline>>,
    cache: Res<PipelineCache>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    (cpu, device): (Res<CullCpu>, Res<RenderDevice>),
    mut counts: Local<[log::CullLog; 2]>,
    mut ctx: RenderContext,
) {
    let Some(pipeline) = pipeline else { return };
    let ready: Vec<_> = (gpu.sets.iter())
        .zip(pipeline.ids)
        .filter(|(set, _)| set.views > 0 && set.squares > 0)
        .filter_map(|(set, id)| {
            let compute = compiled.compute(&cache, id)?;
            Some((
                set,
                set.dynamics.as_ref()?,
                set.bind_group.as_ref()?,
                compute,
            ))
        })
        .collect();
    if ready.is_empty() {
        return;
    }
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = ctx.command_encoder();
    let time_span = diagnostics.time_span(encoder, "flora_cull");
    for (set, dynamics, ..) in &ready {
        let bytes = u64::from(set.views) * set.lists.len() as u64 * ARGS_BYTES;
        encoder.copy_buffer_to_buffer(&dynamics.template, 0, &dynamics.args, 0, bytes);
    }
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("flora_cull"),
            timestamp_writes: None,
        });
        for (set, _, bind_group, compute) in &ready {
            pass.set_pipeline(compute);
            pass.set_bind_group(0, *bind_group, &[]);
            let across = set.squares.min(MOST_GROUPS);
            let down = set.squares.div_ceil(across);
            pass.dispatch_workgroups(across, down, set.views);
        }
    }
    time_span.end(encoder);
    for (what, ((set, own), counts)) in ["flora", "leaf"]
        .into_iter()
        .zip(gpu.sets.iter().zip(&cpu.sets).zip(counts.iter_mut()))
    {
        log::after_cull(what, set, own, &device, encoder, counts);
    }
}

/// The last command of a shaped patch's draw: each of its lists drawn by
/// its indirect draw for the view, the list bound as the plants' vertex
/// buffer. A view the cull did not run for draws nothing.
struct DrawFloraLists;

impl<P: PhaseItem> RenderCommand<P> for DrawFloraLists {
    type Param = SRes<CullGpu>;
    type ViewQuery = Entity;
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _entity: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        gpu: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let entity = item.main_entity();
        let Some((gpu, patch)) = gpu
            .into_inner()
            .sets
            .iter()
            .find_map(|set| Some((set, set.patch_of.get(&entity)?)))
        else {
            return RenderCommandResult::Success;
        };
        let (Some(dynamics), Some(statics), Some(&slot)) =
            (&gpu.dynamics, &gpu.statics, gpu.view_of.get(&view))
        else {
            return RenderCommandResult::Success;
        };
        let seen = slot as usize * gpu.issued.patches() + patch.index as usize;
        if !gpu.seen.get(seen).copied().unwrap_or(true) {
            return RenderCommandResult::Success;
        }
        let lists = gpu.lists.len() as u64;
        if patch.joined {
            let start = u64::from(slot) * u64::from(gpu.region)
                + u64::from(gpu.starts[patch.first as usize]);
            pass.set_vertex_buffer(0, dynamics.visible.slice(start * 4..));
            pass.set_index_buffer(statics.indices.slice(..), IndexFormat::Uint32);
            let at = (u64::from(slot) * lists + u64::from(patch.first)) * ARGS_BYTES;
            pass.multi_draw_indexed_indirect(&dynamics.args, at, patch.count);
            gpu.issued.add::<P>(slot, patch.index, 1);
            return RenderCommandResult::Success;
        }
        let mut draws = 0;
        for index in patch.first..patch.first + patch.count {
            let list = gpu.lists[index as usize];
            let drawn = (slot as usize * gpu.lists.len()) + index as usize;
            if list.capacity == 0 || !gpu.drawn.get(drawn).copied().unwrap_or(true) {
                continue;
            }
            draws += 1;
            let start = (u64::from(slot) * u64::from(gpu.region)
                + u64::from(gpu.starts[index as usize]))
                * 4;
            pass.set_vertex_buffer(0, dynamics.visible.slice(start..));
            let at = (u64::from(slot) * lists + u64::from(index)) * ARGS_BYTES;
            if gpu.firsts[index as usize] == NO_INDEX {
                pass.draw_indirect(&dynamics.args, at);
            } else {
                pass.set_index_buffer(statics.indices.slice(..), IndexFormat::Uint32);
                pass.draw_indexed_indirect(&dynamics.args, at);
            }
        }
        gpu.issued.add::<P>(slot, patch.index, draws);
        RenderCommandResult::Success
    }
}
