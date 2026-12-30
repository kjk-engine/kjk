//! Swing-accurate planar lightsaber & edged-blade dismemberment.
//!
//! View-side like the ragdoll it acts on: every client derives the exact 3D
//! cut plane from the killing blow's snapshot blade sweep (`ragdolls::pass`),
//! slices all straddling skinned, rigid, hooked-head, cloth, and mark meshes
//! in Game Z-up metres (`ragdoll::slice::slice_mesh`), closes every cross-section
//! with a watertight inset-ring cap rendered through `OdysseyMaterial`'s
//! procedural `WOUND_CAP` shader (full fog, shadow tiles, light probes, Ultra
//! RT, prepass motion vectors, HDR bloom, MSAA `DecodeBeforeBloom`, and
//! `going_view::fade`), wraps the cut edge with a `body_marks` scorch collar,
//! spawns `+`-side sibling bones under `body.root` initialized on frame 0,
//! and triggers ballistic bouncing sparks, dynamic combat lights, layered
//! impact audio, selective hit-stop, and directional camera punch.

use std::collections::{BTreeMap, HashMap};

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::mesh::skinning::{SkinnedMesh as Skin, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use ragdoll::slice::{
    CapMesh, CollarMesh, MeshData, NodeDriver, RigidCut, Side, SliceArgs, SliceOutput, SlicePlane,
    SlotNode, node_drivers, rigid_cut, settle_whole_side, skin_slots, slice_mesh,
};
use ragdoll::{Frame, Material};
use sim::SimId;

use crate::sever_fx::{
    CLIP_BLADE_FLESH, CLIP_SABER_FLESH, CLIP_SABER_METAL, DroidSparker, SEAR_SOUNDS, SeverFx,
    build_wound_noise_image,
};
use game_render::material::OdysseyMaterial;
use kjk_game::blaster_view::{BlasterShots, Pulse};
use kjk_game::dismemberment::{
    Cuts, CutsUndone, DismemberPunch, Edge, SMOULDER, Sever, Severed, roll,
};
use kjk_game::lights::{GpuLight, fight_kind};
use kjk_game::ragdolls::Doll;
use kjk_game::sim_host::DismemberSlowRequest;
use kjk_game::sound::{Cue, Cues};

/// Carries out the cuts in play: parts the bodies, draws the wounds, their
/// smoke, sparks and lights, and undoes every cut when the world starts
/// over.
pub struct SeveringPlugin;

impl Plugin for SeveringPlugin {
    fn build(&self, app: &mut App) {
        kjk_game::teardown::add(
            app,
            kjk_game::teardown::Step::Cuts,
            crate::sever_fx::uninstall,
        );
        kjk_game::teardown::add(app, kjk_game::teardown::Step::PlayEffects, uninstall);
        app.init_resource::<Smoulders>()
            .init_resource::<ReboundWeapons>()
            .init_resource::<SeverFx>()
            .add_systems(
                PostUpdate,
                (
                    // Before the play view draws, which runs after this set.
                    uncut.in_set(CutsUndone),
                    // A cut's pieces drawn the frame its limb first flies:
                    // their meshes known to the renderer this frame (the
                    // whole mesh, stretched, shown meanwhile).
                    apply.in_set(Severed).after(kjk_game::play_view::Drawn),
                )
                    .run_if(resource_exists::<kjk_game::play_view::View>)
                    .before(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::asset::AssetEventSystems),
            )
            .add_systems(Update, (cool, crate::sever_fx::ensure_audio_clips))
            .add_systems(
                PostUpdate,
                (
                    smoulder
                        .run_if(resource_exists::<kjk_game::sim_host::PresentedSnapshot>)
                        .after(bevy::transform::TransformSystems::Propagate)
                        .before(kjk_game::fight_effects::FightDrawn),
                    crate::sever_fx::step_and_draw
                        .after(bevy::transform::TransformSystems::Propagate)
                        .before(bevy::asset::AssetEventSystems),
                ),
            );
    }
}

/// Maximum planar cuts processed per frame (multi-kill spike guard).
const MAX_CUTS_PER_FRAME: usize = 3;
/// How long a seared flesh cut glows before cooling completely to charcoal (s).
const COOLING_FLESH_S: f32 = 18.0;
/// How long a seared droid metal cut glows before cooling completely to slag (s).
const COOLING_METAL_S: f32 = 18.0;
/// Exterior molten-wrap + matte carbonization collar width (m) along the cut edge.
const COLLAR_WIDTH_M: f32 = 0.065;
/// Minimum ms between full sub-bass thump layers during multi-kill sweeps.
const THUMP_COOLDOWN_MS: f64 = 80.0;
/// Maximum simultaneous persistent moving stump lights (protects room lamp budget).
const MAX_STUMP_LIGHTS: usize = 4;
/// How long a severed stump casts warm localized amber bounce light (s).
const STUMP_LIGHT_S: f32 = 12.0;

/// A smouldering wound puffs a wisp every `WISP_MS` and stops after
/// `SMOULDER_MS`.
const WISP_MS: f64 = 380.0;
const SMOULDER_MS: f64 = 1800.0;

/// A saber's wound smouldering: a point on a node (its own space),
/// the next wisp and the last (the view's ms).
pub struct Smoulder {
    node: Entity,
    local: Vec3,
    next_ms: f64,
    until_ms: f64,
}

/// Persistent warm amber point light tracking a severed glowing stump cap.
pub struct StumpLight {
    node: Entity,
    local_offset: Vec3,
    since_ms: f64,
    area_scale: f32,
}

/// Active smouldering wisps and persistent stump lights.
#[derive(Resource, Default)]
pub struct Smoulders {
    wisps: Vec<Smoulder>,
    lights: Vec<StumpLight>,
}

/// A wound's cap: a cut never parts one again.
#[derive(Component)]
pub struct WoundCap;

/// A seared cap or molten-wrap collar cooling: since when (animation s, from its
/// first frame) and cooling duration.
#[derive(Component)]
pub struct Searing {
    since: Option<f32>,
    duration: f32,
}

/// A body's mesh parted or rebound, saved so `uncut` restores the exact whole
/// state if the world restarts in the same scene.
#[derive(Component)]
pub struct Parted {
    whole: Handle<Mesh>,
    whole_skin: Option<Skin>,
    whole_material: Option<Handle<OdysseyMaterial>>,
    culled: bool,
}

/// Any entity spawned by a cut (sibling `+` bones, `+` meshes, caps, collars):
/// despawned cleanly on `uncut`.
#[derive(Component)]
pub struct Piece;

/// A child entity (rigid sub-mesh or hooked head model) reparented onto a
/// `+`-side sibling bone, restored on `uncut`.
#[derive(Component)]
pub struct Rehung(Entity, Transform);

/// Rebound weapon anchors to restore on `uncut`.
#[derive(Resource, Default)]
pub struct ReboundWeapons(Vec<(SimId, Entity, Entity)>);

/// Converts a sliced `MeshData` back into a Bevy `Mesh` preserving the EXACT
/// `OdysseyMaterial` vertex attribute layout (`ATTRIBUTE_POSITION` at offset 0,
/// indexed, `NORMAL`, `UV_0`, `UV_1`, `COLOR`, plus `JOINT_INDEX` / `JOINT_WEIGHT`
/// when skinned; never `dangly::SLOT`).
pub fn bevy_mesh_odyssey(data: &MeshData) -> Mesh {
    bevy_mesh_odyssey_owned(data.clone())
}

fn bevy_mesh_odyssey_owned(data: MeshData) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    let n = data.positions.len();
    let skinned = data.is_skinned();
    // POSITION must be inserted FIRST (byte offset 0 required by `ray_structures`).
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
    if data.normals.len() == n {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals);
    }
    if data.uvs.len() == n {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs);
    }
    if data.uvs1.len() == n {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, data.uvs1);
    }
    if data.colors.len() == n {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, data.colors);
    }
    if skinned {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(data.joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, data.weights);
    }
    mesh.insert_indices(Indices::U32(data.indices));
    mesh
}

fn bevy_mesh_cap(cap: CapMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    let n = cap.positions.len();
    let skinned = !cap.joints.is_empty() && cap.joints.len() == n;
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, cap.positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, cap.normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, cap.uvs);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, cap.colors);
    if skinned {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(cap.joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, cap.weights);
    }
    mesh.insert_indices(Indices::U32(cap.indices));
    mesh
}

fn bevy_mesh_collar(collar: CollarMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    let n = collar.positions.len();
    let has_colors = collar.colors.len() == n;
    let skinned = !collar.joints.is_empty() && collar.joints.len() == n;
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, collar.positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, collar.normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, collar.uvs);
    if has_colors {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, collar.colors);
    }
    if skinned {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(collar.joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, collar.weights);
    }
    mesh.insert_indices(Indices::U32(collar.indices));
    mesh
}

/// Zero-allocation fast side classifier directly over a Bevy `Mesh`'s CPU
/// vertex slices (no cloning, no normals, no UVs, early exit on first straddle):
/// - `None`: mesh not readable in `MAIN_WORLD` or empty
/// - `Some(Some(side))`: 100% of vertices lie on `side` (no slicing needed!)
/// - `Some(None)`: mesh straddles `plane`
///
/// Only vertices that some triangle uses count. A mesh of up to 2048 vertices
/// marks them in a bitset on the stack, so it allocates nothing.
pub fn classify_bevy_mesh_side(
    mesh: &Mesh,
    skin_mats: &[Mat4],
    skinned: bool,
    plane: SlicePlane,
    allow_pos_slots: Option<&[bool]>,
    slot_sides: Option<&[Option<Side>]>,
) -> Option<Option<Side>> {
    if !mesh.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
        return None;
    }
    let positions = match mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok()? {
        VertexAttributeValues::Float32x3(v) => v,
        _ => return None,
    };
    if positions.is_empty() {
        return None;
    }
    let n = positions.len();
    let mut small = [0u64; 32];
    let mut large = Vec::new();
    let used_bits: Option<&[u64]> = match mesh.indices() {
        None => None,
        Some(indices) => {
            let words = n.div_ceil(64);
            let bits: &mut [u64] = if words <= small.len() {
                &mut small[..words]
            } else {
                large.resize(words, 0u64);
                &mut large
            };
            let mut it = indices.iter();
            while let (Some(a), Some(b), Some(c)) = (it.next(), it.next(), it.next()) {
                if a < n && b < n && c < n {
                    for i in [a, b, c] {
                        bits[i / 64] |= 1u64 << (i % 64);
                    }
                }
            }
            Some(&*bits)
        }
    };
    let used = |i: usize| used_bits.is_none_or(|bits| (bits[i / 64] >> (i % 64)) & 1 == 1);
    let mut any_neg = false;
    let mut any_pos = false;
    if skinned {
        let (joints, weights) = match (
            mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX).ok(),
            mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).ok(),
        ) {
            (
                Some(VertexAttributeValues::Uint16x4(j)),
                Some(VertexAttributeValues::Float32x4(w)),
            ) if j.len() == positions.len() && w.len() == positions.len() => (j, w),
            _ => return None,
        };
        for (vi, ((&p0, &js), &ws)) in positions.iter().zip(joints).zip(weights).enumerate() {
            if !used(vi) {
                continue;
            }
            if let Some(mask) = allow_pos_slots {
                let mut w_allow = 0.0f32;
                let mut w_total = 0.0f32;
                let mut all_pure_pos = slot_sides.is_some();
                for k in 0..4 {
                    if ws[k] > 0.0 {
                        let slot = usize::from(js[k]);
                        w_total += ws[k];
                        let in_mask = mask.get(slot).copied().unwrap_or(false);
                        if in_mask {
                            w_allow += ws[k];
                        }
                        if !in_mask
                            || slot_sides.and_then(|ss| ss.get(slot).copied().flatten())
                                != Some(Side::Pos)
                        {
                            all_pure_pos = false;
                        }
                    }
                }
                if w_total <= 0.0 || w_allow < 0.5 * w_total {
                    any_neg = true;
                    if any_pos {
                        return Some(None);
                    }
                    continue;
                }
                if all_pure_pos {
                    any_pos = true;
                    if any_neg {
                        return Some(None);
                    }
                    continue;
                }
            }
            let p0 = Vec3::from_array(p0);
            let pw = if ws[1] == 0.0 && ws[2] == 0.0 && ws[3] == 0.0 && ws[0] > 0.0 {
                skin_mats
                    .get(usize::from(js[0]))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY)
                    .transform_point3(p0)
            } else {
                let mut m = Mat4::ZERO;
                let mut total = 0.0f32;
                for k in 0..4 {
                    let w = ws[k];
                    if w > 0.0
                        && let Some(&jm) = skin_mats.get(usize::from(js[k]))
                    {
                        m += jm * w;
                        total += w;
                    }
                }
                if total <= 1.0e-6 {
                    skin_mats
                        .first()
                        .copied()
                        .unwrap_or(Mat4::IDENTITY)
                        .transform_point3(p0)
                } else {
                    if (total - 1.0).abs() > 1.0e-4 {
                        m *= 1.0 / total;
                    }
                    m.transform_point3(p0)
                }
            };
            let d = plane.signed_distance(pw);
            if d < -1.0e-5 {
                any_neg = true;
            } else if d > 1.0e-5 {
                any_pos = true;
            }
            if any_neg && any_pos {
                return Some(None);
            }
        }
    } else {
        let rigid_mat = skin_mats.first().copied().unwrap_or(Mat4::IDENTITY);
        for (vi, &p0) in positions.iter().enumerate() {
            if !used(vi) {
                continue;
            }
            let d = plane.signed_distance(rigid_mat.transform_point3(Vec3::from_array(p0)));
            if d < -1.0e-5 {
                any_neg = true;
            } else if d > 1.0e-5 {
                any_pos = true;
            }
            if any_neg && any_pos {
                return Some(None);
            }
        }
    }
    Some(Some(if any_pos && !any_neg {
        Side::Pos
    } else {
        Side::Neg
    }))
}

/// Extracts `MeshData` (skinned or rigid) from a Bevy `Mesh` whose data still
/// lives in `MAIN_WORLD` (safely returning `None` for `RENDER_WORLD`-only assets).
fn extract_mesh_data(mesh: &Mesh) -> Option<MeshData> {
    if !mesh.asset_usage.contains(RenderAssetUsages::MAIN_WORLD) {
        return None;
    }
    let f3 = |attr| match mesh.try_attribute(attr).ok()? {
        VertexAttributeValues::Float32x3(v) => Some(v.clone()),
        _ => None,
    };
    let f2 = |attr| match mesh.try_attribute(attr).ok() {
        Some(VertexAttributeValues::Float32x2(v)) => v.clone(),
        _ => Vec::new(),
    };
    let f4 = |attr| match mesh.try_attribute(attr).ok() {
        Some(VertexAttributeValues::Float32x4(v)) => v.clone(),
        _ => Vec::new(),
    };
    let positions = f3(Mesh::ATTRIBUTE_POSITION)?;
    let normals = f3(Mesh::ATTRIBUTE_NORMAL).unwrap_or_else(Vec::new);
    let uvs = f2(Mesh::ATTRIBUTE_UV_0);
    let uvs1 = f2(Mesh::ATTRIBUTE_UV_1);
    let colors = f4(Mesh::ATTRIBUTE_COLOR);
    let (joints, weights) = match (
        mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX).ok(),
        mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).ok(),
    ) {
        (Some(VertexAttributeValues::Uint16x4(j)), Some(VertexAttributeValues::Float32x4(w))) => {
            (j.clone(), w.clone())
        }
        _ => (Vec::new(), Vec::new()),
    };
    let indices = match mesh.try_indices().ok()? {
        Indices::U32(v) => v.clone(),
        Indices::U16(v) => v.iter().map(|&i| u32::from(i)).collect(),
    };
    Some(MeshData {
        positions,
        normals,
        uvs,
        uvs1,
        colors,
        joints,
        weights,
        indices,
    })
}

/// Encodes `(edge, material)` into the shader's `params.uv_offset.y` kind value.
fn wound_kind(edge: Edge, material: Material) -> f32 {
    match (edge, material) {
        (Edge::Saber, Material::Flesh) => 0.0,
        (Edge::Saber, Material::Metal) => 1.0,
        (Edge::Blade, Material::Flesh) => 2.0,
        (Edge::Blade, Material::Metal) => 3.0,
    }
}

/// Maps every skeleton node `0..rest.len()` to whether it belongs to the
/// allowed subtree of a scoped (`part_mask`) limb/head cut.
pub fn classify_scoped_nodes(doll: &Doll, part_mask: &[bool]) -> Vec<bool> {
    let n = doll.rest.len();
    let mut part_by_node: Vec<Option<usize>> = vec![None; n];
    for (pi, part) in doll.template.parts.iter().enumerate() {
        if part.node < n {
            part_by_node[part.node] = Some(pi);
        }
    }
    for rider in &doll.template.riders {
        if rider.node < n && part_by_node[rider.node].is_none() {
            part_by_node[rider.node] = Some(rider.part);
        }
    }
    let mut in_scope: Vec<bool> = (0..n)
        .map(|node| {
            let mut cur = Some(node);
            while let Some(ni) = cur {
                if let Some(pi) = part_by_node[ni] {
                    return part_mask.get(pi).copied().unwrap_or(false);
                }
                cur = doll.rest[ni].0;
            }
            false
        })
        .collect();
    // For integrated-head models (Type A: `torsoupr_g` -> `neck_g` -> `head_g`),
    // include intermediate non-part neck bones directly above a scoped `Head`
    // part so neck-level decapitations slice cleanly without pinching. Note
    // that `ragdoll::slice::node_drivers` still places `neck_g` on `Side::Neg` (inherited
    // from `chest`), so neck vertices above the cut plane are rebound onto
    // `head_g` by `filter_skin_for_side`, while sibling children of `neck_g`
    // (e.g. hood/hair bones) stay out of scope.
    for (pi, part) in doll.template.parts.iter().enumerate() {
        if part_mask.get(pi).copied().unwrap_or(false) && part.group == ragdoll::Group::Head {
            let mut cur = doll.rest.get(part.node).and_then(|r| r.0);
            while let Some(ni) = cur {
                if part_by_node[ni].is_some() {
                    break;
                }
                in_scope[ni] = true;
                cur = doll.rest[ni].0;
            }
        }
    }
    in_scope
}

/// The frame of every node relative to its parent at the moment of the cut.
/// A root node's frame is its model-space frame.
fn cut_local_frames(sever: &Sever) -> Vec<Frame> {
    let cut = |i: usize| sever.cut_pose.get(i).copied();
    sever
        .doll
        .rest
        .iter()
        .enumerate()
        .map(|(i, &(parent, translation, rotation))| {
            let rest_local = Frame::new(translation, rotation);
            let Some(model) = cut(i) else {
                return rest_local;
            };
            match parent {
                None => model,
                Some(p) => cut(p).map_or(rest_local, |above| above.inverse().then(model)),
            }
        })
        .collect()
}

/// Computes post-step model-space frames for `+`-side sibling nodes so frame 0
/// renders cleanly at the post-step separated pose with zero jump. A node that
/// no `+` body poses keeps its frame from the moment of the cut, `cut_locals`.
fn post_step_pos_model_frames(sever: &Sever, cut_locals: &[Frame]) -> Vec<Frame> {
    let Doll { template, rest } = &*sever.doll;
    let to_model = sever.cut_root.inverse();
    let mut pos_parts = vec![None; rest.len()];
    for &(orig_part, side, place) in &sever.post_body_frames {
        if side == Side::Pos {
            pos_parts[template.parts[orig_part].node] = Some(to_model.then(place));
        }
    }
    for (rider, &(_, side, place)) in template.riders.iter().zip(&sever.post_rider_frames) {
        if side == Side::Pos {
            pos_parts[rider.node] = Some(to_model.then(place).then(rider.on_part));
        }
    }
    // Fill remaining nodes from their parent chain in model space (`model_space`
    // multiplies each closure return by `above`, so return parent-relative local!).
    kjk_game::ragdolls::model_space(rest, |index, above, rest_local| match pos_parts[index] {
        Some(model) => above.inverse().then(model),
        None => cut_locals.get(index).copied().unwrap_or(rest_local),
    })
}

/// Query tuple for every candidate mesh entity under a character's `body.root`.
type BodyMesh = (
    Entity,
    &'static Mesh3d,
    Option<&'static Skin>,
    &'static MeshMaterial3d<OdysseyMaterial>,
    &'static ChildOf,
    Has<Parted>,
    Option<&'static MeshTag>,
    Option<&'static kjk_game::dangly::Dangly>,
    Has<bevy::camera::visibility::NoFrustumCulling>,
);

/// Existing `body_marks` decals attached to body meshes.
type Marks<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static MeshMaterial3d<crate::glow_shell::GlowMaterial>,
        &'static crate::body_marks::Mark,
        Has<crate::body_marks::Glowing>,
    ),
>;

#[derive(SystemParam)]
pub struct SeverFxParams<'w> {
    pub blasters: Option<ResMut<'w, BlasterShots>>,
    pub cues: Option<ResMut<'w, Cues>>,
    pub sever_fx: ResMut<'w, SeverFx>,
    pub smoulders: ResMut<'w, Smoulders>,
    pub slow_req: Option<ResMut<'w, DismemberSlowRequest>>,
    pub punch: ResMut<'w, DismemberPunch>,
    pub duel_opts: Option<Res<'w, kjk_game::settings::DuelOptions>>,
    pub real_time: Res<'w, Time<Real>>,
}

#[derive(SystemParam)]
pub struct SeverAuxParams<'w> {
    pub draping: Option<ResMut<'w, kjk_game::loose_parts::Draping>>,
    pub solving: Option<ResMut<'w, kjk_game::loose_parts::Solving>>,
    pub mark_state: Option<ResMut<'w, crate::body_marks::State>>,
    pub images: ResMut<'w, Assets<Image>>,
    pub view: Option<ResMut<'w, kjk_game::play_view::View>>,
    pub rebound: ResMut<'w, ReboundWeapons>,
    pub origin: Option<Res<'w, kjk_game::scene::RenderOrigin>>,
}

#[derive(Default)]
pub struct SeverStats {
    cuts: usize,
    marks_parted: usize,
    cut_ms_total: f64,
    cut_ms_max: f64,
}

/// Executes queued planar cuts (up to `MAX_CUTS_PER_FRAME` per frame), slicing
/// every straddling skinned, rigid, hooked-head, cloth, and mark mesh in Game
/// Z-up space and firing all visceral impact effects.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    entities: &bevy::ecs::entity::Entities,
    mut cuts: ResMut<Cuts>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    binds: Res<Assets<SkinnedMeshInverseBindposes>>,
    children: Query<&Children>,
    transforms: Query<(&Transform, Has<Rehung>)>,
    body_meshes: Query<BodyMesh, (Without<WoundCap>, Without<Piece>)>,
    marks: Marks,
    mut fx: SeverFxParams,
    mut aux: SeverAuxParams,
    mut stats: Local<SeverStats>,
    mut facts: ResMut<console::DumpFacts>,
    mut commands: Commands,
) {
    let take = cuts.0.len().min(MAX_CUTS_PER_FRAME);
    for (body_root, nodes, sever) in cuts.0.drain(..take) {
        if !entities.contains_spawned(body_root) {
            continue;
        }
        let cut_started = std::time::Instant::now();
        stats.cuts += 1;

        // 1. Mark victim severed so `body_marks` skips new post-kill saber marks.
        if let Some(ms) = aux.mark_state.as_deref_mut() {
            ms.severed_bodies.insert(sever.victim);
        }

        // 2. Detach draped cloth & freeze cloth solver BEFORE slicing so
        // `drape::drape` never overwrites sliced robes with `undrape` on frame 0!
        let mut detached_cloth: HashMap<Entity, (Handle<Mesh>, u32, Vec<Vec3>)> = HashMap::new();
        if let Some(draping) = aux.draping.as_deref_mut() {
            for (e, own, first, world_pos) in draping.detach_for_sever(body_root) {
                detached_cloth.insert(e, (own, first, world_pos));
            }
        }
        if let Some(solving) = aux.solving.as_deref_mut() {
            solving.freeze_severed(body_root);
        }

        // 3. Classify skeleton nodes & spawn `+`-side sibling bone entities directly
        // under `body_root`, initialized to post-step frame-0 transforms!
        let parents: Vec<Option<usize>> = sever.doll.rest.iter().map(|r| r.0).collect();
        let drivers: Vec<NodeDriver> =
            node_drivers(&sever.doll.template, &parents, &sever.slice_result);
        let scoped_nodes: Option<Vec<bool>> = sever
            .part_mask
            .as_deref()
            .map(|mask| classify_scoped_nodes(&sever.doll, mask));
        let cut_locals = cut_local_frames(&sever);
        let pos_frames = post_step_pos_model_frames(&sever, &cut_locals);
        let mut pos_nodes: Vec<Option<Entity>> = vec![None; nodes.len()];
        for (i, pos_node) in pos_nodes.iter_mut().enumerate() {
            if drivers.get(i).is_some_and(|d| d.on(Side::Pos)) {
                let pf = pos_frames.get(i).copied().unwrap_or(Frame::IDENTITY);
                let sib = commands
                    .spawn((
                        Transform::from_translation(pf.translation).with_rotation(pf.rotation),
                        Piece,
                    ))
                    .id();
                commands.entity(body_root).add_child(sib);
                *pos_node = Some(sib);
            }
        }

        // Map node entity -> skeleton node index for O(1) lookup.
        let node_index: HashMap<Entity, usize> =
            nodes.iter().enumerate().map(|(i, &e)| (e, i)).collect();

        // Register `+`-side sibling nodes on the ragdoll, attach zero-mass floor
        // colliders for held guns/weapons so severed hands never clip underground,
        // and rebind `+`-side weapons (including hands under split forearms!).
        if let Some(view) = aux.view.as_deref_mut() {
            view.cast
                .ragdolls
                .register_pos_nodes(sever.victim, pos_nodes.clone(), cut_locals);
            let weapon_capsules = view.cast.held_weapon_capsules(sever.victim);
            for (hand_ent, [a_hand, b_hand], radius) in weapon_capsules {
                let Some(&hand_idx) = node_index.get(&hand_ent) else {
                    continue;
                };
                let hand_side = drivers[hand_idx].side().unwrap_or_else(|| {
                    let wp = sever
                        .cut_root
                        .then(
                            sever
                                .cut_pose
                                .get(hand_idx)
                                .copied()
                                .unwrap_or(Frame::IDENTITY),
                        )
                        .translation;
                    if sever.plane.signed_distance(wp) >= 0.0 {
                        Side::Pos
                    } else {
                        Side::Neg
                    }
                });
                let mut cur = Some(hand_idx);
                let mut owner_part = None;
                while let Some(ni) = cur {
                    if let Some(pi) = sever.doll.template.parts.iter().position(|p| p.node == ni) {
                        owner_part = Some(pi);
                        break;
                    }
                    cur = sever.doll.rest.get(ni).and_then(|r| r.0);
                }
                if let Some(pi) = owner_part {
                    let part_node = sever.doll.template.parts[pi].node;
                    let part_f = sever
                        .cut_pose
                        .get(part_node)
                        .copied()
                        .unwrap_or(Frame::IDENTITY);
                    let hand_f = sever
                        .cut_pose
                        .get(hand_idx)
                        .copied()
                        .unwrap_or(Frame::IDENTITY);
                    let hand_in_part = part_f.inverse().then(hand_f);
                    view.cast.ragdolls.add_extra_solid(
                        sever.victim,
                        pi,
                        hand_side,
                        ragdoll::Solid::Capsule {
                            ends: [hand_in_part.point(a_hand), hand_in_part.point(b_hand)],
                            radius,
                        },
                    );
                }
            }
            for (i, &orig_node) in nodes.iter().enumerate() {
                let is_pos_hook = match drivers
                    .get(i)
                    .copied()
                    .unwrap_or(NodeDriver::UNPOSED)
                    .side()
                {
                    Some(Side::Pos) => true,
                    Some(Side::Neg) => false,
                    None => {
                        let wp = sever
                            .cut_root
                            .then(sever.cut_pose.get(i).copied().unwrap_or(Frame::IDENTITY))
                            .translation;
                        sever.plane.signed_distance(wp) >= 0.0
                    }
                };
                if is_pos_hook
                    && let Some(new_node) = pos_nodes[i]
                    && view
                        .cast
                        .rebind_weapon_node(sever.victim, orig_node, new_node)
                {
                    aux.rebound.0.push((sever.victim, orig_node, new_node));
                }
            }
        }

        // Remove stale `ShadowMesh` on `body_root` so `shadow_tiles` & Ultra RT rebuild cleanly!
        commands
            .entity(body_root)
            .try_remove::<game_render::shadow_tiles::ShadowMesh>();

        // 4. Shared cap (`wound_cap`) and exterior molten-wrap collar (`wound_collar`) materials.
        let cut_seed = (roll(sever.victim, sever.hit_tick, 7) >> 40) as f32 / ((1u32 << 24) as f32);
        let is_saber = sever.edge == Edge::Saber;
        let kind_f = wound_kind(sever.edge, sever.doll.template.material);
        let cool_duration = match sever.doll.template.material {
            Material::Metal => COOLING_METAL_S,
            Material::Flesh => COOLING_FLESH_S,
        };
        let mut shared_cap_mat: Option<Handle<OdysseyMaterial>> = None;
        let mut shared_collar_mat: Option<Handle<OdysseyMaterial>> = None;
        // Lazily create ONE process-wide 256×256 dual-channel 3D noise LUT shared
        // across every wound cap and exterior molten-wrap collar.
        let wound_noise_lut = fx
            .sever_fx
            .wound_noise_tex
            .get_or_insert_with(|| aux.images.add(build_wound_noise_image()))
            .clone();

        // Track best cross-section chord & centroid across all sliced meshes for VFX/smoke.
        let mut best_area = 0.0f32;
        let mut cut_centroid = sever.plane.point;
        let mut cut_chord: Option<[Vec3; 2]> = None;
        let mut neg_anchor_node: Option<Entity> = None;
        let mut pos_anchor_node: Option<Entity> = None;

        // 5. BFS walk over the ENTIRE entity subtree under `body_root`, tracking
        // each entity's Game Z-up model-space `Frame` (no stale `GlobalTransform`!).
        let mut stack: Vec<(Entity, Frame, Option<usize>)> =
            vec![(body_root, Frame::IDENTITY, None)];
        let mut visited_nodes: HashMap<Entity, Frame> = HashMap::new();
        visited_nodes.insert(body_root, Frame::IDENTITY);
        // Skip held/stowed weapon model subtrees so weapons stay intact in severed hands!
        if let Some(view) = aux.view.as_deref() {
            for wroot in view.cast.weapon_roots(sever.victim) {
                visited_nodes.insert(wroot, Frame::IDENTITY);
            }
        }
        for (i, &opt_sib) in pos_nodes.iter().enumerate() {
            if let Some(sib) = opt_sib {
                visited_nodes.insert(
                    sib,
                    sever.cut_pose.get(i).copied().unwrap_or(Frame::IDENTITY),
                );
            }
        }

        // First collect all entities & their Game-Z-up model frames so child skeletons
        // (`headhook` heads) can resolve their own joints cleanly.
        let mut subtree: Vec<(Entity, Frame, Option<usize>)> = Vec::new();
        while let Some((ent, parent_frame, hook_node_idx)) = stack.pop() {
            let (my_frame, my_hook) = if let Some(&ni) = node_index.get(&ent) {
                (
                    sever.cut_pose.get(ni).copied().unwrap_or(Frame::IDENTITY),
                    Some(ni),
                )
            } else if ent == body_root {
                (Frame::IDENTITY, None)
            } else {
                let local = transforms.get(ent).ok().map_or(Frame::IDENTITY, |(t, _)| {
                    Frame::new(t.translation, t.rotation)
                });
                (parent_frame.then(local), hook_node_idx)
            };
            visited_nodes.insert(ent, my_frame);
            subtree.push((ent, my_frame, my_hook));
            if let Ok(kids) = children.get(ent) {
                for &kid in kids {
                    if !visited_nodes.contains_key(&kid) {
                        stack.push((kid, my_frame, my_hook));
                    }
                }
            }
        }

        // Precompute Game-Z-up world matrices of body nodes.
        let origin_ref = aux.origin.as_deref();
        // Set when a `+` piece still weights a bone with no `+` sibling.
        let unposed = std::cell::Cell::new(false);
        let mut hooked_rehung: HashMap<Entity, bool> = HashMap::new();

        for (entity, entity_model_frame, hook_node_idx) in subtree {
            let Ok((_, mesh3d, skin, material, parent, parted, tag, dangly, unculled)) =
                body_meshes.get(entity)
            else {
                continue;
            };
            // Skip motion proxies (they render nothing in main pass).
            let Some(odyssey_mat) = materials.get(&material.0) else {
                continue;
            };
            if odyssey_mat.motion_only || odyssey_mat.emitted.is_some() || odyssey_mat.listed_quads
            {
                continue;
            }
            // The cut halves are lasting copies of the material, so they
            // take its own look, also while a creature made in play is
            // drawn with a substitute (`game_render::substitute`).
            let is_opaque_body = matches!(
                odyssey_mat.own_surface(),
                kjk_game::surface::Surface::Opaque
                    | kjk_game::surface::Surface::OpaqueEnvMasked
                    | kjk_game::surface::Surface::Cutout
            );
            let base_mat_for_cap = (shared_cap_mat.is_none()
                || (is_saber && shared_collar_mat.is_none()))
            .then(|| odyssey_mat.own_look());
            let base_mat_for_slice = (!fx.sever_fx.sliced_mats.contains_key(&material.0.id()))
                .then(|| odyssey_mat.own_look());
            // Lazily create ONE shared `wound_cap` + ONE shared `wound_collar` material for this cut.
            let cap_mat_handle = shared_cap_mat
                .get_or_insert_with(|| {
                    let initial_age = if is_saber { 0.0 } else { -1.0 };
                    let cap_mat = base_mat_for_cap
                        .as_ref()
                        .expect("base material cloned when shared_cap_mat is None")
                        .clone()
                        .bare()
                        .wound_cap(initial_age, kind_f, Some(wound_noise_lut.clone()));
                    materials.add(cap_mat)
                })
                .clone();
            let collar_mat_handle: Option<Handle<OdysseyMaterial>> = if is_saber {
                Some(
                    shared_collar_mat
                        .get_or_insert_with(|| {
                            let collar_mat = base_mat_for_cap
                                .as_ref()
                                .expect("base material cloned when shared_collar_mat is None")
                                .clone()
                                .bare()
                                .wound_collar(0.0, kind_f, Some(wound_noise_lut.clone()));
                            materials.add(collar_mat)
                        })
                        .clone(),
                )
            } else {
                None
            };
            let mut get_sliced_mat =
                |materials: &mut Assets<OdysseyMaterial>| -> Handle<OdysseyMaterial> {
                    fx.sever_fx
                        .sliced_mats
                        .entry(material.0.id())
                        .or_insert_with(|| {
                            let mat = base_mat_for_slice
                                .as_ref()
                                .cloned()
                                .unwrap_or_else(|| {
                                    materials
                                        .get(&material.0)
                                        .map(OdysseyMaterial::own_look)
                                        .expect("material present")
                                })
                                .sliced_body();
                            materials.add(mat)
                        })
                        .clone()
                };

            let cloth_info = detached_cloth.get(&entity);
            let saved_whole = cloth_info
                .map(|(own, ..)| own.clone())
                .unwrap_or_else(|| mesh3d.0.clone());
            let hook_in_scope = scoped_nodes.as_deref().is_none_or(|scope| {
                hook_node_idx.is_some_and(|hi| scope.get(hi).copied().unwrap_or(false))
            });
            if skin.is_none() && !hook_in_scope {
                continue;
            }

            // Fast zero-allocation pre-pass for non-straddling rigid meshes (skips
            // cloning all 8 vertex buffers on ~80% of droid/helmet/accessory meshes!).
            // A rigid mesh is cut only when its hook node is posed on both sides.
            // Otherwise it goes whole to the side its hook is posed on, or stays as
            // it is when its hook is posed on neither.
            let rigid = rigid_cut(&drivers, hook_node_idx);
            let pos_hook = hook_node_idx.and_then(|hi| pos_nodes[hi]);
            if skin.is_none() && rigid == RigidCut::Keep {
                continue;
            }
            if skin.is_none() && cloth_info.is_none() && dangly.is_none() {
                let wf = sever.cut_root.then(entity_model_frame);
                let node_mat = Mat4::from_rotation_translation(wf.rotation, wf.translation);
                let whole = match rigid {
                    RigidCut::Whole(side) => Some(side),
                    _ => meshes
                        .get(&mesh3d.0)
                        .and_then(|m| {
                            classify_bevy_mesh_side(m, &[node_mat], false, sever.plane, None, None)
                        })
                        .flatten(),
                };
                if let Some(whole_side) = whole {
                    let sliced_mat_opt = is_opaque_body.then(|| get_sliced_mat(&mut materials));
                    if whole_side == Side::Pos
                        && let Some(pos_parent) = pos_hook
                    {
                        let pos_parent_frame = hook_node_idx
                            .and_then(|hi| sever.cut_pose.get(hi).copied())
                            .unwrap_or(Frame::IDENTITY);
                        let rel = pos_parent_frame.inverse().then(entity_model_frame);
                        let pos_t = Transform::from_translation(rel.translation)
                            .with_rotation(rel.rotation);
                        let local_t = transforms
                            .get(entity)
                            .map(|(t, _)| *t)
                            .unwrap_or(Transform::IDENTITY);
                        if node_index.contains_key(&entity) {
                            let mut ent_cmd = commands.entity(entity);
                            if !parted {
                                ent_cmd.insert(Parted {
                                    whole: saved_whole.clone(),
                                    whole_skin: skin.cloned(),
                                    whole_material: None,
                                    culled: !unculled,
                                });
                            }
                            let empty = fx
                                .sever_fx
                                .empty_mesh
                                .get_or_insert_with(|| {
                                    meshes.add(bevy_mesh_odyssey(&MeshData::default()))
                                })
                                .clone();
                            ent_cmd
                                .insert((Mesh3d(empty), bevy::camera::visibility::NoFrustumCulling))
                                .remove::<(
                                    kjk_game::fixed_bounds::FixedBox,
                                    game_render::shadow_tiles::Baked,
                                    kjk_game::dangly::Dangly,
                                )>();
                            let piece_mat = sliced_mat_opt.unwrap_or_else(|| material.0.clone());
                            let mut spawned = commands.spawn((
                                Mesh3d(saved_whole),
                                pos_t,
                                bevy::camera::visibility::NoFrustumCulling,
                                Piece,
                                MeshMaterial3d(piece_mat),
                            ));
                            if let Some(t) = tag {
                                spawned.insert(t.clone());
                            }
                            let pid = spawned.id();
                            commands.entity(pos_parent).add_child(pid);
                        } else if pos_parent != parent.parent() {
                            let already_rehung =
                                transforms.get(entity).is_ok_and(|(_, rehung)| rehung);
                            let mut ent_cmd = commands.entity(entity);
                            if let Some(sm) = sliced_mat_opt {
                                if !parted {
                                    ent_cmd.try_insert(Parted {
                                        whole: saved_whole,
                                        whole_skin: skin.cloned(),
                                        whole_material: Some(material.0.clone()),
                                        culled: !unculled,
                                    });
                                }
                                ent_cmd.try_insert(MeshMaterial3d(sm));
                            }
                            ent_cmd.try_insert((ChildOf(pos_parent), pos_t));
                            if !already_rehung {
                                ent_cmd.try_insert(Rehung(parent.parent(), local_t));
                            }
                        }
                    } else if let Some(sm) = sliced_mat_opt {
                        let mut ent_cmd = commands.entity(entity);
                        if !parted {
                            ent_cmd.try_insert(Parted {
                                whole: saved_whole,
                                whole_skin: skin.cloned(),
                                whole_material: Some(material.0.clone()),
                                culled: !unculled,
                            });
                        }
                        ent_cmd.try_insert(MeshMaterial3d(sm));
                    }
                    continue;
                }
            }

            let Some(mut data) = meshes.get(&mesh3d.0).and_then(extract_mesh_data) else {
                continue;
            };

            // Bake live billowed cloth vertices (detached from `loose_parts::drape`) or `Dangly` sway!
            let mut is_open_sheet = false;
            let mut open_verts: Option<Vec<bool>> = None;
            if let Some((_, first_slot, bevy_world_pts)) = cloth_info {
                if let Some(mesh_asset) = meshes.get(&mesh3d.0)
                    && let Ok(VertexAttributeValues::Uint32(slots)) =
                        mesh_asset.try_attribute(kjk_game::dangly::SLOT)
                {
                    let mut ov = vec![false; data.positions.len()];
                    let mut cloth_count = 0usize;
                    let inv_root = sever.cut_root.inverse();
                    let inv_bind_opt = skin.and_then(|s| binds.get(&s.inverse_bindposes));
                    for (vi, &slot_val) in slots.iter().enumerate() {
                        if slot_val == kjk_game::dangly::NO_SLOT || vi >= data.positions.len() {
                            continue;
                        }
                        ov[vi] = true;
                        cloth_count += 1;
                        let local_slot = (slot_val.saturating_sub(*first_slot) / 2) as usize;
                        if let Some(&bw) = bevy_world_pts.get(local_slot) {
                            let gw = kjk_game::scene::to_game_world(bw, origin_ref);
                            // Un-skin live cloth vertex back to rest space so the planar
                            // slicer sees its exact billowed cloth shape!
                            if let (Some(sk), Some(bp)) = (skin, inv_bind_opt) {
                                let mut m = Mat4::ZERO;
                                let mut wsum = 0.0f32;
                                for k in 0..4 {
                                    let w = data.weights[vi][k];
                                    let j = usize::from(data.joints[vi][k]);
                                    if w > 0.0
                                        && let (Some(&je), Some(&ib)) =
                                            (sk.joints.get(j), bp.get(j))
                                        && let Some(&jf) = visited_nodes.get(&je)
                                    {
                                        let wf = sever.cut_root.then(jf);
                                        m += Mat4::from_rotation_translation(
                                            wf.rotation,
                                            wf.translation,
                                        ) * ib
                                            * w;
                                        wsum += w;
                                    }
                                }
                                if wsum > 1.0e-4 && m.determinant().abs() > 1.0e-8 {
                                    data.positions[vi] = (m * (1.0 / wsum))
                                        .inverse()
                                        .transform_point3(gw)
                                        .to_array();
                                }
                            } else {
                                let mp = inv_root.point(gw);
                                data.positions[vi] =
                                    entity_model_frame.inverse().point(mp).to_array();
                            }
                        }
                    }
                    // Robed humanoid bodies mix solid torso/limbs (`NO_SLOT`) with a draped
                    // cloth skirt (`SLOT != NO_SLOT`): only treat as a pure open sheet when
                    // the entire mesh is cloth; otherwise cap solid body loops normally!
                    if cloth_count >= data.positions.len() {
                        is_open_sheet = true;
                    } else if cloth_count > 0 {
                        open_verts = Some(ov);
                    }
                }
            } else if let Some(dng) = dangly {
                let shown = dng.shown();
                if shown.len() == data.positions.len() {
                    for (dst, &src) in data.positions.iter_mut().zip(shown) {
                        *dst = src.to_array();
                    }
                }
                is_open_sheet = true;
            }

            match skin {
                Some(sk) if data.is_skinned() => {
                    let Some(inv_binds) = binds.get(&sk.inverse_bindposes) else {
                        continue;
                    };
                    // Determine whether joints belong to body skeleton or a hooked child model (`headhook`).
                    let joint_body_idx: Vec<Option<usize>> = sk
                        .joints
                        .iter()
                        .map(|je| node_index.get(je).copied())
                        .collect();
                    let is_body_skin = joint_body_idx.iter().any(Option::is_some);
                    // For scoped cuts (vibroblades), skip hooked child models (e.g. `headhook`
                    // heads) unless their hook bone itself lies inside the allowed subtree.
                    if !is_body_skin && !hook_in_scope {
                        continue;
                    }
                    let slot_in_scope: Option<Vec<bool>> = if is_body_skin {
                        scoped_nodes.as_deref().map(|scope| {
                            joint_body_idx
                                .iter()
                                .map(|opt_bi| {
                                    opt_bi.is_some_and(|bi| scope.get(bi).copied().unwrap_or(false))
                                })
                                .collect()
                        })
                    } else {
                        None
                    };

                    let mut skin_mats = Vec::with_capacity(sk.joints.len());
                    let mut slot_positions = Vec::with_capacity(sk.joints.len());
                    let mut slot_nodes: Vec<SlotNode> = Vec::with_capacity(sk.joints.len());
                    for (j, &je) in sk.joints.iter().enumerate() {
                        let jf = visited_nodes
                            .get(&je)
                            .copied()
                            .unwrap_or(entity_model_frame);
                        let wf = sever.cut_root.then(jf);
                        let ib = inv_binds.get(j).copied().unwrap_or(Mat4::IDENTITY);
                        skin_mats.push(
                            Mat4::from_rotation_translation(wf.rotation, wf.translation) * ib,
                        );
                        slot_positions.push(wf.translation);
                        slot_nodes.push(joint_body_idx[j].map_or(SlotNode::Child, SlotNode::Body));
                    }
                    let slots = skin_slots(&drivers, &slot_nodes, hook_node_idx);
                    let slot_sides = &slots.sides;
                    let pos_fallback = slots.fallback.1;
                    let slot_side =
                        |slot: u16| slot_sides.get(usize::from(slot)).copied().flatten();
                    let args = SliceArgs {
                        plane: sever.plane,
                        skin_matrices: &skin_mats,
                        slot_side: &slot_side,
                        slot_positions: &slot_positions,
                        slot_neg_island: &slots.neg_island,
                        slot_pos_island: &slots.pos_island,
                        fallback_slot: slots.fallback,
                        open_sheet: is_open_sheet,
                        open_verts: open_verts.as_deref(),
                        allow_pos_slots: slot_in_scope.as_deref(),
                        cut_seed,
                        collar_width: if is_saber && !is_open_sheet {
                            COLLAR_WIDTH_M
                        } else {
                            0.0
                        },
                    };
                    let out = slice_mesh(&data, &args);

                    // Build `+`-side `Skin` swapping body joints onto `+`-side sibling entities
                    // (and spawning exact offset proxy bones under `pos_nodes[hi]` for straddling
                    // child-skeleton meshes like a `headhook` Twi'lek head/lekku).
                    // Never leave a `-`-side corpse bone inside `pos_skin`!
                    let fallback_pos_ent = joint_body_idx
                        .get(usize::from(pos_fallback))
                        .copied()
                        .flatten()
                        .and_then(|bi| pos_nodes[bi])
                        .or_else(|| pos_nodes.iter().flatten().copied().next());
                    let make_pos_skin = |cmds: &mut Commands| -> Skin {
                        let hook_frame = hook_node_idx
                            .and_then(|hi| sever.cut_pose.get(hi).copied())
                            .unwrap_or(Frame::IDENTITY);
                        let pos_joints: Vec<Entity> = sk
                            .joints
                            .iter()
                            .enumerate()
                            .map(|(j, &je)| {
                                if let Some(bi) = joint_body_idx[j] {
                                    pos_nodes[bi].or(fallback_pos_ent).unwrap_or(je)
                                } else if let Some(hi) = hook_node_idx
                                    && let Some(new_hook) = pos_nodes[hi]
                                {
                                    let jf = visited_nodes.get(&je).copied().unwrap_or(hook_frame);
                                    let rel = hook_frame.inverse().then(jf);
                                    let proxy = cmds
                                        .spawn((
                                            Transform::from_translation(rel.translation)
                                                .with_rotation(rel.rotation),
                                            Piece,
                                        ))
                                        .id();
                                    cmds.entity(new_hook).add_child(proxy);
                                    proxy
                                } else {
                                    fallback_pos_ent.unwrap_or(je)
                                }
                            })
                            .collect();
                        Skin {
                            inverse_bindposes: sk.inverse_bindposes.clone(),
                            joints: pos_joints,
                        }
                    };

                    // Notes when a used vertex of a `+` piece weights a slot whose node has no
                    // `+` sibling. `make_pos_skin` would bind such a slot to another node.
                    let note_unposed =
                        |indices: &[u32], joints: &[[u16; 4]], weights: &[[f32; 4]]| {
                            let has_sibling =
                                |slot: u16| match joint_body_idx.get(usize::from(slot)) {
                                    Some(Some(bi)) => pos_nodes[*bi].is_some(),
                                    Some(None) => pos_hook.is_some(),
                                    None => true,
                                };
                            let stray = indices.iter().any(|&i| {
                                let i = i as usize;
                                i < joints.len()
                                    && (0..4).any(|k| {
                                        weights[i][k] > 1.0e-4 && !has_sibling(joints[i][k])
                                    })
                            });
                            if stray {
                                unposed.set(true);
                            }
                        };

                    // Part existing `body_marks` decals attached to this skinned mesh (whether
                    // the body mesh itself straddled or fell wholly on one side!), filtering
                    // cross-plane & cross-island bone weights so burn decals never stretch!
                    let mut part_marks =
                        |cmds: &mut Commands,
                         meshes: &mut Assets<Mesh>,
                         pos_skin_opt: Option<&Skin>| {
                            enum MarkSlice {
                                Whole {
                                    side: Side,
                                    rewritten: Option<Handle<Mesh>>,
                                    skinned: bool,
                                },
                                Straddled {
                                    neg: Option<Handle<Mesh>>,
                                    pos: Option<(Handle<Mesh>, bool)>,
                                },
                            }
                            let mut mark_cache: HashMap<AssetId<Mesh>, MarkSlice> = HashMap::new();
                            let mut lazy_pos_skin: Option<Skin> = pos_skin_opt.cloned();
                            for &child in children.get(entity).into_iter().flatten() {
                                let Ok((mark_mesh, stage, &mark, glowing)) = marks.get(child)
                                else {
                                    continue;
                                };
                                let mid = mark_mesh.0.id();
                                if let Some(cached) = mark_cache.get(&mid) {
                                    stats.marks_parted += 1;
                                    match cached {
                                        MarkSlice::Whole {
                                            side: Side::Pos,
                                            rewritten,
                                            skinned,
                                        } => {
                                            let psk = (*skinned).then(|| {
                                                lazy_pos_skin
                                                    .get_or_insert_with(|| make_pos_skin(cmds))
                                                    .clone()
                                            });
                                            let mut ec = cmds.entity(child);
                                            if let Some(mh) = rewritten {
                                                ec.try_insert(Mesh3d(mh.clone()));
                                            }
                                            if let Some(psk) = psk {
                                                ec.try_insert(psk);
                                            } else {
                                                ec.try_remove::<Skin>();
                                            }
                                            ec.try_insert(
                                                bevy::camera::visibility::NoFrustumCulling,
                                            );
                                        }
                                        MarkSlice::Whole {
                                            side: Side::Neg,
                                            rewritten,
                                            skinned,
                                        } => {
                                            let mut ec = cmds.entity(child);
                                            if let Some(mh) = rewritten {
                                                ec.try_insert((
                                                    Mesh3d(mh.clone()),
                                                    bevy::camera::visibility::NoFrustumCulling,
                                                ));
                                            }
                                            if !*skinned {
                                                ec.try_remove::<Skin>();
                                            }
                                        }
                                        MarkSlice::Straddled { neg, pos } => {
                                            if glowing {
                                                cmds.entity(child).try_despawn();
                                            } else {
                                                if let Some(nh) = neg {
                                                    cmds.entity(child)
                                                        .try_insert(Mesh3d(nh.clone()));
                                                } else {
                                                    cmds.entity(child).try_despawn();
                                                }
                                                if let Some((ph, pos_skinned)) = pos {
                                                    let psk = (*pos_skinned).then(|| {
                                                        lazy_pos_skin
                                                            .get_or_insert_with(|| {
                                                                make_pos_skin(cmds)
                                                            })
                                                            .clone()
                                                    });
                                                    let mut gone = cmds.spawn((
                                                        Mesh3d(ph.clone()),
                                                        stage.clone(),
                                                        mark,
                                                        Transform::IDENTITY,
                                                        bevy::camera::visibility::NoFrustumCulling,
                                                        Piece,
                                                        ChildOf(body_root),
                                                    ));
                                                    if let Some(psk) = psk {
                                                        gone.insert(psk);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    continue;
                                }
                                let Some(raw_mesh) = meshes.get(&mark_mesh.0) else {
                                    continue;
                                };
                                let raw_skinned = raw_mesh
                                    .try_attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
                                    .is_ok()
                                    && raw_mesh.try_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_ok();
                                let Some(fast_side) = classify_bevy_mesh_side(
                                    raw_mesh,
                                    &skin_mats,
                                    raw_skinned,
                                    sever.plane,
                                    slot_in_scope.as_deref(),
                                    Some(slot_sides.as_slice()),
                                ) else {
                                    continue;
                                };
                                stats.marks_parted += 1;
                                // A straddling mark is sliced. The slice may still put it wholly
                                // on one side when its bones are posed on that side only.
                                let mut whole = fast_side;
                                let mut sliced = None;
                                if whole.is_none() {
                                    // Despawn a glowing stage at once with zero mesh slicing!
                                    if glowing {
                                        cmds.entity(child).try_despawn();
                                        continue;
                                    }
                                    let Some(mark_data) = extract_mesh_data(raw_mesh) else {
                                        continue;
                                    };
                                    let m_out = slice_mesh(
                                        &mark_data,
                                        &SliceArgs {
                                            plane: sever.plane,
                                            skin_matrices: &skin_mats,
                                            slot_side: &slot_side,
                                            slot_positions: &slot_positions,
                                            slot_neg_island: &slots.neg_island,
                                            slot_pos_island: &slots.pos_island,
                                            fallback_slot: slots.fallback,
                                            open_sheet: true,
                                            open_verts: None,
                                            allow_pos_slots: slot_in_scope.as_deref(),
                                            cut_seed,
                                            collar_width: 0.0,
                                        },
                                    );
                                    if m_out.straddled {
                                        sliced = Some(m_out);
                                    } else {
                                        whole = Some(m_out.whole_side.unwrap_or(Side::Neg));
                                    }
                                }
                                if let Some(whole) = whole {
                                    let (whole, rewritten, skinned) =
                                        match extract_mesh_data(raw_mesh) {
                                            Some(mut mdata) => {
                                                let (side, rewrote) =
                                                    settle_whole_side(&mut mdata, whole, &args);
                                                if side == Side::Pos {
                                                    note_unposed(
                                                        &mdata.indices,
                                                        &mdata.joints,
                                                        &mdata.weights,
                                                    );
                                                }
                                                let skinned = if rewrote {
                                                    mdata.is_skinned()
                                                } else {
                                                    raw_skinned
                                                };
                                                (
                                                    side,
                                                    rewrote.then(|| {
                                                        meshes.add(bevy_mesh_odyssey(&mdata))
                                                    }),
                                                    skinned,
                                                )
                                            }
                                            None => (whole, None, raw_skinned),
                                        };
                                    match whole {
                                        Side::Pos => {
                                            let psk = skinned.then(|| {
                                                lazy_pos_skin
                                                    .get_or_insert_with(|| make_pos_skin(cmds))
                                                    .clone()
                                            });
                                            let mut ec = cmds.entity(child);
                                            if let Some(ref mh) = rewritten {
                                                ec.try_insert(Mesh3d(mh.clone()));
                                            }
                                            if let Some(psk) = psk {
                                                ec.try_insert(psk);
                                            } else {
                                                ec.try_remove::<Skin>();
                                            }
                                            ec.try_insert(
                                                bevy::camera::visibility::NoFrustumCulling,
                                            );
                                        }
                                        Side::Neg => {
                                            let mut ec = cmds.entity(child);
                                            if let Some(ref mh) = rewritten {
                                                ec.try_insert((
                                                    Mesh3d(mh.clone()),
                                                    bevy::camera::visibility::NoFrustumCulling,
                                                ));
                                            }
                                            if !skinned {
                                                ec.try_remove::<Skin>();
                                            }
                                        }
                                    }
                                    mark_cache.insert(
                                        mid,
                                        MarkSlice::Whole {
                                            side: whole,
                                            rewritten,
                                            skinned,
                                        },
                                    );
                                    continue;
                                }
                                let Some(m_out) = sliced else {
                                    continue;
                                };
                                note_unposed(
                                    &m_out.pos.indices,
                                    &m_out.pos.joints,
                                    &m_out.pos.weights,
                                );
                                let neg_skinned = m_out.neg.is_skinned();
                                let pos_skinned = m_out.pos.is_skinned();
                                let neg_h = (!m_out.neg.indices.is_empty())
                                    .then(|| meshes.add(bevy_mesh_odyssey(&m_out.neg)));
                                let pos_h = (!m_out.pos.indices.is_empty())
                                    .then(|| meshes.add(bevy_mesh_odyssey(&m_out.pos)));
                                if let Some(ref nh) = neg_h {
                                    let mut ec = cmds.entity(child);
                                    ec.try_insert(Mesh3d(nh.clone()));
                                    if !neg_skinned {
                                        ec.try_remove::<Skin>();
                                    }
                                } else {
                                    cmds.entity(child).try_despawn();
                                }
                                if let Some(ref ph) = pos_h {
                                    let psk = pos_skinned.then(|| {
                                        lazy_pos_skin
                                            .get_or_insert_with(|| make_pos_skin(cmds))
                                            .clone()
                                    });
                                    let mut gone = cmds.spawn((
                                        Mesh3d(ph.clone()),
                                        stage.clone(),
                                        mark,
                                        Transform::IDENTITY,
                                        bevy::camera::visibility::NoFrustumCulling,
                                        Piece,
                                        ChildOf(body_root),
                                    ));
                                    if let Some(psk) = psk {
                                        gone.insert(psk);
                                    }
                                }
                                mark_cache.insert(
                                    mid,
                                    MarkSlice::Straddled {
                                        neg: neg_h,
                                        pos: pos_h.map(|ph| (ph, pos_skinned)),
                                    },
                                );
                            }
                        };

                    if !out.straddled {
                        // Re-filter any lingering other-side or cross-island weights on a whole
                        // mesh so no vertex jumps or stretches. The mesh may go to the other side
                        // when none of its bones is posed on this one.
                        let (whole, settled) = settle_whole_side(
                            &mut data,
                            out.whole_side.unwrap_or(Side::Neg),
                            &args,
                        );
                        let rewrote_mesh = settled || cloth_info.is_some() || dangly.is_some();
                        // A hooked model whose hook is posed on both sides keeps its own skeleton
                        // on `-`, so its whole-`+` mesh is rebound like a body mesh.
                        let hook_split = hook_node_idx
                            .and_then(|hi| drivers.get(hi))
                            .is_some_and(|d| d.on(Side::Neg) && d.on(Side::Pos));
                        if whole == Side::Pos {
                            if is_body_skin || hook_split {
                                let pos_skin = make_pos_skin(&mut commands);
                                let sliced_mat_opt =
                                    is_opaque_body.then(|| get_sliced_mat(&mut materials));
                                let mut ent_cmd = commands.entity(entity);
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole,
                                        whole_skin: Some(sk.clone()),
                                        whole_material: sliced_mat_opt
                                            .is_some()
                                            .then(|| material.0.clone()),
                                        culled: !unculled,
                                    });
                                }
                                note_unposed(&data.indices, &data.joints, &data.weights);
                                if rewrote_mesh {
                                    ent_cmd.insert(Mesh3d(meshes.add(bevy_mesh_odyssey(&data))));
                                }
                                if let Some(sm) = sliced_mat_opt {
                                    ent_cmd.insert(MeshMaterial3d(sm));
                                }
                                ent_cmd
                                    .insert((
                                        pos_skin.clone(),
                                        bevy::camera::visibility::NoFrustumCulling,
                                    ))
                                    .remove::<(
                                        kjk_game::fixed_bounds::FixedBox,
                                        bevy::camera::visibility::DynamicSkinnedMeshBounds,
                                        game_render::shadow_tiles::Baked,
                                        kjk_game::dangly::Dangly,
                                    )>();
                                part_marks(&mut commands, &mut meshes, Some(&pos_skin));
                            } else if let Some(hi) = hook_node_idx
                                && let Some(new_hook) = pos_nodes[hi]
                            {
                                // Make detached hooked heads/hoods two-sided with dark charred
                                // interior lining so open neck/hood seams are never see-through!
                                if is_opaque_body {
                                    let sm = get_sliced_mat(&mut materials);
                                    let mut ent_cmd = commands.entity(entity);
                                    if !parted {
                                        ent_cmd.insert(Parted {
                                            whole: saved_whole,
                                            whole_skin: skin.cloned(),
                                            whole_material: Some(material.0.clone()),
                                            culled: !unculled,
                                        });
                                    }
                                    ent_cmd.insert((
                                        MeshMaterial3d(sm),
                                        bevy::camera::visibility::NoFrustumCulling,
                                    ));
                                }
                                // Reparent hooked head model root once onto `+`-side sibling hook!
                                let hook_ent = nodes[hi];
                                if let Ok(kids) = children.get(hook_ent) {
                                    for &model_root in kids {
                                        if !node_index.contains_key(&model_root)
                                            && !hooked_rehung.contains_key(&model_root)
                                        {
                                            hooked_rehung.insert(model_root, true);
                                            if entities.contains_spawned(model_root)
                                                && let Ok((&t, already_rehung)) =
                                                    transforms.get(model_root)
                                            {
                                                let mut model_cmd = commands.entity(model_root);
                                                model_cmd.try_insert((ChildOf(new_hook), t));
                                                if !already_rehung {
                                                    model_cmd.try_insert(Rehung(hook_ent, t));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            // Whole-`-`-side mesh: freeze cloth/dangly and use two-sided charred
                            // lining.
                            if rewrote_mesh || is_opaque_body {
                                let sliced_mat_opt =
                                    is_opaque_body.then(|| get_sliced_mat(&mut materials));
                                let mut ent_cmd = commands.entity(entity);
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole,
                                        whole_skin: skin.cloned(),
                                        whole_material: sliced_mat_opt
                                            .is_some()
                                            .then(|| material.0.clone()),
                                        culled: !unculled,
                                    });
                                }
                                if rewrote_mesh {
                                    ent_cmd
                                        .insert((
                                            Mesh3d(meshes.add(bevy_mesh_odyssey(&data))),
                                            bevy::camera::visibility::NoFrustumCulling,
                                        ))
                                        .remove::<(
                                            kjk_game::fixed_bounds::FixedBox,
                                            bevy::camera::visibility::DynamicSkinnedMeshBounds,
                                            game_render::shadow_tiles::Baked,
                                            kjk_game::dangly::Dangly,
                                        )>();
                                }
                                if let Some(sm) = sliced_mat_opt {
                                    ent_cmd.insert(MeshMaterial3d(sm));
                                }
                            }
                            part_marks(&mut commands, &mut meshes, None);
                        }
                        continue;
                    }

                    // Straddling skinned mesh!
                    note_unposed(&out.pos.indices, &out.pos.joints, &out.pos.weights);
                    note_unposed(
                        &out.pos_cap.indices,
                        &out.pos_cap.joints,
                        &out.pos_cap.weights,
                    );
                    note_unposed(
                        &out.pos_collar.indices,
                        &out.pos_collar.joints,
                        &out.pos_collar.weights,
                    );
                    let pos_skin = make_pos_skin(&mut commands);
                    let sliced_mat = get_sliced_mat(&mut materials);

                    // Replace original entity with `-` mesh (two-sided charred lining so
                    // hollow armor plates and open robes are never see-through).
                    let neg_empty = out.neg.indices.is_empty();
                    debug_assert_eq!(!neg_empty, out.neg.is_skinned());
                    let neg_mesh = if neg_empty {
                        fx.sever_fx
                            .empty_mesh
                            .get_or_insert_with(|| {
                                meshes.add(bevy_mesh_odyssey(&MeshData::default()))
                            })
                            .clone()
                    } else {
                        meshes.add(bevy_mesh_odyssey_owned(out.neg))
                    };
                    let mut ent_cmd = commands.entity(entity);
                    if !parted {
                        ent_cmd.insert(Parted {
                            whole: saved_whole,
                            whole_skin: skin.cloned(),
                            whole_material: Some(material.0.clone()),
                            culled: !unculled,
                        });
                    }
                    ent_cmd
                        .insert((
                            Mesh3d(neg_mesh),
                            MeshMaterial3d(sliced_mat.clone()),
                            bevy::camera::visibility::NoFrustumCulling,
                        ))
                        .remove::<(
                            kjk_game::fixed_bounds::FixedBox,
                            bevy::camera::visibility::DynamicSkinnedMeshBounds,
                            game_render::shadow_tiles::Baked,
                            kjk_game::dangly::Dangly,
                        )>();
                    if neg_empty {
                        ent_cmd.remove::<Skin>();
                    }

                    // Spawn `+` body piece under `body_root`.
                    if !out.pos.indices.is_empty() {
                        debug_assert!(out.pos.is_skinned());
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_odyssey_owned(out.pos))),
                            pos_skin.clone(),
                            Transform::IDENTITY,
                            bevy::camera::visibility::NoFrustumCulling,
                            Piece,
                            MeshMaterial3d(sliced_mat),
                        ));
                        if let Some(t) = tag {
                            spawned.insert(t.clone());
                        }
                        let pid = spawned.id();
                        commands.entity(body_root).add_child(pid);
                    }

                    // Spawn `-` and `+` wound caps (`OdysseyMaterial` `WOUND_CAP`).
                    for (cap_data, cap_skin, is_pos) in [
                        (out.neg_cap, sk.clone(), false),
                        (out.pos_cap, pos_skin.clone(), true),
                    ] {
                        if cap_data.indices.is_empty() {
                            continue;
                        }
                        debug_assert!(
                            !cap_data.joints.is_empty()
                                && cap_data.joints.len() == cap_data.positions.len()
                        );
                        if !is_pos && cap_data.area > best_area {
                            best_area = cap_data.area;
                            cut_centroid = cap_data.centroid;
                            cut_chord = cap_data.chord;
                            if let Some(slot) = cap_data.dominant_slot {
                                neg_anchor_node = sk.joints.get(usize::from(slot)).copied();
                            }
                        }
                        if is_pos
                            && pos_anchor_node.is_none()
                            && let Some(slot) = cap_data.dominant_slot
                        {
                            pos_anchor_node = pos_skin.joints.get(usize::from(slot)).copied();
                        }
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_cap(cap_data))),
                            cap_skin,
                            Transform::IDENTITY,
                            bevy::camera::visibility::NoFrustumCulling,
                            Piece,
                            WoundCap,
                            MeshMaterial3d(cap_mat_handle.clone()),
                        ));
                        if is_saber {
                            spawned.insert(Searing {
                                since: None,
                                duration: cool_duration,
                            });
                        }
                        if let Some(t) = tag {
                            spawned.insert(t.clone());
                        }
                        let cid = spawned.id();
                        commands.entity(body_root).add_child(cid);
                    }

                    // Spawn `-` and `+` exterior molten-wrap & carbonized soot collars!
                    if let Some(collar_mat) = collar_mat_handle.as_ref() {
                        for (collar_data, collar_skin) in [
                            (out.neg_collar, sk.clone()),
                            (out.pos_collar, pos_skin.clone()),
                        ] {
                            if collar_data.indices.is_empty() {
                                continue;
                            }
                            debug_assert!(
                                !collar_data.joints.is_empty()
                                    && collar_data.joints.len() == collar_data.positions.len()
                            );
                            let collar_mesh_h = meshes.add(bevy_mesh_collar(collar_data));
                            let mut spawned = commands.spawn((
                                Mesh3d(collar_mesh_h),
                                collar_skin,
                                Transform::IDENTITY,
                                bevy::camera::visibility::NoFrustumCulling,
                                Piece,
                                MeshMaterial3d(collar_mat.clone()),
                                Searing {
                                    since: None,
                                    duration: cool_duration,
                                },
                            ));
                            if let Some(t) = tag {
                                spawned.insert(t.clone());
                            }
                            let cid = spawned.id();
                            commands.entity(body_root).add_child(cid);
                        }
                    }

                    // Part existing `body_marks` children on this straddling mesh!
                    part_marks(&mut commands, &mut meshes, Some(&pos_skin));
                }
                _ => {
                    // Rigid (non-skinned) mesh — droids, turrets, helmets, rigid armor plates!
                    let wf = sever.cut_root.then(entity_model_frame);
                    let node_mat = Mat4::from_rotation_translation(wf.rotation, wf.translation);
                    let out = match rigid {
                        RigidCut::Keep => continue,
                        RigidCut::Whole(side) => SliceOutput {
                            straddled: false,
                            whole_side: Some(side),
                            ..SliceOutput::default()
                        },
                        RigidCut::ByPlane => slice_mesh(
                            &data,
                            &SliceArgs {
                                plane: sever.plane,
                                skin_matrices: &[node_mat],
                                slot_side: &|_| None,
                                slot_positions: &[],
                                slot_neg_island: &[],
                                slot_pos_island: &[],
                                fallback_slot: (0, 0),
                                open_sheet: is_open_sheet,
                                open_verts: open_verts.as_deref(),
                                allow_pos_slots: None,
                                cut_seed,
                                collar_width: if is_saber && !is_open_sheet {
                                    COLLAR_WIDTH_M
                                } else {
                                    0.0
                                },
                            },
                        ),
                    };
                    let pos_parent_frame = hook_node_idx
                        .and_then(|hi| sever.cut_pose.get(hi).copied())
                        .unwrap_or(Frame::IDENTITY);
                    let rel = pos_parent_frame.inverse().then(entity_model_frame);
                    let pos_t =
                        Transform::from_translation(rel.translation).with_rotation(rel.rotation);
                    let local_t = transforms
                        .get(entity)
                        .map(|(t, _)| *t)
                        .unwrap_or(Transform::IDENTITY);

                    if !out.straddled {
                        let sliced_mat_opt = is_opaque_body.then(|| get_sliced_mat(&mut materials));
                        if out.whole_side == Some(Side::Pos)
                            && let Some(pos_parent) = pos_hook
                        {
                            if node_index.contains_key(&entity) {
                                // `entity` is itself a skeleton bone node (standard for KOTOR
                                // droids): never reparent the bone itself; move its mesh to
                                // a `Piece` child on `pos_parent` and clear `entity`'s mesh.
                                let mut ent_cmd = commands.entity(entity);
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole.clone(),
                                        whole_skin: skin.cloned(),
                                        whole_material: None,
                                        culled: !unculled,
                                    });
                                }
                                let empty = fx
                                    .sever_fx
                                    .empty_mesh
                                    .get_or_insert_with(|| {
                                        meshes.add(bevy_mesh_odyssey(&MeshData::default()))
                                    })
                                    .clone();
                                ent_cmd
                                    .insert((
                                        Mesh3d(empty),
                                        bevy::camera::visibility::NoFrustumCulling,
                                    ))
                                    .remove::<(
                                        Skin,
                                        kjk_game::fixed_bounds::FixedBox,
                                        game_render::shadow_tiles::Baked,
                                        kjk_game::dangly::Dangly,
                                    )>();
                                let pos_mesh_h = if cloth_info.is_some() || dangly.is_some() {
                                    meshes.add(bevy_mesh_odyssey(&data))
                                } else {
                                    saved_whole
                                };
                                let piece_mat =
                                    sliced_mat_opt.unwrap_or_else(|| material.0.clone());
                                let mut spawned = commands.spawn((
                                    Mesh3d(pos_mesh_h),
                                    pos_t,
                                    bevy::camera::visibility::NoFrustumCulling,
                                    Piece,
                                    MeshMaterial3d(piece_mat),
                                ));
                                if let Some(t) = tag {
                                    spawned.insert(t.clone());
                                }
                                let pid = spawned.id();
                                commands.entity(pos_parent).add_child(pid);
                            } else if pos_parent != parent.parent() {
                                let already_rehung =
                                    transforms.get(entity).is_ok_and(|(_, rehung)| rehung);
                                let mut ent_cmd = commands.entity(entity);
                                if let Some(sm) = sliced_mat_opt {
                                    if !parted {
                                        ent_cmd.try_insert(Parted {
                                            whole: saved_whole,
                                            whole_skin: skin.cloned(),
                                            whole_material: Some(material.0.clone()),
                                            culled: !unculled,
                                        });
                                    }
                                    ent_cmd.try_insert(MeshMaterial3d(sm));
                                }
                                ent_cmd.try_insert((ChildOf(pos_parent), pos_t));
                                if !already_rehung {
                                    ent_cmd.try_insert(Rehung(parent.parent(), local_t));
                                }
                            }
                        } else if let Some(sm) = sliced_mat_opt {
                            let mut ent_cmd = commands.entity(entity);
                            if !parted {
                                ent_cmd.try_insert(Parted {
                                    whole: saved_whole,
                                    whole_skin: skin.cloned(),
                                    whole_material: Some(material.0.clone()),
                                    culled: !unculled,
                                });
                            }
                            ent_cmd.try_insert(MeshMaterial3d(sm));
                        }
                        continue;
                    }

                    // Straddling rigid mesh (e.g. Battle Droid torso / Astromech dome / Turret)!
                    // `rigid_cut` cuts a mesh only when its hook node has a `+` sibling.
                    let Some(pos_parent) = pos_hook else {
                        continue;
                    };
                    let sliced_mat = get_sliced_mat(&mut materials);
                    let mut ent_cmd = commands.entity(entity);
                    if !parted {
                        ent_cmd.insert(Parted {
                            whole: saved_whole,
                            whole_skin: skin.cloned(),
                            whole_material: Some(material.0.clone()),
                            culled: !unculled,
                        });
                    }
                    ent_cmd
                        .insert((
                            Mesh3d(meshes.add(bevy_mesh_odyssey_owned(out.neg))),
                            MeshMaterial3d(sliced_mat.clone()),
                            bevy::camera::visibility::NoFrustumCulling,
                        ))
                        .remove::<(
                            Skin,
                            kjk_game::fixed_bounds::FixedBox,
                            game_render::shadow_tiles::Baked,
                            kjk_game::dangly::Dangly,
                        )>();

                    if !out.pos.indices.is_empty() {
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_odyssey_owned(out.pos))),
                            pos_t,
                            bevy::camera::visibility::NoFrustumCulling,
                            Piece,
                            MeshMaterial3d(sliced_mat),
                        ));
                        if let Some(t) = tag {
                            spawned.insert(t.clone());
                        }
                        let pid = spawned.id();
                        commands.entity(pos_parent).add_child(pid);
                    }

                    for (cap_data, cap_parent, cap_t, is_pos) in [
                        (out.neg_cap, entity, Transform::IDENTITY, false),
                        (out.pos_cap, pos_parent, pos_t, true),
                    ] {
                        if cap_data.indices.is_empty() {
                            continue;
                        }
                        if !is_pos && cap_data.area > best_area {
                            best_area = cap_data.area;
                            cut_centroid = cap_data.centroid;
                            cut_chord = cap_data.chord;
                            neg_anchor_node = Some(cap_parent);
                        }
                        if is_pos && pos_anchor_node.is_none() {
                            pos_anchor_node = Some(cap_parent);
                        }
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_cap(cap_data))),
                            cap_t,
                            bevy::camera::visibility::NoFrustumCulling,
                            Piece,
                            WoundCap,
                            MeshMaterial3d(cap_mat_handle.clone()),
                        ));
                        if is_saber {
                            spawned.insert(Searing {
                                since: None,
                                duration: cool_duration,
                            });
                        }
                        if let Some(t) = tag {
                            spawned.insert(t.clone());
                        }
                        let cid = spawned.id();
                        commands.entity(cap_parent).add_child(cid);
                    }

                    if let Some(collar_mat) = collar_mat_handle.as_ref() {
                        for (collar_data, collar_parent, collar_t) in [
                            (out.neg_collar, entity, Transform::IDENTITY),
                            (out.pos_collar, pos_parent, pos_t),
                        ] {
                            if collar_data.indices.is_empty() {
                                continue;
                            }
                            let collar_mesh_h = meshes.add(bevy_mesh_collar(collar_data));
                            let mut spawned = commands.spawn((
                                Mesh3d(collar_mesh_h),
                                collar_t,
                                bevy::camera::visibility::NoFrustumCulling,
                                Piece,
                                MeshMaterial3d(collar_mat.clone()),
                                Searing {
                                    since: None,
                                    duration: cool_duration,
                                },
                            ));
                            if let Some(t) = tag {
                                spawned.insert(t.clone());
                            }
                            let cid = spawned.id();
                            commands.entity(collar_parent).add_child(cid);
                        }
                    }
                }
            }
        }

        if unposed.get() {
            warn!(
                victim = sever.victim.0,
                "a piece cut off this body is skinned to a bone that does not move with it"
            );
        }

        // 6. Visceral Impact Package (Sparks, Flash, Dynamic Lights, Smoke, Audio, Hit-Stop, Punch)!
        let chord = cut_chord.unwrap_or_else(|| {
            let half = sever.blade_axis.try_normalize().unwrap_or(Vec3::X) * 0.16;
            [cut_centroid - half, cut_centroid + half]
        });
        let seed = roll(sever.victim, sever.hit_tick, 13);

        if is_saber {
            // 4-tier ballistic spark shower, bouncing floor embers, radial flash & horizontal glint!
            fx.sever_fx.emit_cut(
                chord,
                sever.plane.normal,
                sever.swing_vel,
                sever.doll.template.material,
                sever.floor_z,
                seed,
            );

            // Fast contact flash point light (`blaster_view::BlasterShots::pulses`, 105 ms);
            // persistent warm stump lighting follows each severed cap via `Smoulders::lights`.
            if let Some(blasters) = fx.blasters.as_deref_mut() {
                let is_metal = sever.doll.template.material == Material::Metal;
                blasters.pulses.push(Pulse {
                    at: cut_centroid,
                    colour: if is_metal {
                        Vec3::new(0.88, 0.94, 1.0)
                    } else {
                        Vec3::new(1.0, 0.72, 0.34)
                    },
                    strength: 3.2,
                    radius: 3.0,
                    ms: sever.ms,
                    lasts: 105.0,
                });
            }

            // Restrained translucent wisps (starting 320 ms post-impact so the cut stays crisp)
            // + persistent warm amber point lights riding 4.5 cm outward on each severed cap.
            let area_scale = (best_area / 0.045).sqrt().clamp(0.45, 1.25);
            for (anchor_opt, cap_normal) in [
                (neg_anchor_node, sever.plane.normal),
                (pos_anchor_node, -sever.plane.normal),
            ] {
                let Some(anchor) = anchor_opt else {
                    continue;
                };
                let inv_node = visited_nodes
                    .get(&anchor)
                    .map(|af| sever.cut_root.then(*af).inverse());
                let local_game = inv_node.map_or(Vec3::ZERO, |inv| inv.point(cut_centroid));
                let local_offset = inv_node.map_or(Vec3::ZERO, |inv| {
                    inv.point(cut_centroid + cap_normal * 0.045)
                });
                fx.smoulders.wisps.push(Smoulder {
                    node: anchor,
                    local: local_game,
                    next_ms: sever.ms + 320.0,
                    until_ms: sever.ms + SMOULDER_MS,
                });
                if best_area >= 0.004 {
                    if fx.smoulders.lights.len() >= MAX_STUMP_LIGHTS {
                        fx.smoulders.lights.remove(0);
                    }
                    fx.smoulders.lights.push(StumpLight {
                        node: anchor,
                        local_offset,
                        since_ms: sever.ms,
                        area_scale,
                    });
                }
            }

            // Droid intermittent sparking stump (3–5 s of random 0.3–1.2 s electric sputters!).
            if sever.doll.template.material == Material::Metal
                && let Some(stump_ent) = neg_anchor_node.or(nodes.first().copied())
            {
                let local_game = visited_nodes.get(&stump_ent).map_or(Vec3::ZERO, |af| {
                    sever.cut_root.then(*af).inverse().point(cut_centroid)
                });
                let dur_frac = ((seed >> 24) & 0xff) as f64 / 255.0;
                fx.sever_fx.droid_sparkers.push(DroidSparker {
                    node: stump_ent,
                    local: local_game,
                    floor_z: sever.floor_z,
                    next_ms: sever.ms + 280.0,
                    until_ms: sever.ms + 3000.0 + dur_frac * 2000.0,
                    seed,
                });
            }
        }

        // Layered impact audio (`sound::Cues`, at `now` in units; never duplicates `saberhit`
        // and never reuses `saberbounce`!).
        if let Some(cues) = fx.cues.as_deref_mut() {
            let at_units = cut_centroid / asset_ja::UNIT;
            let pitch_jitter = 0.92 + (((seed >> 16) & 0xff) as f64 / 255.0) * 0.14;
            let heavy_pitch = if sever.heavy_bisection { 0.88 } else { 1.0 };

            // Layer 1: Mono procedural cleave thump (throttled across multi-kill sweeps).
            if sever.ms - fx.sever_fx.last_thump_ms >= THUMP_COOLDOWN_MS {
                fx.sever_fx.last_thump_ms = sever.ms;
                let clip_name = match (sever.edge, sever.doll.template.material) {
                    (Edge::Saber, Material::Flesh) => CLIP_SABER_FLESH,
                    (Edge::Saber, Material::Metal) => CLIP_SABER_METAL,
                    (Edge::Blade, _) => CLIP_BLADE_FLESH,
                };
                let mut thump = Cue::at(clip_name.to_string(), at_units, sever.ms as f32);
                thump.gain = if sever.heavy_bisection { 1.15 } else { 0.90 };
                thump.rate = pitch_jitter * heavy_pitch;
                cues.0.push(thump);
            }

            // Layer 2: Recorded JA plasma sear (`saberhitwall1–3.wav`) for saber cuts.
            if is_saber {
                let sear_idx = (seed as usize) % SEAR_SOUNDS.len();
                let mut sear =
                    Cue::at(SEAR_SOUNDS[sear_idx].to_string(), at_units, sever.ms as f32);
                sear.gain = if sever.doll.template.material == Material::Metal {
                    0.85
                } else {
                    0.68
                };
                sear.rate = if sever.doll.template.material == Material::Metal {
                    0.82 * pitch_jitter
                } else {
                    1.14 * pitch_jitter
                };
                cues.0.push(sear);
            }
        }

        // Selective hit-stop (torso/waist bisection, decapitation, multi-kill, or last enemy).
        if sever.wants_hitstop
            && let Some(slow_req) = fx.slow_req.as_deref_mut()
        {
            let dur = slow_req
                .duration_s
                .map_or(sever.hitstop_s, |cur| cur.max(sever.hitstop_s));
            slow_req.duration_s = Some(dur);
        }

        // Crisp real-time directional camera punch (player-delivered cuts, gated by option).
        let shake_on = fx.duel_opts.as_deref().is_none_or(|o| o.camera_shake);
        if sever.own_player && shake_on {
            fx.punch.trigger(
                sever.swing_vel,
                sever.heavy_bisection,
                fx.real_time.elapsed_secs_f64(),
            );
        }

        let elapsed_ms = cut_started.elapsed().as_secs_f64() * 1000.0;
        stats.cut_ms_total += elapsed_ms;
        stats.cut_ms_max = stats.cut_ms_max.max(elapsed_ms);
    }

    if facts.wanted() {
        facts.0.insert(
            "severing".into(),
            serde_json::json!({
                "cuts": stats.cuts,
                "marks_parted": stats.marks_parted,
                "cut_ms_total": (stats.cut_ms_total * 100.0).round() / 100.0,
                "cut_ms_max": (stats.cut_ms_max * 100.0).round() / 100.0,
            }),
        );
    }
}

/// Emits restrained smouldering wisps and persistent warm amber point lights
/// tracking each severed glowing stump cap (`BlasterShots::steady`).
pub fn smoulder(
    presented: Res<kjk_game::sim_host::PresentedSnapshot>,
    mut smoulders: ResMut<Smoulders>,
    mut bursts: Option<ResMut<kjk_game::fight_effects::Bursts>>,
    mut blasters: Option<ResMut<BlasterShots>>,
    origin: Option<Res<kjk_game::scene::RenderOrigin>>,
    globals: Query<&GlobalTransform>,
) {
    let now = kjk_game::sim_host::view_ms(&presented.0);
    let origin_ref = origin.as_deref();
    if let Some(bursts) = bursts.as_deref_mut() {
        smoulders.wisps.retain_mut(|wound| {
            let Ok(node) = globals.get(wound.node) else {
                return false;
            };
            let at = kjk_game::scene::to_game_world(node.transform_point(wound.local), origin_ref)
                / collision::UNIT;
            while wound.next_ms <= now.min(wound.until_ms) {
                bursts.0.push(kjk_game::fight_effects::Burst {
                    effect: SMOULDER,
                    at,
                    normal: Vec3::Z,
                    ms: wound.next_ms as f32,
                    times: 1,
                    axis: None,
                });
                wound.next_ms += WISP_MS;
            }
            wound.next_ms <= wound.until_ms
        });
    }

    if let Some(blasters) = blasters.as_deref_mut() {
        let smoothstep = |e0: f32, e1: f32, x: f32| -> f32 {
            let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        smoulders.lights.retain(|light| {
            let age_s = ((now - light.since_ms) / 1000.0) as f32;
            if age_s < 0.0 || age_s >= STUMP_LIGHT_S {
                return false;
            }
            let Ok(node) = globals.get(light.node) else {
                return false;
            };
            let pos_bevy = node.transform_point(light.local_offset);
            let fresh = (-age_s * 2.4).exp();
            let main_cool = 1.0 - 0.88 * smoothstep(3.0, 12.0, age_s);
            let tail_out = 1.0 - smoothstep(12.0, STUMP_LIGHT_S, age_s);
            let cooling = main_cool * tail_out;
            let strength = (0.58 + 1.15 * fresh) * light.area_scale * cooling;
            if strength <= 0.01 {
                return false;
            }
            let radius = 0.85 + 0.50 * fresh;
            let colour = Vec3::new(1.0, 0.25 + 0.16 * fresh, 0.02 + 0.06 * fresh);
            blasters.steady.push(GpuLight {
                position_radius: pos_bevy.extend(radius),
                color_multiplier: colour.extend(strength),
                kind: fight_kind(false),
                ..Default::default()
            });
            true
        });
    }
}

/// Advances elapsed cut age (`params.uv_offset.x = age_s`) on both seared
/// `wound_cap` caps and exterior `wound_collar` molten wraps synchronously
/// in sim/view time, removing `Searing` once fully cooled (0.00 ms CPU at rest).
#[allow(clippy::too_many_arguments)]
pub fn cool(
    presented: Option<Res<kjk_game::sim_host::PresentedSnapshot>>,
    time: Res<Time>,
    held: Res<console::AnimationTime>,
    mut caps: ResMut<Assets<OdysseyMaterial>>,
    mut searing: Query<(Entity, &mut Searing, &MeshMaterial3d<OdysseyMaterial>)>,
    mut commands: Commands,
) {
    // Advance cooling in sim/view time so slow-motion, hit-stop, and captures
    // keep the exact physical glow-to-char timing.
    let now = presented
        .as_deref()
        .map(|p| (kjk_game::sim_host::view_ms(&p.0) / 1000.0) as f32)
        .unwrap_or_else(|| kjk_game::scene::animation_seconds(&time, &held));
    let mut updated: BTreeMap<AssetId<OdysseyMaterial>, (f32, f32)> = BTreeMap::new();
    for (entity, mut searing, material) in &mut searing {
        let since = *searing.since.get_or_insert(now);
        let age_s = (now - since).clamp(0.0, searing.duration);
        updated
            .entry(material.0.id())
            .and_modify(|(a, dur)| {
                if age_s < *a {
                    *a = age_s;
                    *dur = searing.duration;
                }
            })
            .or_insert((age_s, searing.duration));
        if age_s >= searing.duration {
            commands.entity(entity).try_remove::<Searing>();
        }
    }
    for (id, (age_s, duration)) in updated {
        // Keep full frame-rate smoothness during the steep initial exponential
        // glow drop (`< 0.6 s`), then quantize updates during the slower char
        // cooldown so Bevy does not re-extract every seared material at 150+ FPS.
        let min_step = if age_s < 0.6 {
            0.0
        } else if age_s < 3.0 {
            0.04
        } else {
            0.10
        };
        if min_step > 0.0
            && let Some(mat) = caps.get(id)
            && (mat.params.uv_offset.x - age_s).abs() < min_step
            && age_s < duration - 0.01
        {
            continue;
        }
        if let Some(mut mat) = caps.get_mut(id) {
            mat.params.uv_offset.x = age_s;
        }
    }
}

/// The cuts' part of the return to the main menu: every piece despawned,
/// and the cuts, their smoke and the rebound weapons forgotten.
pub(crate) fn uninstall(world: &mut World) {
    let rehung: Vec<(Entity, Entity, Transform)> = world
        .query::<(Entity, &Rehung)>()
        .iter(world)
        .map(|(model, &Rehung(hook, hung))| (model, hook, hung))
        .collect();
    for (model, hook, hung) in rehung {
        let hook_alive = world.entities().contains(hook);
        if let Ok(mut entity) = world.get_entity_mut(model) {
            if hook_alive {
                entity.insert((ChildOf(hook), hung));
            }
            entity.remove::<Rehung>();
        }
    }
    let pieces: Vec<Entity> = world
        .query_filtered::<Entity, With<Piece>>()
        .iter(world)
        .collect();
    for entity in pieces {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    if let Some(mut r) = world.get_resource_mut::<Cuts>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Smoulders>() {
        *r = Default::default();
    }
    if let Some(mut r) = world.get_resource_mut::<SeverFx>() {
        r.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<DismemberPunch>() {
        r.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<ReboundWeapons>() {
        *r = Default::default();
    }
}

/// When the world starts over (`SceneSwap`), undoes every cut made in it:
/// drops queued cuts, restores rehung sub-models (before despawning `Piece`
/// sibling bones that hold them as children), restores parted meshes & skins,
/// despawns all spawned `Piece` entities (sibling bones, `+` meshes, caps,
/// collars), restores rebound weapons, and clears smoke/FX.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn uncut(
    entities: &bevy::ecs::entity::Entities,
    swap: Option<Res<kjk_game::sim_host::SceneSwap>>,
    mut seen: Local<Option<u32>>,
    (mut cuts, mut smoulders, mut fx, mut punch, mut rebound): (
        ResMut<Cuts>,
        ResMut<Smoulders>,
        ResMut<SeverFx>,
        ResMut<DismemberPunch>,
        ResMut<ReboundWeapons>,
    ),
    mut view: Option<ResMut<kjk_game::play_view::View>>,
    parted: Query<(Entity, &Parted)>,
    pieces: Query<Entity, With<Piece>>,
    rehung: Query<(Entity, &Rehung)>,
    mut commands: Commands,
) {
    let generation = swap.map(|swap| swap.generation);
    if *seen == generation {
        return;
    }
    *seen = generation;
    cuts.0.clear();
    smoulders.wisps.clear();
    smoulders.lights.clear();
    fx.clear();
    punch.clear();
    if let Some(view) = view.as_deref_mut() {
        for (id, old_node, new_node) in rebound.0.drain(..) {
            view.cast.rebind_weapon_node(id, new_node, old_node);
        }
    } else {
        rebound.0.clear();
    }
    // Reparent rehung sub-models off `+`-side `Piece` sibling bones *before*
    // despawning `Piece` entities, otherwise Bevy recursively despawns the
    // rehung model with its `Piece` parent and the subsequent `insert` panics.
    for (model, &Rehung(hook, hung)) in &rehung {
        let mut model_cmd = commands.entity(model);
        if entities.contains_spawned(hook) {
            model_cmd.try_insert((ChildOf(hook), hung));
        }
        model_cmd.try_remove::<Rehung>();
    }
    for (entity, parted) in &parted {
        let mut body = commands.entity(entity);
        body.try_insert(Mesh3d(parted.whole.clone()))
            .try_remove::<Parted>()
            .try_remove::<game_render::mesh_shapes::HeldMesh>();
        if let Some(skin) = &parted.whole_skin {
            body.try_insert(skin.clone());
        }
        if let Some(mat) = &parted.whole_material {
            body.try_insert(MeshMaterial3d(mat.clone()));
        }
        if parted.culled {
            body.try_remove::<bevy::camera::visibility::NoFrustumCulling>();
            if parted.whole_skin.is_some() {
                kjk_game::fixed_bounds::follow_bones_for_good(&mut body);
            }
        }
    }
    for piece in &pieces {
        commands.entity(piece).try_despawn();
    }
}

/// `kjk sim probes`' group for planar dismemberment lifecycle (`severing`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        (
            "uncut restores rehung heads, transforms, and parted meshes before despawning Piece parents on SceneSwap",
            uncut_rehung_probe(),
        ),
        (
            "uncut handles a Rehung model whose original hook was already despawned",
            uncut_dead_hook_probe(),
        ),
        (
            "apply safely skips a queued cut whose body_root was already despawned",
            apply_dead_body_probe(),
        ),
    ]
}

/// Reproduces a module transition (`SceneSwap`) after a decapitation / rigid
/// detach where a `Rehung` model is a child of a `Piece` sibling bone (and a
/// `Parted` mesh was temporarily held aside).
#[cfg(feature = "probes")]
fn uncut_rehung_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Cuts>();
    world.init_resource::<Smoulders>();
    world.init_resource::<SeverFx>();
    world.init_resource::<DismemberPunch>();
    world.init_resource::<ReboundWeapons>();
    world.init_resource::<Assets<Mesh>>();
    world.insert_resource(kjk_game::sim_host::SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level: sim::Level::arena(),
        scene: true,
        resolver: None,
        step: None,
    });

    let whole_mesh = world.resource_mut::<Assets<Mesh>>().add(Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    ));
    let saved_t = Transform::from_xyz(0.25, -0.5, 1.25);
    let body_root = world.spawn(Transform::IDENTITY).id();
    let orig_hook = world.spawn((Transform::IDENTITY, ChildOf(body_root))).id();
    let pos_hook = world
        .spawn((Transform::IDENTITY, Piece, ChildOf(body_root)))
        .id();
    let nested_piece = world
        .spawn((Transform::IDENTITY, Piece, ChildOf(pos_hook)))
        .id();
    let head_model = world
        .spawn((
            Transform::from_translation(Vec3::Y),
            ChildOf(pos_hook),
            Rehung(orig_hook, saved_t),
        ))
        .id();
    let parted_body = world
        .spawn((
            Transform::IDENTITY,
            ChildOf(body_root),
            Parted {
                whole: whole_mesh.clone(),
                whole_skin: None,
                whole_material: None,
                culled: true,
            },
            bevy::camera::visibility::NoFrustumCulling,
        ))
        .id();

    let system = world.register_system(uncut);
    world
        .run_system(system)
        .map_err(|e| format!("uncut failed: {e}"))?;

    if world.get_entity(pos_hook).is_ok() || world.get_entity(nested_piece).is_ok() {
        return Err("Piece entities survived uncut".into());
    }
    let parent = world
        .get::<ChildOf>(head_model)
        .map(|c| c.parent())
        .ok_or_else(|| "rehung head_model was despawned or lost ChildOf".to_string())?;
    if parent != orig_hook {
        return Err(format!(
            "expected head_model under {orig_hook}, got {parent}"
        ));
    }
    if world.get::<Transform>(head_model) != Some(&saved_t) {
        return Err(format!(
            "expected head_model transform {saved_t:?}, got {:?}",
            world.get::<Transform>(head_model)
        ));
    }
    if world.get::<Rehung>(head_model).is_some() {
        return Err("Rehung component was not removed".into());
    }
    if world
        .get::<Mesh3d>(parted_body)
        .is_none_or(|m| m.0 != whole_mesh)
        || world.get::<Parted>(parted_body).is_some()
        || world
            .get::<bevy::camera::visibility::NoFrustumCulling>(parted_body)
            .is_some()
    {
        return Err(
            "Parted entity failed to restore whole mesh or drop Parted/NoFrustumCulling".into(),
        );
    }
    Ok(format!(
        "head_model rehung back to {orig_hook} with saved transform, parted mesh restored, pieces despawned"
    ))
}

/// Verifies `apply` safely skips a queued cut whose `body_root` was despawned
/// before `apply` ran.
#[cfg(feature = "probes")]
fn apply_dead_body_probe() -> Result<String, String> {
    use std::sync::Arc;

    let nodes = [
        ragdoll::Node {
            name: "l".into(),
            parent: None,
            rest: Frame::new(Vec3::new(-0.1, 0.0, 1.0), Quat::IDENTITY),
        },
        ragdoll::Node {
            name: "r".into(),
            parent: Some(0),
            rest: Frame::new(Vec3::new(0.1, 0.0, 1.0), Quat::IDENTITY),
        },
    ];
    let plan = ragdoll::Plan {
        parts: &[],
        mass: 1.0,
        hips: ("l", "r"),
        stand_ins: &[],
    };
    let skeleton = ragdoll::Skeleton {
        nodes: &nodes,
        skin: &[],
    };
    let template = Arc::new(
        ragdoll::Template::fit(&plan, &skeleton)
            .map_err(|e| format!("minimal ragdoll template failed: {e}"))?,
    );
    let doll = Arc::new(Doll {
        template,
        rest: Arc::from([
            (None, Vec3::ZERO, Quat::IDENTITY),
            (Some(0), Vec3::ZERO, Quat::IDENTITY),
        ]),
    });

    let mut world = World::new();
    world.init_resource::<Cuts>();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<Image>>();
    world.init_resource::<SeverFx>();
    world.init_resource::<Smoulders>();
    world.init_resource::<DismemberPunch>();
    world.init_resource::<ReboundWeapons>();
    world.init_resource::<Time<Real>>();
    world.init_resource::<console::DumpFacts>();

    let dead_root = world.spawn(Transform::IDENTITY).id();
    world.entity_mut(dead_root).despawn();

    let sever = Sever {
        victim: SimId(1),
        doll,
        plane: SlicePlane {
            point: Vec3::Z,
            normal: Vec3::Z,
        },
        blade_axis: Vec3::X,
        swing_vel: Vec3::Y,
        edge: Edge::Saber,
        cut_root: Frame::IDENTITY,
        cut_pose: vec![Frame::IDENTITY; 2],
        slice_result: ragdoll::SliceResult {
            part_split: Vec::new(),
            part_bodies: Vec::new(),
            rider_bodies: Vec::new(),
            separated_pelvis_from_chest: false,
            heavy_bisection: false,
            pos_islands: 0,
            body_islands: Vec::new(),
        },
        part_mask: None,
        post_body_frames: Vec::new(),
        post_rider_frames: Vec::new(),
        floor_z: 0.0,
        hit_tick: 1,
        ms: 0.0,
        own_player: false,
        wants_hitstop: false,
        hitstop_s: 0.0,
        heavy_bisection: false,
    };
    world
        .resource_mut::<Cuts>()
        .0
        .push((dead_root, Vec::new(), sever));

    let system = world.register_system(apply);
    world
        .run_system(system)
        .map_err(|e| format!("apply failed on dead body_root: {e}"))?;
    if !world.resource::<Cuts>().0.is_empty() {
        return Err("queued cut for dead body_root was not drained".into());
    }
    let pieces = world
        .query_filtered::<Entity, With<Piece>>()
        .iter(&world)
        .count();
    if pieces != 0 {
        return Err(format!(
            "dead body_root cut spawned {pieces} Piece entities"
        ));
    }
    Ok("apply cleanly drained and skipped dead body_root cut".into())
}

/// Verifies `uncut` does not panic when a `Rehung` model's saved original
/// hook entity was already despawned before `SceneSwap`.
#[cfg(feature = "probes")]
fn uncut_dead_hook_probe() -> Result<String, String> {
    let mut world = World::new();
    world.init_resource::<Cuts>();
    world.init_resource::<Smoulders>();
    world.init_resource::<SeverFx>();
    world.init_resource::<DismemberPunch>();
    world.init_resource::<ReboundWeapons>();
    world.insert_resource(kjk_game::sim_host::SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level: sim::Level::arena(),
        scene: true,
        resolver: None,
        step: None,
    });

    let dead_hook = world.spawn(Transform::IDENTITY).id();
    world.entity_mut(dead_hook).despawn();
    let pos_hook = world.spawn((Transform::IDENTITY, Piece)).id();
    let head_model = world
        .spawn((
            Transform::IDENTITY,
            ChildOf(pos_hook),
            Rehung(dead_hook, Transform::IDENTITY),
        ))
        .id();

    let system = world.register_system(uncut);
    world
        .run_system(system)
        .map_err(|e| format!("uncut failed with dead hook: {e}"))?;

    if world.get_entity(pos_hook).is_ok() || world.get_entity(head_model).is_ok() {
        return Err("orphaned Piece and child head_model should both be despawned".into());
    }
    Ok("dead hook handled cleanly without panic".into())
}
