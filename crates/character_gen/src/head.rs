//! Pure-Rust parametric MHR head generator, FACS-guided `<= 16`-bone KOTOR skinning,
//! socket/mouth-bag opening, collar blend, and starter eyes/teeth/tongue/hair builders.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use fmt_odyssey::mdl::Model;
use glam::Vec3;

use crate::glb_out::{GeneratedMesh, compute_vertex_normals, reference_world_mats_gltf};
use crate::mhr::MhrPack;
use crate::recipe::{CharacterRecipe, HairMode, HairStyle};

/// Exact 16-bone KOTOR head skin set proven in Slice 2 (with upper eyelids skinned
/// directly to `eyellid`/`eyerlid` and low-motion `f_lns_g`/`f_rns_g` dropped so the
/// face stays strictly `<= 16` bones without `--auto-split-skin`).
pub const HEAD_SKIN_BONES_16: [&str; 16] = [
    "head_g",
    "neck_g",
    "necklwr_g",
    "f_jaw_g",
    "f_um_g",
    "f_llm_g",
    "f_rlm_g",
    "f_lmc_g",
    "f_rmc_g",
    "f_llweye_g",
    "f_rlweye_g",
    "f_mdbrw_g",
    "f_lbrw_g",
    "f_rbrw_g",
    "eyellid",
    "eyerlid",
];

/// Output of the pure-Rust parametric head generator.
#[derive(Debug, Clone)]
pub struct GeneratedHead {
    pub meshes: Vec<GeneratedMesh>,
    pub skin_stem: String,
    pub eye_stem: String,
    pub teeth_stem: String,
    pub hair_stem: String,
    pub head_vertices: usize,
    pub head_triangles: usize,
}

/// Converts MHR Y-up `+Z`-forward cm into glTF Y-up `-Z`-forward metres.
#[inline]
pub(crate) fn mhr_cm_to_gltf_m(p: [f32; 3]) -> Vec3 {
    Vec3::new(-p[0], p[1], -p[2]) * 0.01
}

/// Builds all meshes (`head`, `eyela`, `eyera`, `teethu`, `teethl`, `tongue`, plus
/// `haircap`/`hair`/`hairbangs` per `recipe.hair_mode`) in glTF Y-up space for `reference`.
pub fn generate_head_meshes(
    pack: &MhrPack,
    recipe: &CharacterRecipe,
    reference: &Model,
) -> Result<GeneratedHead, String> {
    let ref_world = reference_world_mats_gltf(reference);
    let get_ref_pos = |name: &str, fallback: Vec3| -> Vec3 {
        ref_world
            .get(&name.to_ascii_lowercase())
            .map(|m| m.w_axis.truncate())
            .unwrap_or(fallback)
    };

    // Keep only bones present in `reference` (always `<= 16`!).
    let active_bones: Vec<String> = HEAD_SKIN_BONES_16
        .iter()
        .filter(|bn| ref_world.contains_key(&bn.to_ascii_lowercase()))
        .map(|s| (*s).to_string())
        .collect();
    if active_bones.is_empty() {
        return Err(
            "reference head skeleton contains none of the expected KOTOR head bones".into(),
        );
    }
    let bone_slot = |name: &str| -> usize {
        active_bones
            .iter()
            .position(|b| b.eq_ignore_ascii_case(name))
            .unwrap_or(0)
    };

    // 1. Evaluate MHR shape (identity + gentle relaxed resting eyelids + composed smile).
    let id_weights = recipe.mhr_identity_weights();
    let expr_weights = [
        (14, 0.24f32),
        (15, 0.24),
        (28, 0.08),
        (29, 0.08),
        (32, 0.07),
        (33, 0.07),
    ];
    let shaped = pack.evaluate_shape(&id_weights, &expr_weights);

    // Identify eye-slit membrane triangles & mouth-seal triangles in template coordinates.
    let jaw_sv = pack.expression_vector(24);
    let mut eye_slit_tris = HashSet::new();
    let mut mouth_seal_tris = HashSet::new();
    let mut l_eye_rim_vs = Vec::new();
    let mut r_eye_rim_vs = Vec::new();

    for (fi, &[a, b, c]) in pack.faces.iter().enumerate() {
        let (pa, pb, pc) = (
            pack.base_shape[a as usize],
            pack.base_shape[b as usize],
            pack.base_shape[c as usize],
        );
        let ymin = pa[1].min(pb[1]).min(pc[1]);
        let ymax = pa[1].max(pb[1]).max(pc[1]);
        let xmin = pa[0].min(pb[0]).min(pc[0]);
        let xmax = pa[0].max(pb[0]).max(pc[0]);
        let zmin = pa[2].min(pb[2]).min(pc[2]);
        if zmin > 10.5 && ymin < 162.20 && ymax > 162.45 {
            if xmin > 1.3 && xmax < 5.0 {
                eye_slit_tris.insert(fi);
                l_eye_rim_vs.extend_from_slice(&[a as usize, b as usize, c as usize]);
            } else if xmax < -1.3 && xmin > -5.0 {
                eye_slit_tris.insert(fi);
                r_eye_rim_vs.extend_from_slice(&[a as usize, b as usize, c as usize]);
            }
        }
        if let Some(jsv) = jaw_sv {
            let ma = Vec3::from_array(jsv[a as usize]).length();
            let mb = Vec3::from_array(jsv[b as usize]).length();
            let mc = Vec3::from_array(jsv[c as usize]).length();
            let zmean = (pa[2] + pb[2] + pc[2]) / 3.0;
            if ma.max(mb).max(mc) > 1.5 && ma.min(mb).min(mc) < 0.3 && zmean > 11.5 {
                mouth_seal_tris.insert(fi);
            }
        }
    }

    // 2. Upright Frankfort similarity fit aligning reshaped eye centers to `eyela`/`eyera`.
    let l_eye_raw = pack
        .joint_index("l_eye")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]))
        .unwrap_or(Vec3::new(-0.0321, 1.6253, -0.1053));
    let r_eye_raw = pack
        .joint_index("r_eye")
        .map(|i| mhr_cm_to_gltf_m(pack.joint_world_pos[i]))
        .unwrap_or(Vec3::new(0.0321, 1.6253, -0.1053));

    let avg_delta = |vs: &[usize]| -> Vec3 {
        if vs.is_empty() {
            return Vec3::ZERO;
        }
        let mut sum = Vec3::ZERO;
        for &v in vs {
            sum += mhr_cm_to_gltf_m(shaped[v]) - mhr_cm_to_gltf_m(pack.base_shape[v]);
        }
        sum / vs.len() as f32
    };
    let l_eye_mhr = l_eye_raw + avg_delta(&l_eye_rim_vs);
    let r_eye_mhr = r_eye_raw + avg_delta(&r_eye_rim_vs);

    let t_eyela = get_ref_pos("eyela", Vec3::new(-0.0311, 0.1452, -0.0584));
    let t_eyera = get_ref_pos("eyera", Vec3::new(0.0311, 0.1452, -0.0584));
    let ipd_mhr = (l_eye_mhr - r_eye_mhr).length().max(0.02);
    let ipd_ref = (t_eyela - t_eyera).length().max(0.02);
    let scale = (ipd_ref / ipd_mhr).clamp(0.95, 1.015);
    let eye_mid_mhr = 0.5 * (l_eye_mhr + r_eye_mhr);
    let eye_mid_ref = 0.5 * (t_eyela + t_eyera) + Vec3::new(0.0, 0.002, 0.0);

    let ipd_base = (l_eye_raw - r_eye_raw).length().max(0.02);
    let scale_base = (ipd_ref / ipd_base).clamp(0.95, 1.015);
    let eye_mid_base = 0.5 * (l_eye_raw + r_eye_raw);
    let xform_base = |p_cm: [f32; 3]| -> Vec3 {
        (mhr_cm_to_gltf_m(p_cm) - eye_mid_base) * scale_base + eye_mid_ref
    };

    let xform =
        |p_cm: [f32; 3]| -> Vec3 { (mhr_cm_to_gltf_m(p_cm) - eye_mid_mhr) * scale + eye_mid_ref };
    let collar_y = |x: f32, z: f32| -> f32 {
        // Matches retail `p_bastilah` / `p_bastilaba` tilted neck collar (`-0.004` throat -> `+0.025` nape)
        let t = ((z + 0.033) / 0.110).clamp(0.0, 1.0);
        let y_base = -0.0042 + t * 0.0294;
        let _ = x;
        y_base
    };
    // Freeze the neck collar seam ring (`p_base.y <= cy + 0.024`) to the neutral template
    // and evaluate `keep_v` on the template so any parametric head shares the exact same
    // collar ring topology and meets any body at `headhook` within `< 0.1 mm` (`neck_join()`).
    let pts_base_fit: Vec<Vec3> = pack.base_shape.iter().copied().map(xform_base).collect();
    let pts_fit: Vec<Vec3> = shaped
        .iter()
        .zip(pts_base_fit.iter())
        .map(|(&p_s, &pb)| {
            let ps = xform(p_s);
            let cy = collar_y(pb.x, pb.z);
            let alpha = ((pb.y - (cy + 0.024)) / 0.032).clamp(0.0, 1.0);
            pb.lerp(ps, alpha)
        })
        .collect();
    let l_eye_fit = (l_eye_mhr - eye_mid_mhr) * scale + eye_mid_ref;
    let r_eye_fit = (r_eye_mhr - eye_mid_mhr) * scale + eye_mid_ref;
    let eye_mid_fit = 0.5 * (l_eye_fit + r_eye_fit);
    let mouth_c = eye_mid_fit + Vec3::new(0.0, -0.065, -0.035);

    // 3. Extract head & neck above tilted collar plane (never clipping the chin!).
    let keep_v: Vec<bool> = pts_base_fit
        .iter()
        .map(|p| {
            let cy = collar_y(p.x, p.z);
            p.y >= cy - 0.0055 && (p.y > 0.045 || p.x.abs() < 0.088)
        })
        .collect();

    let mut kept_faces = Vec::new();
    for (fi, &[a, b, c]) in pack.faces.iter().enumerate() {
        if eye_slit_tris.contains(&fi) || mouth_seal_tris.contains(&fi) {
            continue;
        }
        if keep_v[a as usize] && keep_v[b as usize] && keep_v[c as usize] {
            kept_faces.push(fi);
        }
    }
    if kept_faces.is_empty() {
        return Err("MHR head extraction produced 0 triangles".into());
    }

    // Remap kept vertices into welded head submesh
    let mut used_set = BTreeSet::new();
    for &fi in &kept_faces {
        let [a, b, c] = pack.faces[fi];
        used_set.insert(a as usize);
        used_set.insert(b as usize);
        used_set.insert(c as usize);
    }
    let orig_idx: Vec<usize> = used_set.into_iter().collect();
    let mut v_remap = HashMap::with_capacity(orig_idx.len());
    for (li, &oi) in orig_idx.iter().enumerate() {
        v_remap.insert(oi, li);
    }
    let mut v_weld: Vec<[f32; 3]> = orig_idx.iter().map(|&oi| pts_fit[oi].to_array()).collect();
    let t_weld: Vec<[u32; 3]> = kept_faces
        .iter()
        .map(|&fi| {
            let [a, b, c] = pack.faces[fi];
            [
                v_remap[&(a as usize)] as u32,
                v_remap[&(b as usize)] as u32,
                v_remap[&(c as usize)] as u32,
            ]
        })
        .collect();

    // 4. FACS-guided 16-bone KOTOR facial weights (pruned `< 0.025`, top 4, sum == 1.0).
    let nv = v_weld.len();
    let nb = active_bones.len();
    let mut w_bone = vec![vec![0.0f32; nb]; nv];

    let facs_mag = |exprs: &[usize], power: f32| -> Vec<f32> {
        let mut out = vec![0.0f32; nv];
        for &ei in exprs {
            if let Some(sv) = pack.expression_vector(ei) {
                let mut mx = 0.0f32;
                let mags: Vec<f32> = orig_idx
                    .iter()
                    .map(|&oi| {
                        let m = Vec3::from_array(sv[oi]).length();
                        mx = mx.max(m);
                        m
                    })
                    .collect();
                if mx > 1e-6 {
                    for (dst, m) in out.iter_mut().zip(mags) {
                        *dst = dst.max((m / mx).powf(power));
                    }
                }
            }
        }
        out
    };

    let jaw_m = facs_mag(&[24], 1.0);
    let ulid_l_m = facs_mag(&[14], 1.0);
    let ulid_r_m = facs_mag(&[15], 1.0);
    let llid_l_m = facs_mag(&[28], 1.1);
    let llid_r_m = facs_mag(&[29], 1.1);
    let brow_c_m = facs_mag(&[22, 23], 1.1);
    let brow_l_m = facs_mag(&[0, 66], 1.1);
    let brow_r_m = facs_mag(&[1, 67], 1.1);
    let um_m = facs_mag(&[50, 52], 1.05);
    let llm_m = facs_mag(&[51, 54], 1.05);
    let rlm_m = facs_mag(&[53, 55], 1.05);
    let lmc_m = facs_mag(&[32, 42], 1.2);
    let rmc_m = facs_mag(&[33, 43], 1.2);

    let mhr_jaw_ji = pack.joint_index("c_jaw");
    let head_slot = bone_slot("head_g");
    let neck_slot = bone_slot("neck_g");
    let necklwr_slot = bone_slot("necklwr_g");
    let jaw_slot = bone_slot("f_jaw_g");
    let um_slot = bone_slot("f_um_g");
    let llm_slot = bone_slot("f_llm_g");
    let rlm_slot = bone_slot("f_rlm_g");
    let lmc_slot = bone_slot("f_lmc_g");
    let rmc_slot = bone_slot("f_rmc_g");
    let llweye_slot = bone_slot("f_llweye_g");
    let rlweye_slot = bone_slot("f_rlweye_g");
    let mdbrw_slot = bone_slot("f_mdbrw_g");
    let lbrw_slot = bone_slot("f_lbrw_g");
    let rbrw_slot = bone_slot("f_rbrw_g");
    let eyellid_slot = bone_slot("eyellid");
    let eyerlid_slot = bone_slot("eyerlid");

    for li in 0..nv {
        let p = Vec3::from_array(v_weld[li]);
        let oi = orig_idx[li];
        let is_lower = jaw_m[li] > 0.30;
        let h_col = p.y - collar_y(p.x, p.z);

        let w_necklwr = (1.0 - (h_col + 0.002) / 0.036).clamp(0.0, 1.0).powf(1.4);
        let w_neck = (-((h_col - 0.032) / 0.024).powi(2)).exp() * 0.50 * (1.0 - w_necklwr * 0.7);
        w_bone[li][necklwr_slot] = w_necklwr;
        w_bone[li][neck_slot] = w_neck;

        let loc_l = (1.0 - ((p - l_eye_fit).length() - 0.015) / 0.011).clamp(0.0, 1.0);
        let loc_r = (1.0 - ((p - r_eye_fit).length() - 0.015) / 0.011).clamp(0.0, 1.0);
        let w_ul = if p.x < 0.0 {
            (ulid_l_m[li] * loc_l * ((p.y - (l_eye_fit.y - 0.002)) / 0.004).clamp(0.0, 1.0) * 0.90)
                .clamp(0.0, 0.85)
        } else {
            0.0
        };
        let w_ur = if p.x > 0.0 {
            (ulid_r_m[li] * loc_r * ((p.y - (r_eye_fit.y - 0.002)) / 0.004).clamp(0.0, 1.0) * 0.90)
                .clamp(0.0, 0.85)
        } else {
            0.0
        };
        if eyellid_slot != head_slot {
            w_bone[li][eyellid_slot] = w_ul;
        }
        if eyerlid_slot != head_slot {
            w_bone[li][eyerlid_slot] = w_ur;
        }
        if llweye_slot != head_slot && p.x < 0.0 {
            w_bone[li][llweye_slot] = llid_l_m[li] * (1.0 - w_ul) * 0.34;
        }
        if rlweye_slot != head_slot && p.x > 0.0 {
            w_bone[li][rlweye_slot] = llid_r_m[li] * (1.0 - w_ur) * 0.34;
        }
        if mdbrw_slot != head_slot {
            w_bone[li][mdbrw_slot] = brow_c_m[li] * (-(p.x / 0.022).powi(2)).exp() * 0.34;
        }
        if lbrw_slot != head_slot && p.x < 0.0 {
            w_bone[li][lbrw_slot] = brow_l_m[li] * 0.45;
        }
        if rbrw_slot != head_slot && p.x > 0.0 {
            w_bone[li][rbrw_slot] = brow_r_m[li] * 0.45;
        }

        let w_um = if !is_lower { um_m[li] * 0.58 } else { 0.0 };
        let w_ll_b = if is_lower {
            llm_m[li].max(rlm_m[li]) * 0.56
        } else {
            0.0
        };
        let t_lr = ((p.x + 0.005) / 0.010).clamp(0.0, 1.0);
        let w_llm = w_ll_b * (1.0 - t_lr);
        let w_rlm = w_ll_b * t_lr;
        let w_lmc = if p.x < -0.006 { lmc_m[li] * 0.52 } else { 0.0 };
        let w_rmc = if p.x > 0.006 { rmc_m[li] * 0.52 } else { 0.0 };

        let mut w_mhr_jaw = 0.0f32;
        if let Some(jji) = mhr_jaw_ji {
            for k in 0..8 {
                if pack.skin_indices[oi][k] as usize == jji {
                    w_mhr_jaw += pack.skin_weights[oi][k];
                }
            }
        }
        let mut w_jaw_tot = w_mhr_jaw.max(jaw_m[li] * 0.92);
        if (!is_lower && w_um > 0.15) || (p.y > mouth_c.y + 0.003 && p.z < -0.045) {
            w_jaw_tot = 0.0;
        }
        let w_jaw = (w_jaw_tot - (w_llm + w_rlm) * 0.85 - (w_lmc + w_rmc) * 0.45).clamp(0.0, 1.0);

        if um_slot != head_slot {
            w_bone[li][um_slot] = w_um;
        }
        if llm_slot != head_slot {
            w_bone[li][llm_slot] = w_llm;
        }
        if rlm_slot != head_slot {
            w_bone[li][rlm_slot] = w_rlm;
        }
        if lmc_slot != head_slot {
            w_bone[li][lmc_slot] = w_lmc;
        }
        if rmc_slot != head_slot {
            w_bone[li][rmc_slot] = w_rmc;
        }
        if jaw_slot != head_slot {
            w_bone[li][jaw_slot] = w_jaw;
        }

        let non_head: f32 = w_bone[li]
            .iter()
            .enumerate()
            .filter(|&(bi, _)| bi != head_slot)
            .map(|(_, &w)| w)
            .sum();
        if non_head > 1.0 {
            for (bi, w) in w_bone[li].iter_mut().enumerate() {
                if bi != head_slot {
                    *w /= non_head;
                }
            }
            w_bone[li][head_slot] = 0.0;
        } else {
            w_bone[li][head_slot] = 1.0 - non_head;
        }
    }

    // 5. Smooth collar blend on open bottom neck boundary (watertight overlap under body collar)
    let mut ec: HashMap<(usize, usize), usize> = HashMap::new();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for &[a, b, c] in &t_weld {
        let (a, b, c) = (a as usize, b as usize, c as usize);
        adj[a].extend_from_slice(&[b, c]);
        adj[b].extend_from_slice(&[a, c]);
        adj[c].extend_from_slice(&[a, b]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *ec.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    let mut neck_b = HashSet::new();
    for (&(u, v), &cnt) in &ec {
        if cnt == 1 && 0.5 * (v_weld[u][1] + v_weld[v][1]) < 0.042 {
            neck_b.insert(u);
            neck_b.insert(v);
        }
    }
    let mut ring_dist = vec![99u8; nv];
    let mut q = VecDeque::new();
    for &v in &neck_b {
        ring_dist[v] = 0;
        q.push_back(v);
        w_bone[v].fill(0.0);
        w_bone[v][necklwr_slot] = 1.0;
    }
    while let Some(u) = q.pop_front() {
        if ring_dist[u] >= 4 {
            continue;
        }
        for &w in &adj[u] {
            if ring_dist[w] > ring_dist[u] + 1 {
                ring_dist[w] = ring_dist[u] + 1;
                q.push_back(w);
            }
        }
    }
    // Snap bottom neck boundary gently onto tilted collar ellipse centered at (0, _, 0.022)
    let mut delta = vec![Vec3::ZERO; nv];
    for &v in &neck_b {
        let p = Vec3::from_array(v_weld[v]);
        let dx = p.x;
        let dz = p.z - 0.022;
        let ang = dz.atan2(dx);
        let target_rx = 0.0485;
        let target_rz = 0.0540;
        let tx = ang.cos() * target_rx;
        let tz = 0.022 + ang.sin() * target_rz;
        let ty = collar_y(tx, tz) - 0.004;
        delta[v] = Vec3::new(tx, ty, tz) - p;
    }
    for r in 1..=4u8 {
        let fall = ((4.0 - r as f32) / 4.0).powf(1.8);
        for v in 0..nv {
            if ring_dist[v] == r {
                let mut sum = Vec3::ZERO;
                let mut cnt = 0usize;
                for &nb_v in &adj[v] {
                    if ring_dist[nb_v] < r {
                        sum += delta[nb_v];
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    delta[v] = (sum / cnt as f32) * fall;
                }
            }
        }
    }
    for v in 0..nv {
        let p = Vec3::from_array(v_weld[v]) + delta[v];
        v_weld[v] = p.to_array();
    }

    // Welded smooth normals (blended horizontally outward on bottom collar rings for seamless join)
    let mut n_weld = compute_vertex_normals(&v_weld, &t_weld);
    for v in 0..nv {
        if ring_dist[v] <= 1 {
            let horiz = Vec3::new(v_weld[v][0], 0.0, v_weld[v][2] - 0.022).normalize_or(Vec3::Z);
            let blend = if ring_dist[v] == 0 { 0.72 } else { 0.35 };
            n_weld[v] = Vec3::from_array(n_weld[v])
                .lerp(horiz, blend)
                .normalize_or(Vec3::Y)
                .to_array();
        }
    }

    // 6. Split along UV seams & remap head UVs into [0.02, 0.98]^2
    let mut umin = f32::INFINITY;
    let mut umax = f32::NEG_INFINITY;
    let mut vmin = f32::INFINITY;
    let mut vmax = f32::NEG_INFINITY;
    for &fi in &kept_faces {
        for uv_i in pack.texcoord_faces[fi] {
            let uv = pack.texcoords[uv_i as usize];
            umin = umin.min(uv[0]);
            umax = umax.max(uv[0]);
            vmin = vmin.min(uv[1]);
            vmax = vmax.max(uv[1]);
        }
    }
    let span = (umax - umin).max(vmax - vmin).max(1e-5);
    let u_pad = 0.02 + 0.5 * (0.96 - (umax - umin) / span * 0.96);
    let v_pad = 0.02 + 0.5 * (0.96 - (vmax - vmin) / span * 0.96);

    let mut pair_map: HashMap<(usize, usize), u32> = HashMap::new();
    let mut s_pos = Vec::new();
    let mut s_norm = Vec::new();
    let mut s_uv = Vec::new();
    let mut s_w = Vec::new();
    let mut s_tris = Vec::with_capacity(kept_faces.len());

    for (t_i, &fi) in kept_faces.iter().enumerate() {
        let mut tri = [0u32; 3];
        for c in 0..3 {
            let vi = t_weld[t_i][c] as usize;
            let uvi = pack.texcoord_faces[fi][c] as usize;
            let idx = *pair_map.entry((vi, uvi)).or_insert_with(|| {
                let id = s_pos.len() as u32;
                let uv = pack.texcoords[uvi];
                s_pos.push(v_weld[vi]);
                s_norm.push(n_weld[vi]);
                s_uv.push([
                    u_pad + (uv[0] - umin) / span * 0.96,
                    v_pad + (uv[1] - vmin) / span * 0.96,
                ]);
                s_w.push(w_bone[vi].clone());
                id
            });
            tri[c] = idx;
        }
        s_tris.push(tri);
    }

    // Add duplicated-UV dark oral cavity bag behind cut mouth edges (zero UV smear across lips!)
    let mut dir_edges: HashSet<(u32, u32)> = HashSet::new();
    for &[a, b, c] in &s_tris {
        dir_edges.insert((a, b));
        dir_edges.insert((b, c));
        dir_edges.insert((c, a));
    }
    let mouth_edges: Vec<(u32, u32)> = dir_edges
        .iter()
        .copied()
        .filter(|&(u, v)| {
            if dir_edges.contains(&(v, u)) {
                return false;
            }
            let mid =
                0.5 * (Vec3::from_array(s_pos[u as usize]) + Vec3::from_array(s_pos[v as usize]));
            (mid.y - mouth_c.y).abs() < 0.016 && mid.z < -0.050 && mid.x.abs() < 0.032
        })
        .collect();
    if !mouth_edges.is_empty() {
        let mouth_uv = [0.015f32, 0.985];
        let mut w_head_only = vec![0.0f32; nb];
        w_head_only[head_slot] = 1.0;
        let mut w_jaw_only = vec![0.0f32; nb];
        w_jaw_only[jaw_slot] = 1.0;
        let throat_ctr = [0.0f32, mouth_c.y + 0.002, mouth_c.z + 0.042];
        let throat_idx = s_pos.len() as u32;
        s_pos.push(throat_ctr);
        s_norm.push([0.0, 0.0, -1.0]);
        s_uv.push(mouth_uv);
        s_w.push(w_head_only.clone());

        let mut r0_map: HashMap<u32, u32> = HashMap::new();
        let mut r1_map: HashMap<u32, u32> = HashMap::new();
        for &(u, v) in &mouth_edges {
            for orig in [u, v] {
                if let std::collections::hash_map::Entry::Vacant(e) = r0_map.entry(orig) {
                    let p0 = s_pos[orig as usize];
                    let is_up = s_w[orig as usize][jaw_slot]
                        + s_w[orig as usize][llm_slot]
                        + s_w[orig as usize][rlm_slot]
                        < 0.35;
                    let w_bag = if is_up { &w_head_only } else { &w_jaw_only };
                    let dy = if is_up { 0.010 } else { -0.010 };
                    let n_in = [0.0, if is_up { -1.0 } else { 1.0 }, -0.25];
                    let i0 = s_pos.len() as u32;
                    s_pos.push([p0[0], p0[1], p0[2] + 0.002]);
                    s_norm.push(n_in);
                    s_uv.push(mouth_uv);
                    s_w.push(s_w[orig as usize].clone());
                    let i1 = s_pos.len() as u32;
                    s_pos.push([p0[0] * 0.95, mouth_c.y + dy, throat_ctr[2] - 0.012]);
                    s_norm.push(n_in);
                    s_uv.push(mouth_uv);
                    s_w.push(w_bag.clone());
                    e.insert(i0);
                    r1_map.insert(orig, i1);
                }
            }
            let (u0, v0) = (r0_map[&u], r0_map[&v]);
            let (u1, v1) = (r1_map[&u], r1_map[&v]);
            s_tris.push([v0, u0, u1]);
            s_tris.push([v0, u1, v1]);
            s_tris.push([v1, u1, throat_idx]);
        }
    }

    // Prune `< 0.025`, top 4, normalize exact `sum == 1.0`
    let mut skin_joints = Vec::with_capacity(s_pos.len());
    let mut skin_weights = Vec::with_capacity(s_pos.len());
    for row in &s_w {
        let mut pairs: Vec<(usize, f32)> = row
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w >= 0.025)
            .map(|(bi, &w)| (bi, w))
            .collect();
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
        pairs.truncate(4);
        let sum: f32 = pairs.iter().map(|p| p.1).sum();
        let mut js = [0u8; 4];
        let mut ws = [0.0f32; 4];
        if sum <= 1e-6 {
            js[0] = head_slot as u8;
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

    let skin_stem = recipe.skin_texture_stem();
    let eye_stem = format!("c_eye_{}", &recipe.recipe_hash()[..6]);
    let teeth_stem = "c_tth_01".to_string();
    let hair_stem = format!("c_har_{}", &recipe.recipe_hash()[..6]);

    let head_vertices = s_pos.len();
    let head_triangles = s_tris.len();

    let mut meshes = Vec::new();
    meshes.push(GeneratedMesh {
        node_name: "head".into(),
        parent_if_new: None,
        material_name: skin_stem.clone(),
        positions_world: s_pos.clone(),
        normals_world: s_norm.clone(),
        uvs: s_uv,
        triangles: s_tris.clone(),
        skin_bones: active_bones,
        skin_joints,
        skin_weights,
        dangly_constraints: Vec::new(),
    });

    // 7. Procedural `< 200`-tri eyeballs, teeth, tongue, and modular hair (`full | under_hood | hidden`)
    let gaze_pt = eye_mid_fit + Vec3::new(0.0, -0.02, -1.50);
    if ref_world.contains_key("eyela") {
        meshes.push(build_eyeball(
            "eyela",
            &eye_stem,
            l_eye_fit + Vec3::new(0.0, -0.0018, 0.0032),
            gaze_pt,
            0.0117,
        ));
    }
    if ref_world.contains_key("eyera") {
        meshes.push(build_eyeball(
            "eyera",
            &eye_stem,
            r_eye_fit + Vec3::new(0.0, -0.0018, 0.0032),
            gaze_pt,
            0.0117,
        ));
    }
    if ref_world.contains_key("teethu") {
        meshes.push(build_dental_arch(
            "teethu",
            &teeth_stem,
            mouth_c + Vec3::new(0.0, -0.0012, 0.0075),
            true,
        ));
    }
    if ref_world.contains_key("teethl") {
        meshes.push(build_dental_arch(
            "teethl",
            &teeth_stem,
            mouth_c + Vec3::new(0.0, -0.0020, 0.0092),
            false,
        ));
    }
    if ref_world.contains_key("tongue")
        && ref_world.contains_key("f_tonguetip_g")
        && ref_world.contains_key("f_jaw_g")
    {
        meshes.push(build_tongue(
            &teeth_stem,
            mouth_c + Vec3::new(0.0, -0.0055, 0.0145),
            mouth_c + Vec3::new(0.0, -0.0075, 0.044),
        ));
    }

    // Modular hair honoring `hair_mode = full | under_hood | hidden`
    if recipe.hair_mode != HairMode::Hidden {
        let tucked = recipe.hair_mode == HairMode::UnderHood;
        let haircap = build_scalp_cap(&s_pos, &s_norm, &s_tris, eye_mid_fit, &hair_stem, tucked);
        if !haircap.triangles.is_empty() {
            meshes.push(haircap);
        }
        if !tucked && recipe.hair_style != HairStyle::Buzz {
            if ref_world.contains_key("hair") && recipe.hair_style == HairStyle::Ponytail {
                meshes.push(build_ponytail(&hair_stem, eye_mid_fit));
            }
            if ref_world.contains_key("hairbangs") {
                meshes.push(build_framing_bangs(
                    &hair_stem,
                    eye_mid_fit,
                    recipe.hair_style,
                ));
            }
        }
    }

    Ok(GeneratedHead {
        meshes,
        skin_stem,
        eye_stem,
        teeth_stem,
        hair_stem,
        head_vertices,
        head_triangles,
    })
}

fn build_eyeball(
    node_name: &str,
    mat_name: &str,
    center: Vec3,
    gaze_target: Vec3,
    radius: f32,
) -> GeneratedMesh {
    let n_seg = 16usize;
    let n_rings = 6usize;
    let fwd = (gaze_target - center).normalize_or(Vec3::NEG_Z);
    let right = Vec3::Y.cross(fwd).normalize_or(Vec3::X);
    let up = fwd.cross(right).normalize_or(Vec3::Y);

    let mut pos = vec![(center + fwd * radius).to_array()];
    let mut nrm = vec![fwd.to_array()];
    let mut uv = vec![[0.5f32, 0.5]];

    for ri in 0..n_rings {
        let t = ri as f32 / (n_rings - 1) as f32;
        let phi = (11.0f32 + t * 97.0).to_radians();
        let uv_r = (phi / 78.0f32.to_radians()).min(0.96) * 0.5;
        let (sp, cp) = (phi.sin(), phi.cos());
        for si in 0..n_seg {
            let th = (si as f32 / n_seg as f32) * std::f32::consts::TAU;
            let (ct, st) = (th.cos(), th.sin());
            let d = right * (sp * ct) + up * (sp * st) + fwd * cp;
            pos.push((center + d * radius).to_array());
            nrm.push(d.to_array());
            uv.push([0.5 - uv_r * ct, 0.5 - uv_r * st]);
        }
    }
    let mut tris = Vec::with_capacity(n_seg + (n_rings - 1) * n_seg * 2);
    for si in 0..n_seg {
        tris.push([0, (1 + si) as u32, (1 + (si + 1) % n_seg) as u32]);
    }
    for ri in 0..n_rings - 1 {
        let r0 = 1 + ri * n_seg;
        let r1 = 1 + (ri + 1) * n_seg;
        for si in 0..n_seg {
            let s1 = (si + 1) % n_seg;
            let (a0, b0) = ((r0 + si) as u32, (r0 + s1) as u32);
            let (a1, b1) = ((r1 + si) as u32, (r1 + s1) as u32);
            tris.push([a0, a1, b1]);
            tris.push([a0, b1, b0]);
        }
    }

    GeneratedMesh {
        node_name: node_name.into(),
        parent_if_new: None,
        material_name: mat_name.into(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: Vec::new(),
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        dangly_constraints: Vec::new(),
    }
}

fn build_dental_arch(
    node_name: &str,
    mat_name: &str,
    center: Vec3,
    is_upper: bool,
) -> GeneratedMesh {
    let n_seg = 14usize;
    let sgn = if is_upper { 1.0f32 } else { -1.0f32 };
    let rows = [
        (0.0095 * sgn, 0.0f32, 0.02f32),
        (0.0, 0.0, 0.48),
        (0.0, 0.0032, 0.48),
        (0.0095 * sgn, 0.0035, 0.02),
    ];
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    for &(dy, dz_in, v_uv) in &rows {
        for i in 0..=n_seg {
            let u = i as f32 / n_seg as f32;
            let s = (u - 0.5) * 2.0;
            pos.push([
                center.x + s * 0.0215,
                center.y + dy + s * s * 0.0012 * sgn,
                center.z + s * s * 0.022 + dz_in,
            ]);
            uv.push([u, v_uv]);
        }
    }
    let stride = n_seg + 1;
    let mut tris = Vec::new();
    for r in 0..3 {
        for i in 0..n_seg {
            let a0 = (r * stride + i) as u32;
            let b0 = a0 + 1;
            let a1 = ((r + 1) * stride + i) as u32;
            let b1 = a1 + 1;
            if is_upper {
                tris.push([a0, a1, b1]);
                tris.push([a0, b1, b0]);
            } else {
                tris.push([a0, b1, a1]);
                tris.push([a0, b0, b1]);
            }
        }
    }
    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: node_name.into(),
        parent_if_new: None,
        material_name: mat_name.into(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: Vec::new(),
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        dangly_constraints: Vec::new(),
    }
}

fn build_tongue(mat_name: &str, tip: Vec3, back: Vec3) -> GeneratedMesh {
    let (nu, nv) = (8usize, 6usize);
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut sj = Vec::new();
    let mut sw = Vec::new();
    for iv in 0..=nv {
        let tv = iv as f32 / nv as f32;
        let c = back.lerp(tip, tv);
        let hw = 0.0175 * (1.0 - 0.45 * tv.powf(1.6));
        let ah = 0.0065 * (tv.max(0.08) * std::f32::consts::PI * 0.85).sin();
        let tw = ((tv - 0.25) / 0.75).clamp(0.0, 1.0);
        for iu in 0..=nu {
            let tu = iu as f32 / nu as f32;
            let s = (tu - 0.5) * 2.0;
            pos.push([
                c.x + s * hw,
                c.y + ah * (1.0 - s * s) - 0.001 * (-(s / 0.25).powi(2)).exp(),
                c.z + s * s * 0.004 * (0.3 + 0.7 * tv),
            ]);
            uv.push([tu, 0.55 + tv * 0.42]);
            sj.push([0, 1, 0, 0]);
            sw.push([tw, 1.0 - tw, 0.0, 0.0]);
        }
    }
    let stride = nu + 1;
    let mut tris = Vec::new();
    for iv in 0..nv {
        for iu in 0..nu {
            let a0 = (iv * stride + iu) as u32;
            let b0 = a0 + 1;
            let a1 = ((iv + 1) * stride + iu) as u32;
            let b1 = a1 + 1;
            tris.push([a0, b1, a1]);
            tris.push([a0, b0, b1]);
        }
    }
    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "tongue".into(),
        parent_if_new: None,
        material_name: mat_name.into(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: vec!["f_tonguetip_g".into(), "f_jaw_g".into()],
        skin_joints: sj,
        skin_weights: sw,
        dangly_constraints: Vec::new(),
    }
}

fn build_scalp_cap(
    head_pos: &[[f32; 3]],
    head_norm: &[[f32; 3]],
    head_tris: &[[u32; 3]],
    eye_mid: Vec3,
    mat_name: &str,
    tucked_under_hood: bool,
) -> GeneratedMesh {
    let is_scalp: Vec<bool> = head_pos
        .iter()
        .map(|&p| {
            let z_rel = p[2] - eye_mid.z;
            let ts = ((z_rel + 0.015) / 0.075).clamp(0.0, 1.0);
            let tss = ts * ts * (3.0 - 2.0 * ts);
            let hline = (eye_mid.y + 0.048) * (1.0 - tss) + (eye_mid.y - 0.068) * tss
                - 0.010 * (p[0].abs() / 0.055).clamp(0.0, 1.0);
            let is_ear = p[0].abs() > 0.072
                && p[1] < eye_mid.y + 0.008
                && p[1] > eye_mid.y - 0.042
                && z_rel > 0.036
                && z_rel < 0.082;
            p[1] > hline && !is_ear && p[1] > eye_mid.y - 0.084
        })
        .collect();

    let mut used = BTreeSet::new();
    let mut kept = Vec::new();
    for &[a, b, c] in head_tris {
        if is_scalp[a as usize] && is_scalp[b as usize] && is_scalp[c as usize] {
            kept.push([a, b, c]);
            used.insert(a as usize);
            used.insert(b as usize);
            used.insert(c as usize);
        }
    }
    let remap_vec: Vec<usize> = used.into_iter().collect();
    let mut remap = HashMap::with_capacity(remap_vec.len());
    for (ni, &oi) in remap_vec.iter().enumerate() {
        remap.insert(oi, ni as u32);
    }
    let tris: Vec<[u32; 3]> = kept
        .iter()
        .map(|&[a, b, c]| {
            [
                remap[&(a as usize)],
                remap[&(b as usize)],
                remap[&(c as usize)],
            ]
        })
        .collect();

    let vol_scale = if tucked_under_hood { 0.35 } else { 1.0 };
    let mut pos = Vec::with_capacity(remap_vec.len());
    let mut uv = Vec::with_capacity(remap_vec.len());
    for &oi in &remap_vec {
        let p = Vec3::from_array(head_pos[oi]);
        let n = Vec3::from_array(head_norm[oi]);
        let off =
            (0.0018 + 0.0045 * ((p.y - (eye_mid.y + 0.035)) / 0.055).clamp(0.0, 1.0)) * vol_scale;
        let q = p + n * off;
        pos.push(q.to_array());
        let az = q.x.atan2(-(q.z - (eye_mid.z + 0.055)));
        let u = 0.04 + ((az / std::f32::consts::TAU + 0.5).rem_euclid(1.0)) * 0.38;
        let v = ((q.z - (eye_mid.z - 0.025)) / 0.175).clamp(0.02, 0.98);
        uv.push([u, v]);
    }
    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "haircap".into(),
        parent_if_new: Some("head_g".into()),
        material_name: mat_name.into(),
        positions_world: pos,
        normals_world: nrm,
        uvs: uv,
        triangles: tris,
        skin_bones: Vec::new(),
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        dangly_constraints: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn push_ribbon(
    pos: &mut Vec<[f32; 3]>,
    uv: &mut Vec<[f32; 2]>,
    tris: &mut Vec<[u32; 3]>,
    cons: &mut Vec<f32>,
    pts: &[Vec3],
    widths: &[f32],
    out_n: &[Vec3],
    u_range: (f32, f32),
    c_vals: &[f32],
) {
    let base = pos.len() as u32;
    let n = pts.len();
    for i in 0..n {
        let tv = i as f32 / (n - 1).max(1) as f32;
        let tan = if i == 0 {
            pts[1] - pts[0]
        } else if i == n - 1 {
            pts[n - 1] - pts[n - 2]
        } else {
            pts[i + 1] - pts[i - 1]
        }
        .normalize_or(Vec3::NEG_Y);
        let n_dir = out_n[i].normalize_or(Vec3::Z);
        let side = tan.cross(n_dir).normalize_or(Vec3::X);
        let n_orth = side.cross(tan).normalize_or(Vec3::Z);
        let hw = widths[i] * 0.5;
        for (ci, s) in [-1.0f32, 0.0, 1.0].into_iter().enumerate() {
            let p = pts[i] + side * (s * hw) + n_orth * (0.002 * (1.0 - s * s));
            pos.push(p.to_array());
            uv.push([u_range.0 + (ci as f32 / 2.0) * (u_range.1 - u_range.0), tv]);
            cons.push(c_vals[i]);
        }
    }
    for i in 0..n.saturating_sub(1) {
        let r0 = base + (i * 3) as u32;
        let r1 = base + ((i + 1) * 3) as u32;
        for c in 0..2u32 {
            tris.push([r0 + c, r1 + c, r1 + c + 1]);
            tris.push([r0 + c, r1 + c + 1, r0 + c + 1]);
        }
    }
}

fn build_ponytail(mat_name: &str, eye_mid: Vec3) -> GeneratedMesh {
    let tie = eye_mid + Vec3::new(0.0, 0.046, 0.146);
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut tris = Vec::new();
    let mut cons = Vec::new();

    for (r_idx, &(count, r_rad, w0, drop_len, flare)) in [
        (6usize, 0.014f32, 0.034f32, 0.170f32, 0.018f32),
        (10, 0.021, 0.030, 0.190, 0.032),
    ]
    .iter()
    .enumerate()
    {
        for k in 0..count {
            let ang = (k as f32 / count as f32) * std::f32::consts::TAU + r_idx as f32 * 0.32;
            let (ca, sa) = (ang.cos(), ang.sin());
            let mut pts = Vec::with_capacity(8);
            let mut ws = Vec::with_capacity(8);
            let mut ns = Vec::with_capacity(8);
            let mut cs = Vec::with_capacity(8);
            for ip in 0..8 {
                let t = ip as f32 / 7.0;
                pts.push(Vec3::new(
                    tie.x
                        + ca * (r_rad
                            + flare * (t * std::f32::consts::PI * 0.85).sin() * (1.0 - 0.45 * t)),
                    tie.y + sa * r_rad * (1.0 - 0.7 * t) - drop_len * t.powf(1.15)
                        + 0.01 * (t * std::f32::consts::PI).sin(),
                    tie.z + 0.016 + 0.034 * (t * std::f32::consts::PI * 0.75).sin() + 0.018 * t,
                ));
                ns.push(Vec3::new(ca, 0.15 + 0.25 * sa, 0.75 + 0.25 * sa.abs()));
                ws.push(w0 * (1.0 - 0.70 * t.powf(1.35)));
                cs.push(if t <= 0.16 {
                    0.0
                } else {
                    let u = (t - 0.16) / 0.84;
                    255.0 * (1.0 - (0.05 + 0.58 * u * u * (3.0 - 2.0 * u)))
                });
            }
            let slot = (k + r_idx) % 4;
            let u0 = 0.55 + slot as f32 * (0.45 / 4.0) + 0.004;
            let u1 = 0.55 + (slot + 1) as f32 * (0.45 / 4.0) - 0.004;
            push_ribbon(
                &mut pos,
                &mut uv,
                &mut tris,
                &mut cons,
                &pts,
                &ws,
                &ns,
                (u0, u1),
                &cs,
            );
        }
    }
    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "hair".into(),
        parent_if_new: None,
        material_name: mat_name.into(),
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

fn build_framing_bangs(mat_name: &str, eye_mid: Vec3, style: HairStyle) -> GeneratedMesh {
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut tris = Vec::new();
    let mut cons = Vec::new();

    let drop_scale = match style {
        HairStyle::Bob => 1.15f32,
        HairStyle::ShortCrop => 0.48,
        HairStyle::Ponytail => 1.0,
        HairStyle::Buzz => 0.0,
    };
    let sweep = [
        (
            Vec3::new(-0.036, 0.062, -0.010),
            Vec3::new(0.006, 0.046, -0.029),
            Vec3::new(0.064, 0.026, -0.006),
            0.030f32,
        ),
        (
            Vec3::new(-0.024, 0.064, -0.012),
            Vec3::new(0.022, 0.049, -0.028),
            Vec3::new(0.070, 0.018, 0.004),
            0.028,
        ),
        (
            Vec3::new(-0.030, 0.062, -0.012),
            Vec3::new(-0.058, 0.044, -0.018),
            Vec3::new(-0.074, 0.008, 0.006),
            0.028,
        ),
    ];
    for (si, &(a0, a1, a2, w0)) in sweep.iter().enumerate() {
        let (p0, p1, p2) = (eye_mid + a0, eye_mid + a1, eye_mid + a2);
        let mut pts = Vec::with_capacity(8);
        let mut ws = Vec::with_capacity(8);
        let mut ns = Vec::with_capacity(8);
        let mut cs = Vec::with_capacity(8);
        for ip in 0..8 {
            let t = ip as f32 / 7.0;
            let p = p0 * (1.0 - t).powi(2) + p1 * (2.0 * (1.0 - t) * t) + p2 * (t * t);
            pts.push(p);
            ns.push(p - (eye_mid + Vec3::new(0.0, 0.01, 0.055)));
            ws.push(w0 * (1.0 - 0.65 * t.powf(1.35)));
            cs.push(if t <= 0.40 {
                0.0
            } else {
                255.0 * (1.0 - 0.22 * ((t - 0.40) / 0.60))
            });
        }
        let slot = si % 4;
        let u0 = 0.55 + slot as f32 * (0.45 / 4.0) + 0.004;
        let u1 = 0.55 + (slot + 1) as f32 * (0.45 / 4.0) - 0.004;
        push_ribbon(
            &mut pos,
            &mut uv,
            &mut tris,
            &mut cons,
            &pts,
            &ws,
            &ns,
            (u0, u1),
            &cs,
        );
    }

    for sgn in [-1.0f32, 1.0] {
        let locks = [
            (
                0.056f32,
                0.044f32,
                -0.006f32,
                0.073,
                0.006,
                -0.008,
                0.064,
                -0.068 * drop_scale,
                -0.006,
                0.022f32,
            ),
            (
                0.062,
                0.038,
                0.006,
                0.078,
                -0.002,
                0.008,
                0.070,
                -0.078 * drop_scale,
                0.008,
                0.024,
            ),
            (
                0.066,
                0.030,
                0.020,
                0.080,
                -0.006,
                0.022,
                0.072,
                -0.060 * drop_scale,
                0.024,
                0.024,
            ),
        ];
        for (li, &(sx, sy, sz, mx, my, mz, ex, ey, ez, w0)) in locks.iter().enumerate() {
            let p0 = eye_mid + Vec3::new(sgn * sx, sy, sz);
            let p1 = eye_mid + Vec3::new(sgn * mx, my, mz);
            let p2 = eye_mid + Vec3::new(sgn * ex, ey, ez);
            let mut pts = Vec::with_capacity(8);
            let mut ws = Vec::with_capacity(8);
            let mut ns = Vec::with_capacity(8);
            let mut cs = Vec::with_capacity(8);
            for ip in 0..8 {
                let t = ip as f32 / 7.0;
                let p = p0 * (1.0 - t).powi(2) + p1 * (2.0 * (1.0 - t) * t) + p2 * (t * t);
                pts.push(p);
                ns.push(p - (eye_mid + Vec3::new(0.0, -0.01, 0.055)));
                ws.push(w0 * (1.0 - 0.72 * t.powf(1.35)));
                cs.push(if t <= 0.25 {
                    0.0
                } else {
                    let u = (t - 0.25) / 0.75;
                    255.0 * (1.0 - (0.04 + 0.42 * u * u * (3.0 - 2.0 * u)))
                });
            }
            let slot = (li + if sgn < 0.0 { 0 } else { 2 }) % 4;
            let u0 = 0.55 + slot as f32 * (0.45 / 4.0) + 0.004;
            let u1 = 0.55 + (slot + 1) as f32 * (0.45 / 4.0) - 0.004;
            push_ribbon(
                &mut pos,
                &mut uv,
                &mut tris,
                &mut cons,
                &pts,
                &ws,
                &ns,
                (u0, u1),
                &cs,
            );
        }
    }

    let nrm = compute_vertex_normals(&pos, &tris);
    GeneratedMesh {
        node_name: "hairbangs".into(),
        parent_if_new: None,
        material_name: mat_name.into(),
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
