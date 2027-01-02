//! Renders grown hanging plant strands and their attached 3D leaf clusters:
//! - Stem ribbons (`Step 3` + `Step 4` bark strips): camera-facing cylindrical
//!   ribbons with rounded tube normals, bark colour/normal/roughness maps,
//!   minimum 1.3 px screen width, prepass depth & TAA motion vectors, room
//!   lightmaps, contact shadows, and area fog.
//! - Strand leaf clusters (`Step 4`): 3D leaf clusters from `flora/hanging/`
//!   pulled on the GPU from one instance buffer per room, lightmap and kind,
//!   of which `flora_cull` draws only the leaves in view and in reach, + one
//!   shared variant geometry buffer per kind, with alpha-cutout coverage mips, normal
//!   maps, roughness-modulated wet sheen, backlit translucency, prepass depth &
//!   motion vectors, and room/frustum/distance culling.
//!
//! Draws only under Enhanced lighting when the area supplies hanging rules and
//! a valid `flora/<area>.hanging.bin`. Areas without hanging data and Classic
//! lighting spawn zero entities and pay zero cost.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use kjk_game::display::Display;
use kjk_game::hanging::{self, HangingBake, HangingKind, HangingRules, HangingView, ObjVariant};
use kjk_game::leaf_sheets;
use kjk_game::scene::{self, Culling, PrimaryScene};
use kjk_game::shading_file::HangLook;
use kjk_game::viewer::LoadedScene;
use kjk_game::wall_shape::on_all_cores;

use crate::flora_cull::{
    CullBlock, FloraCull, FloraCullGeneration, HANGING, LEAF_SWING_MOST, Leaf, LeafShape, List,
};
use crate::{
    ALPHA_TEST, BAKED, CLOCK, FOGGED, GrassMaterial, GrassParams, HANG_ART, HANG_NORMAL,
    HANG_ROUGH, LIGHTMAPPED, LINEAR_LIGHTMAP, STRAND_INFO, STRAND_MODE_LEAF,
    STRAND_MODE_LEAF_CULLED, STRAND_MODE_STEM,
};

pub(crate) mod count;

const LEAF_CHUNK_M: f32 = 16.0;
const HANG_FAR_M: f32 = 52.0;
const HANG_FADE_START_M: f32 = 38.0;
/// `strand_ribbon` in `grass.wesl` widens a stem by its knots, by at most this factor.
const STEM_KNOT_GIRTH: f32 = 1.22;
/// `strand_ribbon` keeps a stem at least 0.85 pixels wide on each side of its middle. This is that
/// width in metres at `HANG_FAR_M`, for the smallest view and the widest lens the shader allows.
const STEM_FAR_HALF_WIDTH_M: f32 = 0.85 * 2.0 * HANG_FAR_M / (480.0 * 0.5);

/// A spawned hanging-strand or hanging-leaf batch for one room.
#[derive(Component)]
pub(crate) struct HangingStrandMesh(usize);

#[derive(Default)]
pub(crate) struct StrandCache {
    spawned_enhanced: Option<bool>,
    loaded_once: bool,
    bake_mtime: Option<SystemTime>,
    rules_mtime: Option<SystemTime>,
    look: HangLook,
    last_stat_secs: f32,
    contacts_visible: bool,
    contacts: Vec<u32>,
}

// Keep a sparse footprint of the bottom of the woody mesh in its own frame.
// The scaled and rotated points below use exactly the instance's basis.
fn footprint(mesh: &ObjVariant) -> Vec<Vec3> {
    let mut samples: Vec<Vec3> = Vec::new();
    for &pos in &mesh.positions {
        let p = Vec3::from_array(pos);
        if p.z.abs() < 0.033
            && samples
                .iter()
                .all(|q| q.distance_squared(p) > 0.076 * 0.076)
        {
            samples.push(p);
        }
    }
    samples
}

// One linked list per hash bucket. Collisions are harmless because the
// shader tests distance and orientation in world space before shading.
fn contact(data: &mut Vec<u32>, p: Vec3, n: Vec3, radius: f32) {
    const MASK: u32 = (1 << 17) - 1;
    if data.is_empty() {
        data.resize(MASK as usize + 2, 0);
        data[0] = MASK;
    }
    let r = radius.clamp(0.04, 0.24);
    let lo = ((p - Vec3::splat(r)) * 2.0).floor().as_ivec3();
    let hi = ((p + Vec3::splat(r)) * 2.0).floor().as_ivec3();
    let at = data.len() as u32;
    // At most eight half-metre cells intersect this sample.
    if data.len() + 20 > kjk_game::surface_walls::WALL_ROOT_WORDS {
        return;
    }
    let byte = |v: f32| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
    let packed = u32::from_le_bytes([byte(n.x), byte(n.y), byte(n.z), (r * 1000.0).round() as u8]);
    data.extend([p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), packed]);
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let key = (x as u32).wrapping_mul(73856093)
                    ^ (y as u32).wrapping_mul(19349663)
                    ^ (z as u32).wrapping_mul(83492791);
                let bucket = 1 + (key & MASK) as usize;
                let next = data[bucket];
                data[bucket] = data.len() as u32;
                data.extend([at, next]);
            }
        }
    }
}

/// GPU layout of one vertex inside `HangLeafShapes` (`3 * vec4<f32>`).
#[repr(C)]
#[derive(Clone, Copy)]
struct GpuLeafVert {
    pos_sway: [f32; 4],
    norm_shade: [f32; 4],
    uv_pad: [f32; 4],
}

/// A box that grows with what is put into it.
#[derive(Clone, Copy)]
struct Extent {
    min: Vec3,
    max: Vec3,
}

impl Extent {
    const EMPTY: Extent = Extent {
        min: Vec3::INFINITY,
        max: Vec3::NEG_INFINITY,
    };

    fn add(&mut self, center: Vec3, half: Vec3) {
        self.min = self.min.min(center - half);
        self.max = self.max.max(center + half);
    }

    fn of_points(points: &[[f32; 3]]) -> Extent {
        let mut extent = Extent::EMPTY;
        for &point in points {
            extent.add(Vec3::from_array(point), Vec3::ZERO);
        }
        extent
    }

    fn aabb(&self) -> Aabb {
        Aabb::from_min_max(self.min, self.max)
    }

    /// The radius of the sphere round it that the cull tests, a little larger for
    /// rounding.
    fn radius(&self) -> f32 {
        0.5 * (self.max - self.min).length() * 1.001 + 0.005
    }
}

/// GPU layout of one leaf cluster instance along a strand (`5 * vec4<f32>`).
#[repr(C)]
#[derive(Clone, Copy)]
struct GpuLeafInstance {
    anchor_scale: [f32; 4],
    y_along: [f32; 4],
    z_touch: [f32; 4],
    rock_len: [f32; 4],
    meta: [f32; 4],
    /// How far it hangs free (`hangs_free`), which the culled leaves take in
    /// their variant's place in `meta` (`encode_leaf_instances`).
    free: f32,
}

impl GpuLeafInstance {
    fn variant(&self) -> usize {
        self.meta[3] as usize
    }

    /// The sphere round this plant.
    fn sphere(&self, shape: &Extent) -> (Vec3, f32) {
        let half = (shape.max - shape.min) * 0.5;
        (
            self.extent(shape).0,
            half.length() * self.anchor_scale[3].abs(),
        )
    }

    /// How far (metres) it hangs free. For a plant that is hung whole, how far
    /// its lowest or highest corner is from its hold.
    fn reach(&self, shape: &Extent) -> f32 {
        if self.free < HANG_WHOLE_M {
            return self.free;
        }
        let (middle, half) = self.extent(shape);
        (middle.z - self.anchor_scale[2]).abs() + half.z
    }

    /// The box of this plant, turned and scaled as `hang_leaf_eval` in `grass.wesl` does it.
    /// `shape` is the box of the plant's variant in the variant's own space.
    fn extent(&self, shape: &Extent) -> (Vec3, Vec3) {
        let [x, y, z, scale] = self.anchor_scale;
        let y_dir = Vec4::from_array(self.y_along).truncate().normalize();
        let z_dir = Vec4::from_array(self.z_touch).truncate().normalize();
        let turn = Mat3::from_cols(y_dir.cross(z_dir).normalize(), y_dir, z_dir);
        let center = (shape.min + shape.max) * 0.5;
        let half = (shape.max - shape.min) * 0.5;
        (
            Vec3::new(x, y, z) + turn * center * scale,
            turn.abs() * half * scale.abs(),
        )
    }
}

fn piece_bounds(plants: &[GpuLeafInstance], shapes: &[Extent]) -> Aabb {
    let mut extent = Extent::EMPTY;
    for plant in plants {
        let (center, half) = plant.extent(&shapes[plant.variant().min(shapes.len() - 1)]);
        extent.add(center, half);
    }
    extent.aabb()
}

struct StemTextures {
    art: Option<Handle<Image>>,
    normal: Option<Handle<Image>>,
    rough: Option<Handle<Image>>,
}

/// Whether each leaf is tested alone on the graphics card (`flora_cull`).
/// `KJK_HANG_CULL=0` draws whole chunks instead.
fn culled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KJK_HANG_CULL").map_or(true, |on| on.trim() != "0"))
}

/// How strongly the hanging plants sway in the area's wind (`KJK_HANG_SWAY`): 1
/// as the ground's plants do, 0 not at all.
fn sway() -> f32 {
    static SWAY: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SWAY.get_or_init(|| {
        let asked = std::env::var("KJK_HANG_SWAY").ok();
        let asked = asked.and_then(|sway| sway.trim().parse::<f32>().ok());
        // Whole chunks are drawn without sway.
        if culled() {
            asked.unwrap_or(1.0).max(0.0)
        } else {
            0.0
        }
    })
}

/// The most (radians) a hanging plant turns in the wind (`grass.wesl`'s
/// `hang_turn`): its gust, its own swing along and across the wind, all in the
/// strongest wind.
const SWING_MOST: f32 = (0.11 + 0.05 + 0.03) * 1.3;

/// How far (metres) each joint of a strand hangs from where the strand is held:
/// by its hold, and wherever it rests on the rock. A joint between two such
/// places is held by both. Joints on the rock are at 0 and stay still.
fn hangs_free(joints: &[hanging::StrandJoint]) -> Vec<f32> {
    const ON_ROCK: f32 = 0.5;
    let place = |k: usize| Vec3::from_array(joints[k].position);
    let held = |k: usize| k == 0 || joints[k].touching > ON_ROCK;
    let mut above = vec![0.0f32; joints.len()];
    for k in 1..joints.len() {
        if !held(k) {
            above[k] = above[k - 1] + place(k).distance(place(k - 1));
        }
    }
    let mut free = above;
    let mut below: Option<f32> = None;
    for k in (0..joints.len()).rev() {
        below = if held(k) {
            Some(0.0)
        } else {
            below.map(|below| below + place(k).distance(place(k + 1)))
        };
        if let Some(below) = below {
            free[k] = free[k] * below / (free[k] + below).max(1e-6);
        }
        // The cull knows no larger swing.
        free[k] = free[k].min(LEAF_SWING_MOST / SWING_MOST);
    }
    free
}

/// The variants' triangles as numbers of the corners in the kind's shape
/// buffer, where equal corners of a variant share the first one's number,
/// and each variant's list, then each variant's list of its simple form.
struct LeafForms {
    indices: Vec<u32>,
    lists: Vec<List>,
    /// The width of each variant's leaves (metres), and whether they are strips.
    wide: Vec<(f32, bool)>,
    /// The simple forms' corners (`build_leaf_shape_buffer`).
    simple: Vec<(usize, usize, Vec3)>,
}

impl LeafForms {
    /// The plants stand about `scale` times as large as the variants. `simplified`
    /// holds the meshes done for other kinds.
    fn of(variants: &[ObjVariant], scale: f32, simplified: &leaf_sheets::Meshes) -> LeafForms {
        let max_corners = variants
            .iter()
            .map(|v| v.positions.len())
            .max()
            .unwrap_or(0);
        let mut simple = Vec::new();
        let mut indices = Vec::new();
        let mut lists = Vec::new();
        let (mut simple_lists, mut wide) = (Vec::new(), Vec::new());
        for (number, variant) in variants.iter().enumerate() {
            let first = indices.len() as u32;
            let mut own: HashMap<[u32; 9], u32> = HashMap::new();
            for corner in 0..variant.positions.len() {
                let ([x, y, z], [i, j, k], [u, v]) = (
                    variant.positions[corner],
                    variant.normals[corner],
                    variant.uvs[corner],
                );
                let bits = [x, y, z, i, j, k, u, v, variant.sway[corner]].map(f32::to_bits);
                let at = (number * max_corners + corner) as u32;
                indices.push(*own.entry(bits).or_insert(at));
            }
            lists.push(List {
                vertices: variant.positions.len() as u32,
                capacity: 0,
                first,
                corners: own.len() as u32,
            });
            let mesh = leaf_sheets::Triangles {
                places: &variant.positions,
                uvs: &variant.uvs,
            };
            let mut form = simplified.simplify(mesh, scale);
            let strips = form
                .triangles
                .is_empty()
                .then(|| kjk_game::grass_blades::strips(mesh, &variant.points))
                .flatten();
            wide.push((
                strips.as_ref().map_or(form.wide, |strips| strips.wide),
                strips.is_some(),
            ));
            form = strips.unwrap_or(form);
            simple_lists.push(List {
                vertices: form.triangles.len() as u32,
                capacity: 0,
                first: indices.len() as u32,
                corners: form.corners.len() as u32,
            });
            let at = (variants.len() * max_corners + simple.len()) as u32;
            indices.extend(form.triangles.iter().map(|corner| at + corner));
            simple.extend(
                form.corners
                    .iter()
                    .map(|&(from, place)| (number, from as usize, place)),
            );
        }
        lists.extend(simple_lists);
        LeafForms {
            indices,
            lists,
            wide,
            simple,
        }
    }
}

struct KindLeafAssets {
    indices: Arc<Vec<u32>>,
    lists: Vec<List>,
    /// `LeafForms::wide`.
    wide: Vec<(f32, bool)>,
    /// Each variant's own corners.
    corners: Vec<u32>,
    root_points: Vec<Vec<Vec3>>,
    shape_buf: Handle<ShaderBuffer>,
    max_corners: usize,
    variant_count: usize,
    extents: Vec<Extent>,
    art: Option<Handle<Image>>,
    normal: Option<Handle<Image>>,
    rough: Option<Handle<Image>>,
}

impl KindLeafAssets {
    /// The variant of a plant that is hung whole.
    fn whole_variant(&self, seed: u32) -> usize {
        (hash_u32(seed ^ 0x2545_f491) as usize) % self.variant_count
    }

    /// Whether a plant of `kind` that is hung whole sways by itself: one made of
    /// cards of leaves, or one whose mesh has a simple form, which only leaves and
    /// blades have.
    fn sways(&self, kind: &HangingKind, variant: usize) -> bool {
        kind.shape == hanging::KindShape::Card
            || self.lists[self.variant_count + variant].vertices > 0
    }
}

/// Spawns, live-reloads, and room-culls the area's grown hanging strands and
/// strand leaves.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_strands(
    mut commands: Commands,
    primary: PrimaryScene,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    display: Option<Res<Display>>,
    culling: Res<Culling>,
    view: Res<HangingView>,
    time: Res<Time<Real>>,
    old: Query<Entity, With<HangingStrandMesh>>,
    mut spawned: Query<(&HangingStrandMesh, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut cache: Local<StrandCache>,
    mut generation: ResMut<FloraCullGeneration>,
) {
    let Some(loaded) = primary.get() else {
        if cache.loaded_once {
            for e in &old {
                commands.entity(e).try_despawn();
            }
            kjk_game::surface_walls::upload_root_contacts(&mut buffers, &[]);
            *cache = StrandCache::default();
        }
        return;
    };

    let enhanced = lighting.is_some_and(|l| l.enhanced());

    // Poll bake and rules mtimes every 0.5 s when the area has hanging data,
    // so both `kjk bake-hanging` and live edits to `flora/<area>.hanging.toml`
    // update strands and leaves live in Studio.
    let mut disk_changed = false;
    if enhanced && cache.loaded_once && loaded.area_data.hanging_file().is_some() {
        let now = time.elapsed_secs();
        if now - cache.last_stat_secs >= 0.5 {
            cache.last_stat_secs = now;
            if let Some(path) = bake_file_path(loaded)
                && let Ok(meta) = std::fs::metadata(&path)
                && let Ok(mtime) = meta.modified()
                && cache.bake_mtime != Some(mtime)
            {
                disk_changed = true;
            }
            if let Some((_, rules_file)) = loaded.area_data.hanging_file()
                && let Ok(meta) = std::fs::metadata(rules_file)
                && let Ok(mtime) = meta.modified()
                && cache.rules_mtime != Some(mtime)
            {
                disk_changed = true;
            }
            if loaded.area_data.shading::<HangLook>().0 != cache.look {
                disk_changed = true;
            }
        }
    }

    let visible = enhanced
        && display.as_deref().is_none_or(|d| d.grass)
        && !matches!(*view, HangingView::Measure(_));
    let rebuild = primary.is_changed() || cache.spawned_enhanced != Some(enhanced) || disk_changed;
    if rebuild || cache.contacts_visible != visible {
        cache.contacts_visible = visible;
        if rebuild {
            cache.contacts.clear();
        }
        kjk_game::surface_walls::upload_root_contacts(
            &mut buffers,
            if visible { &cache.contacts } else { &[] },
        );
    }

    if rebuild {
        for e in &old {
            commands.entity(e).try_despawn();
        }
        cache.spawned_enhanced = Some(enhanced);
        cache.loaded_once = true;
        cache.last_stat_secs = time.elapsed_secs();
        cache.bake_mtime = None;
        cache.rules_mtime = None;
        cache.look = loaded.area_data.shading_logged();

        if enhanced
            && let Some(root) = primary.root()
            && let Some((mod_root, rules, bake, bake_mtime, rules_mtime)) =
                load_rules_and_bake(loaded)
        {
            cache.bake_mtime = bake_mtime;
            cache.rules_mtime = rules_mtime;
            if !bake.strands.is_empty() {
                let grass_on = display.as_deref().is_none_or(|d| d.grass);
                let show_strands = grass_on && !matches!(*view, HangingView::Measure(_));
                let look = cache.look;
                let (stem_batches, leaf_chunks, leaf_clusters) = spawn_strands_and_leaves(
                    &mut commands,
                    root,
                    loaded,
                    mod_root.as_deref(),
                    &rules,
                    &bake,
                    &look,
                    &culling,
                    show_strands,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                    &mut buffers,
                    &mut cache.contacts,
                );
                if cache.contacts.len() + 20 > kjk_game::surface_walls::WALL_ROOT_WORDS {
                    bevy::log::warn!("hanging root contact grid full, some contacts omitted");
                }
                generation.0[HANGING] += 1;
                bevy::log::info!("hanging root contacts: {} words", cache.contacts.len());
                if visible {
                    kjk_game::surface_walls::upload_root_contacts(&mut buffers, &cache.contacts);
                }
                bevy::log::info!(
                    "hanging strands: spawned {} strands ({} joints, {stem_batches} stem batches) + {leaf_clusters} leaf clusters ({leaf_chunks} chunks)",
                    bake.strands.len(),
                    bake.joints.len()
                );
            }
        }
        return;
    }

    // Keep visibility in sync with room culling, Display::grass, and HangingView.
    let grass_on = display.as_deref().is_none_or(|d| d.grass);
    let show_strands = enhanced && grass_on && !matches!(*view, HangingView::Measure(_));
    for (batch, mut vis) in &mut spawned {
        let want = if show_strands && culling.shows(batch.0) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != want {
            *vis = want;
        }
    }
}

fn bake_file_path(loaded: &LoadedScene) -> Option<PathBuf> {
    if let Some(p) = loaded.area_data.hanging_bake_file() {
        return Some(p.to_path_buf());
    }
    let (root, _) = loaded.area_data.hanging_file()?;
    let candidate = hanging::bake_file_in(root, loaded.area_data.area());
    candidate.is_file().then_some(candidate)
}

/// The rules' mod folder, the rules, the bake, and the times the bake's file and the
/// rules' file were last changed.
type RulesAndBake = (
    Option<PathBuf>,
    HangingRules,
    HangingBake,
    Option<SystemTime>,
    Option<SystemTime>,
);

fn load_rules_and_bake(loaded: &LoadedScene) -> Option<RulesAndBake> {
    if let Some(path) = bake_file_path(loaded)
        && let Some((root, rules_file)) = loaded.area_data.hanging_file()
    {
        let bake_mtime = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok());
        let rules_mtime = std::fs::metadata(rules_file)
            .ok()
            .and_then(|m| m.modified().ok());
        if let Ok(rules) = HangingRules::read(root, rules_file)
            && let Ok(bytes) = std::fs::read(&path)
            && let Ok(bake) = HangingBake::decode(&bytes)
        {
            return Some((
                Some(root.to_path_buf()),
                rules,
                bake,
                bake_mtime,
                rules_mtime,
            ));
        }
    }
    loaded
        .hanging
        .as_deref()
        .map(|h| (None, h.rules.clone(), h.bake.clone(), None, None))
}

fn load_tex_handle(
    root: &Path,
    rel: Option<&str>,
    alpha: bool,
    clamp: bool,
    rescale_cutout: bool,
    images: &mut Assets<Image>,
    cache: &mut HashMap<(String, bool, bool), Handle<Image>>,
) -> Option<Handle<Image>> {
    let rel = rel?;
    let key = (rel.to_string(), clamp, rescale_cutout);
    if let Some(h) = cache.get(&key) {
        return Some(h.clone());
    }
    let path = root.join(rel);
    if !path.is_file() {
        return None;
    }
    let ir = hanging::load_picture_rgba(&path, alpha, clamp)?;
    let img = if rescale_cutout && ir.can_rescale_alpha_mips() {
        scene::image(&kjk_game::scene::rescaled_cutout_ir(&ir, ALPHA_TEST))
    } else {
        scene::image(&ir)
    };
    let handle = images.add(img);
    cache.insert(key, handle.clone());
    Some(handle)
}

/// `grass.wesl`'s `HANG_WHOLE_M`: a plant that is hung whole and sways.
const HANG_WHOLE_M: f32 = 10.0;
/// `grass.wesl`'s `HANG_FREE_STEPS`.
const HANG_FREE_STEPS: f32 = 100.0;

/// The most corners one piece of a leaf chunk draws (`spawn_strands_and_leaves`).
const LEAF_PIECE_CORNERS: usize = 1 << 21;

/// The number of corners a piece of `count` corners is drawn with: the next
/// of eight steps between powers of two, so pieces of every kind share
/// their mesh (`spawn_strands_and_leaves`) and draw at most an eighth more
/// corners, which collapse to nothing (`grass.wesl`, `hang_leaf_eval`).
fn leaf_size_class(count: usize) -> usize {
    if count <= 8 {
        return count;
    }
    let step = (count.next_power_of_two() / 2) / 8;
    count.div_ceil(step) * step
}

/// The variants' corners, `max_corners` for each, then the corners `simple` of
/// their simple forms, each the variant and the corner it comes from and its
/// place.
fn build_leaf_shape_buffer(
    variants: &[ObjVariant],
    simple: &[(usize, usize, Vec3)],
    buffers: &mut Assets<ShaderBuffer>,
) -> (Handle<ShaderBuffer>, usize) {
    let max_corners = variants
        .iter()
        .map(|v| v.positions.len())
        .max()
        .unwrap_or(0);
    // Header: 1 x vec4<u32> = [max_corners, num_variants, 0, 0] (16 bytes),
    // followed by num_variants * max_corners * GpuLeafVert (48 bytes each).
    let header_bytes = 16usize;
    let vert_count = variants.len() * max_corners + simple.len();
    let total_bytes = header_bytes + vert_count * std::mem::size_of::<GpuLeafVert>();
    let mut raw = vec![0u8; total_bytes];

    let header: [u32; 4] = [max_corners as u32, variants.len() as u32, 0, 0];
    for (i, word) in header.iter().enumerate() {
        raw[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }

    let mut offset = header_bytes;
    let corners = variants
        .iter()
        .flat_map(|variant| (0..max_corners).map(move |c| (variant, c, None)))
        .chain(
            simple
                .iter()
                .map(|&(variant, c, place)| (&variants[variant], c, Some(place))),
        );
    for (variant, c, place) in corners {
        {
            let v = if c < variant.positions.len() {
                let p = place.map_or(variant.positions[c], |place| place.to_array());
                let n = variant.normals[c];
                let uv = variant.uvs[c];
                let sway = variant.sway[c];
                // Subtle self-shading: darken near petiole/cluster base for crisp 3D depth, brighter at leaf tips.
                let shade = (0.72 + (sway / 0.10).clamp(0.0, 1.0) * 0.34).clamp(0.70, 1.06);
                GpuLeafVert {
                    pos_sway: [p[0], p[1], p[2], sway],
                    norm_shade: [n[0], n[1], n[2], shade],
                    uv_pad: [uv[0], uv[1], 0.0, 0.0],
                }
            } else {
                GpuLeafVert {
                    pos_sway: [0.0; 4],
                    norm_shade: [0.0; 4],
                    uv_pad: [0.0; 4],
                }
            };
            let floats: [f32; 12] = [
                v.pos_sway[0],
                v.pos_sway[1],
                v.pos_sway[2],
                v.pos_sway[3],
                v.norm_shade[0],
                v.norm_shade[1],
                v.norm_shade[2],
                v.norm_shade[3],
                v.uv_pad[0],
                v.uv_pad[1],
                v.uv_pad[2],
                v.uv_pad[3],
            ];
            for f in floats {
                raw[offset..offset + 4].copy_from_slice(&f.to_le_bytes());
                offset += 4;
            }
        }
    }

    let handle = buffers.add(ShaderBuffer::new(raw, RenderAssetUsages::RENDER_WORLD));
    (handle, max_corners)
}

fn encode_leaf_instances(instances: &[GpuLeafInstance]) -> ShaderBuffer {
    let mut raw = Vec::with_capacity(std::mem::size_of_val(instances));
    for inst in instances {
        let mut meta = inst.meta;
        if culled() {
            meta[3] = (inst.free * HANG_FREE_STEPS).round() + inst.meta[3].fract();
        }
        for vec in [
            inst.anchor_scale,
            inst.y_along,
            inst.z_touch,
            inst.rock_len,
            meta,
        ] {
            for f in vec {
                raw.extend_from_slice(&f.to_le_bytes());
            }
        }
    }
    ShaderBuffer::new(raw, RenderAssetUsages::RENDER_WORLD)
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

#[inline]
fn hash_f32(seed: u32, salt: u32) -> f32 {
    (hash_u32(seed ^ salt.wrapping_mul(0x9e37_79b9)) & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// The leaves of each room, lightmap and kind, chunk after chunk, and each chunk's
/// number of them.
type JoinedLeaves = BTreeMap<(usize, u16, u16), (Vec<GpuLeafInstance>, Vec<u32>)>;

/// The mesh file of a kind's leaves, or of the whole plant, when it has any.
fn mesh_of(kind: &HangingKind) -> Option<&str> {
    let leafy = kind.leaf_spacing_m > 0.005 || kind.shape != hanging::KindShape::Strand;
    kind.mesh.as_deref().filter(|_| leafy)
}

#[allow(clippy::too_many_arguments)]
fn spawn_strands_and_leaves(
    commands: &mut Commands,
    root: Entity,
    loaded: &LoadedScene,
    mod_root: Option<&Path>,
    rules: &HangingRules,
    bake: &HangingBake,
    look: &HangLook,
    culling: &Culling,
    show_strands: bool,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<GrassMaterial>,
    images: &mut Assets<Image>,
    buffers: &mut Assets<ShaderBuffer>,
    contacts: &mut Vec<u32>,
) -> (usize, usize, usize) {
    let area_light = loaded.area_light();
    let (fog_color, fog_range, fogged) = match area_light.fog {
        Some(f) => (
            Vec4::new(f.color[0], f.color[1], f.color[2], 1.0),
            Vec4::new(f.near, f.far, 0.0, 0.0),
            true,
        ),
        None => (Vec4::ZERO, Vec4::ZERO, false),
    };
    // The ground's wind (`params` in `lib.rs`).
    let area_wind = kjk_game::area_wind::of_plants(loaded);
    let wind = area_wind.truncate().truncate() * sway();
    // How far the wind can move a point that hangs `free` metres.
    let swings = |free: f32| {
        if wind == Vec2::ZERO {
            0.0
        } else {
            free * SWING_MOST
        }
    };

    // Every kind's leaves and their simple forms, each mesh read once.
    let mut files: HashMap<&str, OnceLock<Option<Arc<Vec<ObjVariant>>>>> = HashMap::new();
    for mesh in rules.kinds.iter().filter_map(mesh_of) {
        files.entry(mesh).or_default();
    }
    let simplified = leaf_sheets::Meshes::default();
    let mut leaves = on_all_cores(rules.kinds.len(), 1, |number| {
        let kind = &rules.kinds[number];
        let (mesh, folder) = (mesh_of(kind)?, mod_root?);
        let variants = files[mesh]
            .get_or_init(|| hanging::load_obj_variants(&folder.join(mesh)).map(Arc::new))
            .clone()?;
        let [least, most] = if kind.leaf_spacing_m > 0.005 {
            kind.leaf_scale
        } else {
            kind.scale
        };
        let forms = LeafForms::of(&variants, 0.5 * (least + most), &simplified);
        Some((variants, forms))
    });

    // Preload per-kind stem textures and leaf textures once.
    let mut tex_cache: HashMap<(String, bool, bool), Handle<Image>> = HashMap::new();
    let mut stem_tex_by_kind: Vec<StemTextures> = Vec::with_capacity(rules.kinds.len());
    let mut leaf_assets_by_kind: Vec<Option<KindLeafAssets>> =
        Vec::with_capacity(rules.kinds.len());

    for (kind, leaves) in rules.kinds.iter().zip(&mut leaves) {
        let stem_tex = if let Some(mroot) = mod_root {
            StemTextures {
                art: load_tex_handle(
                    mroot,
                    kind.stem_picture.as_deref(),
                    false,
                    false,
                    false,
                    images,
                    &mut tex_cache,
                ),
                normal: load_tex_handle(
                    mroot,
                    kind.stem_normal_map.as_deref(),
                    false,
                    false,
                    false,
                    images,
                    &mut tex_cache,
                ),
                rough: load_tex_handle(
                    mroot,
                    kind.stem_roughness_map.as_deref(),
                    false,
                    false,
                    false,
                    images,
                    &mut tex_cache,
                ),
            }
        } else {
            StemTextures {
                art: None,
                normal: None,
                rough: None,
            }
        };
        stem_tex_by_kind.push(stem_tex);

        let leaf_assets = if let Some(mroot) = mod_root
            && let Some((variants, forms)) = leaves.take()
        {
            let (shape_buf, max_corners) =
                build_leaf_shape_buffer(&variants, &forms.simple, buffers);
            let LeafForms {
                indices,
                lists,
                wide,
                simple,
            } = forms;
            bevy::log::info!(
                "hanging forms: {}: triangles {:?}, leaves {:?} m wide",
                kind.name,
                lists
                    .iter()
                    .map(|list| list.vertices / 3)
                    .collect::<Vec<_>>(),
                wide
            );
            if max_corners > 0 {
                let art = load_tex_handle(
                    mroot,
                    kind.picture.as_deref(),
                    true,
                    true,
                    true,
                    images,
                    &mut tex_cache,
                );
                let normal = load_tex_handle(
                    mroot,
                    kind.normal_map.as_deref(),
                    false,
                    true,
                    false,
                    images,
                    &mut tex_cache,
                );
                let rough = load_tex_handle(
                    mroot,
                    kind.roughness_map.as_deref(),
                    false,
                    true,
                    false,
                    images,
                    &mut tex_cache,
                );
                Some(KindLeafAssets {
                    indices: Arc::new(indices),
                    lists,
                    wide,
                    root_points: if kind.name == "ivy-fork" {
                        variants.iter().map(footprint).collect()
                    } else {
                        Vec::new()
                    },
                    corners: variants.iter().map(|v| v.positions.len() as u32).collect(),
                    shape_buf,
                    max_corners,
                    variant_count: variants.len(),
                    extents: variants
                        .iter()
                        .enumerate()
                        .map(|(number, variant)| {
                            let mut extent = Extent::of_points(&variant.positions);
                            for (_, _, place) in simple.iter().filter(|corner| corner.0 == number) {
                                extent.add(*place, Vec3::ZERO);
                            }
                            extent
                        })
                        .collect(),
                    art,
                    normal,
                    rough,
                })
            } else {
                None
            }
        } else {
            None
        };
        leaf_assets_by_kind.push(leaf_assets);
    }

    let mut lm_cache: BTreeMap<String, Handle<Image>> = BTreeMap::new();
    let resolve_lm = |lm_idx: u16,
                      lm_cache: &mut BTreeMap<String, Handle<Image>>,
                      images: &mut Assets<Image>|
     -> (Option<Handle<Image>>, bool) {
        let lm_name = (lm_idx != u16::MAX)
            .then(|| bake.lightmaps.get(usize::from(lm_idx)).map(String::as_str))
            .flatten();
        let lightmap = lm_name.and_then(|name| {
            let tex = loaded.textures.get(name)?;
            Some(
                lm_cache
                    .entry(name.to_string())
                    .or_insert_with(|| images.add(scene::material_image(tex)))
                    .clone(),
            )
        });
        let linear_lightmap = lm_name.is_some_and(|name| {
            loaded
                .textures
                .get(name)
                .is_some_and(|t| t.encoding == asset_odyssey::texture::Encoding::Rgba16Float)
        });
        (lightmap, linear_lightmap)
    };

    // 1. Spawn stem ribbons batched by `(room, lightmap, stem_kind_group)`.
    let mut stems_by_batch: HashMap<(usize, u16, u16), Vec<usize>> = HashMap::new();
    for (idx, s) in bake.strands.iter().enumerate() {
        let tex_group = if stem_tex_by_kind
            .get(usize::from(s.kind))
            .is_some_and(|t| t.art.is_some())
        {
            s.kind
        } else {
            u16::MAX
        };
        stems_by_batch
            .entry((usize::from(s.room), s.lightmap, tex_group))
            .or_default()
            .push(idx);
    }

    let mut stem_batches = 0usize;
    for ((room_idx, lm_idx, tex_group), strand_indices) in stems_by_batch {
        let (lightmap, linear_lightmap) = resolve_lm(lm_idx, &mut lm_cache, images);
        let origin = loaded
            .rooms
            .get(room_idx)
            .and_then(|r| r.model)
            .and_then(|m| loaded.models.get(m))
            .map_or(Vec3::ZERO, |p| Vec3::from_array(p.offset));

        let (art, relief, leaf_maps) = if tex_group != u16::MAX {
            let t = &stem_tex_by_kind[usize::from(tex_group)];
            (t.art.clone(), t.normal.clone(), t.rough.clone())
        } else {
            (None, None, None)
        };

        let mut flags = 0u32;
        if fogged {
            flags |= FOGGED;
        }
        if lightmap.is_some() {
            flags |= LIGHTMAPPED;
        }
        if loaded.baked {
            flags |= BAKED;
        }
        if linear_lightmap {
            flags |= LINEAR_LIGHTMAP;
        }
        if art.is_some() {
            flags |= HANG_ART;
        }
        if relief.is_some() {
            flags |= HANG_NORMAL;
        }
        if leaf_maps.is_some() {
            flags |= HANG_ROUGH;
        }

        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut tangents: Vec<[f32; 4]> = Vec::new();
        let mut uv0: Vec<[f32; 2]> = Vec::new();
        let mut uv1: Vec<[f32; 2]> = Vec::new();
        let mut colors: Vec<[f32; 4]> = Vec::new();
        let mut infos: Vec<[f32; 4]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut extent = Extent::EMPTY;
        let mut parts: Vec<count::Part> = Vec::new();

        for s_idx in strand_indices {
            let s = &bake.strands[s_idx];
            let start = s.first_joint as usize;
            let len = usize::from(s.joint_count);
            if len < 2 || start + len > bake.joints.len() {
                continue;
            }
            let joints = &bake.joints[start..start + len];
            let color = rules
                .kinds
                .get(usize::from(s.kind))
                .map_or([0.19, 0.27, 0.13], |k| k.color);
            let seed_phase = (s.seed & 0xFFFF) as f32 / 65535.0;
            let free = hangs_free(joints);
            let base_v = positions.len() as u32;

            for k in 0..len {
                let p = Vec3::from_array(joints[k].position);
                let prev_p = if k > 0 {
                    Vec3::from_array(joints[k - 1].position)
                } else {
                    p
                };
                let next_p = if k + 1 < len {
                    Vec3::from_array(joints[k + 1].position)
                } else {
                    p
                };
                let dir = (next_p - prev_p).try_normalize().unwrap_or(-Vec3::Z);
                let rn = joints[k].normal;
                let info = [joints[k].touching, s.length_m, seed_phase, free[k]];
                let col = [color[0], color[1], color[2], s.sky];
                // A thick woody stem (a liana or wall creeper main runner) is thickest
                // at its root and thins toward its tip, with slow gnarled knots and
                // node swellings.
                let radius = if s.radius_m > 0.009 {
                    let along = joints[k].along;
                    let metres = along * s.length_m;
                    let girth = 0.78 + 0.56 * hash_f32(s.seed, 61);
                    // 6.28 is a tuned phase spread, not a full turn. Writing `TAU`
                    // would move every knot of the judged strands.
                    #[allow(clippy::approx_constant)]
                    let knots = 1.0
                        + 0.12 * (metres * 4.3 + seed_phase * 6.28).sin()
                        + 0.07 * (metres * 11.7 + seed_phase * 17.0).sin();
                    let node = (0.5 + 0.5 * (metres * 10.5 + seed_phase * 40.0).sin()).powi(12);
                    s.radius_m
                        * girth
                        * (1.35 - 0.88 * along.powf(0.75))
                        * knots
                        * (1.0 + 0.32 * node)
                } else {
                    s.radius_m
                };

                let half_width = (radius * STEM_KNOT_GIRTH).max(STEM_FAR_HALF_WIDTH_M);
                extent.add(p, Vec3::splat(half_width + swings(free[k])));

                positions.push(joints[k].position);
                normals.push(dir.to_array());
                tangents.push([rn[0], rn[1], rn[2], -radius]);
                uv0.push([0.0, joints[k].along]);
                uv1.push(s.uv2);
                colors.push(col);
                infos.push(info);

                positions.push(joints[k].position);
                normals.push(dir.to_array());
                tangents.push([rn[0], rn[1], rn[2], radius]);
                uv0.push([1.0, joints[k].along]);
                uv1.push(s.uv2);
                colors.push(col);
                infos.push(info);
            }

            if crate::flora_cull::log::on() {
                let points: Vec<[f32; 3]> = joints.iter().map(|j| j.position).collect();
                let bounds = Extent::of_points(&points).aabb();
                parts.push(count::Part {
                    middle: bounds.center.into(),
                    radius: Vec3::from(bounds.half_extents).length(),
                    triangles: 2 * (len as u32 - 1),
                });
            }

            for k in 0..(len as u32 - 1) {
                let b = base_v + k * 2;
                indices.push(b);
                indices.push(b + 1);
                indices.push(b + 2);
                indices.push(b + 1);
                indices.push(b + 3);
                indices.push(b + 2);
            }
        }

        if indices.is_empty() {
            continue;
        }

        let sent = indices.len() as u32 / 3;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv0);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv1);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        mesh.insert_attribute(STRAND_INFO, infos);
        mesh.insert_indices(Indices::U32(indices));

        let aabb = extent.aabb();

        let material = materials.add(GrassMaterial {
            params: GrassParams {
                ambient: Vec4::new(
                    area_light.ambient[0],
                    area_light.ambient[1],
                    area_light.ambient[2],
                    1.0,
                ),
                diffuse: Vec4::ONE,
                emissive: Vec4::ZERO,
                fog_color,
                fog_range,
                shape: Vec4::new(
                    1.0,
                    HANG_FAR_M * HANG_FAR_M,
                    HANG_FADE_START_M * HANG_FADE_START_M,
                    flags as f32,
                ),
                wind: wind.extend(area_wind.z).extend(area_wind.w),
                flash_at: Vec4::ZERO,
                flash_colour: Vec4::ZERO,
                origin: origin.extend(0.0),
                hang: *look,
            },
            art,
            lightmap,
            clock: CLOCK,
            doorway: game_render::material::NO_CUT,
            probes: kjk_game::light_probes::AREA_PROBES,
            lights: kjk_game::lights::AREA_LIGHTS,
            motion: false,
            contact: true,
            shaped: None,
            strand: STRAND_MODE_STEM,
            relief,
            leaf_maps,
        });

        let vis = if show_strands && culling.shows(room_idx) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };

        let mut piece = commands.spawn((
            HangingStrandMesh(room_idx),
            ChildOf(root),
            scene::RoomPart(room_idx),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            aabb,
            crate::chunk_range(&aabb, HANG_FAR_M),
            NoAutoAabb,
            Transform::IDENTITY,
            vis,
            bevy::light::NotShadowCaster,
        ));
        if crate::flora_cull::log::on() {
            piece.insert(count::Counted {
                kind: "stems".into(),
                sent,
                parts,
            });
        }
        stem_batches += 1;
    }

    // 2. Generate and spawn 3D leaf clusters along leafy strands, chunked into
    //    16 m cells per `(room, lightmap, kind)` so frustum and distance culling
    //    skip off-screen walls cleanly.
    type LeafChunkKey = (usize, u16, u16, i32, i32);
    let mut leaf_chunks: HashMap<LeafChunkKey, Vec<GpuLeafInstance>> = HashMap::new();
    let mut total_leaf_clusters = 0usize;

    for s in &bake.strands {
        let kind_idx = usize::from(s.kind);
        let Some(kind) = rules.kinds.get(kind_idx) else {
            continue;
        };
        let Some(assets) = leaf_assets_by_kind.get(kind_idx).and_then(Option::as_ref) else {
            continue;
        };
        if kind.leaf_spacing_m <= 0.005 || assets.variant_count == 0 {
            continue;
        }
        // Leave a small share of strands as bare tendrils for natural variety.
        if hash_f32(s.seed, 11) < kind.leaf_bare_share {
            continue;
        }
        let start = s.first_joint as usize;
        let len = usize::from(s.joint_count);
        if len < 2 || start + len > bake.joints.len() {
            continue;
        }
        let joints = &bake.joints[start..start + len];

        let free = hangs_free(joints);
        let mut cum_len = Vec::with_capacity(len);
        cum_len.push(0.0f32);
        for k in 1..len {
            let d = Vec3::from_array(joints[k].position)
                .distance(Vec3::from_array(joints[k - 1].position));
            cum_len.push(cum_len[k - 1] + d);
        }
        let total_len = *cum_len.last().unwrap_or(&0.0);
        if total_len < 0.12 {
            continue;
        }

        let seed_phase = (s.seed & 0xFFFF) as f32 / 65535.0;
        let woody_main = kind.main_girth > 1.2 && s.radius_m > kind.radius_m * 1.25;
        let start_d = (kind.leaf_start * total_len).max(0.05);
        let mut cursor = start_d + hash_f32(s.seed, 19) * kind.leaf_spacing_m * 0.7;
        let mut step_idx = 0u32;
        let mut seg = 0usize;

        while cursor < total_len - 0.12 {
            while seg + 1 < len - 1 && cum_len[seg + 1] < cursor {
                seg += 1;
            }
            let d0 = cum_len[seg];
            let d1 = cum_len[seg + 1];
            let t = if d1 > d0 + 1e-5 {
                ((cursor - d0) / (d1 - d0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let j0 = &joints[seg];
            let j1 = &joints[seg + 1];
            let p0 = Vec3::from_array(j0.position);
            let p1 = Vec3::from_array(j1.position);
            let anchor = p0.lerp(p1, t);
            let tangent = (p1 - p0).try_normalize().unwrap_or(-Vec3::Z);
            let rock_n = Vec3::from_array(j0.normal)
                .lerp(Vec3::from_array(j1.normal), t)
                .try_normalize()
                .unwrap_or(Vec3::X);
            let along = j0.along + (j1.along - j0.along) * t;
            let touching = j0.touching + (j1.touching - j0.touching) * t;

            // Organic multi-frequency leafy bursts separated by brief bare curved stem stretches,
            // breaking up any beaded-string or symmetrical spacing regularity.
            let w1 = 0.5 + 0.5 * (along * 14.5 + seed_phase * std::f32::consts::TAU * 3.0).sin();
            let w2 = 0.5 + 0.5 * (along * 31.0 + seed_phase * std::f32::consts::TAU * 7.0).cos();
            let burst = w1 * 0.65 + w2 * 0.35;
            let keep_prob = (1.0 + (kind.leaf_tip_density - 1.0) * along) * (0.28 + 1.05 * burst);
            // A creeper's woody main stem shows bare, knotted stretches near its
            // root: it keeps only a sparse scatter of leaves along its lower woody
            // spine, while its slender side shoots carry the dense shingled foliage.
            let keep_prob = if woody_main {
                let t = ((along - 0.22) / 0.52).clamp(0.0, 1.0);
                keep_prob * (0.08 + 0.70 * t * t * (3.0 - 2.0 * t))
            } else {
                keep_prob
            };
            let r_keep = hash_f32(s.seed, 100 + step_idx * 7);
            if r_keep <= keep_prob {
                let (y_dir, z_dir) = leaf_basis(tangent, rock_n, touching, s.seed, step_idx);
                let base_scale = kind.leaf_scale[0]
                    + hash_f32(s.seed, 101 + step_idx * 7)
                        * (kind.leaf_scale[1] - kind.leaf_scale[0]);
                // Fuller lush leaves near the upper brow/root tapering to fine wispy tips,
                // with irregular botanical size variation between adjacent clusters.
                let tip_taper = 1.06 - 0.54 * along;
                let size_jitter = 0.78 + hash_f32(s.seed, 105 + step_idx * 11) * 0.44;
                let scale = base_scale * tip_taper * size_jitter;

                let variant = (hash_u32(s.seed ^ step_idx.wrapping_mul(2654435761)) as usize)
                    % assets.variant_count;
                let sky_packed = s.sky.clamp(0.0, 0.995);

                let cell_x = (anchor.x / LEAF_CHUNK_M).floor() as i32;
                let cell_y = (anchor.y / LEAF_CHUNK_M).floor() as i32;
                let entry = leaf_chunks
                    .entry((usize::from(s.room), s.lightmap, s.kind, cell_x, cell_y))
                    .or_default();
                entry.push(GpuLeafInstance {
                    anchor_scale: [anchor.x, anchor.y, anchor.z, scale],
                    y_along: [y_dir.x, y_dir.y, y_dir.z, along],
                    z_touch: [z_dir.x, z_dir.y, z_dir.z, touching],
                    rock_len: [rock_n.x, rock_n.y, rock_n.z, s.length_m],
                    meta: [s.uv2[0], s.uv2[1], seed_phase, variant as f32 + sky_packed],
                    free: free[seg] + (free[seg + 1] - free[seg]) * t,
                });
                total_leaf_clusters += 1;
            }

            // Irregular step advance: pack tightly inside leafy bursts, wider gaps between bursts.
            let r_step = hash_f32(s.seed, 102 + step_idx * 7);
            let step_jitter = if burst > 0.55 {
                0.42 + r_step * 0.55
            } else {
                0.85 + r_step * 1.15
            };
            cursor += kind.leaf_spacing_m * step_jitter;
            step_idx = step_idx.wrapping_add(1);
        }

        // Terminate every leafy strand with a small drooping tip bud anchored on the
        // solid stem slightly above the pinched end so no leaf ever floats detached.
        if len >= 3 {
            let j_prev = &joints[len - 3];
            let j_bud = &joints[len - 2];
            let p_prev = Vec3::from_array(j_prev.position);
            let p_bud = Vec3::from_array(j_bud.position);
            let tip_tangent = (p_bud - p_prev).try_normalize().unwrap_or(-Vec3::Z);
            let tip_rock_n = Vec3::from_array(j_bud.normal)
                .try_normalize()
                .unwrap_or(Vec3::X);
            let (mut y_dir, mut z_dir) = leaf_basis(
                tip_tangent,
                tip_rock_n,
                j_bud.touching,
                s.seed ^ 0x51a7_9921,
                step_idx.wrapping_add(1),
            );
            // Tilt the terminal bud softly downward along the trailing stem tip.
            y_dir = (y_dir * 0.55 + tip_tangent * 0.84).normalize();
            let x_dir = y_dir.cross(z_dir).try_normalize().unwrap_or(Vec3::X);
            z_dir = x_dir.cross(y_dir).normalize();

            let tip_scale = (kind.leaf_scale[0]
                + hash_f32(s.seed, 991) * (kind.leaf_scale[1] - kind.leaf_scale[0]))
                * 0.48;
            let variant = (hash_u32(s.seed ^ 0x9e37_79b9) as usize) % assets.variant_count;
            let sky_packed = s.sky.clamp(0.0, 0.995);
            let cell_x = (p_bud.x / LEAF_CHUNK_M).floor() as i32;
            let cell_y = (p_bud.y / LEAF_CHUNK_M).floor() as i32;
            let entry = leaf_chunks
                .entry((usize::from(s.room), s.lightmap, s.kind, cell_x, cell_y))
                .or_default();
            entry.push(GpuLeafInstance {
                anchor_scale: [p_bud.x, p_bud.y, p_bud.z, tip_scale],
                y_along: [y_dir.x, y_dir.y, y_dir.z, j_bud.along],
                z_touch: [z_dir.x, z_dir.y, z_dir.z, j_bud.touching],
                rock_len: [tip_rock_n.x, tip_rock_n.y, tip_rock_n.z, s.length_m],
                meta: [s.uv2[0], s.uv2[1], seed_phase, variant as f32 + sky_packed],
                free: free[len - 2],
            });
            total_leaf_clusters += 1;
        }
    }

    // Plants placed whole at a hold (ivy, bracket fungi, moss beards): one
    // instance of the kind's mesh each, drawn and shaded like the vine leaves.
    // Ivy lies flat on its host (the mesh's +Z faces out of it). Fungi and
    // beards stand upright (+Z up, +Y out of the host).
    //
    // Wood and moss at the very hold of a leafy plant carry its leaves, so they
    // move with it. Other solid plants stay still.
    let hold_of = |h: &hanging::PlacedHold| (h.position.map(f32::to_bits), h.seed);
    let leafy_holds: HashSet<([u32; 3], u32)> = (bake.holds.iter())
        .filter(|h| {
            let number = usize::from(h.kind);
            let assets = leaf_assets_by_kind.get(number).and_then(Option::as_ref);
            (rules.kinds.get(number).zip(assets)).is_some_and(|(kind, assets)| {
                kind.shape != hanging::KindShape::Strand
                    && assets.sways(kind, assets.whole_variant(h.seed))
            })
        })
        .map(hold_of)
        .collect();
    for h in &bake.holds {
        let kind_idx = usize::from(h.kind);
        let Some(kind) = rules.kinds.get(kind_idx) else {
            continue;
        };
        if kind.shape == hanging::KindShape::Strand {
            continue;
        }
        let Some(assets) = leaf_assets_by_kind.get(kind_idx).and_then(Option::as_ref) else {
            continue;
        };
        let n = Vec3::from_array(h.normal)
            .try_normalize()
            .unwrap_or(Vec3::Z);
        let flat = kind.name.to_ascii_lowercase().contains("ivy");
        let (y_dir, z_dir) = if flat {
            let up_wall = (Vec3::Z - n * n.z)
                .try_normalize()
                .unwrap_or_else(|| n.cross(Vec3::X).normalize());
            let side = n.cross(up_wall).normalize();
            // The woody runner follows a nearly horizontal rock seam. Its shoots
            // share the hold and seed, so both meshes need the same small tilt.
            let turn_span = match kind.name.as_str() {
                "ivy-fork" | "ivy-shoots" => 0.28,
                _ => 1.6,
            };
            let turn = (hash_f32(h.seed, 41) - 0.5) * turn_span;
            let (st, ct) = turn.sin_cos();
            ((up_wall * ct + side * st).normalize(), n)
        } else {
            let out = Vec3::new(n.x, n.y, 0.0).try_normalize().unwrap_or(Vec3::X);
            let side = Vec3::Z.cross(out);
            let turn = (hash_f32(h.seed, 41) - 0.5) * 0.7;
            let (st, ct) = turn.sin_cos();
            let y_dir = (out * ct + side * st).normalize();
            if kind.lean < 0.0 {
                // A hanging kind (a moss beard) falls from its hold and away from
                // the bark or rock by 15 to 30 degrees, instead of lying flat on it.
                let away = 0.27 + hash_f32(h.seed, 43) * 0.32;
                let z_dir = (Vec3::Z - y_dir * away).normalize();
                ((y_dir - z_dir * y_dir.dot(z_dir)).normalize(), z_dir)
            } else if kind.name.to_ascii_lowercase().contains("fungi") {
                // A shelf (a bracket fungus) tilts by up to 14 degrees each way
                // and droops or lifts by up to 10, so that a cluster of them is
                // not a row of level fins.
                let roll = (hash_f32(h.seed, 44) - 0.5) * 0.48;
                let pitch = (hash_f32(h.seed, 45) - 0.5) * 0.36;
                let x_dir = y_dir.cross(Vec3::Z);
                let z_dir = (Vec3::Z + x_dir * roll.sin() + y_dir * pitch.sin()).normalize();
                ((y_dir - z_dir * y_dir.dot(z_dir)).normalize(), z_dir)
            } else {
                (y_dir, Vec3::Z)
            }
        };
        let p = Vec3::from_array(h.position) + n * h.standoff_m;
        let variant = assets.whole_variant(h.seed);
        if let Some(points) = assets.root_points.get(variant) {
            let x_dir = y_dir.cross(z_dir).normalize();
            for point in points {
                let centre = p + (x_dir * point.x + y_dir * point.y + z_dir * point.z) * h.scale;
                contact(contacts, centre, n, 0.092 * h.scale);
            }
        } else if kind.name == "rim-spill" || kind.name == "crack-fern" {
            contact(contacts, p, n, (0.105 * h.scale).min(0.225));
        }
        let sky_packed = h.sky.clamp(0.0, 0.995);
        let cell_x = (p.x / LEAF_CHUNK_M).floor() as i32;
        let cell_y = (p.y / LEAF_CHUNK_M).floor() as i32;
        let entry = leaf_chunks
            .entry((usize::from(h.room), h.lightmap, h.kind, cell_x, cell_y))
            .or_default();
        entry.push(GpuLeafInstance {
            anchor_scale: [p.x, p.y, p.z, h.scale],
            y_along: [y_dir.x, y_dir.y, y_dir.z, 0.5],
            z_touch: [z_dir.x, z_dir.y, z_dir.z, if flat { 0.8 } else { 0.3 }],
            rock_len: [n.x, n.y, n.z, 1.0],
            meta: [
                h.uv2[0],
                h.uv2[1],
                (h.seed & 0xFFFF) as f32 / 65535.0,
                variant as f32 + sky_packed,
            ],
            free: if assets.sways(kind, variant) || leafy_holds.contains(&hold_of(h)) {
                HANG_WHOLE_M
            } else {
                0.0
            },
        });
        total_leaf_clusters += 1;
    }

    let mut spawned_leaf_chunks = 0usize;
    // The leaf chunks' meshes hold no data the shader reads: their vertices
    // only say how many corners to draw. A chunk is drawn in pieces of at
    // most `LEAF_PIECE_CORNERS` corners, so nearly every piece is as long as
    // the others, and pieces of one size class share one mesh. Before, each
    // chunk kept a buffer as long as all its corners (10 GB on Dxun's
    // 402dxn), then the size classes of whole chunks still kept 2.9 GB.
    let mut blank_leaf_meshes: HashMap<usize, Handle<Mesh>> = HashMap::new();
    let mut leaf_pieces = Vec::with_capacity(leaf_chunks.len());
    let mut joined = JoinedLeaves::new();
    for (key, instances) in leaf_chunks {
        let max_corners = leaf_assets_by_kind
            .get(usize::from(key.2))
            .and_then(Option::as_ref)
            .map_or(1, |assets| assets.max_corners.max(1));
        let per_piece = (LEAF_PIECE_CORNERS / max_corners).max(1);
        if culled() {
            let (all, squares) = joined.entry((key.0, key.1, key.2)).or_default();
            squares.push(instances.len() as u32);
            all.extend(instances.into_iter().enumerate().map(|(number, mut leaf)| {
                leaf.rock_len[3] = (number % per_piece) as f32;
                leaf
            }));
            continue;
        }
        for piece in instances.chunks(per_piece) {
            leaf_pieces.push((key, piece.to_vec()));
        }
    }
    let chunk_count: usize = joined.values().map(|(_, squares)| squares.len()).sum();
    let pieces = leaf_pieces
        .into_iter()
        .map(|((room, lightmap, kind, ..), leaves)| ((room, lightmap, kind), (leaves, Vec::new())))
        .chain(joined);
    for ((room_idx, lm_idx, kind_u16), (instances, squares)) in pieces {
        let kind_idx = usize::from(kind_u16);
        let Some(kind) = rules.kinds.get(kind_idx) else {
            continue;
        };
        let Some(assets) = leaf_assets_by_kind.get(kind_idx).and_then(Option::as_ref) else {
            continue;
        };
        if instances.is_empty() {
            continue;
        }
        let (lightmap, linear_lightmap) = resolve_lm(lm_idx, &mut lm_cache, images);
        let origin = loaded
            .rooms
            .get(room_idx)
            .and_then(|r| r.model)
            .and_then(|m| loaded.models.get(m))
            .map_or(Vec3::ZERO, |p| Vec3::from_array(p.offset));

        let mut flags = 0u32;
        if fogged {
            flags |= FOGGED;
        }
        if lightmap.is_some() {
            flags |= LIGHTMAPPED;
        }
        if loaded.baked {
            flags |= BAKED;
        }
        if linear_lightmap {
            flags |= LINEAR_LIGHTMAP;
        }
        if assets.art.is_some() {
            flags |= HANG_ART;
        }
        if assets.normal.is_some() {
            flags |= HANG_NORMAL;
        }
        if assets.rough.is_some() {
            flags |= HANG_ROUGH;
        }

        let inst_buf = buffers.add(encode_leaf_instances(&instances));
        let corner_count = if culled() {
            3
        } else {
            leaf_size_class(instances.len() * assets.max_corners)
        };
        let mesh = blank_leaf_meshes
            .entry(corner_count)
            .or_insert_with(|| meshes.add(kjk_game::grass_blades::blank_mesh(corner_count)))
            .clone();

        let aabb = piece_bounds(&instances, &assets.extents);

        let material = materials.add(GrassMaterial {
            params: GrassParams {
                ambient: Vec4::new(
                    area_light.ambient[0],
                    area_light.ambient[1],
                    area_light.ambient[2],
                    1.0,
                ),
                diffuse: Vec4::new(
                    kind.leaf_tint[0],
                    kind.leaf_tint[1],
                    kind.leaf_tint[2],
                    kind.leaf_back,
                ),
                emissive: Vec4::new(kind.leaf_sheen, 0.0, 0.0, 0.0),
                fog_color,
                fog_range,
                shape: Vec4::new(
                    1.0,
                    HANG_FAR_M * HANG_FAR_M,
                    HANG_FADE_START_M * HANG_FADE_START_M,
                    flags as f32,
                ),
                wind: wind.extend(area_wind.z).extend(area_wind.w),
                flash_at: Vec4::ZERO,
                flash_colour: Vec4::ZERO,
                origin: origin.extend(0.0),
                hang: *look,
            },
            art: assets.art.clone(),
            lightmap,
            clock: CLOCK,
            doorway: game_render::material::NO_CUT,
            probes: kjk_game::light_probes::AREA_PROBES,
            lights: kjk_game::lights::AREA_LIGHTS,
            motion: false,
            contact: true,
            shaped: Some((inst_buf, assets.shape_buf.clone())),
            strand: if culled() {
                STRAND_MODE_LEAF_CULLED
            } else {
                STRAND_MODE_LEAF
            },
            relief: assets.normal.clone(),
            leaf_maps: assets.rough.clone(),
        });

        let vis = if show_strands && culling.shows(room_idx) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };

        let mut piece = commands.spawn((
            HangingStrandMesh(room_idx),
            ChildOf(root),
            scene::RoomPart(room_idx),
            Mesh3d(mesh),
            MeshMaterial3d(material),
            aabb,
            crate::chunk_range(&aabb, HANG_FAR_M),
            NoAutoAabb,
            Transform::IDENTITY,
            vis,
            bevy::light::NotShadowCaster,
        ));
        if culled() {
            let leaves: Vec<Leaf> = instances
                .iter()
                .map(|leaf| {
                    let variant = leaf.variant().min(assets.extents.len() - 1);
                    let shape = &assets.extents[variant];
                    Leaf {
                        middle: leaf.extent(shape).0,
                        scale: leaf.anchor_scale[3],
                        shape: variant as u32,
                        swing: swings(leaf.reach(shape)),
                    }
                })
                .collect();
            let shapes: Vec<LeafShape> = (assets.extents.iter().zip(&assets.wide))
                .map(|(extent, &(wide, strips))| LeafShape {
                    radius: extent.radius(),
                    wide,
                    strips,
                })
                .collect();
            let block = CullBlock::of_leaves(
                &leaves,
                &shapes,
                &squares,
                assets.lists.clone(),
                assets.indices.clone(),
                assets.max_corners as u32,
                HANG_FAR_M,
            );
            piece.insert((
                FloraCull(Arc::new(block)),
                bevy::render::batching::NoAutomaticBatching,
            ));
        } else if crate::flora_cull::log::on() {
            piece.insert(count::Counted {
                kind: kind.name.clone(),
                sent: corner_count as u32 / 3,
                parts: instances
                    .iter()
                    .map(|plant| {
                        let variant = plant.variant().min(assets.extents.len() - 1);
                        let (middle, radius) = plant.sphere(&assets.extents[variant]);
                        count::Part {
                            middle,
                            radius,
                            triangles: assets.corners[variant] / 3,
                        }
                    })
                    .collect(),
            });
        }
        spawned_leaf_chunks += 1;
    }

    if culled() {
        bevy::log::info!(
            "hanging leaves: {spawned_leaf_chunks} pieces of {chunk_count} chunks are culled leaf by leaf"
        );
    }
    let blank_corners: usize = blank_leaf_meshes.keys().sum();
    bevy::log::info!(
        "hanging leaves: {spawned_leaf_chunks} pieces share {} blank meshes of {} MB in all",
        blank_leaf_meshes.len(),
        blank_corners * 4 / (1024 * 1024)
    );
    (stem_batches, spawned_leaf_chunks, total_leaf_clusters)
}

/// Builds a right-handed `(y_dir, z_dir)` orientation for a vine leaf cluster
/// (`+Y` outward from strand/rock, `-Z` downward droop) at one point along a
/// strand, alternating sides while keeping rock-touching leaves pointed clear
/// of the rock wall.
fn leaf_basis(
    tangent: Vec3,
    rock_n: Vec3,
    touching: f32,
    seed: u32,
    step_idx: u32,
) -> (Vec3, Vec3) {
    let up_axis = (-tangent).try_normalize().unwrap_or(Vec3::Z);
    // Project rock normal orthogonal to the strand axis to get the outward reference.
    let mut out_ref = rock_n - up_axis * rock_n.dot(up_axis);
    if out_ref.length_squared() < 1e-4 {
        let fallback = if up_axis.x.abs() < 0.8 {
            Vec3::X
        } else {
            Vec3::Y
        };
        out_ref = fallback - up_axis * fallback.dot(up_axis);
    }
    let out_ref = out_ref.normalize();
    let side_ref = up_axis.cross(out_ref).normalize();

    // Break strict left-right alternation ~32% of the time so vines never look like
    // neat symmetrical craft-store leaf pairs.
    let flip = hash_f32(seed, 305 + step_idx * 17) < 0.32;
    let alt = if ((step_idx + (seed & 1)).is_multiple_of(2)) ^ flip {
        1.0f32
    } else {
        -1.0f32
    };
    let r_ang = hash_f32(seed, 301 + step_idx * 13);
    if touching > 0.35 {
        // The leaf clusters' blades run along (+Y, -Z) and face (+Y, +Z). A leaf on
        // the rock shingles flush over the stone: facing outward along the rock
        // normal, fanned cleanly left/right on the rock plane even when the stem
        // runs horizontally along a strata seam.
        let stem_wall = (tangent - out_ref * tangent.dot(out_ref))
            .try_normalize()
            .unwrap_or(-up_axis);
        let fall = -Vec3::Z - out_ref * -out_ref.z;
        let down_wall = if fall.length() > 0.35 {
            (fall.normalize() * 0.65 + stem_wall * 0.35)
                .try_normalize()
                .unwrap_or(stem_wall)
        } else {
            stem_wall
        };
        let wall_side = out_ref.cross(down_wall).try_normalize().unwrap_or(side_ref);
        let fan = alt * (0.32 + r_ang * 0.82);
        let (sf, cf) = fan.sin_cos();
        let blade = (down_wall * cf + wall_side * sf).normalize();
        let lift = 0.06 + hash_f32(seed, 302 + step_idx * 13) * 0.14;
        let face = (out_ref - blade * lift).normalize();
        let blade = (blade - face * blade.dot(face)).normalize();
        // Rotate by ~26 deg so clusters with ~-25 deg leaf pitch lie snug against the rock.
        let y_dir = (blade * 0.89 + face * 0.45).normalize();
        let z_dir = (face * 0.89 - blade * 0.45).normalize();
        return (y_dir, z_dir);
    }
    // Hanging free: a full alternating spiral around the strand (38 to 145 degrees
    // from the rock), so the leaves face the canyon's light.
    let angle = alt * (0.65 + r_ang * 1.85);
    let (sa, ca) = angle.sin_cos();
    let mut y_dir = (out_ref * ca + side_ref * sa).normalize();

    let pitch = (hash_f32(seed, 302 + step_idx * 13) - 0.45) * 0.48;
    let roll = (hash_f32(seed, 303 + step_idx * 13) - 0.5) * 0.36;
    let mut z_dir = (up_axis + y_dir * pitch).normalize();
    let x_dir = y_dir.cross(z_dir).try_normalize().unwrap_or(side_ref);
    z_dir = (x_dir.cross(y_dir) + x_dir * roll).normalize();
    y_dir = z_dir.cross(x_dir).normalize();

    (y_dir, z_dir)
}

/// The corners of two made-up plants, one that hangs and one that stands, and 200
/// such plants turned every way.
#[cfg(feature = "probes")]
fn probe_plants() -> ([&'static [[f32; 3]]; 2], Vec<GpuLeafInstance>) {
    let shapes: [&'static [[f32; 3]]; 2] = [
        &[[-0.6, 0.0, -2.8], [0.6, 0.3, 0.0], [0.1, 0.1, -1.0]],
        &[[-0.5, -0.4, 0.0], [0.5, 0.5, 1.1], [0.0, 0.2, 0.4]],
    ];
    let plants = (0..200u32)
        .map(|seed| {
            let pick = |salt: u32| hash_f32(seed, salt) * 2.0 - 1.0;
            let y_dir = Vec3::new(pick(1), pick(2), pick(3) + 0.01).normalize();
            let z_dir = (Vec3::new(pick(4), pick(5), pick(6))
                + y_dir.any_orthogonal_vector() * 2.0)
                .normalize();
            GpuLeafInstance {
                anchor_scale: [
                    pick(7) * 8.0,
                    pick(8) * 8.0,
                    pick(9) * 20.0,
                    1.0 + 0.4 * pick(10),
                ],
                y_along: y_dir.extend(0.5).to_array(),
                z_touch: z_dir.extend(0.5).to_array(),
                rock_len: [0.0, 0.0, 1.0, 1.0],
                meta: [0.0, 0.0, 0.0, (seed % 2) as f32 + 0.9],
                free: 0.0,
            }
        })
        .collect();
    (shapes, plants)
}

/// The box of a piece holds every corner of its plants, placed as `hang_leaf_eval` places them, and
/// a camera within `HANG_FAR_M` of a corner is within the piece's range.
#[cfg(feature = "probes")]
pub(crate) fn boxes_probe() -> Result<String, String> {
    let (shapes, plants) = probe_plants();
    let extents = shapes.map(Extent::of_points);
    let (mut corners, mut outside, mut culled) = (0usize, 0usize, 0usize);
    for piece in plants.chunks(5) {
        let bounds = piece_bounds(piece, &extents);
        let range = crate::chunk_range(&bounds, HANG_FAR_M);
        for plant in piece {
            let [x, y, z, scale] = plant.anchor_scale;
            let y_dir = Vec4::from_array(plant.y_along).truncate();
            let z_dir = Vec4::from_array(plant.z_touch).truncate();
            let x_dir = y_dir.cross(z_dir).normalize();
            for &[a, b, c] in shapes[plant.variant()] {
                let corner = Vec3::new(x, y, z) + (x_dir * a + y_dir * b + z_dir * c) * scale;
                let off = (corner - Vec3::from(bounds.center)).abs();
                corners += 1;
                outside += usize::from(off.cmpgt(Vec3::from(bounds.half_extents) + 1e-3).any());
                let away = (corner - Vec3::from(bounds.center)).normalize_or(Vec3::X);
                let eye = corner + away * (HANG_FAR_M - 0.01);
                culled += usize::from(range.is_culled(eye.distance(bounds.center.into())));
            }
        }
    }
    crate::check(
        outside == 0 && culled == 0,
        format!(
            "{corners} corners, {outside} outside their box, {culled} left out within {HANG_FAR_M} m"
        ),
    )
}

/// The sphere that the cull tests holds every corner of a plant that is hung whole,
/// moved as `leaf_swing` in `grass.wesl` moves it, in the strongest wind from any
/// side.
#[cfg(feature = "probes")]
pub(crate) fn sway_probe() -> Result<String, String> {
    // `hang_turn`'s gust and own swing along the wind, and its swing across it.
    let turn = 1.3 * Vec2::new(0.11 + 0.05, 0.6 * 0.05).length();
    let (shapes, plants) = probe_plants();
    let extents = shapes.map(Extent::of_points);
    let (mut corners, mut outside, mut farthest) = (0usize, 0usize, 0.0f32);
    for mut plant in plants {
        plant.free = HANG_WHOLE_M;
        let extent = &extents[plant.variant()];
        let [x, y, z, scale] = plant.anchor_scale;
        let y_dir = Vec4::from_array(plant.y_along).truncate();
        // A plant that is hung whole has its axes at right angles.
        let z_dir = Vec4::from_array(plant.z_touch).truncate();
        let z_dir = z_dir.reject_from_normalized(y_dir).normalize();
        plant.z_touch = z_dir.extend(0.5).to_array();
        let x_dir = y_dir.cross(z_dir).normalize();
        let middle = plant.extent(extent).0;
        let swing = (plant.reach(extent) * SWING_MOST).min(LEAF_SWING_MOST);
        let radius = extent.radius() * scale + swing;
        for &[a, b, c] in shapes[plant.variant()] {
            let off = (x_dir * a + y_dir * b + z_dir * c) * scale;
            for side in 0..16 {
                let bend = Vec2::from_angle(side as f32 * std::f32::consts::TAU / 16.0) * turn;
                let moved = (bend * off.z.abs()).extend(-0.5 * turn * turn * off.z);
                corners += 1;
                farthest = farthest.max(moved.length());
                outside +=
                    usize::from((Vec3::new(x, y, z) + off + moved).distance(middle) > radius);
            }
        }
    }
    crate::check(
        outside == 0,
        format!(
            "{corners} moved corners, {outside} outside their sphere, moved up to {farthest:.2} m"
        ),
    )
}

#[allow(dead_code)]
fn _kind_is_leafy(k: &HangingKind) -> bool {
    k.leaf_spacing_m > 0.0 && k.mesh.is_some()
}
