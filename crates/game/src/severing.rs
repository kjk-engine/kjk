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
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::mesh::skinning::{SkinnedMesh as Skin, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use ragdoll::slice::{CapMesh, CollarMesh, MeshData, Side, SliceArgs, SlicePlane, slice_mesh};
use ragdoll::{Frame, Material, PartSplit, SliceResult};
use sim::SimId;
use sim::combat::fighter::Event;
use sim::combat::sheet::damage_types;
use sim::combat::{Delivery, Sheet};

use crate::blaster_view::{BlasterShots, Pulse};
use crate::material::OdysseyMaterial;
use crate::ragdolls::Doll;
use crate::sever_fx::{
    CLIP_BLADE_FLESH, CLIP_SABER_FLESH, CLIP_SABER_METAL, DismemberPunch, DroidSparker,
    SEAR_SOUNDS, SeverFx,
};
use crate::sim_host::DismemberSlowRequest;
use crate::sound::{Cue, Cues};

/// Maximum planar cuts processed per frame (multi-kill spike guard).
const MAX_CUTS_PER_FRAME: usize = 3;
/// How long a seared flesh cut glows before it is a cool burn (s).
const COOLING_FLESH_S: f32 = 1.65;
/// How long a seared droid metal cut glows before cooling (s).
const COOLING_METAL_S: f32 = 1.85;
/// Exterior scorch collar width (m) along the cut edge for `body_marks`.
const COLLAR_WIDTH_M: f32 = 0.032;
/// Minimum ms between full sub-bass thump layers during multi-kill sweeps.
const THUMP_COOLDOWN_MS: f64 = 80.0;

/// JA particle effects requested by severing (`combat_fx`).
const PUFF: &str = "saber/saber_cut";
const SMOULDER: &str = "volumetric/black_smoke";
const WISP_MS: f64 = 130.0;
const SMOULDER_MS: f64 = 1100.0;
pub const EFFECTS: [&str; 2] = [PUFF, SMOULDER];

/// A saber's wound smouldering: a point on a node (its own space, Bevy's),
/// the next wisp and the last (the view's ms).
pub struct Smoulder {
    node: Entity,
    local: Vec3,
    next_ms: f64,
    until_ms: f64,
}

/// The wounds smouldering.
#[derive(Resource, Default)]
pub struct Smoulders(Vec<Smoulder>);

/// What cut: a lightsaber, seared and smoking, or a blade's edge (a sword,
/// a vibroblade), raw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Saber,
    Blade,
}

/// The edge a killing `hit` struck with, if one that cuts.
pub fn edge(hit: &Event, striker: Option<&Sheet>) -> Option<Edge> {
    let edged = damage_types::SLASHING | damage_types::PIERCING;
    match hit.weapon? {
        Delivery::Saber(_) => Some(Edge::Saber),
        Delivery::Melee => striker?
            .weapons
            .iter()
            .flatten()
            .any(|w| w.delivery == Delivery::Melee && w.damage_types & edged != 0)
            .then_some(Edge::Blade),
        _ => None,
    }
}

/// Deterministic roll in `0..100` from character id and hit tick.
pub fn roll_percent(id: SimId, tick: u64, salt: u64) -> u64 {
    roll(id, tick, salt) % 100
}

fn roll(id: SimId, tick: u64, salt: u64) -> u64 {
    crate::view_rng::mix64(
        u64::from(id.0)
            .wrapping_mul(crate::view_rng::GOLDEN_64)
            .wrapping_add(tick.wrapping_mul(0xD1B5_4A32_D192_ED03))
            .wrapping_add(salt),
    )
}

/// A planar dismemberment queued from `ragdolls::update` for `severing::apply`.
pub struct Sever {
    pub victim: SimId,
    pub doll: Arc<Doll>,
    pub plane: SlicePlane,
    pub blade_axis: Vec3,
    pub swing_vel: Vec3,
    pub edge: Edge,
    /// Pre-step Game Z-up body root and model-space node poses (exact pose at cut).
    pub cut_root: Frame,
    pub cut_pose: Vec<Frame>,
    /// Dual-half ragdoll partition returned by `ragdoll::World::slice`.
    pub slice_result: SliceResult,
    /// Optional part allow-list for scoped cuts (e.g. vibroblade limb/head-only
    /// dismemberment); `None` means full-body planar dismemberment (lightsabers).
    pub part_mask: Option<Vec<bool>>,
    /// Post-step world frames of all live bodies (`(orig_part, side, frame)`)
    /// so `+`-side sibling bones initialize on frame 0 with zero snap.
    pub post_body_frames: Vec<(usize, Side, Frame)>,
    /// Post-step world frames of template riders (`(orig_part, side, frame)`).
    pub post_rider_frames: Vec<(usize, Side, Frame)>,
    pub floor_z: f32,
    pub hit_tick: u64,
    pub ms: f64,
    pub own_player: bool,
    pub wants_hitstop: bool,
    pub hitstop_s: f64,
    pub heavy_bisection: bool,
}

/// A cut the scene owes: `(body_root, body_nodes, sever)`.
pub type Owed = (Entity, Vec<Entity>, Sever);

/// The cuts the scene owes.
#[derive(Resource, Default)]
pub struct Cuts(pub Vec<Owed>);

/// System set marking completion of `severing::apply` (ordered before
/// `going_view::fade`, `stealth_view::cloaks`, `holo_view::draw`, and
/// `TransformSystems::Propagate`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Severed;

/// A wound's cap: a cut never parts one again.
#[derive(Component)]
pub struct WoundCap;

/// A seared cap cooling: since when (animation s, from its first frame),
/// cooling duration, and shader material handle.
#[derive(Component)]
pub struct Searing {
    since: Option<f32>,
    duration: f32,
}

/// An additive scorch-collar glow layer cooling rapidly to red then black
/// before despawning (leaving only the permanent dark charred burn ring).
#[derive(Component)]
pub struct SearingCollar {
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
fn bevy_mesh_odyssey(data: &MeshData) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    // POSITION must be inserted FIRST (byte offset 0 required by `ray_structures`).
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions.clone());
    if data.normals.len() == data.positions.len() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals.clone());
    }
    if data.uvs.len() == data.positions.len() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs.clone());
    }
    if data.uvs1.len() == data.positions.len() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, data.uvs1.clone());
    }
    if data.colors.len() == data.positions.len() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, data.colors.clone());
    }
    if data.is_skinned() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(data.joints.clone()),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, data.weights.clone());
    }
    mesh.insert_indices(Indices::U32(data.indices.clone()));
    mesh
}

fn bevy_mesh_cap(cap: &CapMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, cap.positions.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, cap.normals.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, cap.uvs.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, cap.colors.clone());
    if !cap.joints.is_empty() && cap.joints.len() == cap.positions.len() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(cap.joints.clone()),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, cap.weights.clone());
    }
    mesh.insert_indices(Indices::U32(cap.indices.clone()));
    mesh
}

fn bevy_mesh_collar(collar: &CollarMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, collar.positions.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, collar.normals.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, collar.uvs.clone());
    if !collar.joints.is_empty() && collar.joints.len() == collar.positions.len() {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(collar.joints.clone()),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, collar.weights.clone());
    }
    mesh.insert_indices(Indices::U32(collar.indices.clone()));
    mesh
}

/// Re-filters skinning weights on a whole-`side` mesh (which didn't straddle
/// the cut plane) so no vertex retains a weight to an opposite-side bone or a
/// different disconnected physics island on `side` (evaluated per spatial
/// connected component so two separate limbs in one mesh follow their own
/// island while touching cloth/trousers never stretch).
/// Returns `true` if any vertex position/normal/skinning weight was rewritten.
fn filter_whole_side_skin(
    data: &mut MeshData,
    side: Side,
    slot_sides: &[Option<Side>],
    slot_side_islands: &[u8],
    slot_positions: &[Vec3],
    skin_mats: &[Mat4],
    fallback: u16,
) -> bool {
    let n_verts = data.positions.len();
    if n_verts == 0 || !data.is_skinned() {
        return false;
    }
    let other_side = match side {
        Side::Neg => Side::Pos,
        Side::Pos => Side::Neg,
    };
    let eval_world = |data: &MeshData, vi: usize| -> (Vec3, Vec3) {
        let p0 = Vec3::from_array(data.positions[vi]);
        let n0 = data
            .normals
            .get(vi)
            .copied()
            .map_or(Vec3::Z, Vec3::from_array);
        let mut m = Mat4::ZERO;
        let mut wsum = 0.0f32;
        for k in 0..4 {
            let w = data.weights[vi][k];
            if w > 0.0
                && let Some(&jm) = skin_mats.get(usize::from(data.joints[vi][k]))
            {
                m += jm * w;
                wsum += w;
            }
        }
        if wsum > 1.0e-5 {
            m *= 1.0 / wsum;
        } else {
            m = Mat4::IDENTITY;
        }
        (
            m.transform_point3(p0),
            (Mat3::from_mat4(m) * n0).normalize_or_zero(),
        )
    };

    // Determine whether `side` has >= 2 distinct physics islands.
    let mut first_isl = 0u8;
    let mut multi_isl = false;
    for &isl in slot_side_islands {
        if isl > 0 {
            if first_isl == 0 {
                first_isl = isl;
            } else if isl != first_isl {
                multi_isl = true;
                break;
            }
        }
    }

    // Per-vertex target island (0 when single-island).
    let mut vert_target_isl = vec![0u8; n_verts];
    if multi_isl && data.indices.len() >= 3 {
        let mut posed = Vec::with_capacity(n_verts);
        for vi in 0..n_verts {
            posed.push(eval_world(data, vi).0);
        }
        let mut spatial_id: HashMap<(i32, i32, i32), usize> = HashMap::new();
        let mut parent: Vec<usize> = Vec::new();
        let find = |parent: &mut Vec<usize>, mut x: usize| -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        };
        let mut v_node = vec![0usize; n_verts];
        for vi in 0..n_verts {
            let p = posed[vi];
            let key = (
                (p.x * 500.0).round() as i32,
                (p.y * 500.0).round() as i32,
                (p.z * 500.0).round() as i32,
            );
            v_node[vi] = *spatial_id.entry(key).or_insert_with(|| {
                let id = parent.len();
                parent.push(id);
                id
            });
        }
        for tri in data.indices.as_chunks::<3>().0 {
            let r0 = find(&mut parent, v_node[tri[0] as usize]);
            let r1 = find(&mut parent, v_node[tri[1] as usize]);
            let r2 = find(&mut parent, v_node[tri[2] as usize]);
            if r1 != r0 {
                parent[r1] = r0;
            }
            if r2 != r0 {
                parent[r2] = r0;
            }
        }
        let mut comp_scores: HashMap<usize, HashMap<u8, f32>> = HashMap::new();
        let mut comp_cent: HashMap<usize, (Vec3, usize)> = HashMap::new();
        for vi in 0..n_verts {
            let r = find(&mut parent, v_node[vi]);
            let scores = comp_scores.entry(r).or_default();
            let c = comp_cent.entry(r).or_insert((Vec3::ZERO, 0));
            c.0 += posed[vi];
            c.1 += 1;
            for k in 0..4 {
                let w = data.weights[vi][k];
                if w > 0.0
                    && let Some(&isl) = slot_side_islands.get(usize::from(data.joints[vi][k]))
                    && isl > 0
                {
                    *scores.entry(isl).or_insert(0.0) += w;
                }
            }
        }
        let mut comp_isl: HashMap<usize, u8> = HashMap::new();
        for (&r, scores) in &comp_scores {
            let chosen = scores
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(&isl, _)| isl)
                .unwrap_or_else(|| {
                    let (sum_p, cnt) = comp_cent[&r];
                    let c = sum_p / cnt.max(1) as f32;
                    let mut best = first_isl;
                    let mut best_d2 = f32::MAX;
                    for (j, &pos) in slot_positions.iter().enumerate() {
                        if let Some(&isl) = slot_side_islands.get(j)
                            && isl > 0
                        {
                            let d2 = pos.distance_squared(c);
                            if d2 < best_d2 {
                                best_d2 = d2;
                                best = isl;
                            }
                        }
                    }
                    best
                });
            comp_isl.insert(r, chosen);
        }
        for vi in 0..n_verts {
            let r = find(&mut parent, v_node[vi]);
            vert_target_isl[vi] = comp_isl.get(&r).copied().unwrap_or(first_isl);
        }
    }

    let mut rewrote = false;
    for (vi, &target_isl) in vert_target_isl.iter().enumerate() {
        let mut kept = 0.0f32;
        let mut changed = false;
        let mut new_w = data.weights[vi];
        let mut new_j = data.joints[vi];
        for k in 0..4 {
            if new_w[k] > 0.0 {
                let s = usize::from(new_j[k]);
                let ok = if target_isl > 0 {
                    slot_side_islands.get(s).copied().unwrap_or(0) == target_isl
                } else {
                    slot_sides.get(s).copied().flatten() != Some(other_side)
                };
                if ok {
                    kept += new_w[k];
                } else {
                    new_w[k] = 0.0;
                    changed = true;
                }
            }
        }
        if !changed {
            continue;
        }
        let (wp, wn) = eval_world(data, vi);
        if kept > 1.0e-4 {
            let inv = 1.0 / kept;
            let mut comp_j = [0u16; 4];
            let mut comp_w = [0.0f32; 4];
            let mut dst = 0usize;
            for k in 0..4 {
                if new_w[k] > 0.0 {
                    comp_j[dst] = new_j[k];
                    comp_w[dst] = new_w[k] * inv;
                    dst += 1;
                }
            }
            new_j = comp_j;
            new_w = comp_w;
        } else {
            // Pick nearest valid slot on `side` (and `target_isl` if multi-island).
            let mut pick = fallback;
            let mut best_d2 = f32::MAX;
            for (j, &pos) in slot_positions.iter().enumerate() {
                let ok = if target_isl > 0 {
                    slot_side_islands.get(j).copied().unwrap_or(0) == target_isl
                } else {
                    slot_sides.get(j).copied().flatten() != Some(other_side)
                };
                if ok {
                    let d2 = pos.distance_squared(wp);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        pick = j as u16;
                    }
                }
            }
            new_j = [pick, 0, 0, 0];
            new_w = [1.0, 0.0, 0.0, 0.0];
        }
        let mut m_new = Mat4::ZERO;
        let mut w_new = 0.0f32;
        for k in 0..4 {
            let w = new_w[k];
            if w > 0.0
                && let Some(&jm) = skin_mats.get(usize::from(new_j[k]))
            {
                m_new += jm * w;
                w_new += w;
            }
        }
        if w_new > 1.0e-5 {
            m_new *= 1.0 / w_new;
        } else {
            m_new = Mat4::IDENTITY;
        }
        if m_new.determinant().abs() > 1.0e-8 {
            data.positions[vi] = m_new.inverse().transform_point3(wp).to_array();
            if vi < data.normals.len() {
                data.normals[vi] = (Mat3::from_mat4(m_new).transpose() * wn)
                    .normalize_or_zero()
                    .to_array();
            }
        }
        data.joints[vi] = new_j;
        data.weights[vi] = new_w;
        rewrote = true;
    }
    rewrote
}

/// Zero-allocation fast side classifier directly over a Bevy `Mesh`'s CPU
/// vertex slices (no cloning, no normals, no UVs, early exit on first straddle):
/// - `None`: mesh not readable in `MAIN_WORLD` or empty
/// - `Some(Some(side))`: 100% of vertices lie on `side` (no slicing needed!)
/// - `Some(None)`: mesh straddles `plane`
fn classify_bevy_mesh_side(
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
        for ((&p0, &js), &ws) in positions.iter().zip(joints).zip(weights) {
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
        for &p0 in positions {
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
fn classify_scoped_nodes(doll: &Doll, part_mask: &[bool]) -> Vec<bool> {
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
    // that `classify_nodes` still places `neck_g` on `Side::Neg` (inherited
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

/// Classifies every skeleton node `0..rest.len()` into `Some(Neg)`, `Some(Pos)`,
/// or `None` (split across both halves).
fn classify_nodes(doll: &Doll, result: &SliceResult) -> Vec<Option<Side>> {
    let n = doll.rest.len();
    let mut node_side: Vec<Option<Option<Side>>> = vec![None; n];
    for (pi, part) in doll.template.parts.iter().enumerate() {
        let s = match result.part_split[pi] {
            PartSplit::Neg => Some(Side::Neg),
            PartSplit::Pos => Some(Side::Pos),
            PartSplit::Split { .. } => None,
        };
        if part.node < n {
            node_side[part.node] = Some(s);
        }
    }
    for (ri, rider) in doll.template.riders.iter().enumerate() {
        if rider.node < n
            && let Some(&(_, side)) = result.rider_bodies.get(ri)
        {
            node_side[rider.node] = Some(Some(side));
        }
    }
    // Unowned nodes inherit from their nearest ancestor part; nodes above all
    // parts (e.g. `rootdummy`) always stay on `-` so no `+` sibling freezes at origin.
    (0..n)
        .map(|node| {
            if let Some(s) = node_side[node] {
                return s;
            }
            let mut up = doll.rest[node].0;
            while let Some(p) = up {
                if let Some(s) = node_side[p] {
                    // Inherit Split (`None`) too so child hooks like `headhook` exist on BOTH halves!
                    return s;
                }
                up = doll.rest[p].0;
            }
            Some(Side::Neg)
        })
        .collect()
}

/// Maps every skeleton node `0..rest.len()` to its per-side Rapier physics
/// island IDs: `(neg_islands, pos_islands)` where `0` means no body on that
/// side and `1..` identifies each disconnected connected-component island.
fn classify_node_islands(doll: &Doll, result: &SliceResult) -> (Vec<u8>, Vec<u8>) {
    let n = doll.rest.len();
    let mut neg_isl = vec![0u8; n];
    let mut pos_isl = vec![0u8; n];
    let map_neg = |raw: u8| -> u8 {
        if raw == 0 {
            1
        } else if raw >= 128 {
            raw.saturating_sub(126).max(2)
        } else {
            0
        }
    };
    let map_pos = |raw: u8| -> u8 { if (1..=127).contains(&raw) { raw } else { 0 } };
    for (pi, part) in doll.template.parts.iter().enumerate() {
        if part.node < n
            && let Some(&(nb_opt, pb_opt)) = result.part_bodies.get(pi)
        {
            if let Some(nb) = nb_opt
                && let Some(&raw) = result.body_islands.get(nb)
            {
                neg_isl[part.node] = map_neg(raw);
            }
            if let Some(pb) = pb_opt
                && let Some(&raw) = result.body_islands.get(pb)
            {
                pos_isl[part.node] = map_pos(raw);
            }
        }
    }
    for (ri, rider) in doll.template.riders.iter().enumerate() {
        if rider.node < n
            && let Some(&(body_idx, side)) = result.rider_bodies.get(ri)
            && let Some(&raw) = result.body_islands.get(body_idx)
        {
            match side {
                Side::Neg => neg_isl[rider.node] = map_neg(raw),
                Side::Pos => pos_isl[rider.node] = map_pos(raw),
            }
        }
    }
    let inherit = |raw_tbl: &[u8]| -> Vec<u8> {
        (0..n)
            .map(|node| {
                if raw_tbl[node] > 0 {
                    return raw_tbl[node];
                }
                let mut up = doll.rest[node].0;
                while let Some(p) = up {
                    if raw_tbl[p] > 0 {
                        return raw_tbl[p];
                    }
                    up = doll.rest[p].0;
                }
                0
            })
            .collect()
    };
    (inherit(&neg_isl), inherit(&pos_isl))
}

/// Computes post-step model-space frames for `+`-side sibling nodes so frame 0
/// renders cleanly at the post-step separated pose with zero jump.
fn post_step_pos_model_frames(sever: &Sever) -> Vec<Frame> {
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
    crate::ragdolls::model_space(rest, |index, above, rest_local| match pos_parts[index] {
        Some(model) => above.inverse().then(model),
        None => {
            if rest[index].0.is_none() {
                sever.cut_pose.get(index).copied().unwrap_or(rest_local)
            } else {
                rest_local
            }
        }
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
    Option<&'static crate::dangly::Dangly>,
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
    pub bursts: Option<ResMut<'w, crate::combat_fx::Bursts>>,
    pub blasters: Option<ResMut<'w, BlasterShots>>,
    pub cues: Option<ResMut<'w, Cues>>,
    pub sever_fx: ResMut<'w, SeverFx>,
    pub smoulders: ResMut<'w, Smoulders>,
    pub slow_req: Option<ResMut<'w, DismemberSlowRequest>>,
    pub punch: ResMut<'w, DismemberPunch>,
    pub duel_opts: Option<Res<'w, crate::settings::DuelOptions>>,
    pub real_time: Res<'w, Time<Real>>,
}

#[derive(SystemParam)]
pub struct SeverAuxParams<'w> {
    pub draping: Option<ResMut<'w, crate::loose_parts::Draping>>,
    pub solving: Option<ResMut<'w, crate::loose_parts::Solving>>,
    pub mark_looks: Option<ResMut<'w, crate::body_marks::Looks>>,
    pub mark_state: Option<ResMut<'w, crate::body_marks::State>>,
    pub glow_mats: ResMut<'w, Assets<crate::glow_shell::GlowMaterial>>,
    pub view: Option<ResMut<'w, crate::play_view::View>>,
    pub rebound: ResMut<'w, ReboundWeapons>,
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
    mut cuts: ResMut<Cuts>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    binds: Res<Assets<SkinnedMeshInverseBindposes>>,
    children: Query<&Children>,
    transforms: Query<&Transform>,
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
        let node_sides = classify_nodes(&sever.doll, &sever.slice_result);
        let (node_neg_islands, node_pos_islands) =
            classify_node_islands(&sever.doll, &sever.slice_result);
        let scoped_nodes: Option<Vec<bool>> = sever
            .part_mask
            .as_deref()
            .map(|mask| classify_scoped_nodes(&sever.doll, mask));
        let pos_frames = post_step_pos_model_frames(&sever);
        let mut pos_nodes: Vec<Option<Entity>> = vec![None; nodes.len()];
        for i in 0..nodes.len() {
            if node_sides[i] != Some(Side::Neg) {
                let pf = pos_frames.get(i).copied().unwrap_or(Frame::IDENTITY);
                let sib = commands
                    .spawn((
                        Transform::from_translation(pf.translation).with_rotation(pf.rotation),
                        Piece,
                    ))
                    .id();
                commands.entity(body_root).add_child(sib);
                pos_nodes[i] = Some(sib);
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
                .register_pos_nodes(sever.victim, pos_nodes.clone());
            let weapon_capsules = view.cast.held_weapon_capsules(sever.victim);
            for (hand_ent, [a_hand, b_hand], radius) in weapon_capsules {
                let Some(&hand_idx) = node_index.get(&hand_ent) else {
                    continue;
                };
                let hand_side = node_sides[hand_idx].unwrap_or_else(|| {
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
                let is_pos_hook = match node_sides[i] {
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
            .remove::<crate::shadow_tiles::ShadowMesh>();

        // 4. Shared cap material (`OdysseyMaterial::bare().wound_cap(...)`) & collar materials.
        let cut_seed = (roll(sever.victim, sever.hit_tick, 7) >> 40) as f32 / ((1u32 << 24) as f32);
        let is_saber = sever.edge == Edge::Saber;
        let kind_f = wound_kind(sever.edge, sever.doll.template.material);
        let cool_duration = match sever.doll.template.material {
            Material::Metal => COOLING_METAL_S,
            Material::Flesh => COOLING_FLESH_S,
        };
        let mut shared_cap_mat: Option<Handle<OdysseyMaterial>> = None;
        let collar_stages: Vec<(Handle<crate::glow_shell::GlowMaterial>, bool)> = if is_saber {
            aux.mark_looks
                .as_deref_mut()
                .map(|looks| {
                    looks
                        .stages(&mut aux.glow_mats)
                        .into_iter()
                        .map(|(mat_h, is_glow)| {
                            // Clone a per-cut `GlowMaterial` for the additive glow stage
                            // so it cools quickly to red -> black without affecting other marks!
                            if is_glow && let Some(cloned) = aux.glow_mats.get(&mat_h).cloned() {
                                (aux.glow_mats.add(cloned), true)
                            } else {
                                (mat_h, is_glow)
                            }
                        })
                        .collect()
                })
                .unwrap_or_else(Vec::new)
        } else {
            Vec::new()
        };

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
                let local = transforms
                    .get(ent)
                    .ok()
                    .map_or(Frame::IDENTITY, |t| Frame::new(t.translation, t.rotation));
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
        let to_game = crate::scene::game_to_bevy().inverse();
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
            let is_opaque_body = matches!(
                odyssey_mat.surface,
                crate::material::Surface::Opaque
                    | crate::material::Surface::OpaqueEnvMasked
                    | crate::material::Surface::Cutout
            );
            let base_mat_for_cap = shared_cap_mat.is_none().then(|| odyssey_mat.clone());
            let base_mat_for_slice = (!fx.sever_fx.sliced_mats.contains_key(&material.0.id()))
                .then(|| odyssey_mat.clone());
            // Lazily create ONE shared `OdysseyMaterial::bare().wound_cap(...)` for this cut.
            let cap_mat_handle = shared_cap_mat
                .get_or_insert_with(|| {
                    let heat = if is_saber { 1.0 } else { 0.0 };
                    let cap_mat = base_mat_for_cap
                        .expect("base material cloned when shared_cap_mat is None")
                        .bare()
                        .wound_cap(heat, kind_f);
                    materials.add(cap_mat)
                })
                .clone();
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
                                        .cloned()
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
            if skin.is_none() && cloth_info.is_none() && dangly.is_none() {
                let wf = sever.cut_root.then(entity_model_frame);
                let node_mat = Mat4::from_rotation_translation(wf.rotation, wf.translation);
                if let Some(Some(whole_side)) = meshes.get(&mesh3d.0).and_then(|m| {
                    classify_bevy_mesh_side(m, &[node_mat], false, sever.plane, None, None)
                }) {
                    let sliced_mat_opt = is_opaque_body.then(|| get_sliced_mat(&mut materials));
                    if whole_side == Side::Pos {
                        let pos_parent = hook_node_idx
                            .and_then(|hi| pos_nodes[hi])
                            .unwrap_or(body_root);
                        let pos_parent_frame = hook_node_idx
                            .and_then(|hi| sever.cut_pose.get(hi).copied())
                            .unwrap_or(Frame::IDENTITY);
                        let rel = pos_parent_frame.inverse().then(entity_model_frame);
                        let pos_t = Transform::from_translation(rel.translation)
                            .with_rotation(rel.rotation);
                        let local_t = transforms
                            .get(entity)
                            .copied()
                            .unwrap_or(Transform::IDENTITY);
                        if node_index.contains_key(&entity) {
                            let mut ent_cmd = commands.entity(entity);
                            if !parted {
                                ent_cmd.insert(Parted {
                                    whole: saved_whole.clone(),
                                    whole_skin: None,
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
                                    crate::fixed_bounds::FixedBox,
                                    crate::shadow_tiles::Baked,
                                    crate::dangly::Dangly,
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
                            let mut ent_cmd = commands.entity(entity);
                            if let Some(sm) = sliced_mat_opt {
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole,
                                        whole_skin: None,
                                        whole_material: Some(material.0.clone()),
                                        culled: !unculled,
                                    });
                                }
                                ent_cmd.insert(MeshMaterial3d(sm));
                            }
                            ent_cmd.insert((
                                ChildOf(pos_parent),
                                pos_t,
                                Rehung(parent.parent(), local_t),
                            ));
                        }
                    } else if let Some(sm) = sliced_mat_opt {
                        let mut ent_cmd = commands.entity(entity);
                        if !parted {
                            ent_cmd.insert(Parted {
                                whole: saved_whole,
                                whole_skin: None,
                                whole_material: Some(material.0.clone()),
                                culled: !unculled,
                            });
                        }
                        ent_cmd.insert(MeshMaterial3d(sm));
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
                        mesh_asset.try_attribute(crate::dangly::SLOT)
                {
                    let mut ov = vec![false; data.positions.len()];
                    let mut cloth_count = 0usize;
                    let inv_root = sever.cut_root.inverse();
                    let inv_bind_opt = skin.and_then(|s| binds.get(&s.inverse_bindposes));
                    for (vi, &slot_val) in slots.iter().enumerate() {
                        if slot_val == crate::dangly::NO_SLOT || vi >= data.positions.len() {
                            continue;
                        }
                        ov[vi] = true;
                        cloth_count += 1;
                        let local_slot = (slot_val.saturating_sub(*first_slot) / 2) as usize;
                        if let Some(&bw) = bevy_world_pts.get(local_slot) {
                            let gw = to_game * bw;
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
                    let mut slot_sides: Vec<Option<Side>> = Vec::with_capacity(sk.joints.len());
                    let mut slot_neg_islands: Vec<u8> = Vec::with_capacity(sk.joints.len());
                    let mut slot_pos_islands: Vec<u8> = Vec::with_capacity(sk.joints.len());
                    let hook_neg_isl = hook_node_idx
                        .and_then(|hi| node_neg_islands.get(hi).copied())
                        .unwrap_or(0);
                    let hook_pos_isl = hook_node_idx
                        .and_then(|hi| node_pos_islands.get(hi).copied())
                        .unwrap_or(0);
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
                        let (s, neg_isl, pos_isl) = if let Some(bi) = joint_body_idx[j] {
                            (
                                node_sides[bi],
                                node_neg_islands.get(bi).copied().unwrap_or(0),
                                node_pos_islands.get(bi).copied().unwrap_or(0),
                            )
                        } else {
                            // Child skeleton joint (e.g. `headhook` head/lekku): classify by world pos.
                            let side = if sever.plane.signed_distance(wf.translation) >= 0.0 {
                                Side::Pos
                            } else {
                                Side::Neg
                            };
                            match side {
                                Side::Pos => (Some(Side::Pos), 0, hook_pos_isl.max(1)),
                                Side::Neg => (Some(Side::Neg), hook_neg_isl.max(1), 0),
                            }
                        };
                        slot_sides.push(s);
                        slot_neg_islands.push(neg_isl);
                        slot_pos_islands.push(pos_isl);
                    }

                    let neg_fallback = slot_sides
                        .iter()
                        .position(|&s| s == Some(Side::Neg) || s.is_none())
                        .unwrap_or(0) as u16;
                    let pos_fallback = slot_sides
                        .iter()
                        .position(|&s| s == Some(Side::Pos) || s.is_none())
                        .unwrap_or(0) as u16;

                    let out = slice_mesh(
                        &data,
                        &SliceArgs {
                            plane: sever.plane,
                            skin_matrices: &skin_mats,
                            slot_side: &|slot| slot_sides.get(usize::from(slot)).copied().flatten(),
                            slot_positions: &slot_positions,
                            slot_neg_island: &slot_neg_islands,
                            slot_pos_island: &slot_pos_islands,
                            fallback_slot: (neg_fallback, pos_fallback),
                            open_sheet: is_open_sheet,
                            open_verts: open_verts.as_deref(),
                            allow_pos_slots: slot_in_scope.as_deref(),
                            cut_seed,
                            collar_width: if is_saber && !is_open_sheet {
                                COLLAR_WIDTH_M
                            } else {
                                0.0
                            },
                        },
                    );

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
                                },
                                Straddled {
                                    neg: Option<Handle<Mesh>>,
                                    pos: Option<Handle<Mesh>>,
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
                                        } => {
                                            let psk = lazy_pos_skin
                                                .get_or_insert_with(|| make_pos_skin(cmds))
                                                .clone();
                                            let mut ec = cmds.entity(child);
                                            if let Some(mh) = rewritten {
                                                ec.insert(Mesh3d(mh.clone()));
                                            }
                                            ec.insert((
                                                psk,
                                                bevy::camera::visibility::NoFrustumCulling,
                                            ));
                                        }
                                        MarkSlice::Whole {
                                            side: Side::Neg,
                                            rewritten,
                                        } => {
                                            if let Some(mh) = rewritten {
                                                cmds.entity(child).insert((
                                                    Mesh3d(mh.clone()),
                                                    bevy::camera::visibility::NoFrustumCulling,
                                                ));
                                            }
                                        }
                                        MarkSlice::Straddled { neg, pos } => {
                                            if glowing {
                                                cmds.entity(child).despawn();
                                            } else {
                                                if let Some(nh) = neg {
                                                    cmds.entity(child).insert(Mesh3d(nh.clone()));
                                                } else {
                                                    cmds.entity(child).despawn();
                                                }
                                                if let Some(ph) = pos {
                                                    let psk = lazy_pos_skin
                                                        .get_or_insert_with(|| make_pos_skin(cmds))
                                                        .clone();
                                                    let gone = cmds
                                                    .spawn((
                                                        Mesh3d(ph.clone()),
                                                        stage.clone(),
                                                        mark,
                                                        psk,
                                                        Transform::IDENTITY,
                                                        bevy::camera::visibility::NoFrustumCulling,
                                                        Piece,
                                                    ))
                                                    .id();
                                                    cmds.entity(body_root).add_child(gone);
                                                }
                                            }
                                        }
                                    }
                                    continue;
                                }
                                let Some(raw_mesh) = meshes.get(&mark_mesh.0) else {
                                    continue;
                                };
                                let Some(fast_side) = classify_bevy_mesh_side(
                                    raw_mesh,
                                    &skin_mats,
                                    true,
                                    sever.plane,
                                    slot_in_scope.as_deref(),
                                    Some(&slot_sides),
                                ) else {
                                    continue;
                                };
                                stats.marks_parted += 1;
                                if let Some(whole) = fast_side {
                                    let rewritten = if is_body_skin
                                        && let Some(mut mdata) = extract_mesh_data(raw_mesh)
                                    {
                                        let (isl_tbl, fb) = match whole {
                                            Side::Neg => (&slot_neg_islands[..], neg_fallback),
                                            Side::Pos => (&slot_pos_islands[..], pos_fallback),
                                        };
                                        filter_whole_side_skin(
                                            &mut mdata,
                                            whole,
                                            &slot_sides,
                                            isl_tbl,
                                            &slot_positions,
                                            &skin_mats,
                                            fb,
                                        )
                                        .then(|| meshes.add(bevy_mesh_odyssey(&mdata)))
                                    } else {
                                        None
                                    };
                                    match whole {
                                        Side::Pos => {
                                            let psk = lazy_pos_skin
                                                .get_or_insert_with(|| make_pos_skin(cmds))
                                                .clone();
                                            let mut ec = cmds.entity(child);
                                            if let Some(ref mh) = rewritten {
                                                ec.insert(Mesh3d(mh.clone()));
                                            }
                                            ec.insert((
                                                psk,
                                                bevy::camera::visibility::NoFrustumCulling,
                                            ));
                                        }
                                        Side::Neg => {
                                            if let Some(ref mh) = rewritten {
                                                cmds.entity(child).insert((
                                                    Mesh3d(mh.clone()),
                                                    bevy::camera::visibility::NoFrustumCulling,
                                                ));
                                            }
                                        }
                                    }
                                    mark_cache.insert(
                                        mid,
                                        MarkSlice::Whole {
                                            side: whole,
                                            rewritten,
                                        },
                                    );
                                    continue;
                                }
                                // Straddling mark: despawn glowing stage immediately with zero mesh slicing!
                                if glowing {
                                    cmds.entity(child).despawn();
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
                                        slot_side: &|slot| {
                                            slot_sides.get(usize::from(slot)).copied().flatten()
                                        },
                                        slot_positions: &slot_positions,
                                        slot_neg_island: &slot_neg_islands,
                                        slot_pos_island: &slot_pos_islands,
                                        fallback_slot: (neg_fallback, pos_fallback),
                                        open_sheet: true,
                                        open_verts: None,
                                        allow_pos_slots: slot_in_scope.as_deref(),
                                        cut_seed,
                                        collar_width: 0.0,
                                    },
                                );
                                let neg_h = (!m_out.neg.indices.is_empty())
                                    .then(|| meshes.add(bevy_mesh_odyssey(&m_out.neg)));
                                let pos_h = (!m_out.pos.indices.is_empty())
                                    .then(|| meshes.add(bevy_mesh_odyssey(&m_out.pos)));
                                if let Some(ref nh) = neg_h {
                                    cmds.entity(child).insert(Mesh3d(nh.clone()));
                                } else {
                                    cmds.entity(child).despawn();
                                }
                                if let Some(ref ph) = pos_h {
                                    let psk = lazy_pos_skin
                                        .get_or_insert_with(|| make_pos_skin(cmds))
                                        .clone();
                                    let gone = cmds
                                        .spawn((
                                            Mesh3d(ph.clone()),
                                            stage.clone(),
                                            mark,
                                            psk,
                                            Transform::IDENTITY,
                                            bevy::camera::visibility::NoFrustumCulling,
                                            Piece,
                                        ))
                                        .id();
                                    cmds.entity(body_root).add_child(gone);
                                }
                                mark_cache.insert(
                                    mid,
                                    MarkSlice::Straddled {
                                        neg: neg_h,
                                        pos: pos_h,
                                    },
                                );
                            }
                        };

                    if !out.straddled {
                        if out.whole_side == Some(Side::Pos) {
                            if is_body_skin {
                                // Re-filter any lingering `-`-side or cross-island weights on a
                                // whole-`Pos` mesh so no vertex jumps or stretches when bound to `pos_skin`.
                                let rewrote_mesh = cloth_info.is_some()
                                    || dangly.is_some()
                                    || filter_whole_side_skin(
                                        &mut data,
                                        Side::Pos,
                                        &slot_sides,
                                        &slot_pos_islands,
                                        &slot_positions,
                                        &skin_mats,
                                        pos_fallback,
                                    );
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
                                        crate::fixed_bounds::FixedBox,
                                        bevy::camera::visibility::DynamicSkinnedMeshBounds,
                                        crate::shadow_tiles::Baked,
                                        crate::dangly::Dangly,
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
                                            whole_skin: None,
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
                                            if let Ok(&t) = transforms.get(model_root) {
                                                commands.entity(model_root).insert((
                                                    ChildOf(new_hook),
                                                    t,
                                                    Rehung(hook_ent, t),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            // Whole-`-`-side mesh: re-filter any lingering `+`-side or cross-island
                            // bone weights so seam vertices never stretch toward frozen `+` bones or
                            // another `-` island, freeze cloth/dangly, and use two-sided charred lining.
                            let rewrote_mesh = cloth_info.is_some()
                                || dangly.is_some()
                                || (is_body_skin
                                    && filter_whole_side_skin(
                                        &mut data,
                                        Side::Neg,
                                        &slot_sides,
                                        &slot_neg_islands,
                                        &slot_positions,
                                        &skin_mats,
                                        neg_fallback,
                                    ));
                            if rewrote_mesh || is_opaque_body {
                                let sliced_mat_opt =
                                    is_opaque_body.then(|| get_sliced_mat(&mut materials));
                                let mut ent_cmd = commands.entity(entity);
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole,
                                        whole_skin: None,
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
                                            crate::fixed_bounds::FixedBox,
                                            bevy::camera::visibility::DynamicSkinnedMeshBounds,
                                            crate::shadow_tiles::Baked,
                                            crate::dangly::Dangly,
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
                    let pos_skin = make_pos_skin(&mut commands);
                    let sliced_mat = get_sliced_mat(&mut materials);

                    // Replace original entity with `-` mesh (two-sided charred lining so
                    // hollow armor plates and open robes are never see-through).
                    let mut ent_cmd = commands.entity(entity);
                    if !parted {
                        ent_cmd.insert(Parted {
                            whole: saved_whole,
                            whole_skin: None,
                            whole_material: Some(material.0.clone()),
                            culled: !unculled,
                        });
                    }
                    ent_cmd
                        .insert((
                            Mesh3d(meshes.add(bevy_mesh_odyssey(&out.neg))),
                            MeshMaterial3d(sliced_mat.clone()),
                            bevy::camera::visibility::NoFrustumCulling,
                        ))
                        .remove::<(
                            crate::fixed_bounds::FixedBox,
                            bevy::camera::visibility::DynamicSkinnedMeshBounds,
                            crate::shadow_tiles::Baked,
                            crate::dangly::Dangly,
                        )>();

                    // Spawn `+` body piece under `body_root`.
                    if !out.pos.indices.is_empty() {
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_odyssey(&out.pos))),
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
                        (&out.neg_cap, sk.clone(), false),
                        (&out.pos_cap, pos_skin.clone(), true),
                    ] {
                        if cap_data.indices.is_empty() {
                            continue;
                        }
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

                    // Spawn `-` and `+` exterior scorch collars using `body_marks` materials!
                    for (collar_data, collar_skin) in [
                        (&out.neg_collar, sk.clone()),
                        (&out.pos_collar, pos_skin.clone()),
                    ] {
                        if collar_data.indices.is_empty() || collar_stages.is_empty() {
                            continue;
                        }
                        let collar_mesh_h = meshes.add(bevy_mesh_collar(collar_data));
                        for (stage_mat, is_glow) in &collar_stages {
                            let mut spawned = commands.spawn((
                                Mesh3d(collar_mesh_h.clone()),
                                collar_skin.clone(),
                                Transform::IDENTITY,
                                bevy::camera::visibility::NoFrustumCulling,
                                Piece,
                                MeshMaterial3d(stage_mat.clone()),
                            ));
                            if *is_glow {
                                spawned.insert(SearingCollar {
                                    since: None,
                                    duration: cool_duration * 0.72,
                                });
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
                    let out = slice_mesh(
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
                    );
                    let pos_parent = hook_node_idx
                        .and_then(|hi| pos_nodes[hi])
                        .unwrap_or(body_root);
                    let pos_parent_frame = hook_node_idx
                        .and_then(|hi| sever.cut_pose.get(hi).copied())
                        .unwrap_or(Frame::IDENTITY);
                    let rel = pos_parent_frame.inverse().then(entity_model_frame);
                    let pos_t =
                        Transform::from_translation(rel.translation).with_rotation(rel.rotation);
                    let local_t = transforms
                        .get(entity)
                        .copied()
                        .unwrap_or(Transform::IDENTITY);

                    if !out.straddled {
                        let sliced_mat_opt = is_opaque_body.then(|| get_sliced_mat(&mut materials));
                        if out.whole_side == Some(Side::Pos) {
                            if node_index.contains_key(&entity) {
                                // `entity` is itself a skeleton bone node (standard for KOTOR
                                // droids): never reparent the bone itself; move its mesh to
                                // a `Piece` child on `pos_parent` and clear `entity`'s mesh.
                                let mut ent_cmd = commands.entity(entity);
                                if !parted {
                                    ent_cmd.insert(Parted {
                                        whole: saved_whole.clone(),
                                        whole_skin: None,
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
                                        crate::fixed_bounds::FixedBox,
                                        crate::shadow_tiles::Baked,
                                        crate::dangly::Dangly,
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
                                let mut ent_cmd = commands.entity(entity);
                                if let Some(sm) = sliced_mat_opt {
                                    if !parted {
                                        ent_cmd.insert(Parted {
                                            whole: saved_whole,
                                            whole_skin: None,
                                            whole_material: Some(material.0.clone()),
                                            culled: !unculled,
                                        });
                                    }
                                    ent_cmd.insert(MeshMaterial3d(sm));
                                }
                                ent_cmd.insert((
                                    ChildOf(pos_parent),
                                    pos_t,
                                    Rehung(parent.parent(), local_t),
                                ));
                            }
                        } else if let Some(sm) = sliced_mat_opt {
                            let mut ent_cmd = commands.entity(entity);
                            if !parted {
                                ent_cmd.insert(Parted {
                                    whole: saved_whole,
                                    whole_skin: None,
                                    whole_material: Some(material.0.clone()),
                                    culled: !unculled,
                                });
                            }
                            ent_cmd.insert(MeshMaterial3d(sm));
                        }
                        continue;
                    }

                    // Straddling rigid mesh (e.g. Battle Droid torso / Astromech dome / Turret)!
                    let sliced_mat = get_sliced_mat(&mut materials);
                    let mut ent_cmd = commands.entity(entity);
                    if !parted {
                        ent_cmd.insert(Parted {
                            whole: saved_whole,
                            whole_skin: None,
                            whole_material: Some(material.0.clone()),
                            culled: !unculled,
                        });
                    }
                    ent_cmd
                        .insert((
                            Mesh3d(meshes.add(bevy_mesh_odyssey(&out.neg))),
                            MeshMaterial3d(sliced_mat.clone()),
                            bevy::camera::visibility::NoFrustumCulling,
                        ))
                        .remove::<(
                            crate::fixed_bounds::FixedBox,
                            crate::shadow_tiles::Baked,
                            crate::dangly::Dangly,
                        )>();

                    if !out.pos.indices.is_empty() {
                        let mut spawned = commands.spawn((
                            Mesh3d(meshes.add(bevy_mesh_odyssey(&out.pos))),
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
                        (&out.neg_cap, entity, Transform::IDENTITY, false),
                        (&out.pos_cap, pos_parent, pos_t, true),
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

                    for (collar_data, collar_parent, collar_t) in [
                        (&out.neg_collar, entity, Transform::IDENTITY),
                        (&out.pos_collar, pos_parent, pos_t),
                    ] {
                        if collar_data.indices.is_empty() || collar_stages.is_empty() {
                            continue;
                        }
                        let collar_mesh_h = meshes.add(bevy_mesh_collar(collar_data));
                        for (stage_mat, is_glow) in &collar_stages {
                            let mut spawned = commands.spawn((
                                Mesh3d(collar_mesh_h.clone()),
                                collar_t,
                                bevy::camera::visibility::NoFrustumCulling,
                                Piece,
                                MeshMaterial3d(stage_mat.clone()),
                            ));
                            if *is_glow {
                                spawned.insert(SearingCollar {
                                    since: None,
                                    duration: cool_duration * 0.72,
                                });
                            }
                            let cid = spawned.id();
                            commands.entity(collar_parent).add_child(cid);
                        }
                    }
                }
            }
        }

        // 6. Visceral Impact Package (Sparks, Flash, Dynamic Lights, Smoke, Audio, Hit-Stop, Punch)!
        let chord = cut_chord.unwrap_or_else(|| {
            let half = sever.blade_axis.try_normalize().unwrap_or(Vec3::X) * 0.16;
            [cut_centroid - half, cut_centroid + half]
        });
        let seed = roll(sever.victim, sever.hit_tick, 13);

        if is_saber {
            // Ballistic bouncing spark fountain + cut-seam HDR plasma flash!
            fx.sever_fx.emit_cut(
                chord,
                sever.plane.normal,
                sever.swing_vel,
                sever.doll.template.material,
                sever.floor_z,
                seed,
            );

            // JA `saber/saber_cut` burst (sparks, steam, smoke).
            if let Some(bursts) = fx.bursts.as_deref_mut() {
                bursts.0.push(crate::combat_fx::Burst {
                    effect: PUFF,
                    at: cut_centroid / collision::UNIT,
                    normal: sever.plane.normal,
                    ms: sever.ms as f32,
                    times: 1,
                    axis: None,
                });
            }

            // Two-stage dynamic combat light (`blaster_view::BlasterShots::pulses`, Game Z-up metres).
            if let Some(blasters) = fx.blasters.as_deref_mut() {
                let is_metal = sever.doll.template.material == Material::Metal;
                blasters.pulses.push(Pulse {
                    at: cut_centroid,
                    colour: if is_metal {
                        Vec3::new(0.85, 0.92, 1.0)
                    } else {
                        Vec3::new(1.0, 0.65, 0.28)
                    },
                    strength: 3.0,
                    radius: 4.5,
                    ms: sever.ms,
                    lasts: 180.0,
                });
                // Add cooling ember glow only while light pulse list has headroom
                // so room lamps never get evicted from `MAX_LIGHTS = 32`!
                if blasters.pulses.len() < 12 {
                    blasters.pulses.push(Pulse {
                        at: cut_centroid,
                        colour: Vec3::new(1.0, 0.22, 0.03),
                        strength: 0.75,
                        radius: 1.9,
                        ms: sever.ms,
                        lasts: 550.0,
                    });
                }
            }

            // Dual-half rising smoke (`Smoulders`) attached to exact local cut centroids.
            for anchor in [neg_anchor_node, pos_anchor_node].into_iter().flatten() {
                let local_game = visited_nodes.get(&anchor).map_or(Vec3::ZERO, |af| {
                    sever.cut_root.then(*af).inverse().point(cut_centroid)
                });
                fx.smoulders.0.push(Smoulder {
                    node: anchor,
                    local: local_game,
                    next_ms: sever.ms,
                    until_ms: sever.ms + SMOULDER_MS,
                });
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

/// The smouldering wounds' wisps up to the view's moment, each where its
/// wound is now (`combat_fx` plays them).
pub fn smoulder(
    presented: Res<crate::sim_host::PresentedSnapshot>,
    mut smoulders: ResMut<Smoulders>,
    bursts: Option<ResMut<crate::combat_fx::Bursts>>,
    globals: Query<&GlobalTransform>,
) {
    let Some(mut bursts) = bursts else {
        return;
    };
    let now = crate::sim_host::view_ms(&presented.0);
    let to_game = crate::scene::game_to_bevy().inverse();
    smoulders.0.retain_mut(|wound| {
        let Ok(node) = globals.get(wound.node) else {
            return false;
        };
        let at = to_game * node.transform_point(wound.local) / collision::UNIT;
        while wound.next_ms <= now.min(wound.until_ms) {
            bursts.0.push(crate::combat_fx::Burst {
                effect: SMOULDER,
                at,
                normal: Vec3::Z,
                ms: wound.next_ms as f32,
                times: 2,
                axis: None,
            });
            wound.next_ms += WISP_MS;
        }
        wound.next_ms <= wound.until_ms
    });
}

/// Cools the seared `WOUND_CAP` caps and additive scorch-collar glow strips:
/// drives cap `params.uv_offset.x` (`heat`) smoothly from `1.0` to `0.0` over
/// `duration` seconds and shifts the scorch-collar glow rapidly from bright
/// orange -> deep crimson red -> black (despawning the glow layer once cool so
/// only the charred black burn ring remains and cooled wounds cost 0.00 ms CPU).
#[allow(clippy::too_many_arguments)]
pub fn cool(
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    time: Res<Time>,
    held: Res<console::AnimationTime>,
    mut caps: ResMut<Assets<OdysseyMaterial>>,
    mut glow_mats: ResMut<Assets<crate::glow_shell::GlowMaterial>>,
    mut searing: Query<(Entity, &mut Searing, &MeshMaterial3d<OdysseyMaterial>)>,
    mut searing_collars: Query<(
        Entity,
        &mut SearingCollar,
        &MeshMaterial3d<crate::glow_shell::GlowMaterial>,
    )>,
    mut commands: Commands,
) {
    // Advance cooling in sim/view time so slow-motion, hit-stop, and captures
    // keep the exact physical glow-to-char timing.
    let now = presented
        .as_deref()
        .map(|p| (crate::sim_host::view_ms(&p.0) / 1000.0) as f32)
        .unwrap_or_else(|| crate::scene::animation_seconds(&time, &held));
    let mut updated: BTreeMap<AssetId<OdysseyMaterial>, f32> = BTreeMap::new();
    for (entity, mut searing, material) in &mut searing {
        let since = *searing.since.get_or_insert(now);
        let cooled = ((now - since) / searing.duration).clamp(0.0, 1.0);
        let heat = 1.0 - cooled;
        updated
            .entry(material.0.id())
            .and_modify(|h| *h = h.max(heat))
            .or_insert(heat);
        if cooled >= 1.0 {
            commands.entity(entity).remove::<Searing>();
        }
    }
    for (id, heat) in updated {
        if let Some(mut mat) = caps.get_mut(id) {
            mat.params.uv_offset.x = heat;
        }
    }

    let mut updated_collars: BTreeMap<AssetId<crate::glow_shell::GlowMaterial>, f32> =
        BTreeMap::new();
    for (entity, mut collar, material) in &mut searing_collars {
        let since = *collar.since.get_or_insert(now);
        let cooled = ((now - since) / collar.duration).clamp(0.0, 1.0);
        let heat = 1.0 - cooled;
        updated_collars
            .entry(material.0.id())
            .and_modify(|h| *h = h.max(heat))
            .or_insert(heat);
        if cooled >= 1.0 {
            commands.entity(entity).despawn();
        }
    }
    for (id, heat) in updated_collars {
        if let Some(mut mat) = glow_mats.get_mut(id) {
            // Shift cleanly from fiery orange -> deep cherry red -> black.
            let hot = heat.powf(1.35);
            let rgb = if hot > 0.55 {
                let u = (hot - 0.55) / 0.45;
                Vec3::new(0.92, 0.08, 0.005).lerp(Vec3::new(1.15, 0.55, 0.12), u)
            } else {
                let u = hot / 0.55;
                Vec3::ZERO.lerp(Vec3::new(0.92, 0.08, 0.005), u * u)
            };
            mat.tint = rgb.extend(hot);
        }
    }
}

/// When the world starts over (`SceneSwap`), undoes every cut made in it:
/// drops queued cuts, restores parted meshes & skins, despawns all spawned
/// `Piece` entities (sibling bones, `+` meshes, caps, collars), restores
/// rehung sub-models and rebound weapons, and clears smoke/FX.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn uncut(
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    mut seen: Local<Option<u32>>,
    (mut cuts, mut smoulders, mut fx, mut punch, mut rebound): (
        ResMut<Cuts>,
        ResMut<Smoulders>,
        ResMut<SeverFx>,
        ResMut<DismemberPunch>,
        ResMut<ReboundWeapons>,
    ),
    mut view: Option<ResMut<crate::play_view::View>>,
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
    smoulders.0.clear();
    fx.clear();
    punch.clear();
    if let Some(view) = view.as_deref_mut() {
        for (id, old_node, new_node) in rebound.0.drain(..) {
            view.cast.rebind_weapon_node(id, new_node, old_node);
        }
    } else {
        rebound.0.clear();
    }
    for (entity, parted) in &parted {
        let mut body = commands.entity(entity);
        body.insert(Mesh3d(parted.whole.clone())).remove::<Parted>();
        if let Some(skin) = &parted.whole_skin {
            body.insert(skin.clone());
        }
        if let Some(mat) = &parted.whole_material {
            body.insert(MeshMaterial3d(mat.clone()));
        }
        if parted.culled {
            body.remove::<bevy::camera::visibility::NoFrustumCulling>();
            crate::fixed_bounds::follow_bones_for_good(&mut body);
        }
    }
    for piece in &pieces {
        commands.entity(piece).despawn();
    }
    for (model, &Rehung(hook, hung)) in &rehung {
        commands
            .entity(model)
            .insert((ChildOf(hook), hung))
            .remove::<Rehung>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_scoped_nodes_includes_neck_excludes_hood_and_handles_headhook() {
        // Type A: torsoupr_g (2) -> neck_g (3) -> head_g (4), plus sibling hood (5) under neck_g.
        let raw_a: &[(&str, Option<usize>, [f32; 3])] = &[
            ("pelvis_g", None, [0.0, 0.0, 0.95]),
            ("torso_g", Some(0), [0.0, 0.0, 1.08]),
            ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
            ("neck_g", Some(2), [0.0, 0.0, 1.48]),
            ("head_g", Some(3), [0.0, 0.0, 1.54]),
            ("hood_g", Some(3), [0.0, -0.05, 1.50]),
            ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
            ("lforearm_g", Some(6), [-0.24, 0.0, 1.10]),
            ("lhand_g", Some(7), [-0.25, 0.0, 0.85]),
            ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
            ("rforearm_g", Some(9), [0.24, 0.0, 1.10]),
            ("rhand_g", Some(10), [0.25, 0.0, 0.85]),
            ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
            ("lshin_g", Some(12), [-0.11, 0.0, 0.50]),
            ("lfoot_g", Some(13), [-0.11, 0.0, 0.08]),
            ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
            ("rshin_g", Some(15), [0.11, 0.0, 0.50]),
            ("rfoot_g", Some(16), [0.11, 0.0, 0.08]),
        ];
        let nodes_a: Vec<ragdoll::Node> = raw_a
            .iter()
            .map(|&(name, parent, pos)| ragdoll::Node {
                name: name.into(),
                parent,
                rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
            })
            .collect();
        let rest_a: Vec<(Option<usize>, Vec3, Quat)> = raw_a
            .iter()
            .map(|&(_, parent, pos)| (parent, Vec3::from_array(pos), Quat::IDENTITY))
            .collect();
        let tmpl_a = ragdoll::Template::fit(
            &ragdoll::humanoid::PLAN,
            &ragdoll::Skeleton {
                nodes: &nodes_a,
                skin: &[],
            },
        )
        .expect("type A humanoid fits");
        let doll_a = Doll {
            template: Arc::new(tmpl_a),
            rest: Arc::from(rest_a),
        };
        let head_mask: Vec<bool> = doll_a
            .template
            .parts
            .iter()
            .map(|p| p.group == ragdoll::Group::Head)
            .collect();
        let scoped_a = classify_scoped_nodes(&doll_a, &head_mask);
        assert!(scoped_a[4], "head_g must be in scope");
        assert!(
            scoped_a[3],
            "intermediate neck_g must be in scope for Head cut"
        );
        assert!(!scoped_a[2], "chest (torsoupr_g) must stay out of scope");
        assert!(
            !scoped_a[5],
            "sibling hood_g under neck_g must stay out of scope"
        );

        // Type B: torsoupr_g (2) -> headhook (3) with no neck_g / head_g.
        let raw_b: &[(&str, Option<usize>, [f32; 3])] = &[
            ("pelvis_g", None, [0.0, 0.0, 0.95]),
            ("torso_g", Some(0), [0.0, 0.0, 1.08]),
            ("torsoupr_g", Some(1), [0.0, 0.0, 1.36]),
            ("headhook", Some(2), [0.0, 0.0, 1.48]),
            ("lbicep_g", Some(2), [-0.20, 0.0, 1.38]),
            ("lforearm_g", Some(4), [-0.24, 0.0, 1.10]),
            ("lhand_g", Some(5), [-0.25, 0.0, 0.85]),
            ("rbicep_g", Some(2), [0.20, 0.0, 1.38]),
            ("rforearm_g", Some(7), [0.24, 0.0, 1.10]),
            ("rhand_g", Some(8), [0.25, 0.0, 0.85]),
            ("lthigh_g", Some(0), [-0.11, 0.0, 0.92]),
            ("lshin_g", Some(10), [-0.11, 0.0, 0.50]),
            ("lfoot_g", Some(11), [-0.11, 0.0, 0.08]),
            ("rthigh_g", Some(0), [0.11, 0.0, 0.92]),
            ("rshin_g", Some(13), [0.11, 0.0, 0.50]),
            ("rfoot_g", Some(14), [0.11, 0.0, 0.08]),
        ];
        let nodes_b: Vec<ragdoll::Node> = raw_b
            .iter()
            .map(|&(name, parent, pos)| ragdoll::Node {
                name: name.into(),
                parent,
                rest: Frame::new(Vec3::from_array(pos), Quat::IDENTITY),
            })
            .collect();
        let rest_b: Vec<(Option<usize>, Vec3, Quat)> = raw_b
            .iter()
            .map(|&(_, parent, pos)| (parent, Vec3::from_array(pos), Quat::IDENTITY))
            .collect();
        let tmpl_b = ragdoll::Template::fit(
            &ragdoll::humanoid::PLAN,
            &ragdoll::Skeleton {
                nodes: &nodes_b,
                skin: &[],
            },
        )
        .expect("type B humanoid fits");
        let doll_b = Doll {
            template: Arc::new(tmpl_b),
            rest: Arc::from(rest_b),
        };
        let head_mask_b: Vec<bool> = doll_b
            .template
            .parts
            .iter()
            .map(|p| p.group == ragdoll::Group::Head)
            .collect();
        let scoped_b = classify_scoped_nodes(&doll_b, &head_mask_b);
        assert!(scoped_b[3], "headhook must be in scope for Head cut");
        assert!(!scoped_b[2], "torsoupr_g must stay out of scope");
    }

    #[test]
    fn classify_bevy_mesh_side_matches_slice_mesh_on_scoped_and_bent_pos_decals() {
        let plane = SlicePlane::new(Vec3::new(0.0, 0.0, 0.5), Vec3::Z);
        let mats = [Mat4::IDENTITY; 3];
        // Slot 0 = chest (Neg, out of scope), Slot 1 = split arm (in scope), Slot 2 = bent hand (Pos, in scope).
        let allow = [false, true, true];
        let slot_sides = [Some(Side::Neg), None, Some(Side::Pos)];

        // Case 1: Decal on bent hand (slot 2 = wholly Pos) whose geometry sits BELOW the plane (z = 0.2)!
        let bent_hand_data = MeshData {
            positions: vec![[0.0, 0.0, 0.2], [0.05, 0.0, 0.2], [0.0, 0.05, 0.2]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0]; 3],
            uvs1: Vec::new(),
            colors: Vec::new(),
            joints: vec![[2, 0, 0, 0]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
        };
        let bent_hand_mesh = bevy_mesh_odyssey(&bent_hand_data);
        let fast = classify_bevy_mesh_side(
            &bent_hand_mesh,
            &mats,
            true,
            plane,
            Some(&allow),
            Some(&slot_sides),
        );
        let full = slice_mesh(
            &bent_hand_data,
            &SliceArgs {
                plane,
                skin_matrices: &mats,
                slot_side: &|s| slot_sides[usize::from(s)],
                slot_positions: &[],
                slot_neg_island: &[],
                slot_pos_island: &[],
                fallback_slot: (0, 2),
                open_sheet: true,
                open_verts: None,
                allow_pos_slots: Some(&allow),
                cut_seed: 0.0,
                collar_width: 0.0,
            },
        );
        assert_eq!(fast, Some(Some(Side::Pos)));
        assert_eq!(full.whole_side, Some(Side::Pos));

        // Case 2: Chest-dominant vertex (95% chest, 5% arm) ABOVE the plane must stay Neg in BOTH.
        let chest_flap_data = MeshData {
            positions: vec![[0.0, 0.0, 0.8], [0.05, 0.0, 0.8], [0.0, 0.05, 0.8]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0]; 3],
            uvs1: Vec::new(),
            colors: Vec::new(),
            joints: vec![[0, 1, 0, 0]; 3],
            weights: vec![[0.95, 0.05, 0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
        };
        let chest_flap_mesh = bevy_mesh_odyssey(&chest_flap_data);
        let fast2 = classify_bevy_mesh_side(
            &chest_flap_mesh,
            &mats,
            true,
            plane,
            Some(&allow),
            Some(&slot_sides),
        );
        let full2 = slice_mesh(
            &chest_flap_data,
            &SliceArgs {
                plane,
                skin_matrices: &mats,
                slot_side: &|s| slot_sides[usize::from(s)],
                slot_positions: &[],
                slot_neg_island: &[],
                slot_pos_island: &[],
                fallback_slot: (0, 1),
                open_sheet: true,
                open_verts: None,
                allow_pos_slots: Some(&allow),
                cut_seed: 0.0,
                collar_width: 0.0,
            },
        );
        assert_eq!(fast2, Some(Some(Side::Neg)));
        assert_eq!(full2.whole_side, Some(Side::Neg));
    }
}
