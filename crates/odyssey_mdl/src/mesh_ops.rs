//! Geometry preparation operations for `kjk mdl pack`:
//! - Strict vertex deduplication (weld epsilon `1e-5`)
//! - MikkTSpace-compatible angle-weighted tangent-space generation
//! - `> 16`-bone `SKIN` mesh greedy triangle partitioning
//! - Forsyth linear-speed vertex-cache triangle optimization
//! - Backface offset duplication for single-sided hair meshes
//! - Procedural C² quintic `smootherstep` curved-rim dangly constraint baker

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{Vec2, Vec3};

use crate::sidecar::CurvedRimMeta;

/// Intermediate mesh representation in KOTOR Z-up space used during `pack`.
#[derive(Debug, Clone)]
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
    let mut accum = vec![Vec3::ZERO; positions.len()];
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            continue;
        }
        let pa = Vec3::from_array(positions[ia]);
        let pb = Vec3::from_array(positions[ib]);
        let pc = Vec3::from_array(positions[ic]);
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
                (n / len).to_array()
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
    let mut tan_accum = vec![Vec3::ZERO; n];
    let mut bitan_accum = vec![Vec3::ZERO; n];

    if uvs.len() == n {
        for &[ia, ib, ic] in triangles {
            let (a, b, c) = (ia as usize, ib as usize, ic as usize);
            if a >= n || b >= n || c >= n {
                continue;
            }
            let p0 = Vec3::from_array(positions[a]);
            let p1 = Vec3::from_array(positions[b]);
            let p2 = Vec3::from_array(positions[c]);
            let uv0 = Vec2::from_array(uvs[a]);
            let uv1 = Vec2::from_array(uvs[b]);
            let uv2 = Vec2::from_array(uvs[c]);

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
                let angle = d1.dot(d2).clamp(-1.0, 1.0).acos();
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
            .map(Vec3::from_array)
            .unwrap_or(Vec3::Z)
            .normalize_or_zero();
        let normal = if normal.length_squared() < 1e-6 {
            Vec3::Z
        } else {
            normal
        };

        let raw_t = tan_accum[i];
        let ortho_t = raw_t - normal * normal.dot(raw_t);
        let tangent = if ortho_t.length_squared() > 1e-10 {
            ortho_t.normalize()
        } else {
            // Deterministic orthogonal fallback for degenerate UVs.
            let ref_axis = if normal.z.abs() < 0.9 {
                Vec3::Z
            } else {
                Vec3::X
            };
            ref_axis.cross(normal).normalize()
        };

        let sign = if normal.cross(tangent).dot(bitan_accum[i]) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let bitangent = normal.cross(tangent) * sign;

        mdx_basis.push([bitangent.to_array(), tangent.to_array(), normal.to_array()]);
        gltf_tangents.push([tangent.x, tangent.y, tangent.z, sign]);
    }

    (mdx_basis, gltf_tangents)
}

/// One compacted skin partition with at most `16` unique bones.
#[derive(Debug, Clone)]
pub struct SkinPartition {
    pub mesh: PreparedMesh,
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

/// Partitions a skinned [`PreparedMesh`] into one or more [`SkinPartition`]s, each
/// referencing at most `max_bones` (16) unique bones.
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
        let mut list: Vec<(u16, usize)> = bone_counts.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        return Err(SkinLimitError {
            bone_vertex_counts: list,
        });
    }

    // Compute per-triangle bone set (up to 12 bones per triangle).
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

    // Greedy bin-packing: grow each partition by picking triangles that add the
    // fewest new bones (0 first, then minimal delta) until no remaining triangle
    // fits within `max_bones`.
    let mut remaining: Vec<usize> = (0..mesh.triangles.len()).collect();
    let mut partitions: Vec<SkinPartition> = Vec::new();

    while !remaining.is_empty() {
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
        partitions.push(build_partition(mesh, &current_tris));
    }

    Ok(partitions)
}

fn build_partition(mesh: &PreparedMesh, tri_indices: &[usize]) -> SkinPartition {
    let has_uv2 = mesh.uv2.len() == mesh.positions.len();
    let has_dangly = mesh.dangly_constraints.len() == mesh.positions.len();

    let mut vert_remap: HashMap<u32, u32> = HashMap::new();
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
            s.max(0.0).powf(1.5)
        };
        score += 2.0 * (active_tris as f32).powf(-0.5);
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

/// Declaratively bakes Odyssey dangly constraints (`0.0..=255.0`) along a curved
/// top rim using C² quintic `smootherstep`.
///
/// Matches `kjk`'s `PartDanglyMesh::Animate`: `constraint = 255 * (1 - freedom)`,
/// so vertices within `pin_rim_m` of the top rim receive `255.0` (pinned, zero reach)
/// and transition smoothly over `ramp_frac * height_span` to `255.0 * (1 - max_freedom)`.
pub fn bake_dangly_curved_rim(positions: &[[f32; 3]], cfg: &CurvedRimMeta) -> Vec<f32> {
    if positions.is_empty() {
        return Vec::new();
    }
    let width_idx = match cfg.width_axis {
        'y' => 1,
        'z' => 2,
        _ => 0,
    };
    let drop_idx = if width_idx == 2 { 1 } else { 2 };

    // Estimate the curved top rim envelope along width buckets so waist/flap rims curve naturally.
    let mut min_w = f32::INFINITY;
    let mut max_w = f32::NEG_INFINITY;
    let mut min_d = f32::INFINITY;
    let mut max_d = f32::NEG_INFINITY;
    for p in positions {
        min_w = min_w.min(p[width_idx]);
        max_w = max_w.max(p[width_idx]);
        min_d = min_d.min(p[drop_idx]);
        max_d = max_d.max(p[drop_idx]);
    }
    let w_span = (max_w - min_w).max(1e-5);
    let d_span = (max_d - min_d).max(1e-5);

    const BINS: usize = 16;
    let mut rim_max = [f32::NEG_INFINITY; BINS];
    for p in positions {
        let bin = (((p[width_idx] - min_w) / w_span) * (BINS - 1) as f32)
            .round()
            .clamp(0.0, (BINS - 1) as f32) as usize;
        rim_max[bin] = rim_max[bin].max(p[drop_idx]);
    }
    for v in &mut rim_max {
        if !v.is_finite() {
            *v = max_d;
        }
    }

    let ramp_dist = (cfg.ramp_frac.clamp(1e-4, 1.0) * d_span).max(1e-4);
    let max_freedom = cfg.max_freedom.clamp(0.0, 1.0);

    positions
        .iter()
        .map(|p| {
            let bin = (((p[width_idx] - min_w) / w_span) * (BINS - 1) as f32)
                .round()
                .clamp(0.0, (BINS - 1) as f32) as usize;
            let dist_from_rim = (rim_max[bin] - p[drop_idx]).max(0.0);
            if dist_from_rim <= cfg.pin_rim_m {
                255.0
            } else {
                let t = (dist_from_rim - cfg.pin_rim_m) / ramp_dist;
                let freedom = smootherstep(t) * max_freedom;
                (255.0 * (1.0 - freedom)).clamp(0.0, 255.0)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_auto_split_partitions_20_bones_cleanly() {
        // 20 disjoint triangles, each bound to a distinct bone 0..20.
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uv1 = Vec::new();
        let mut triangles = Vec::new();
        let mut skin_node_indices = Vec::new();
        let mut skin_weights = Vec::new();
        for b in 0..20u16 {
            let base = positions.len() as u32;
            let x = f32::from(b);
            positions.extend_from_slice(&[[x, 0.0, 0.0], [x + 0.5, 0.0, 0.0], [x, 0.5, 0.0]]);
            normals.extend_from_slice(&[[0.0, 0.0, 1.0]; 3]);
            uv1.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
            triangles.push([base, base + 1, base + 2]);
            skin_node_indices.extend_from_slice(&[[b, 0, 0, 0]; 3]);
            skin_weights.extend_from_slice(&[[1.0, 0.0, 0.0, 0.0]; 3]);
        }
        let mesh = PreparedMesh {
            positions,
            normals,
            uv1,
            uv2: Vec::new(),
            triangles,
            skin_node_indices,
            skin_weights,
            dangly_constraints: Vec::new(),
        };

        // Strict mode fails with 20 bones listed.
        let err = partition_skin_mesh(&mesh, 16, false).expect_err("must fail >16 bones");
        assert_eq!(err.bone_vertex_counts.len(), 20);

        // Auto-split produces 2 partitions of 16 and 4 bones with all 20 triangles preserved.
        let parts = partition_skin_mesh(&mesh, 16, true).expect("auto split succeeds");
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.bone_nodes.len() <= 16));
        let total_tris: usize = parts.iter().map(|p| p.mesh.triangles.len()).sum();
        assert_eq!(total_tris, 20);
    }

    #[test]
    fn tangent_basis_is_orthonormal() {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let normals = vec![[0.0, 0.0, 1.0]; 4];
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let triangles = vec![[0, 1, 2], [0, 2, 3]];
        let (basis, gltf_t) = compute_tangent_basis(&positions, &normals, &uvs, &triangles);
        for (i, [b, t, n]) in basis.iter().enumerate() {
            let bv = Vec3::from_array(*b);
            let tv = Vec3::from_array(*t);
            let nv = Vec3::from_array(*n);
            assert!((tv.length() - 1.0).abs() < 1e-5);
            assert!((bv.length() - 1.0).abs() < 1e-5);
            assert!(tv.dot(nv).abs() < 1e-5);
            assert!(bv.dot(nv).abs() < 1e-5);
            assert!(tv.dot(bv).abs() < 1e-5);
            assert!((gltf_t[i][3].abs() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn forsyth_preserves_all_triangles() {
        let tris = vec![[0, 1, 2], [0, 2, 3], [1, 4, 2], [2, 4, 5]];
        let opt = optimize_vertex_cache(6, &tris);
        assert_eq!(opt.len(), tris.len());
        let orig_set: BTreeSet<[u32; 3]> = tris.into_iter().collect();
        let opt_set: BTreeSet<[u32; 3]> = opt.into_iter().collect();
        assert_eq!(orig_set, opt_set);
    }

    #[test]
    fn curved_rim_smootherstep_pins_rim_and_ramps() {
        let positions = vec![
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 0.99],
            [0.0, 0.0, 0.5],
            [0.0, 0.0, 0.0],
        ];
        let cfg = CurvedRimMeta {
            width_axis: 'x',
            pin_rim_m: 0.012,
            ramp_frac: 0.4,
            max_freedom: 0.94,
        };
        let c = bake_dangly_curved_rim(&positions, &cfg);
        assert!((c[0] - 255.0).abs() < 1e-4);
        assert!((c[1] - 255.0).abs() < 1e-4);
        assert!((c[3] - 255.0 * 0.06).abs() < 1e-3);
        assert!(c[2] <= 255.0 && c[2] >= c[3]);
    }
}
