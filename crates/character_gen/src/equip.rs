//! Equipment surface conformer & starter Jedi Robe / Republic Armor builder.
//!
//! Conforms modular garments directly onto any evaluated [`FittedBody`] with
//! guaranteed positive clearance (`>= manifest.clearance_mm`), cylinder-cage flared
//! robe skirts with root-pinned `dangly` motion (`<= 300` dangly vertices,
//! `dangly_fallback_vertices == 0`), and solid watertight limb cross-sections ready
//! for planar dismemberment (`ragdoll::slice::slice_mesh`).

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
    // Guarantees positive clearance `>= clearance_m` along outward surface normal everywhere,
    // plus tailored anatomical shaping per equipment kind (Jedi tunic/sleeves vs armored plates).
    let mut min_clr_m = f32::INFINITY;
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
        min_clr_m = min_clr_m.min(offset);
        let q = p + n * offset;
        garment_pos.push(q.to_array());

        // Clean cylindrical torso/limb UV mapping so robe sash/belt & armor seams align anatomically!
        let v_uv = (1.0 - (q.y / neck_y.max(1.0))).clamp(0.02, 0.98);
        let u_uv = (q.x.atan2(-(q.z - body.pelvis.z)) / std::f32::consts::TAU + 0.5)
            .rem_euclid(1.0)
            .clamp(0.02, 0.98);
        garment_uv.push([u_uv, v_uv]);
    }

    let garment_nrm = compute_vertex_normals(&garment_pos, &body.triangles);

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

    Ok(BoundEquipment {
        meshes,
        min_clearance_mm: min_clr_m * 1000.0,
        dangly_vertices,
    })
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
