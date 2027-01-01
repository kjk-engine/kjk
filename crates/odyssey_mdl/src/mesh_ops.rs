//! Geometry preparation operations for `kjk mdl pack`:
//! - Strict vertex deduplication (weld epsilon `1e-5`)
//! - MikkTSpace-compatible angle-weighted tangent-space generation
//! - `> 16`-bone `SKIN` mesh greedy triangle partitioning
//! - Forsyth linear-speed vertex-cache triangle optimization
//! - Backface offset duplication for single-sided hair meshes
//! - Procedural C² quintic `smootherstep` curved-rim dangly constraint baker

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use collision::libm::{acos, log, pow};
use fmt_odyssey::{DetFloat as _, fmin};
use glam::{DMat4, DVec2, DVec3};

use crate::coord::{narrow, wide};
use crate::sidecar::CurvedRimMeta;

/// Intermediate mesh representation in KOTOR Z-up space used during `pack`.
#[derive(Debug, Clone, Default)]
pub struct PreparedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv1: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    /// Per-vertex `(node_indices, weights)` referencing model node indices (not yet mapped to 0..16 slots).
    pub skin_node_indices: Vec<[u16; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    /// Per-vertex dangly constraints in `0.0..=255.0`.
    pub dangly_constraints: Vec<f32>,
}

/// Quantized deduplication key for strict vertex welding (`1e-5` epsilon).
#[derive(Hash, PartialEq, Eq)]
struct VertexKey {
    pos: [i32; 3],
    norm: [i32; 3],
    uv1: [i32; 2],
    uv2: [i32; 2],
    joints: [u16; 4],
    weights: [i32; 4],
    constraint: i32,
}

fn quant(v: f32, inv_eps: f32) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (v * inv_eps).round() as i32
}

/// Deduplicates vertices strictly on `(pos, normal, uv1, uv2, skin, dangly)` with
/// epsilon `1e-5` and drops degenerate triangles (`a == b || b == c || c == a`).
pub fn deduplicate_mesh(mesh: &PreparedMesh) -> PreparedMesh {
    const INV_EPS: f32 = 1e5;
    let has_uv2 = mesh.uv2.len() == mesh.positions.len();
    let has_skin = mesh.skin_node_indices.len() == mesh.positions.len()
        && mesh.skin_weights.len() == mesh.positions.len();
    let has_dangly = mesh.dangly_constraints.len() == mesh.positions.len();

    let mut map: HashMap<VertexKey, u32> = HashMap::with_capacity(mesh.positions.len());
    let mut remap = vec![0u32; mesh.positions.len()];

    let mut positions = Vec::with_capacity(mesh.positions.len());
    let mut normals = Vec::with_capacity(mesh.normals.len());
    let mut uv1 = Vec::with_capacity(mesh.uv1.len());
    let mut uv2 = if has_uv2 {
        Vec::with_capacity(mesh.uv2.len())
    } else {
        Vec::new()
    };
    let mut skin_node_indices = if has_skin {
        Vec::with_capacity(mesh.skin_node_indices.len())
    } else {
        Vec::new()
    };
    let mut skin_weights = if has_skin {
        Vec::with_capacity(mesh.skin_weights.len())
    } else {
        Vec::new()
    };
    let mut dangly_constraints = if has_dangly {
        Vec::with_capacity(mesh.dangly_constraints.len())
    } else {
        Vec::new()
    };

    for (i, remap_slot) in remap.iter_mut().enumerate().take(mesh.positions.len()) {
        let p = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
        let u1 = mesh.uv1.get(i).copied().unwrap_or([0.0, 0.0]);
        let u2 = if has_uv2 { mesh.uv2[i] } else { [0.0, 0.0] };
        let j = if has_skin {
            mesh.skin_node_indices[i]
        } else {
            [0; 4]
        };
        let w = if has_skin {
            mesh.skin_weights[i]
        } else {
            [0.0; 4]
        };
        let c = if has_dangly {
            mesh.dangly_constraints[i]
        } else {
            0.0
        };

        let key = VertexKey {
            pos: [
                quant(p[0], INV_EPS),
                quant(p[1], INV_EPS),
                quant(p[2], INV_EPS),
            ],
            norm: [
                quant(n[0], INV_EPS),
                quant(n[1], INV_EPS),
                quant(n[2], INV_EPS),
            ],
            uv1: [quant(u1[0], INV_EPS), quant(u1[1], INV_EPS)],
            uv2: [quant(u2[0], INV_EPS), quant(u2[1], INV_EPS)],
            joints: j,
            weights: [
                quant(w[0], INV_EPS),
                quant(w[1], INV_EPS),
                quant(w[2], INV_EPS),
                quant(w[3], INV_EPS),
            ],
            constraint: quant(c, 1e3),
        };

        let new_idx = *map.entry(key).or_insert_with(|| {
            let idx = positions.len() as u32;
            positions.push(p);
            normals.push(n);
            uv1.push(u1);
            if has_uv2 {
                uv2.push(u2);
            }
            if has_skin {
                skin_node_indices.push(j);
                skin_weights.push(w);
            }
            if has_dangly {
                dangly_constraints.push(c);
            }
            idx
        });
        *remap_slot = new_idx;
    }

    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    for &[a, b, c] in &mesh.triangles {
        let (Some(&na), Some(&nb), Some(&nc)) = (
            remap.get(a as usize),
            remap.get(b as usize),
            remap.get(c as usize),
        ) else {
            continue;
        };
        if na != nb && nb != nc && nc != na {
            triangles.push([na, nb, nc]);
        }
    }

    PreparedMesh {
        positions,
        normals,
        uv1,
        uv2,
        triangles,
        skin_node_indices,
        skin_weights,
        dangly_constraints,
    }
}

/// Computes smooth area-weighted vertex normals if a mesh lacks normals.
pub fn compute_vertex_normals(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<[f32; 3]> {
    let mut accum = vec![DVec3::ZERO; positions.len()];
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            continue;
        }
        let [pa, pb, pc] = [ia, ib, ic].map(|v| wide(positions[v]));
        let cross = (pb - pa).cross(pc - pa);
        accum[ia] += cross;
        accum[ib] += cross;
        accum[ic] += cross;
    }
    accum
        .into_iter()
        .map(|n| {
            let len = n.length();
            if len.is_finite() && len > 1e-12 {
                narrow(n / len)
            } else {
                [0.0, 0.0, 1.0]
            }
        })
        .collect()
}

/// MikkTSpace-compatible angle-weighted tangent space generator.
///
/// Returns `(mdx_basis, gltf_tangents)`:
/// - `mdx_basis[i] = [bitangent, tangent, normal]` (orthonormal frame for Odyssey MDX `tangent1`)
/// - `gltf_tangents[i] = [tx, ty, tz, sign]` where `bitangent = cross(normal, tangent) * sign`
pub fn compute_tangent_basis(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    triangles: &[[u32; 3]],
) -> (Vec<[[f32; 3]; 3]>, Vec<[f32; 4]>) {
    let n = positions.len();
    let mut tan_accum = vec![DVec3::ZERO; n];
    let mut bitan_accum = vec![DVec3::ZERO; n];

    if uvs.len() == n {
        for &[ia, ib, ic] in triangles {
            let (a, b, c) = (ia as usize, ib as usize, ic as usize);
            if a >= n || b >= n || c >= n {
                continue;
            }
            let [p0, p1, p2] = [a, b, c].map(|v| wide(positions[v]));
            let [uv0, uv1, uv2] = [a, b, c].map(|v| DVec2::from_array(uvs[v].map(f64::from)));

            let e1 = p1 - p0;
            let e2 = p2 - p0;
            let duv1 = uv1 - uv0;
            let duv2 = uv2 - uv0;
            let det = duv1.x * duv2.y - duv1.y * duv2.x;
            if !det.is_finite() || det.abs() < 1e-12 {
                continue;
            }
            let inv_det = 1.0 / det;
            let face_t = ((e1 * duv2.y - e2 * duv1.y) * inv_det).normalize_or_zero();
            let face_b = ((e2 * duv1.x - e1 * duv2.x) * inv_det).normalize_or_zero();

            // Corner-angle weighting (MikkTSpace-style).
            let corners = [
                (
                    a,
                    (p1 - p0).normalize_or_zero(),
                    (p2 - p0).normalize_or_zero(),
                ),
                (
                    b,
                    (p2 - p1).normalize_or_zero(),
                    (p0 - p1).normalize_or_zero(),
                ),
                (
                    c,
                    (p0 - p2).normalize_or_zero(),
                    (p1 - p2).normalize_or_zero(),
                ),
            ];
            for (vi, d1, d2) in corners {
                let angle = acos(d1.dot(d2).clamp(-1.0, 1.0));
                if angle.is_finite() && angle > 0.0 {
                    tan_accum[vi] += face_t * angle;
                    bitan_accum[vi] += face_b * angle;
                }
            }
        }
    }

    let mut mdx_basis = Vec::with_capacity(n);
    let mut gltf_tangents = Vec::with_capacity(n);
    for i in 0..n {
        let normal = normals
            .get(i)
            .copied()
            .map_or(DVec3::Z, wide)
            .normalize_or(DVec3::Z);

        let raw_t = tan_accum[i];
        let ortho_t = raw_t - normal * normal.dot(raw_t);
        let tangent = if ortho_t.length_squared() > 1e-10 {
            ortho_t.normalize()
        } else {
            // Deterministic orthogonal fallback for degenerate UVs.
            let ref_axis = if normal.z.abs() < 0.9 {
                DVec3::Z
            } else {
                DVec3::X
            };
            ref_axis.cross(normal).normalize()
        };

        let sign = if normal.cross(tangent).dot(bitan_accum[i]) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let bitangent = normal.cross(tangent) * sign;

        mdx_basis.push([bitangent, tangent, normal].map(narrow));
        gltf_tangents.push([tangent.x, tangent.y, tangent.z, sign].map(|v| v as f32));
    }

    (mdx_basis, gltf_tangents)
}

/// One compacted skin partition with at most `16` unique bones.
#[derive(Debug, Clone)]
pub struct SkinPartition {
    pub mesh: PreparedMesh,
    /// The vertex of the unsplit mesh that each vertex of `mesh` was copied from. Data that was
    /// computed once for the whole mesh, such as the tangents, is looked up by it, so a vertex
    /// on the border of two partitions carries the same bits in both.
    pub source: Vec<u32>,
    /// Ordered list of model node indices for slots `0..bone_nodes.len()` (`<= 16`).
    pub bone_nodes: Vec<u16>,
    /// Per-vertex 4 bone slots (`0..bone_nodes.len()`, or `-1.0` when weight is 0).
    pub vertex_slots: Vec<[f32; 4]>,
    pub vertex_weights: Vec<[f32; 4]>,
}

/// Partitioning error returned in strict mode when a `SKIN` mesh exceeds 16 bones.
#[derive(Debug, Clone)]
pub struct SkinLimitError {
    pub bone_vertex_counts: Vec<(u16, usize)>,
}

/// The most meshes that one skinned mesh is split into.
pub const MAX_SKIN_PARTS: usize = 64;

/// The error for a mesh with the bones `counts`, the most used bone first.
fn limit_error(counts: BTreeMap<u16, usize>) -> SkinLimitError {
    let mut list: Vec<(u16, usize)> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    SkinLimitError {
        bone_vertex_counts: list,
    }
}

/// Partitions a skinned [`PreparedMesh`] into one or more [`SkinPartition`]s, each
/// referencing at most `max_bones` (16) unique bones.
///
/// A vertex that several partitions use is copied to each with the same bits in its position,
/// normal, texture place and weights ([`SkinPartition::source`]).
///
/// When `auto_split` is `false` and the mesh uses more than `max_bones` bones,
/// returns `Err(SkinLimitError)` with per-bone vertex counts instead of silently
/// dropping bone weights.
pub fn partition_skin_mesh(
    mesh: &PreparedMesh,
    max_bones: usize,
    auto_split: bool,
) -> Result<Vec<SkinPartition>, SkinLimitError> {
    let vcount = mesh.positions.len();
    let mut bone_counts: BTreeMap<u16, usize> = BTreeMap::new();
    for vi in 0..vcount {
        let joints = mesh.skin_node_indices[vi];
        let weights = mesh.skin_weights[vi];
        let mut seen_on_v = [None; 4];
        for k in 0..4 {
            if weights[k] > 0.0 {
                let b = joints[k];
                if !seen_on_v.contains(&Some(b)) {
                    seen_on_v[k] = Some(b);
                    *bone_counts.entry(b).or_insert(0) += 1;
                }
            }
        }
    }

    if bone_counts.len() <= max_bones {
        let all_tris: Vec<usize> = (0..mesh.triangles.len()).collect();
        return Ok(vec![build_partition(mesh, &all_tris)]);
    }

    if !auto_split {
        return Err(limit_error(bone_counts));
    }

    // The bones of each triangle (up to 12).
    let tri_bones: Vec<Vec<u16>> = mesh
        .triangles
        .iter()
        .map(|&[a, b, c]| {
            let mut set = BTreeSet::new();
            for v in [a as usize, b as usize, c as usize] {
                if v < vcount {
                    for k in 0..4 {
                        if mesh.skin_weights[v][k] > 0.0 {
                            set.insert(mesh.skin_node_indices[v][k]);
                        }
                    }
                }
            }
            set.into_iter().collect()
        })
        .collect();

    // The clustering replaces the greedy split only when it needs fewer partitions, so a mesh
    // that the greedy split already handles well packs to the same bytes as before.
    let greedy = greedy_groups(&tri_bones, max_bones);
    let clustered =
        clustered_groups(&tri_bones, max_bones).filter(|groups| groups.len() <= MAX_SKIN_PARTS);
    let groups = match (greedy, clustered) {
        (Some(greedy), Some(clustered)) if clustered.len() < greedy.len() => clustered,
        (Some(greedy), _) => greedy,
        (None, Some(clustered)) => clustered,
        (None, None) => return Err(limit_error(bone_counts)),
    };
    Ok(groups
        .iter()
        .map(|tris| build_partition(mesh, tris))
        .collect())
}

/// Grows one group of triangles after the other. Each group takes the triangle that adds the
/// fewest new bones until no remaining triangle fits within `max_bones`. Returns `None` when it
/// needs more than [`MAX_SKIN_PARTS`] groups.
fn greedy_groups(tri_bones: &[Vec<u16>], max_bones: usize) -> Option<Vec<Vec<usize>>> {
    let mut remaining: Vec<usize> = (0..tri_bones.len()).collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();

    while !remaining.is_empty() {
        if groups.len() == MAX_SKIN_PARTS {
            return None;
        }
        let mut current_bones: BTreeSet<u16> = BTreeSet::new();
        let mut current_tris: Vec<usize> = Vec::new();

        // Seed with the first remaining triangle.
        let seed = remaining.swap_remove(0);
        for &b in &tri_bones[seed] {
            current_bones.insert(b);
        }
        current_tris.push(seed);

        loop {
            // Fast pass: absorb every remaining triangle already covered by `current_bones`.
            let mut absorbed = false;
            let mut i = 0;
            while i < remaining.len() {
                let ti = remaining[i];
                if tri_bones[ti].iter().all(|b| current_bones.contains(b)) {
                    current_tris.push(remaining.swap_remove(i));
                    absorbed = true;
                } else {
                    i += 1;
                }
            }

            if remaining.is_empty() || current_bones.len() >= max_bones {
                break;
            }

            // Pick the remaining triangle that adds the fewest new bones and still fits.
            let mut best_pos: Option<usize> = None;
            let mut best_add = usize::MAX;
            for (pos, &ti) in remaining.iter().enumerate() {
                let add = tri_bones[ti]
                    .iter()
                    .filter(|b| !current_bones.contains(b))
                    .count();
                if current_bones.len() + add <= max_bones && add < best_add {
                    best_add = add;
                    best_pos = Some(pos);
                    if add == 1 {
                        break;
                    }
                }
            }

            if let Some(pos) = best_pos {
                let ti = remaining.swap_remove(pos);
                for &b in &tri_bones[ti] {
                    current_bones.insert(b);
                }
                current_tris.push(ti);
            } else if !absorbed {
                break;
            }
        }

        current_tris.sort_unstable();
        groups.push(current_tris);
    }
    Some(groups)
}

/// How many times `clustered_groups` tries again with other choices.
const CLUSTER_ROUNDS: u32 = 48;
/// How many of the uncovered bone sets `clustered_groups` tries to grow each group from.
const CLUSTER_SEEDS: usize = 48;
/// How many times `clustered_groups` tries to do with one group fewer.
const CLUSTER_REPAIRS: u32 = 300;
/// How many seeds it tries for a group then.
const CLUSTER_REPAIR_SEEDS: usize = 8;

/// Splits the triangles by their bone sets into as few groups of at most `max_bones` bones as a
/// repeated greedy cover finds. Each round picks, again and again, the group of bones that
/// covers the most triangles that are still uncovered. Later rounds weigh the sets differently,
/// from a fixed seed, so the result is the same on every run.
///
/// Returns `None` when the mesh has more than 128 bones or a triangle needs more than
/// `max_bones` bones on its own.
fn clustered_groups(tri_bones: &[Vec<u16>], max_bones: usize) -> Option<Vec<Vec<usize>>> {
    let bones: BTreeSet<u16> = tri_bones.iter().flatten().copied().collect();
    if bones.len() > 128 {
        return None;
    }
    let slot: HashMap<u16, u32> = bones.iter().copied().zip(0u32..).collect();
    let masks: Vec<u128> = tri_bones
        .iter()
        .map(|set| set.iter().fold(0u128, |mask, b| mask | 1 << slot[b]))
        .collect();
    let most = u32::try_from(max_bones).ok()?;
    if masks.iter().any(|mask| mask.count_ones() > most) {
        return None;
    }

    // The bone sets that no other set contains, each with its number of triangles. A smaller
    // set is covered by whichever group takes a set around it.
    let mut counts: BTreeMap<u128, u64> = BTreeMap::new();
    for &mask in &masks {
        *counts.entry(mask).or_insert(0) += 1;
    }
    let mut by_size: Vec<u128> = counts.keys().copied().collect();
    by_size.sort_by_key(|mask| (std::cmp::Reverse(mask.count_ones()), *mask));
    let mut sets: Vec<(u128, u64)> = Vec::new();
    for mask in by_size {
        match sets.iter_mut().find(|(outer, _)| mask & !outer == 0) {
            Some((_, count)) => *count += counts[&mask],
            None => sets.push((mask, counts[&mask])),
        }
    }

    let mut best: Option<Vec<u128>> = None;
    let mut state = 0x9E37_79B9u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for round in 0..CLUSTER_ROUNDS {
        let mut open: Vec<(u128, f64)> = sets
            .iter()
            .map(|&(mask, count)| {
                // Few triangles with many bones are the hard ones to place, so a set's worth
                // grows only slowly with its triangles.
                let shake = 0.8 * f64::from(random()) / f64::from(u32::MAX);
                let shake = if round == 0 { 1.0 } else { 0.6 + shake };
                (mask, (1.0 + log(count as f64)) * shake)
            })
            .collect();
        let mut groups: Vec<u128> = Vec::new();
        while !open.is_empty() && best.as_ref().is_none_or(|b| groups.len() + 1 < b.len()) {
            let stride = open.len().div_ceil(CLUSTER_SEEDS);
            let grown = open
                .iter()
                .step_by(stride)
                .map(|&(seed, _)| grow_group(seed, &open, most))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((group, _)) = grown else { break };
            open.retain(|(mask, _)| mask & !group != 0);
            groups.push(group);
        }
        if open.is_empty() && best.as_ref().is_none_or(|b| groups.len() < b.len()) {
            best = Some(groups);
        }
    }

    // Two to four groups that lie together are taken out and grown again, which now and then
    // needs one group fewer.
    let mut groups = best?;
    for _ in 0..CLUSTER_REPAIRS {
        if groups.len() < 3 {
            break;
        }
        let first = groups[random() as usize % groups.len()];
        let mut near: Vec<(u32, u128)> = groups
            .iter()
            .map(|&group| ((group & first).count_ones() * 8 + random() % 24, group))
            .collect();
        near.sort_by_key(|&(shared, group)| (std::cmp::Reverse(shared), group));
        let out = 2 + random() as usize % 3;
        let mut next: Vec<u128> = near.iter().skip(out).map(|&(_, group)| group).collect();
        let mut open: Vec<(u128, f64)> = sets
            .iter()
            .filter(|(mask, _)| next.iter().all(|group| mask & !group != 0))
            .map(|&(mask, count)| {
                let shake = 0.4 + 1.2 * f64::from(random()) / f64::from(u32::MAX);
                (mask, (1.0 + log(count as f64)) * shake)
            })
            .collect();
        while !open.is_empty() && next.len() < groups.len() {
            let stride = open.len().div_ceil(CLUSTER_REPAIR_SEEDS);
            let grown = open
                .iter()
                .step_by(stride)
                .map(|&(seed, _)| grow_group(seed, &open, most))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((group, _)) = grown else { break };
            open.retain(|(mask, _)| mask & !group != 0);
            next.push(group);
        }
        // An equal number is taken too, so the search moves on.
        if open.is_empty() {
            groups = next;
        }
    }

    let mut tris: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    for (ti, mask) in masks.iter().enumerate() {
        let at = groups.iter().position(|group| mask & !group == 0)?;
        tris[at].push(ti);
    }
    tris.retain(|group| !group.is_empty());
    Some(tris)
}

/// Grows the bone set `seed` by the sets of `open` that give the most worth for each new bone,
/// until no other fits within `most` bones. Returns the bones and the worth they cover.
fn grow_group(seed: u128, open: &[(u128, f64)], most: u32) -> (u128, f64) {
    let mut group = seed;
    loop {
        let mut next: Option<(f64, u128)> = None;
        for &(mask, worth) in open {
            let new = (mask & !group).count_ones();
            if new == 0 || (group | mask).count_ones() > most {
                continue;
            }
            let gain = worth / f64::from(new * new);
            if next.is_none_or(|(best, _)| gain > best) {
                next = Some((gain, mask));
            }
        }
        match next {
            Some((_, mask)) => group |= mask,
            None => break,
        }
    }
    let worth = (open.iter())
        .filter(|(mask, _)| mask & !group == 0)
        .map(|(_, worth)| worth)
        .sum();
    (group, worth)
}

fn build_partition(mesh: &PreparedMesh, tri_indices: &[usize]) -> SkinPartition {
    let has_uv2 = mesh.uv2.len() == mesh.positions.len();
    let has_dangly = mesh.dangly_constraints.len() == mesh.positions.len();

    let mut vert_remap: HashMap<u32, u32> = HashMap::new();
    let mut source = Vec::new();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv1 = Vec::new();
    let mut uv2 = Vec::new();
    let mut skin_node_indices = Vec::new();
    let mut skin_weights = Vec::new();
    let mut dangly_constraints = Vec::new();
    let mut triangles = Vec::with_capacity(tri_indices.len());
    let mut bone_set: BTreeSet<u16> = BTreeSet::new();

    for &ti in tri_indices {
        let tri = mesh.triangles[ti];
        let mut new_tri = [0u32; 3];
        for (corner, &old_v) in tri.iter().enumerate() {
            let new_v = *vert_remap.entry(old_v).or_insert_with(|| {
                let idx = positions.len() as u32;
                let ov = old_v as usize;
                source.push(old_v);
                positions.push(mesh.positions[ov]);
                normals.push(mesh.normals.get(ov).copied().unwrap_or([0.0, 0.0, 1.0]));
                uv1.push(mesh.uv1.get(ov).copied().unwrap_or([0.0, 0.0]));
                if has_uv2 {
                    uv2.push(mesh.uv2[ov]);
                }
                let joints = mesh.skin_node_indices[ov];
                let weights = mesh.skin_weights[ov];
                for k in 0..4 {
                    if weights[k] > 0.0 {
                        bone_set.insert(joints[k]);
                    }
                }
                skin_node_indices.push(joints);
                skin_weights.push(weights);
                if has_dangly {
                    dangly_constraints.push(mesh.dangly_constraints[ov]);
                }
                idx
            });
            new_tri[corner] = new_v;
        }
        triangles.push(new_tri);
    }

    let bone_nodes: Vec<u16> = bone_set.into_iter().collect();
    let bone_to_slot: HashMap<u16, f32> = bone_nodes
        .iter()
        .enumerate()
        .map(|(slot, &node)| (node, slot as f32))
        .collect();

    let mut vertex_slots = Vec::with_capacity(positions.len());
    let mut vertex_weights = Vec::with_capacity(positions.len());
    for i in 0..positions.len() {
        let mut slots = [-1.0f32; 4];
        let mut weights = [0.0f32; 4];
        let mut sum = 0.0f32;
        for k in 0..4 {
            let w = skin_weights[i][k];
            if w > 0.0
                && let Some(&slot) = bone_to_slot.get(&skin_node_indices[i][k])
            {
                slots[k] = slot;
                weights[k] = w;
                sum += w;
            }
        }
        if sum > 0.0 {
            for w in &mut weights {
                *w /= sum;
            }
        } else if !bone_nodes.is_empty() {
            slots[0] = 0.0;
            weights[0] = 1.0;
        }
        vertex_slots.push(slots);
        vertex_weights.push(weights);
    }

    SkinPartition {
        mesh: PreparedMesh {
            positions,
            normals,
            uv1,
            uv2,
            triangles,
            skin_node_indices,
            skin_weights,
            dangly_constraints,
        },
        source,
        bone_nodes,
        vertex_slots,
        vertex_weights,
    }
}

/// Tom Forsyth linear-speed vertex-cache triangle reordering (`--optimize-cache`).
pub fn optimize_vertex_cache(vertex_count: usize, triangles: &[[u32; 3]]) -> Vec<[u32; 3]> {
    const CACHE_SIZE: usize = 32;
    let tri_count = triangles.len();
    if tri_count <= 2 || vertex_count == 0 {
        return triangles.to_vec();
    }

    // Build vertex -> incident triangles adjacency.
    let mut valence = vec![0u32; vertex_count];
    for &[a, b, c] in triangles {
        for v in [a as usize, b as usize, c as usize] {
            if v < vertex_count {
                valence[v] += 1;
            }
        }
    }
    let mut offsets = vec![0usize; vertex_count + 1];
    for v in 0..vertex_count {
        offsets[v + 1] = offsets[v] + valence[v] as usize;
    }
    let mut v_tris = vec![0usize; offsets[vertex_count]];
    let mut cursor = offsets[..vertex_count].to_vec();
    for (ti, &[a, b, c]) in triangles.iter().enumerate() {
        for v in [a as usize, b as usize, c as usize] {
            if v < vertex_count {
                v_tris[cursor[v]] = ti;
                cursor[v] += 1;
            }
        }
    }

    let score_vertex = |cache_pos: i32, active_tris: u32| -> f32 {
        if active_tris == 0 {
            return -1.0;
        }
        let mut score = if cache_pos < 0 {
            0.0
        } else if cache_pos < 3 {
            0.75
        } else {
            let s = 1.0 - (cache_pos - 3) as f32 / (CACHE_SIZE - 3) as f32;
            let s = s.fmax(0.0);
            s * s.sqrt()
        };
        score += 2.0 / (active_tris as f32).sqrt();
        score
    };

    let mut active_tris = valence;
    let mut cache_pos = vec![-1i32; vertex_count];
    let mut v_score: Vec<f32> = (0..vertex_count)
        .map(|v| score_vertex(-1, active_tris[v]))
        .collect();
    let mut t_score: Vec<f32> = triangles
        .iter()
        .map(|&[a, b, c]| {
            v_score.get(a as usize).copied().unwrap_or(0.0)
                + v_score.get(b as usize).copied().unwrap_or(0.0)
                + v_score.get(c as usize).copied().unwrap_or(0.0)
        })
        .collect();
    let mut emitted = vec![false; tri_count];
    let mut cache: Vec<usize> = Vec::with_capacity(CACHE_SIZE + 3);
    let mut out = Vec::with_capacity(tri_count);
    let mut scan_hint = 0usize;

    let find_best_unemitted =
        |scan: &mut usize, emitted: &[bool], t_score: &[f32]| -> Option<usize> {
            while *scan < emitted.len() && emitted[*scan] {
                *scan += 1;
            }
            let mut best = None;
            let mut best_s = f32::NEG_INFINITY;
            for ti in *scan..emitted.len() {
                if !emitted[ti] && t_score[ti] > best_s {
                    best_s = t_score[ti];
                    best = Some(ti);
                }
            }
            best
        };

    let mut next_tri = find_best_unemitted(&mut scan_hint, &emitted, &t_score);
    while let Some(ti) = next_tri {
        emitted[ti] = true;
        let tri = triangles[ti];
        out.push(tri);

        // Decrement active valence and move vertices to front of LRU cache.
        let mut touched_verts = Vec::with_capacity(CACHE_SIZE + 3);
        for v in [tri[0] as usize, tri[1] as usize, tri[2] as usize] {
            if v < vertex_count {
                active_tris[v] = active_tris[v].saturating_sub(1);
                if let Some(pos) = cache.iter().position(|&cv| cv == v) {
                    cache.remove(pos);
                }
                cache.insert(0, v);
            }
        }
        // Update cache positions & collect all vertices whose score may have changed.
        for (pos, &v) in cache.iter().enumerate() {
            cache_pos[v] = if pos < CACHE_SIZE { pos as i32 } else { -1 };
            touched_verts.push(v);
        }
        cache.truncate(CACHE_SIZE);

        let mut best_local: Option<(usize, f32)> = None;
        for &v in &touched_verts {
            let old = v_score[v];
            let new = score_vertex(cache_pos[v], active_tris[v]);
            let delta = new - old;
            v_score[v] = new;
            for &inc_ti in &v_tris[offsets[v]..offsets[v + 1]] {
                if !emitted[inc_ti] {
                    t_score[inc_ti] += delta;
                    if best_local.is_none_or(|(_, s)| t_score[inc_ti] > s) {
                        best_local = Some((inc_ti, t_score[inc_ti]));
                    }
                }
            }
        }

        next_tri = best_local
            .map(|(ti, _)| ti)
            .or_else(|| find_best_unemitted(&mut scan_hint, &emitted, &t_score));
    }

    out
}

/// Duplicates every triangle with reversed winding, flipped normal, and position
/// offset along `-normal * offset_m` (for single-sided hair meshes).
pub fn apply_backface_offset(mesh: &mut PreparedMesh, offset_m: f32) {
    let orig_v = mesh.positions.len();
    let orig_t = mesh.triangles.len();
    let has_uv2 = mesh.uv2.len() == orig_v;
    let has_skin = mesh.skin_node_indices.len() == orig_v && mesh.skin_weights.len() == orig_v;
    let has_dangly = mesh.dangly_constraints.len() == orig_v;

    mesh.positions.reserve(orig_v);
    mesh.normals.reserve(orig_v);
    mesh.uv1.reserve(orig_v);
    if has_uv2 {
        mesh.uv2.reserve(orig_v);
    }
    if has_skin {
        mesh.skin_node_indices.reserve(orig_v);
        mesh.skin_weights.reserve(orig_v);
    }
    if has_dangly {
        mesh.dangly_constraints.reserve(orig_v);
    }

    for i in 0..orig_v {
        let p = mesh.positions[i];
        let n = mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
        mesh.positions.push([
            p[0] - n[0] * offset_m,
            p[1] - n[1] * offset_m,
            p[2] - n[2] * offset_m,
        ]);
        mesh.normals.push([-n[0], -n[1], -n[2]]);
        mesh.uv1
            .push(mesh.uv1.get(i).copied().unwrap_or([0.0, 0.0]));
        if has_uv2 {
            mesh.uv2.push(mesh.uv2[i]);
        }
        if has_skin {
            mesh.skin_node_indices.push(mesh.skin_node_indices[i]);
            mesh.skin_weights.push(mesh.skin_weights[i]);
        }
        if has_dangly {
            mesh.dangly_constraints.push(mesh.dangly_constraints[i]);
        }
    }

    let base = orig_v as u32;
    mesh.triangles.reserve(orig_t);
    for ti in 0..orig_t {
        let [a, b, c] = mesh.triangles[ti];
        mesh.triangles.push([base + a, base + c, base + b]);
    }
}

/// C² quintic smootherstep (`6t^5 - 15t^4 + 10t^3`) clamped to `[0, 1]`.
#[inline]
pub fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Declaratively bakes Odyssey dangly constraints (`0.0..=255.0`) along a
/// world-space curved top rim using C² quintic `smootherstep` + linear blend.
///
/// Matches `kjk`'s `PartDanglyMesh::Animate` (`crates/game/src/dangly.rs`) and
/// `crates/loose_wear/src/hair.rs`:
/// - `0.0` pins a vertex completely (zero displacement / skipped by spring).
/// - Non-zero constraints map to `freedom = 1 - constraint / 255`.
///
/// Matches `tools/character_remaster/blender/body_physics.py`:
/// 1. Transforms positions into KOTOR world space via `node_world`.
/// 2. Welds duplicate UV-seam vertices at `1e-4` m and finds connected
///    components; tiny hardware/strap islands (`< cfg.min_comp_verts`) stay
///    rigidly pinned at `0.0`.
/// 3. Computes a local `18 mm` width-window maximum world-Z envelope per
///    component and Gaussian-smooths it (`sigma = 15 mm`).
/// 4. Pins vertices with `z >= z_top - pin_rim_m` at `0.0` and ramps freedom
///    smoothly below that line using `0.85 * smootherstep(d / ramp_frac) + 0.15 * d`
///    clamped to `[0.008, max_freedom]`.
pub fn bake_dangly_curved_rim(
    positions: &[[f32; 3]],
    triangles: &[[u32; 3]],
    node_world: DMat4,
    cfg: &CurvedRimMeta,
) -> Vec<f32> {
    if positions.is_empty() {
        return Vec::new();
    }

    const WELD_M: f32 = 1e-4;
    const LINEAR_BLEND: f32 = 0.15;
    const MIN_FREEDOM: f32 = 0.008;

    let width_idx = match cfg.width_axis.to_ascii_lowercase() {
        'y' => 1,
        'z' => 2,
        _ => 0,
    };
    let drop_idx = if width_idx == 2 { 1 } else { 2 };

    let wpts: Vec<[f32; 3]> = positions
        .iter()
        .map(|&p| narrow(node_world.transform_point3(wide(p))))
        .collect();

    let comps = if triangles.is_empty() {
        vec![(0..positions.len()).collect::<Vec<usize>>()]
    } else {
        welded_components(&wpts, triangles, WELD_M)
    };

    let mut constraints = vec![0.0f32; positions.len()];
    let max_freedom = cfg.max_freedom.clamp(0.0, 1.0);
    let ramp_frac = cfg.ramp_frac.clamp(1e-4, 1.0);

    for comp in comps {
        if !triangles.is_empty() && comp.len() < cfg.min_comp_verts {
            // Tiny hardware/strap islands stay rigidly pinned (`0.0`).
            continue;
        }
        let cu: Vec<f32> = comp.iter().map(|&vi| wpts[vi][width_idx]).collect();
        let cz: Vec<f32> = comp.iter().map(|&vi| wpts[vi][drop_idx]).collect();
        let zmin = cz.iter().copied().fold(f32::INFINITY, fmin);

        let z_top = top_line(&cu, &cz);

        let floor_freedom = MIN_FREEDOM.fmin(max_freedom);
        for (k, &vi) in comp.iter().enumerate() {
            let top_line = z_top[k] - cfg.pin_rim_m;
            if cz[k] >= top_line {
                constraints[vi] = 0.0;
            } else {
                let hang_len = (top_line - zmin).fmax(1e-4);
                let d = ((top_line - cz[k]) / hang_len).clamp(0.0, 1.0);
                let s = smootherstep(d / ramp_frac);
                let u = (1.0 - LINEAR_BLEND) * s + LINEAR_BLEND * d;
                let freedom = if max_freedom > 0.0 {
                    (max_freedom * u).clamp(floor_freedom, max_freedom)
                } else {
                    0.0
                };
                constraints[vi] = (255.0 * (1.0 - freedom)).clamp(0.0, 255.0);
            }
        }
    }

    constraints
}

/// The smoothed height of the top edge of a piece of cloth above each of its
/// vertices. `across` has the place of each vertex along the edge and `height`
/// its height, in metres.
///
/// The vertices are put into strips of 1 mm along the edge. The work for a
/// strip depends on the number of strips near it, and not on the number of
/// vertices, so a mesh with all its vertices in one place takes no longer than
/// another mesh.
fn top_line(across: &[f32], height: &[f32]) -> Vec<f32> {
    const STRIPS_PER_M: f64 = 1_000.0;
    /// The strips to each side whose highest vertex counts.
    const TOP_REACH: i64 = 18;
    /// The strips to each side that take part in the smoothing, and the
    /// strips after which a height counts much less.
    const SMOOTH_REACH: i64 = 90;
    const SMOOTH_SIGMA: f64 = 15.0;

    struct Strip {
        at: i64,
        top: f32,
        vertices: f64,
    }

    let strip_of = |&u: &f32| (f64::from(u) * STRIPS_PER_M).floor() as i64;
    let places: Vec<i64> = across.iter().map(strip_of).collect();
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&k| places[k]);
    let mut strips: Vec<Strip> = Vec::new();
    for &k in &order {
        match strips.last_mut() {
            Some(last) if last.at == places[k] => {
                last.top = last.top.fmax(height[k]);
                last.vertices += 1.0;
            }
            _ => strips.push(Strip {
                at: places[k],
                top: height[k],
                vertices: 1.0,
            }),
        }
    }

    // The strips at most `reach` to each side of each strip.
    let near = |reach: i64| {
        let (mut left, mut right) = (0usize, 0usize);
        let strips = &strips;
        (strips.iter()).map(move |strip| {
            while strips[left].at < strip.at.saturating_sub(reach) {
                left += 1;
            }
            while right < strips.len() && strips[right].at <= strip.at.saturating_add(reach) {
                right += 1;
            }
            left..right
        })
    };
    let tops: Vec<f32> = near(TOP_REACH)
        .map(|window| (strips[window].iter()).fold(f32::NEG_INFINITY, |top, s| top.fmax(s.top)))
        .collect();
    let weights: Vec<f64> = (0..=SMOOTH_REACH)
        .map(|away| {
            let far = away as f64 / SMOOTH_SIGMA;
            pow(std::f64::consts::E, -0.5 * far * far)
        })
        .collect();
    let smooth: Vec<f32> = near(SMOOTH_REACH)
        .zip(&strips)
        .map(|(window, strip)| {
            let (mut sum, mut total) = (0.0f64, 0.0f64);
            for (other, &top) in strips[window.clone()].iter().zip(&tops[window]) {
                let weight = other.vertices * weights[other.at.abs_diff(strip.at) as usize];
                total += weight;
                sum += weight * f64::from(top);
            }
            (sum / total) as f32
        })
        .collect();

    let mut out = vec![0.0f32; places.len()];
    let mut strip = 0usize;
    for &k in &order {
        while strips[strip].at < places[k] {
            strip += 1;
        }
        out[k] = smooth[strip];
    }
    out
}

/// Connected components after welding duplicate UV-seam vertices at `weld_m`
/// (matches `loose::tress::WELD` and `body_physics.py::_welded_components`).
fn welded_components(wpts: &[[f32; 3]], triangles: &[[u32; 3]], weld_m: f32) -> Vec<Vec<usize>> {
    let inv_weld = 1.0 / weld_m.fmax(1e-9);
    let mut place_of: HashMap<[i64; 3], usize> = HashMap::with_capacity(wpts.len());
    let mut welded: Vec<usize> = Vec::with_capacity(wpts.len());
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();

    for (i, p) in wpts.iter().enumerate() {
        let key = [
            (p[0] * inv_weld).round() as i64,
            (p[1] * inv_weld).round() as i64,
            (p[2] * inv_weld).round() as i64,
        ];
        let rep = *place_of.entry(key).or_insert(i);
        welded.push(rep);
        members.entry(rep).or_insert_with(Vec::new).push(i);
    }

    let mut adj: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= welded.len() || ib >= welded.len() || ic >= welded.len() {
            continue;
        }
        let edges = [
            (welded[ia], welded[ib]),
            (welded[ib], welded[ic]),
            (welded[ic], welded[ia]),
        ];
        for (u, v) in edges {
            if u != v {
                adj.entry(u).or_insert_with(HashSet::new).insert(v);
                adj.entry(v).or_insert_with(HashSet::new).insert(u);
            }
        }
    }

    let mut visited: HashSet<usize> = HashSet::with_capacity(members.len());
    let mut comps: Vec<Vec<usize>> = Vec::new();
    let mut roots: Vec<usize> = members.keys().copied().collect();
    roots.sort_unstable();

    for root in roots {
        if !visited.insert(root) {
            continue;
        }
        let mut stack = vec![root];
        let mut comp_verts = Vec::new();
        while let Some(u) = stack.pop() {
            if let Some(vs) = members.get(&u) {
                comp_verts.extend_from_slice(vs);
            }
            if let Some(nbs) = adj.get(&u) {
                for &nb in nbs {
                    if visited.insert(nb) {
                        stack.push(nb);
                    }
                }
            }
        }
        // A hash set lists its members in a different order in each run.
        comp_verts.sort_unstable();
        comps.push(comp_verts);
    }
    comps
}

/// Facial speech & blink bones verified against `game::face` and `game::speech`.
/// Vertices weighted to any of these bones are locked during `meshopt` LOD
/// simplification so dialogue lip-sync, jaw opening, and eyelid closure stay
/// watertight and artifact-free even at LOD2.
pub const FACIAL_LOCK_BONES: &[&str] = &[
    "eyellid",
    "eyerlid",
    "f_um_g",
    "f_llm_g",
    "f_rlm_g",
    "f_lmc_g",
    "f_rmc_g",
    "f_jaw_g",
    "f_tonguetip_g",
    "f_lns_g",
    "f_rns_g",
];

/// The prefix of the face bones that kjk computes from a head's face file (`fx_00` and so on).
pub const FACE_BONE_PREFIX: &str = "fx_";

/// The bones of the games' heads that a face file may read (docs/FACE.md). A head with `fx_`
/// bones keeps all of them, also those whose own mesh it replaces.
pub const FACE_DRIVER_BONES: &[&str] = &[
    "f_jaw_g",
    "f_um_g",
    "f_lmc_g",
    "f_rmc_g",
    "f_llm_g",
    "f_rlm_g",
    "f_tonguetip_g",
    "f_lbrw_g",
    "f_rbrw_g",
    "f_mdbrw_g",
    "f_llweye_g",
    "f_rlweye_g",
    "f_lns_g",
    "f_rns_g",
    "eyela",
    "eyera",
    "eyellid",
    "eyerlid",
    "neck_g",
    "head_g",
    "necklwr_g",
];

/// Places on a face that is skinned to `fx_` bones where LOD simplification keeps every vertex,
/// each a node and the radius around it in metres. These are the lips, and the eyelids with the
/// skin next to them, which the eyeball would come through if it were flatter. All other skin of such a face may be simplified, because locking every vertex of an
/// `fx_` bone would lock the whole face.
pub const FACE_LOCK_PLACES: &[(&str, f32)] = &[
    ("f_um_g", 0.012),
    ("f_lmc_g", 0.012),
    ("f_rmc_g", 0.012),
    ("f_llm_g", 0.012),
    ("f_rlm_g", 0.012),
    ("eyela", 0.024),
    ("eyera", 0.024),
];

/// Configuration for `simplify_prepared_mesh`.
#[derive(Debug, Clone, Copy)]
pub struct SimplifyConfig {
    /// Target triangle fraction (`0.0..=1.0`, e.g. `0.50` for LOD1, `0.25` for LOD2).
    pub target_ratio: f32,
    /// Maximum allowed absolute geometric error in metres (`SimplifyOptions::ErrorAbsolute`).
    pub target_error_m: f32,
    /// Meshes with fewer triangles than this threshold are kept untouched.
    pub min_triangles: usize,
}

/// Simplifies a deduplicated `PreparedMesh` via `meshopt::simplify::simplify_with_attributes_and_locks`
/// while preserving UV-seam coincidence, open boundaries (neck, wrists, ankles, hair edges),
/// facial speech/blink vertices, pinned dangly rims, normals, UVs, and skin weights.
pub fn simplify_prepared_mesh(
    mesh: &PreparedMesh,
    locked_bone_nodes: &HashSet<u16>,
    is_dangly: bool,
    config: SimplifyConfig,
) -> PreparedMesh {
    simplify_prepared_mesh_locked(mesh, locked_bone_nodes, |_| false, is_dangly, config)
}

/// [`simplify_prepared_mesh`] that also keeps every vertex whose place `keep` answers for.
pub fn simplify_prepared_mesh_locked(
    mesh: &PreparedMesh,
    locked_bone_nodes: &HashSet<u16>,
    keep: impl Fn([f32; 3]) -> bool,
    is_dangly: bool,
    config: SimplifyConfig,
) -> PreparedMesh {
    let tri_count = mesh.triangles.len();
    let vert_count = mesh.positions.len();
    if vert_count == 0
        || tri_count < config.min_triangles
        || !config.target_ratio.is_finite()
        || config.target_ratio >= 0.999
    {
        return mesh.clone();
    }

    // Snap near-coincident UV-seam / hard-normal duplicate vertices to exact
    // bit-identical positions so meshoptimizer's spatial position hash treats
    // interior UV seams as topological interior edges while `LockBorder` locks
    // only true open geometric boundaries (neck seam, wrists, ankles, hair rim).
    const INV_SNAP_EPS: f32 = 1e5;
    let mut pos_reps: HashMap<[i32; 3], [f32; 3]> = HashMap::with_capacity(vert_count);
    let mut snapped_positions: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
    for &p in &mesh.positions {
        let key = [
            quant(p[0], INV_SNAP_EPS),
            quant(p[1], INV_SNAP_EPS),
            quant(p[2], INV_SNAP_EPS),
        ];
        let rep = *pos_reps.entry(key).or_insert(p);
        snapped_positions.push(rep);
    }

    // Pack snapped positions as tightly-packed `[f32; 3]` bytes (stride = 12).
    let mut pos_bytes = Vec::with_capacity(vert_count * 12);
    for p in &snapped_positions {
        for c in p {
            pos_bytes.extend_from_slice(&c.to_ne_bytes());
        }
    }
    let Ok(adapter) = meshopt::VertexDataAdapter::new(&pos_bytes, 12, 0) else {
        return mesh.clone();
    };

    // Pack `[nx, ny, nz, u, v]` attribute stream (5 f32s = 20 bytes stride).
    const ATTR_FLOATS: usize = 5;
    const ATTR_STRIDE: usize = ATTR_FLOATS * std::mem::size_of::<f32>();
    const ATTR_WEIGHTS: [f32; ATTR_FLOATS] = [0.5, 0.5, 0.5, 1.0, 1.0];
    assert!(
        ATTR_STRIDE <= 256 && ATTR_WEIGHTS.len() <= 32,
        "meshopt attribute limits exceeded"
    );
    let mut attrs = Vec::with_capacity(vert_count * ATTR_FLOATS);
    for i in 0..vert_count {
        let n = mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
        let uv = mesh.uv1.get(i).copied().unwrap_or([0.0, 0.0]);
        attrs.extend_from_slice(&[n[0], n[1], n[2], uv[0], uv[1]]);
    }

    // Build per-vertex lock slice (`&[bool]`): lock facial speech/blink bone
    // vertices and pinned dangly rim vertices (`constraint == 0.0`).
    let has_skin =
        mesh.skin_node_indices.len() == vert_count && mesh.skin_weights.len() == vert_count;
    let has_dangly = mesh.dangly_constraints.len() == vert_count;
    let mut locks = vec![false; vert_count];
    for (i, locked) in locks.iter_mut().enumerate() {
        if has_skin && !locked_bone_nodes.is_empty() {
            let nodes = mesh.skin_node_indices[i];
            let weights = mesh.skin_weights[i];
            if (0..4).any(|k| weights[k] > 0.01 && locked_bone_nodes.contains(&nodes[k])) {
                *locked = true;
            }
        }
        if is_dangly && has_dangly && mesh.dangly_constraints[i] <= 0.001 {
            *locked = true;
        }
        *locked |= keep(mesh.positions[i]);
    }

    let mut indices = Vec::with_capacity(tri_count * 3);
    for &[a, b, c] in &mesh.triangles {
        indices.push(a);
        indices.push(b);
        indices.push(c);
    }

    let target_tris = ((tri_count as f32) * config.target_ratio.clamp(0.05, 1.0))
        .round()
        .fmax(12.0) as usize;
    let target_indices = (target_tris * 3).min(indices.len());
    let options = meshopt::SimplifyOptions::LockBorder | meshopt::SimplifyOptions::ErrorAbsolute;

    let simplified_indices = meshopt::simplify_with_attributes_and_locks(
        &indices,
        &adapter,
        &attrs,
        &ATTR_WEIGHTS,
        ATTR_STRIDE,
        &locks,
        target_indices,
        config.target_error_m.fmax(1e-5),
        options,
        None,
    );
    if simplified_indices.len() < 3 || simplified_indices.len() >= indices.len() {
        return mesh.clone();
    }

    // Compact vertex buffers to only vertices referenced by surviving triangles.
    // `meshopt` indexes into the original vertex array, so skin weights,
    // dangly constraints, normals, and UVs remain exact without renormalization.
    let has_uv2 = mesh.uv2.len() == vert_count;
    let mut remap = vec![u32::MAX; vert_count];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv1 = Vec::new();
    let mut uv2 = Vec::new();
    let mut skin_node_indices = Vec::new();
    let mut skin_weights = Vec::new();
    let mut dangly_constraints = Vec::new();
    let mut triangles = Vec::with_capacity(simplified_indices.len() / 3);

    for tri in simplified_indices.as_chunks::<3>().0 {
        let mut out_tri = [0u32; 3];
        let mut valid = true;
        for (slot, &old_idx) in tri.iter().enumerate() {
            let old = old_idx as usize;
            if old >= vert_count {
                valid = false;
                break;
            }
            let mapped = if remap[old] != u32::MAX {
                remap[old]
            } else {
                let next = positions.len() as u32;
                remap[old] = next;
                positions.push(snapped_positions[old]);
                normals.push(mesh.normals.get(old).copied().unwrap_or([0.0, 0.0, 1.0]));
                uv1.push(mesh.uv1.get(old).copied().unwrap_or([0.0, 0.0]));
                if has_uv2 {
                    uv2.push(mesh.uv2[old]);
                }
                if has_skin {
                    skin_node_indices.push(mesh.skin_node_indices[old]);
                    skin_weights.push(mesh.skin_weights[old]);
                }
                if has_dangly {
                    dangly_constraints.push(mesh.dangly_constraints[old]);
                }
                next
            };
            out_tri[slot] = mapped;
        }
        if valid && out_tri[0] != out_tri[1] && out_tri[1] != out_tri[2] && out_tri[2] != out_tri[0]
        {
            triangles.push(out_tri);
        }
    }

    if triangles.is_empty() {
        return mesh.clone();
    }

    PreparedMesh {
        positions,
        normals,
        uv1,
        uv2,
        triangles,
        skin_node_indices,
        skin_weights,
        dangly_constraints,
    }
}
