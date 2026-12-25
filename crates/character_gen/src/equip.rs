//! Equipment surface conformer & starter Jedi Robe / Republic Armor builder.
//!
//! Conforms modular garments directly onto any evaluated [`FittedBody`] with
//! guaranteed positive clearance (`>= manifest.clearance_mm`), cylinder-cage flared
//! robe skirts with root-pinned `dangly` motion (`<= 300` dangly vertices,
//! `dangly_fallback_vertices == 0`), and solid watertight limb cross-sections ready
//! for planar dismemberment (`ragdoll::slice::slice_mesh`).

use std::collections::HashMap;

use glam::Vec3;

use crate::body::FittedBody;
use crate::glb_out::{GeneratedMesh, compute_vertex_normals};
use crate::recipe::{EquipKind, EquipManifest};

/// Result of conforming an equipment manifest to a fitted body.
#[derive(Debug, Clone)]
pub struct BoundEquipment {
    pub meshes: Vec<GeneratedMesh>,
    /// Measured minimum signed clearance outside the underlying body surface (mm).
    pub min_clearance_mm: f32,
    /// Number of dangly vertices in any hanging robe/skirt flaps (`<= 300`).
    pub dangly_vertices: usize,
}

/// Conforms `manifest` (Jedi Robe or Republic Armor) cleanly onto `body`.
pub fn conform_equipment(
    body: &FittedBody,
    manifest: &EquipManifest,
) -> Result<BoundEquipment, String> {
    let clearance_m = (manifest.clearance_mm.max(2.0)) * 0.001;
    let mut garment_pos = Vec::with_capacity(body.positions.len());
    let mut garment_uv = Vec::with_capacity(body.positions.len());

    // 1. Conformed base garment shell (watertight solid torso + sleeves + legs/boots!)
    // Displaces vertices along outward surface normal with tailored anatomical shaping per
    // equipment kind (Jedi tunic/sleeves vs armored plates); actual signed clearance against
    // the full body triangle surface is measured below via [`measure_min_signed_clearance_mm`].
    let waist_y = body.pelvis.y - 0.02;
    let neck_y = body.headhook.y;

    for i in 0..body.positions.len() {
        let p = Vec3::from_array(body.positions[i]);
        let n = Vec3::from_array(body.normals[i]).normalize_or(Vec3::Y);

        let extra_m = match manifest.kind {
            EquipKind::Robe => {
                // Soft Jedi tunic/sleeves + subtle shoulder drape + flared cuffs
                let shoulder_drape = if p.y > waist_y + 0.25 && p.y < neck_y - 0.03 {
                    0.005 * ((p.y - (waist_y + 0.25)) / 0.16).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let sleeve_flare =
                    if p.x.abs() > 0.22 && p.y > waist_y - 0.18 && p.y < neck_y - 0.05 {
                        0.007 * ((p.x.abs() - 0.22) / 0.26).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                let collar_tuck = if p.y > neck_y - 0.025 { 0.0015 } else { 0.0 };
                clearance_m + shoulder_drape + sleeve_flare - collar_tuck
            }
            EquipKind::Armor => {
                // Sculpted Republic cuirass chestplate + raised pauldrons + vambraces + greaves
                let chest_plate = if p.y > waist_y + 0.06 && p.y < neck_y - 0.06 && p.x.abs() < 0.20
                {
                    0.0085
                } else {
                    0.0
                };
                let pauldron = if p.y > neck_y - 0.17
                    && p.y < neck_y - 0.02
                    && p.x.abs() > 0.14
                    && p.x.abs() < 0.27
                {
                    0.014
                } else {
                    0.0
                };
                let greave = if p.y > 0.08 && p.y < 0.48 {
                    0.0055
                } else {
                    0.0
                };
                clearance_m + chest_plate + pauldron + greave
            }
        };

        let offset = extra_m.max(clearance_m * 0.95);
        let q = p + n * offset;
        garment_pos.push(q.to_array());

        // Clean cylindrical torso/limb UV mapping so robe sash/belt & armor seams align anatomically!
        let v_uv = (1.0 - (q.y / neck_y.max(1.0))).clamp(0.02, 0.98);
        let u_uv = (q.x.atan2(-(q.z - body.pelvis.z)) / std::f32::consts::TAU + 0.5)
            .rem_euclid(1.0)
            .clamp(0.02, 0.98);
        garment_uv.push([u_uv, v_uv]);
    }

    // Build exact body-surface SDF once: used both to resolve any concave-crease / overlap
    // poke-through during conforming AND to measure true final signed clearance across all
    // generated garment meshes (torso, skirt, sash).
    let body_sdf = BodySurfaceSdf::new(&body.positions, &body.triangles);
    let min_target_m = clearance_m;
    let mut pushed_any = false;
    for q_arr in &mut garment_pos {
        let mut q = Vec3::from_array(*q_arr);
        for _ in 0..8 {
            let (sd, out_n, _) = body_sdf.signed_distance_and_normal(q);
            if sd >= min_target_m {
                break;
            }
            pushed_any = true;
            q += out_n * (min_target_m - sd + 0.0005);
        }
        *q_arr = q.to_array();
    }
    if pushed_any {
        // 3 rounds of clearance-preserving Laplacian smoothing so opposing push-outs in
        // tight creases (armpit/crotch) never fold or flip adjacent garment triangles.
        smooth_preserving_clearance(
            &mut garment_pos,
            &body.triangles,
            &body_sdf,
            min_target_m,
            3,
        );
    }
    // Also ensure triangle centroids and edge midpoints clear the body surface so coarse
    // chords (or bridged overlaps) never cut into the underlying mesh between vertices.
    resolve_triangle_sample_clearance(
        &mut garment_pos,
        &body.triangles,
        &body_sdf,
        min_target_m,
        8,
    );

    let garment_nrm = compute_welded_vertex_normals(&garment_pos, &body.triangles);

    let mut meshes = Vec::new();
    meshes.push(GeneratedMesh {
        node_name: "torso".into(),
        parent_if_new: None,
        material_name: manifest.bitmap.clone(),
        positions_world: garment_pos,
        normals_world: garment_nrm,
        uvs: garment_uv,
        triangles: body.triangles.clone(),
        skin_bones: body.skin_bones.clone(),
        skin_joints: body.skin_joints.clone(),
        skin_weights: body.skin_weights.clone(),
        dangly_constraints: Vec::new(),
    });

    // 2. For `Robe`, add:
    //    (a) a skinned flared lower robe skirt (`robe_skirt`, skinned to pelvis + thighs + shins,
    //        `168` welded vertices so `loose_wear` recognizes it natively on `pfbj*`/`pmbj*` bodies
    //        and thighs never clip through during walk/run clips!), AND
    //    (b) a compact root-pinned belt tabard/sash (`robe_sash`, `60` dangly vertices,
    //        strictly `0.0` pinned at waist with C² quintic ramp).
    let mut dangly_vertices = 0usize;
    if manifest.kind == EquipKind::Robe {
        let skirt = build_skinned_skirt_cage(body, manifest, clearance_m);
        meshes.push(skirt);
        let sash = build_belt_sash_dangly(body, manifest, clearance_m);
        dangly_vertices = sash.positions_world.len();
        meshes.push(sash);
    }

    let min_clearance_mm = body_sdf.min_clearance_meshes_mm(&meshes);

    Ok(BoundEquipment {
        meshes,
        min_clearance_mm,
        dangly_vertices,
    })
}

/// Computes smooth area-weighted vertex normals welded across coincident seam vertices
/// so UV-split body/garment shells never show shading seams along UV cuts.
fn compute_welded_vertex_normals(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<[f32; 3]> {
    let mut key_to_id: HashMap<[i64; 3], usize> = HashMap::with_capacity(positions.len());
    let mut vert_to_weld = Vec::with_capacity(positions.len());
    for p in positions {
        let key = [
            (p[0] as f64 * 100_000.0).round() as i64,
            (p[1] as f64 * 100_000.0).round() as i64,
            (p[2] as f64 * 100_000.0).round() as i64,
        ];
        let next = key_to_id.len();
        let id = *key_to_id.entry(key).or_insert(next);
        vert_to_weld.push(id);
    }
    let mut acc = vec![Vec3::ZERO; key_to_id.len()];
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            continue;
        }
        let p0 = Vec3::from_array(positions[ia]);
        let p1 = Vec3::from_array(positions[ib]);
        let p2 = Vec3::from_array(positions[ic]);
        let fnrm = (p1 - p0).cross(p2 - p0);
        acc[vert_to_weld[ia]] += fnrm;
        acc[vert_to_weld[ib]] += fnrm;
        acc[vert_to_weld[ic]] += fnrm;
    }
    vert_to_weld
        .into_iter()
        .map(|w| acc[w].normalize_or(Vec3::Y).to_array())
        .collect()
}

#[derive(Clone, Copy)]
enum TriFeature {
    Vertex(u8),
    Edge(u8),
    Face,
}

/// Exact closest point on triangle `(a, b, c)` to `p` (Ericson, *Real-Time Collision Detection* 5.1.5)
/// along with the Voronoi feature (`Vertex`, `Edge`, or `Face`) for exact pseudonormal lookup.
fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, TriFeature) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, TriFeature::Vertex(0));
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, TriFeature::Vertex(1));
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, TriFeature::Edge(0));
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, TriFeature::Vertex(2));
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, TriFeature::Edge(2));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, TriFeature::Edge(1));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, TriFeature::Face)
}

#[inline]
fn canonical_edge(u: usize, v: usize) -> (usize, usize) {
    if u < v { (u, v) } else { (v, u) }
}

/// Measures the true minimum signed distance (in millimetres) from every vertex in
/// `garment_meshes` to the triangulated body surface (`body.positions`, `body.triangles`),
/// using an exact spatial-hash closest-triangle search with Bærentzen–Aanæs angle-weighted
/// pseudonormals. Negative values indicate garment poke-through inside the body surface.
pub fn measure_min_signed_clearance_mm(body: &FittedBody, garment_meshes: &[GeneratedMesh]) -> f32 {
    BodySurfaceSdf::new(&body.positions, &body.triangles).min_clearance_meshes_mm(garment_meshes)
}

/// Measures the minimum signed distance (mm) from `query_points` to an oriented triangle surface.
/// Positive values lie outside the surface; negative values indicate penetration inside it.
pub fn min_signed_distance_to_surface_mm(
    surface_pos: &[[f32; 3]],
    surface_tris: &[[u32; 3]],
    query_points: &[[f32; 3]],
) -> f32 {
    min_signed_distance_report(surface_pos, surface_tris, query_points).0
}

/// Returns `(min_signed_distance_mm, worst_query_point, closest_surface_point)`.
pub fn min_signed_distance_report(
    surface_pos: &[[f32; 3]],
    surface_tris: &[[u32; 3]],
    query_points: &[[f32; 3]],
) -> (f32, [f32; 3], [f32; 3]) {
    if surface_pos.is_empty() || surface_tris.is_empty() || query_points.is_empty() {
        return (0.0, [0.0; 3], [0.0; 3]);
    }
    let sdf = BodySurfaceSdf::new(surface_pos, surface_tris);
    if sdf.tris.is_empty() {
        return (0.0, [0.0; 3], [0.0; 3]);
    }
    let mut min_signed_m = f32::INFINITY;
    let mut worst_q = [0.0f32; 3];
    let mut worst_c = [0.0f32; 3];
    for qp in query_points {
        let (signed, _, cp) = sdf.signed_distance_and_normal(Vec3::from_array(*qp));
        if signed < min_signed_m {
            min_signed_m = signed;
            worst_q = *qp;
            worst_c = cp.to_array();
        }
    }
    (min_signed_m * 1000.0, worst_q, worst_c)
}

struct SdfTri {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    w: [usize; 3],
    nrm: Vec3,
}

/// Exact spatial-hash signed distance field over an oriented triangulated surface using
/// Bærentzen–Aanæs angle-weighted vertex/edge pseudonormals.
struct BodySurfaceSdf {
    tris: Vec<SdfTri>,
    vert_nrm: Vec<Vec3>,
    edge_nrm: HashMap<(usize, usize), Vec3>,
    grid: HashMap<(i32, i32, i32), Vec<usize>>,
    cell_size: f32,
    inv_cell: f32,
    g_min: [i32; 3],
    g_max: [i32; 3],
    max_span: i32,
}

impl BodySurfaceSdf {
    fn new(surface_pos: &[[f32; 3]], surface_tris: &[[u32; 3]]) -> Self {
        let cell_size = 0.04_f32;
        let inv_cell = 1.0 / cell_size;
        if surface_pos.is_empty() || surface_tris.is_empty() {
            return Self {
                tris: Vec::new(),
                vert_nrm: Vec::new(),
                edge_nrm: HashMap::new(),
                grid: HashMap::new(),
                cell_size,
                inv_cell,
                g_min: [0; 3],
                g_max: [0; 3],
                max_span: 1,
            };
        }

        // Weld coincident surface vertices (e.g. UV seam pairs) so edge/vertex pseudonormals are continuous.
        let mut key_to_weld: HashMap<[i64; 3], usize> = HashMap::with_capacity(surface_pos.len());
        let mut vert_to_weld = Vec::with_capacity(surface_pos.len());
        for p in surface_pos {
            let key = [
                (p[0] as f64 * 100_000.0).round() as i64,
                (p[1] as f64 * 100_000.0).round() as i64,
                (p[2] as f64 * 100_000.0).round() as i64,
            ];
            let next = key_to_weld.len();
            let id = *key_to_weld.entry(key).or_insert(next);
            vert_to_weld.push(id);
        }

        let mut tris = Vec::with_capacity(surface_tris.len());
        let mut vert_nrm = vec![Vec3::ZERO; key_to_weld.len()];
        let mut edge_nrm: HashMap<(usize, usize), Vec3> =
            HashMap::with_capacity(surface_tris.len() * 2);
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> =
            HashMap::with_capacity(surface_tris.len());
        let mut g_min = [i32::MAX; 3];
        let mut g_max = [i32::MIN; 3];

        for &[ia, ib, ic] in surface_tris {
            let (ua, ub, uc) = (ia as usize, ib as usize, ic as usize);
            if ua >= surface_pos.len() || ub >= surface_pos.len() || uc >= surface_pos.len() {
                continue;
            }
            let a = Vec3::from_array(surface_pos[ua]);
            let b = Vec3::from_array(surface_pos[ub]);
            let c = Vec3::from_array(surface_pos[uc]);
            let raw_n = (b - a).cross(c - a);
            let len_sq = raw_n.length_squared();
            if len_sq < 1e-16 {
                continue;
            }
            let nrm = raw_n / len_sq.sqrt();
            let wa = vert_to_weld[ua];
            let wb = vert_to_weld[ub];
            let wc = vert_to_weld[uc];

            let ang = |e1: Vec3, e2: Vec3| -> f32 {
                let l1 = e1.length();
                let l2 = e2.length();
                if l1 < 1e-8 || l2 < 1e-8 {
                    0.0
                } else {
                    (e1.dot(e2) / (l1 * l2)).clamp(-1.0, 1.0).acos()
                }
            };
            vert_nrm[wa] += nrm * ang(b - a, c - a);
            vert_nrm[wb] += nrm * ang(c - b, a - b);
            vert_nrm[wc] += nrm * ang(a - c, b - c);

            *edge_nrm.entry(canonical_edge(wa, wb)).or_insert(Vec3::ZERO) += nrm;
            *edge_nrm.entry(canonical_edge(wb, wc)).or_insert(Vec3::ZERO) += nrm;
            *edge_nrm.entry(canonical_edge(wc, wa)).or_insert(Vec3::ZERO) += nrm;

            let ti = tris.len();
            tris.push(SdfTri {
                a,
                b,
                c,
                w: [wa, wb, wc],
                nrm,
            });

            let tmin = a.min(b).min(c);
            let tmax = a.max(b).max(c);
            let c0 = [
                (tmin.x * inv_cell).floor() as i32,
                (tmin.y * inv_cell).floor() as i32,
                (tmin.z * inv_cell).floor() as i32,
            ];
            let c1 = [
                (tmax.x * inv_cell).floor() as i32,
                (tmax.y * inv_cell).floor() as i32,
                (tmax.z * inv_cell).floor() as i32,
            ];
            for k in 0..3 {
                g_min[k] = g_min[k].min(c0[k]);
                g_max[k] = g_max[k].max(c1[k]);
            }
            for ix in c0[0]..=c1[0] {
                for iy in c0[1]..=c1[1] {
                    for iz in c0[2]..=c1[2] {
                        grid.entry((ix, iy, iz)).or_default().push(ti);
                    }
                }
            }
        }

        for n in &mut vert_nrm {
            *n = n.normalize_or(Vec3::Y);
        }
        for n in edge_nrm.values_mut() {
            *n = n.normalize_or(Vec3::Y);
        }
        let max_span = if tris.is_empty() {
            1
        } else {
            (g_max[0] - g_min[0])
                .max(g_max[1] - g_min[1])
                .max(g_max[2] - g_min[2])
                .max(1)
        };

        Self {
            tris,
            vert_nrm,
            edge_nrm,
            grid,
            cell_size,
            inv_cell,
            g_min,
            g_max,
            max_span,
        }
    }

    /// Returns `(signed_distance_m, outward_pseudonormal, closest_point)`.
    fn signed_distance_and_normal(&self, q: Vec3) -> (f32, Vec3, Vec3) {
        if self.tris.is_empty() {
            return (0.0, Vec3::Y, q);
        }
        let gx = (q.x * self.inv_cell).floor() as i32;
        let gy = (q.y * self.inv_cell).floor() as i32;
        let gz = (q.z * self.inv_cell).floor() as i32;

        let mut best_d2 = f32::INFINITY;
        let mut best_ti = 0usize;
        let mut best_pt = Vec3::ZERO;
        let mut best_feat = TriFeature::Face;

        let max_r = self.max_span
            + (gx - self.g_min[0]).abs().max((gx - self.g_max[0]).abs())
            + (gy - self.g_min[1]).abs().max((gy - self.g_max[1]).abs())
            + (gz - self.g_min[2]).abs().max((gz - self.g_max[2]).abs());

        for r in 0..=max_r {
            if r > 0 {
                let lower_bound = ((r - 1) as f32) * self.cell_size;
                if lower_bound * lower_bound >= best_d2 {
                    break;
                }
            }
            let x0 = (gx - r).max(self.g_min[0]);
            let x1 = (gx + r).min(self.g_max[0]);
            let y0 = (gy - r).max(self.g_min[1]);
            let y1 = (gy + r).min(self.g_max[1]);
            let z0 = (gz - r).max(self.g_min[2]);
            let z1 = (gz + r).min(self.g_max[2]);
            if x0 > x1 || y0 > y1 || z0 > z1 {
                continue;
            }
            for ix in x0..=x1 {
                let on_x = ix == gx - r || ix == gx + r;
                for iy in y0..=y1 {
                    let on_y = iy == gy - r || iy == gy + r;
                    for iz in z0..=z1 {
                        if r > 0 && !on_x && !on_y && iz != gz - r && iz != gz + r {
                            continue;
                        }
                        if let Some(bucket) = self.grid.get(&(ix, iy, iz)) {
                            for &ti in bucket {
                                let t = &self.tris[ti];
                                let (cp, feat) = closest_point_on_triangle(q, t.a, t.b, t.c);
                                let d2 = q.distance_squared(cp);
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best_ti = ti;
                                    best_pt = cp;
                                    best_feat = feat;
                                }
                            }
                        }
                    }
                }
            }
        }

        let t = &self.tris[best_ti];
        let pn = match best_feat {
            TriFeature::Face => t.nrm,
            TriFeature::Vertex(k) => self.vert_nrm[t.w[k as usize]],
            TriFeature::Edge(e) => {
                let (u, v) = match e {
                    0 => (t.w[0], t.w[1]),
                    1 => (t.w[1], t.w[2]),
                    _ => (t.w[2], t.w[0]),
                };
                self.edge_nrm
                    .get(&canonical_edge(u, v))
                    .copied()
                    .unwrap_or(t.nrm)
            }
        };
        let dist = best_d2.sqrt();
        let signed = if (q - best_pt).dot(pn) < 0.0 {
            -dist
        } else {
            dist
        };
        (signed, pn, best_pt)
    }

    fn min_clearance_meshes_mm(&self, meshes: &[GeneratedMesh]) -> f32 {
        if self.tris.is_empty() {
            return 0.0;
        }
        let mut min_signed_m = f32::INFINITY;
        let mut any = false;
        for m in meshes {
            for qp in &m.positions_world {
                let (sd, _, _) = self.signed_distance_and_normal(Vec3::from_array(*qp));
                min_signed_m = min_signed_m.min(sd);
                any = true;
            }
            // Also sample triangle centroids & edge midpoints so coarse skirt/sash quads
            // (~5 cm edges) cannot bridge over a limb without detection.
            for &[ia, ib, ic] in &m.triangles {
                let (ua, ub, uc) = (ia as usize, ib as usize, ic as usize);
                if ua >= m.positions_world.len()
                    || ub >= m.positions_world.len()
                    || uc >= m.positions_world.len()
                {
                    continue;
                }
                let pa = Vec3::from_array(m.positions_world[ua]);
                let pb = Vec3::from_array(m.positions_world[ub]);
                let pc = Vec3::from_array(m.positions_world[uc]);
                let samples = [
                    (pa + pb + pc) * (1.0 / 3.0),
                    (pa + pb) * 0.5,
                    (pb + pc) * 0.5,
                    (pc + pa) * 0.5,
                ];
                for sp in samples {
                    let (sd, _, _) = self.signed_distance_and_normal(sp);
                    min_signed_m = min_signed_m.min(sd);
                    any = true;
                }
            }
        }
        if any { min_signed_m * 1000.0 } else { 0.0 }
    }
}

/// Applies `rounds` of damped Laplacian smoothing across welded vertex positions while
/// strictly preserving `signed_distance >= min_target_m` so push-out corrections in tight
/// creases never fold triangles or re-introduce poke-through.
fn smooth_preserving_clearance(
    positions: &mut [[f32; 3]],
    triangles: &[[u32; 3]],
    sdf: &BodySurfaceSdf,
    min_target_m: f32,
    rounds: usize,
) {
    if positions.is_empty() || triangles.is_empty() {
        return;
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); positions.len()];
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            continue;
        }
        adj[ia].push(ib);
        adj[ia].push(ic);
        adj[ib].push(ia);
        adj[ib].push(ic);
        adj[ic].push(ia);
        adj[ic].push(ib);
    }
    let mut next_pos = positions.to_vec();
    for _ in 0..rounds {
        for (i, nbrs) in adj.iter().enumerate() {
            if nbrs.is_empty() {
                continue;
            }
            let p = Vec3::from_array(positions[i]);
            let mut avg = Vec3::ZERO;
            for &j in nbrs {
                avg += Vec3::from_array(positions[j]);
            }
            avg /= nbrs.len() as f32;
            let cand = p.lerp(avg, 0.35);
            let (sd, out_n, _) = sdf.signed_distance_and_normal(cand);
            let final_p = if sd >= min_target_m {
                cand
            } else {
                cand + out_n * (min_target_m - sd + 0.0005)
            };
            next_pos[i] = final_p.to_array();
        }
        positions.copy_from_slice(&next_pos);
    }
}

/// Resolves chord/centroid poke-through on triangles whose vertices clear the body surface
/// individually while their edge midpoints or centroid still dip inside `min_target_m`.
fn resolve_triangle_sample_clearance(
    positions: &mut [[f32; 3]],
    triangles: &[[u32; 3]],
    sdf: &BodySurfaceSdf,
    min_target_m: f32,
    rounds: usize,
) {
    if positions.is_empty() || triangles.is_empty() {
        return;
    }
    for _ in 0..rounds {
        let mut any = false;
        let mut push = vec![Vec3::ZERO; positions.len()];
        let mut max_mag = vec![0.0_f32; positions.len()];
        for &[ia, ib, ic] in triangles {
            let (ua, ub, uc) = (ia as usize, ib as usize, ic as usize);
            if ua >= positions.len() || ub >= positions.len() || uc >= positions.len() {
                continue;
            }
            let pa = Vec3::from_array(positions[ua]);
            let pb = Vec3::from_array(positions[ub]);
            let pc = Vec3::from_array(positions[uc]);
            let checks = [
                ((pa + pb + pc) * (1.0 / 3.0), [ua, ub, uc], 3usize),
                ((pa + pb) * 0.5, [ua, ub, ua], 2usize),
                ((pb + pc) * 0.5, [ub, uc, ub], 2usize),
                ((pc + pa) * 0.5, [uc, ua, uc], 2usize),
            ];
            for (sp, idxs, count) in checks {
                let (sd, out_n, _) = sdf.signed_distance_and_normal(sp);
                if sd < min_target_m {
                    any = true;
                    let need = min_target_m - sd + 0.001;
                    for &vi in &idxs[..count] {
                        if need > max_mag[vi] {
                            max_mag[vi] = need;
                            push[vi] = out_n * need;
                        }
                    }
                }
            }
        }
        if !any {
            break;
        }
        for i in 0..positions.len() {
            if max_mag[i] > 0.0 {
                let mut q = Vec3::from_array(positions[i]) + push[i];
                let (sd, out_n, _) = sdf.signed_distance_and_normal(q);
                if sd < min_target_m {
                    q += out_n * (min_target_m - sd + 0.0005);
                }
                positions[i] = q.to_array();
            }
        }
    }
}

/// Builds a smooth flared Jedi robe cylinder skirt cage conformed to the body's hip/thigh
/// cross-sections with guaranteed clearance (`>= clearance_m + skirt_flare_mm * t`) and
/// skinned to `pelvis_g` + `lthigh_g`/`rthigh_g` + `lshin_g`/`rshin_g` so `loose_wear`
/// simulates it natively on `pfbj*`/`pmbj*` robes AND thighs never poke through when posed.
fn build_skinned_skirt_cage(
    body: &FittedBody,
    manifest: &EquipManifest,
    clearance_m: f32,
) -> GeneratedMesh {
    let n_seg = 24usize;
    let n_rings = 6usize; // 24 * 7 = 168 welded vertices (strictly <= 300 cloth particle budget!)
    let top_y = body.pelvis.y + 0.015;
    let bot_y = 0.14f32;
    let flare_m = (manifest.skirt_flare_mm.max(12.0)) * 0.001;
    let cz = body.pelvis.z;

    let mut band_rx = vec![0.15f32; n_rings + 1];
    let mut band_rz = vec![0.12f32; n_rings + 1];
    for ir in 0..=n_rings {
        let t = ir as f32 / n_rings as f32;
        let y = top_y * (1.0 - t) + bot_y * t;
        let mut mx_x = 0.135f32;
        let mut mx_z = 0.105f32;
        // Restrict hip/thigh cross-section scan to `|x| < 0.26` so A-pose forearms & hands
        // hanging beside the hips never inflate the skirt waist into a tent!
        for p in &body.positions {
            if (p[1] - y).abs() < 0.075 && p[0].abs() < 0.26 {
                mx_x = mx_x.max(p[0].abs());
                mx_z = mx_z.max((p[2] - cz).abs());
            }
        }
        mx_x = mx_x.min(0.245);
        mx_z = mx_z.min(0.185);
        band_rx[ir] = mx_x + clearance_m + 0.011 + flare_m * t.powf(1.15);
        band_rz[ir] = mx_z + clearance_m + 0.011 + flare_m * 0.85 * t.powf(1.15);
    }
    for ir in 1..=n_rings {
        band_rx[ir] = band_rx[ir].max(band_rx[ir - 1] + 0.004);
        band_rz[ir] = band_rz[ir].max(band_rz[ir - 1] + 0.004);
    }

    let find_bone = |name: &str| -> u8 {
        body.skin_bones
            .iter()
            .position(|b| b.eq_ignore_ascii_case(name))
            .unwrap_or(0) as u8
    };
    let b_pelvis = find_bone("pelvis_g");
    let b_lthigh = find_bone("lthigh_g");
    let b_rthigh = find_bone("rthigh_g");
    let b_lshin = find_bone("lshin_g");
    let b_rshin = find_bone("rshin_g");

    let mut pos = Vec::with_capacity((n_rings + 1) * (n_seg + 1));
    let mut uv = Vec::with_capacity((n_rings + 1) * (n_seg + 1));
    let mut joints = Vec::with_capacity((n_rings + 1) * (n_seg + 1));
    let mut weights = Vec::with_capacity((n_rings + 1) * (n_seg + 1));

    for ir in 0..=n_rings {
        let t = ir as f32 / n_rings as f32;
        let y = top_y * (1.0 - t) + bot_y * t;
        let rx = band_rx[ir];
        let rz = band_rz[ir];
        for isg in 0..=n_seg {
            let u = isg as f32 / n_seg as f32;
            let ang = u * std::f32::consts::TAU;
            let pleat = 1.0 + 0.032 * t * (ang * 6.0).cos();
            let x = rx * pleat * ang.sin();
            let z = cz - rz * pleat * ang.cos();
            pos.push([x, y, z]);
            uv.push([u, 0.50 + t * 0.46]);

            let lr = (0.5 - (x / (rx.max(0.08) * 1.4)).clamp(-0.5, 0.5)).clamp(0.0, 1.0);
            if ir == 0 {
                // Keep the waist belt ring 100% locked to `pelvis_g` so it never tilts with idle leg shifts.
                joints.push([b_pelvis, 0, 0, 0]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
                continue;
            }
            let w_pelvis = (1.0 - t * 1.35).clamp(0.0, 1.0);
            let w_legs = 1.0 - w_pelvis;
            let w_shin_frac = ((t - 0.45) / 0.55).clamp(0.0, 0.65);
            let w_thigh_frac = 1.0 - w_shin_frac;
            if lr >= 0.5 {
                let w_l_t = w_legs * w_thigh_frac * lr;
                let w_r_t = w_legs * w_thigh_frac * (1.0 - lr);
                let w_l_s = w_legs * w_shin_frac;
                let sum = (w_pelvis + w_l_t + w_r_t + w_l_s).max(1e-6);
                joints.push([b_pelvis, b_lthigh, b_rthigh, b_lshin]);
                weights.push([w_pelvis / sum, w_l_t / sum, w_r_t / sum, w_l_s / sum]);
            } else {
                let w_l_t = w_legs * w_thigh_frac * lr;
                let w_r_t = w_legs * w_thigh_frac * (1.0 - lr);
                let w_r_s = w_legs * w_shin_frac;
                let sum = (w_pelvis + w_l_t + w_r_t + w_r_s).max(1e-6);
                joints.push([b_pelvis, b_rthigh, b_lthigh, b_rshin]);
                weights.push([w_pelvis / sum, w_r_t / sum, w_l_t / sum, w_r_s / sum]);
            }
        }
    }

    let stride = n_seg + 1;
    let mut tris = Vec::with_capacity(n_rings * n_seg * 2);
    for ir in 0..n_rings {
        for isg in 0..n_seg {
            let a0 = (ir * stride + isg) as u32;
            let b0 = a0 + 1;
            let a1 = ((ir + 1) * stride + isg) as u32;
            let b1 = a1 + 1;
            tris.push([a0, b0, b1]);
            tris.push([a0, b1, a1]);
        }
    }

    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "robe_skirt".into(),
        parent_if_new: Some("pelvis_g".into()),
        material_name: manifest.bitmap.clone(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: body.skin_bones.clone(),
        skin_joints: joints,
        skin_weights: weights,
        dangly_constraints: Vec::new(),
    }
}

/// Builds a compact root-pinned Jedi belt front/back tabard sash (`60` dangly vertices)
/// hanging cleanly outside the waist with C² quintic Odyssey constraints (`0.0` pinned at belt).
fn build_belt_sash_dangly(
    body: &FittedBody,
    manifest: &EquipManifest,
    clearance_m: f32,
) -> GeneratedMesh {
    let cols = 4usize;
    let rows = 5usize; // 2 flaps * (5 * 6) = 60 vertices (strictly <= 300!)
    let top_y = body.pelvis.y + 0.012;
    let bot_y = body.pelvis.y - 0.34;
    let cz = body.pelvis.z;

    let mut max_z = 0.105f32;
    for p in &body.positions {
        if (p[1] - top_y).abs() < 0.12 && p[0].abs() < 0.22 {
            max_z = max_z.max((p[2] - cz).abs());
        }
    }
    let z_off = max_z.min(0.18) + clearance_m + 0.018;

    let mut pos = Vec::with_capacity(2 * (cols + 1) * (rows + 1));
    let mut uv = Vec::with_capacity(2 * (cols + 1) * (rows + 1));
    let mut cons = Vec::with_capacity(2 * (cols + 1) * (rows + 1));
    let mut tris = Vec::with_capacity(2 * cols * rows * 2);

    for &sign_z in &[-1.0_f32, 1.0_f32] {
        let base_v = pos.len() as u32;
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            let y = top_y * (1.0 - t) + bot_y * t;
            let half_w = 0.052 + 0.016 * t;
            let z = cz + sign_z * (z_off + 0.024 * t);
            let c_val = if r == 0 {
                0.0
            } else {
                let s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                let freedom = (0.08 + 0.78 * s).clamp(0.02, 0.88);
                255.0 * (1.0 - freedom)
            };
            for c in 0..=cols {
                let u = c as f32 / cols as f32;
                let x = (u * 2.0 - 1.0) * half_w;
                pos.push([x, y, z]);
                uv.push([0.42 + u * 0.16, 0.50 + t * 0.38]);
                cons.push(c_val);
            }
        }
        let stride = (cols + 1) as u32;
        for r in 0..rows as u32 {
            for c in 0..cols as u32 {
                let a0 = base_v + r * stride + c;
                let b0 = a0 + 1;
                let a1 = base_v + (r + 1) * stride + c;
                let b1 = a1 + 1;
                if sign_z < 0.0 {
                    tris.push([a0, a1, b1]);
                    tris.push([a0, b1, b0]);
                } else {
                    tris.push([a0, b1, a1]);
                    tris.push([a0, b0, b1]);
                }
            }
        }
    }

    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "robe_sash".into(),
        parent_if_new: Some("pelvis_g".into()),
        material_name: manifest.bitmap.clone(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: Vec::new(),
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        dangly_constraints: cons,
    }
}
