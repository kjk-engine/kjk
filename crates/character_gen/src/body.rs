//! Pure-Rust MHR full-body evaluator & KOTOR body skeleton mapper.
//!
//! Aligns an evaluated MHR body (`id[0..45]`) directly onto a reference KOTOR body
//! skeleton (`pelvis_g` -> `headhook`) and maps MHR's 127 joints onto KOTOR's canonical
//! body bones (`pelvis_g`, `torso_g`, `torsoupr_g`, `lthigh_g`/`rthigh_g`, `lshin_g`/`rshin_g`,
//! `lfoot_g`/`rfoot_g`, `lcollar_g`/`rcollar_g`, `lbicep_g`/`rbicep_g`, `lforearm_g`/`rforearm_g`,
//! `lhand_g`/`rhand_g`, `necklwr_g`).

use std::collections::HashMap;

use fmt_odyssey::mdl::Model;
use glam::Vec3;

use crate::glb_out::{compute_vertex_normals, reference_world_mats_gltf};
use crate::head::mhr_cm_to_gltf_m;
use crate::mhr::MhrPack;
use crate::recipe::CharacterRecipe;

/// Fitted MHR body surface in KOTOR glTF Y-up world space (metres), ready for
/// equipment conforming (`equip.rs`) and dismemberment verification.
#[derive(Debug, Clone)]
pub struct FittedBody {
    /// Vertex positions in glTF Y-up metres (feet at `y ~ 0.0`, collar at `headhook.y`).
    pub positions: Vec<[f32; 3]>,
    /// Smooth outward surface normals.
    pub normals: Vec<[f32; 3]>,
    /// Top-left glTF UVs.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices (body region below headhook collar).
    pub triangles: Vec<[u32; 3]>,
    /// Ordered list of KOTOR body bone names referenced by `skin_joints`.
    pub skin_bones: Vec<String>,
    /// Per-vertex 4 joint indices into `skin_bones`.
    pub skin_joints: Vec<[u8; 4]>,
    /// Per-vertex 4 normalized bone weights (`sum == 1.0`).
    pub skin_weights: Vec<[f32; 4]>,
    /// Original welded MHR vertex index for every emitted (possibly UV-split) vertex.
    pub weld_id: Vec<usize>,
    /// Reference `headhook` position in glTF Y-up metres.
    pub headhook: Vec3,
    /// Reference `pelvis_g` position in glTF Y-up metres.
    pub pelvis: Vec3,
    /// Height multiplier actually applied (`~0.90..1.10`).
    pub height_scale: f32,
}

/// Evaluates `pack` with `recipe`, aligns feet/hips/collar to `reference` body skeleton,
/// and transfers MHR joint weights onto KOTOR's canonical body bone set.
pub fn evaluate_fitted_body(
    pack: &MhrPack,
    recipe: &CharacterRecipe,
    reference: &Model,
) -> Result<FittedBody, String> {
    let ref_world = reference_world_mats_gltf(reference);
    let get_ref = |name: &str, fb: Vec3| -> Vec3 {
        ref_world
            .get(&name.to_ascii_lowercase())
            .map(|m| m.w_axis.truncate())
            .unwrap_or(fb)
    };

    let headhook = get_ref("headhook", Vec3::new(0.0, 1.45, 0.0));
    let pelvis_ref = get_ref("pelvis_g", Vec3::new(0.0, 1.05, 0.02));

    let id_w = recipe.mhr_identity_weights();
    let shaped = pack.evaluate_shape(&id_w, &[]);

    // Align MHR body vertically from ground (`y_min`) to collar (`c_neck`) matching `headhook.y`!
    let neck_y_mhr = pack
        .joint_index("c_neck")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]).y)
        .unwrap_or(1.442);
    let y_min_base = pack
        .base_shape
        .iter()
        .map(|p| mhr_cm_to_gltf_m(*p).y)
        .fold(f32::INFINITY, f32::min);
    let base_span = (neck_y_mhr - y_min_base).max(0.8);
    // Track A (`--preserve-skeleton`): keep vertical joint heights locked to the reference
    // KOTOR skeleton (`height_scale = 1.0`), modulate torso/limb girth & shoulder taper,
    // and freeze the collar seam ring (`y >= headhook.y - 0.012`) to the neutral template
    // so every head meets every body within `< 0.1 mm`!
    let height_scale = 1.0_f32;
    let base_scale = headhook.y / base_span;

    // Match MHR's horizontal shoulder span to the reference KOTOR skeleton (`lbicep_g` <-> `rbicep_g`)
    // so the head-to-shoulder ratio matches the target skeleton (e.g., `p_bastilaba` female vs male)
    // and arms sit squarely over the preserved shoulder/collar pivots.
    let ref_sh_span = (get_ref("lbicep_g", Vec3::new(-0.15, 1.35, 0.0))
        - get_ref("rbicep_g", Vec3::new(0.15, 1.35, 0.0)))
    .length();
    let mhr_l_arm = pack
        .joint_index("l_uparm")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]))
        .unwrap_or(Vec3::new(-0.19, 1.35, 0.0));
    let mhr_r_arm = pack
        .joint_index("r_uparm")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]))
        .unwrap_or(Vec3::new(0.19, 1.35, 0.0));
    let mhr_sh_span = (mhr_l_arm - mhr_r_arm).length().max(0.18) * base_scale;
    let width_fit = (ref_sh_span / mhr_sh_span).clamp(0.76, 1.04);

    let mut pts_all: Vec<Vec3> = Vec::with_capacity(shaped.len());
    let build = recipe.build.clamp(-1.0, 1.0);
    let athletic = recipe.athletic.clamp(-1.0, 1.0);
    for (&p_cm, &p_base_cm) in shaped.iter().zip(pack.base_shape.iter()) {
        let mut pb = mhr_cm_to_gltf_m(p_base_cm);
        pb.y = (pb.y - y_min_base) * base_scale;
        pb.x *= base_scale * width_fit;
        pb.z = pb.z * base_scale * width_fit + pelvis_ref.z;

        let mut p = mhr_cm_to_gltf_m(p_cm);
        p.y = pb.y; // Track A: keep vertical limb/joint heights aligned to preserved skeleton!
        // MHR `id[0]` already supplies anatomical girth; keep subtle localized torso/limb
        // emphasis so limbs stay centered on the preserved KOTOR joints (no barrel distortion).
        p.x *= base_scale * width_fit * (1.0 + build * 0.065);
        p.z = p.z * base_scale * width_fit * (1.0 + build * 0.075) + pelvis_ref.z;
        // Heroic V-taper for `athletic`: broaden upper chest/shoulders, trim waist slightly.
        if p.y > pelvis_ref.y - 0.04 && p.y < headhook.y - 0.04 && p.x.abs() < 0.25 {
            let t = ((p.y - pelvis_ref.y) / (headhook.y - pelvis_ref.y)).clamp(0.0, 1.0);
            let taper = athletic * (0.075 * t - 0.045 * (1.0 - t));
            p.x *= 1.0 + taper;
            p.z = (p.z - pelvis_ref.z) * (1.0 + taper * 0.45) + pelvis_ref.z;
        }
        // Freeze neck collar seam ring to template so mismatched heads & bodies meet seamlessly
        let collar_alpha = ((headhook.y - 0.012 - pb.y) / 0.045).clamp(0.0, 1.0);
        pts_all.push(pb.lerp(p, collar_alpha));
    }

    // Keep body faces below `headhook.y + 0.025` (collar line)
    let keep_v: Vec<bool> = pts_all.iter().map(|p| p.y <= headhook.y + 0.024).collect();
    let mut kept_faces: Vec<usize> = Vec::with_capacity(pack.faces.len());
    for (fi, &[a, b, c]) in pack.faces.iter().enumerate() {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if !keep_v[ia] || !keep_v[ib] || !keep_v[ic] {
            continue;
        }
        kept_faces.push(fi);
    }
    if kept_faces.is_empty() {
        return Err("fitted body extraction produced 0 triangles".into());
    }

    // Compute smooth welded vertex normals over ALL MHR faces BEFORE cutting the collar
    // or splitting UV seam corners so collar-rim vertices match the head's pre-cut normals
    // (no one-sided collar normals) and UV-seam pairs share identical positions & normals.
    let pts_all_arr: Vec<[f32; 3]> = pts_all.iter().map(|p| p.to_array()).collect();
    let welded_normals = compute_vertex_normals(&pts_all_arr, &pack.faces);

    // Deduplicate by `(vertex_idx, uv_idx)` (matching `head.rs`) so UV seam edges retain
    // distinct texcoords on each side of the seam instead of collapsing onto the first corner.
    let mut pair_map: HashMap<(usize, usize), u32> = HashMap::with_capacity(pts_all.len());
    let mut positions = Vec::with_capacity(pts_all.len());
    let mut normals = Vec::with_capacity(pts_all.len());
    let mut uvs = Vec::with_capacity(pts_all.len());
    let mut orig_idx = Vec::with_capacity(pts_all.len());
    let mut triangles = Vec::with_capacity(kept_faces.len());

    for &fi in &kept_faces {
        let face = pack.faces[fi];
        let uv_face = pack.texcoord_faces[fi];
        let mut tri = [0u32; 3];
        for corner in 0..3 {
            let vi = face[corner] as usize;
            let uv_i = uv_face[corner] as usize;
            let ni = *pair_map.entry((vi, uv_i)).or_insert_with(|| {
                let id = positions.len() as u32;
                positions.push(pts_all_arr[vi]);
                normals.push(welded_normals[vi]);
                uvs.push(pack.texcoords.get(uv_i).copied().unwrap_or([0.5, 0.5]));
                orig_idx.push(vi);
                id
            });
            tri[corner] = ni;
        }
        triangles.push(tri);
    }

    // Map MHR joints -> KOTOR canonical body bones present in `reference`!
    let preferred_bones = [
        "pelvis_g",
        "torso_g",
        "torsoupr_g",
        "necklwr_g",
        "lthigh_g",
        "lshin_g",
        "lfoot_g",
        "rthigh_g",
        "rshin_g",
        "rfoot_g",
        "lcollar_g",
        "lbicep_g",
        "lforearm_g",
        "lhand_g",
        "rcollar_g",
        "rbicep_g",
        "rforearm_g",
        "rhand_g",
    ];
    let skin_bones: Vec<String> = preferred_bones
        .iter()
        .filter(|b| ref_world.contains_key(&b.to_ascii_lowercase()))
        .map(|s| (*s).to_string())
        .collect();
    if skin_bones.is_empty() {
        return Err(
            "reference body skeleton contains none of the canonical KOTOR body bones".into(),
        );
    }
    let bone_slot: HashMap<String, usize> = skin_bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.to_ascii_lowercase(), i))
        .collect();
    let slot_of = |name: &str| -> usize {
        bone_slot
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
    };

    // Auto-detect whether MHR `l_*`/`r_*` X-sign matches the reference skeleton's `lthigh_g`/`rthigh_g`
    // in glTF Y-up space so left/right limb bones can never cross-bind.
    let ref_l_x = get_ref("lthigh_g", Vec3::new(-0.09, 0.90, 0.0)).x;
    let ref_r_x = get_ref("rthigh_g", Vec3::new(0.09, 0.90, 0.0)).x;
    let mhr_l_x = pack
        .joint_index("l_upleg")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]).x)
        .unwrap_or(-0.09);
    let mhr_r_x = pack
        .joint_index("r_upleg")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]).x)
        .unwrap_or(0.09);
    let swap_lr = (ref_l_x - ref_r_x) * (mhr_l_x - mhr_r_x) < 0.0;

    // Map each MHR joint name -> KOTOR body bone slot (including midfoot `*_transversetarsal`,
    // all finger/metacarpal joints, and a spatial height fallback so NO limb joint ever falls
    // back to `pelvis_g` and stretches during animation!).
    let mhr_to_kotor: Vec<usize> = pack
        .joint_names
        .iter()
        .enumerate()
        .map(|(ji, jn)| {
            let l = jn.to_ascii_lowercase();
            if l.contains("neck") || l.contains("head") || l.contains("jaw") || l.contains("eye") {
                slot_of("necklwr_g")
            } else if l.contains("spine3") || l.contains("spine2") {
                slot_of("torsoupr_g")
            } else if l.contains("spine1") || l.contains("spine0") {
                slot_of("torso_g")
            } else if l.starts_with("l_") || l.starts_with("r_") {
                let is_left = l.starts_with("l_") ^ swap_lr;
                let side = |lb: &str, rb: &str| slot_of(if is_left { lb } else { rb });
                let rest = &l[2..];
                if rest.contains("clav") {
                    side("lcollar_g", "rcollar_g")
                } else if rest.contains("uparm") {
                    side("lbicep_g", "rbicep_g")
                } else if rest.contains("lowarm") {
                    side("lforearm_g", "rforearm_g")
                } else if rest.contains("wrist")
                    || rest.contains("hand")
                    || rest.contains("thumb")
                    || rest.contains("index")
                    || rest.contains("middle")
                    || rest.contains("ring")
                    || rest.contains("pinky")
                    || rest.contains("palm")
                    || rest.contains("carp")
                {
                    side("lhand_g", "rhand_g")
                } else if rest.contains("upleg") || rest.contains("hip") || rest.contains("thigh") {
                    side("lthigh_g", "rthigh_g")
                } else if rest.contains("lowleg") || rest.contains("knee") || rest.contains("shin")
                {
                    side("lshin_g", "rshin_g")
                } else if rest.contains("foot")
                    || rest.contains("ball")
                    || rest.contains("taloc")
                    || rest.contains("subtal")
                    || rest.contains("tars")
                    || rest.contains("toe")
                    || rest.contains("ankle")
                    || rest.contains("heel")
                {
                    side("lfoot_g", "rfoot_g")
                } else {
                    // Spatial fallback by joint elevation so no unknown `l_*`/`r_*` joint ever snaps to pelvis!
                    let jy =
                        (mhr_cm_to_gltf_m(pack.joint_world_pos[ji]).y - y_min_base) * base_scale;
                    if jy < 0.20 {
                        side("lfoot_g", "rfoot_g")
                    } else if jy < 0.56 {
                        side("lshin_g", "rshin_g")
                    } else if jy < pelvis_ref.y {
                        side("lthigh_g", "rthigh_g")
                    } else {
                        side("lhand_g", "rhand_g")
                    }
                }
            } else {
                slot_of("pelvis_g")
            }
        })
        .collect();

    let mut skin_joints = Vec::with_capacity(positions.len());
    let mut skin_weights = Vec::with_capacity(positions.len());
    let mut accum = vec![0.0f32; skin_bones.len()];
    for &oi in &orig_idx {
        accum.fill(0.0);
        for k in 0..8 {
            let w = pack.skin_weights[oi][k];
            if w > 1e-4 {
                let ji = pack.skin_indices[oi][k] as usize;
                let ks = mhr_to_kotor.get(ji).copied().unwrap_or(0);
                accum[ks] += w;
            }
        }
        let mut pairs: Vec<(usize, f32)> = accum
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w >= 0.01)
            .map(|(bi, &w)| (bi, w))
            .collect();
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
        pairs.truncate(4);
        let sum: f32 = pairs.iter().map(|p| p.1).sum();
        let mut js = [0u8; 4];
        let mut ws = [0.0f32; 4];
        if sum <= 1e-6 {
            js[0] = 0;
            ws[0] = 1.0;
        } else {
            for (k, &(bi, w)) in pairs.iter().enumerate() {
                js[k] = bi as u8;
                ws[k] = w / sum;
            }
        }
        skin_joints.push(js);
        skin_weights.push(ws);
    }

    Ok(FittedBody {
        positions,
        normals,
        uvs,
        triangles,
        skin_bones,
        skin_joints,
        skin_weights,
        weld_id: orig_idx,
        headhook,
        pelvis: pelvis_ref,
        height_scale,
    })
}
