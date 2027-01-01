//! Deterministic pure-Rust starter kit & shared crowd skin palette texture generators.
//!
//! All `_rm` alpha bytes strictly honor `kjk`'s `odyssey_skin.wesl` / `material_maps.rs` contract:
//! - Skin (including lips): `_rm.a = 0` (`1 - a = 1.0`, full SSS + LEADR pores + sebum oil).
//! - Brows, lashes, scalp, beard, eyes, teeth, tongue, hair, robes, armor: `_rm.a = 255`
//!   (non-skin, zero accidental car-paint clear coat).

use std::path::{Path, PathBuf};

use image::{Rgb, RgbImage, Rgba, RgbaImage};

use crate::recipe::{CharacterRecipe, EquipKind, EquipManifest};

/// Paths of generated diffuse, optional normal, and `_rm` PNGs.
#[derive(Debug, Clone)]
pub struct GeneratedTextureSet {
    pub stem: String,
    pub diffuse_png: PathBuf,
    pub normal_png: Option<PathBuf>,
    pub rm_png: PathBuf,
    pub is_alpha_cutout: bool,
    pub rm_txi: Option<String>,
}

/// Generates anatomical shared-palette (or custom) face skin diffuse + `_n` + `_rm` PNGs.
pub fn generate_skin_texture_set(
    recipe: &CharacterRecipe,
    out_dir: &Path,
) -> Result<GeneratedTextureSet, String> {
    let size = recipe.texture_size.clamp(256, 2048);
    let stem = recipe.skin_texture_stem();
    let base = recipe.skin_swatch.base_rgb();
    let mut diff = RgbImage::new(size, size);
    let mut height = vec![0.5f32; (size * size) as usize];
    let mut rm = RgbaImage::new(size, size);

    // Exact probed MHR v1.2.2 remapped head UV landmarks (`u` midline = 0.500):
    // brows:    du=0.096, v=0.212
    // lid_fold: du=0.094, v=0.256
    // eyes:     du=0.094, v=0.295
    // undereye: du=0.094, v=0.342
    // nose_tip: du=0.000, v=0.426
    // nostrils: du=0.032, v=0.457
    // lips:     du=0.000, v=0.565 (half-width ~0.074)
    // chin:     du=0.000, v=0.681
    // neck:     v > 0.80
    let inv = 1.0 / size as f32;
    for y in 0..size {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..size {
            let u = (x as f32 + 0.5) * inv;
            let du = (u - 0.50).abs();

            // Multi-frequency deterministic organic dermis grain (breaks up flat clay!)
            let n1 = hash_noise_2d(u * 18.0, v * 18.0, 11);
            let n2 = hash_noise_2d(u * 64.0, v * 64.0, 29);
            let n3 = hash_noise_2d(u * 192.0, v * 192.0, 53);

            // Regional hemoglobin/melanin tint aligned to exact probed MHR landmarks
            let cheek = gaussian(du - 0.130, 0.075) * gaussian(v - 0.430, 0.085);
            let nose = gaussian(du, 0.042) * gaussian(v - 0.426, 0.055);
            let tzone = (nose + gaussian(du, 0.11) * gaussian(v - 0.155, 0.065)).min(1.0);
            let undereye = gaussian(du - 0.094, 0.044) * gaussian(v - 0.342, 0.020);
            let lip = gaussian(du, 0.066) * gaussian(v - 0.565, 0.032);
            let lip_seam = gaussian(du, 0.064) * gaussian(v - 0.564, 0.0065);
            let brow = gaussian(du - 0.096, 0.052)
                * gaussian(v - (0.212 - 0.011 * gaussian(du - 0.108, 0.036)), 0.014);
            let lid_crease = gaussian(du - 0.094, 0.044) * gaussian(v - 0.256, 0.008);
            let eye_rim = gaussian(du - 0.094, 0.044) * gaussian(v - 0.295, 0.013);
            let nostril = gaussian(du - 0.032, 0.014) * gaussian(v - 0.457, 0.010);
            let neck_fade = ((v - 0.84) / 0.11).clamp(0.0, 1.0);

            // Optional facial hair/stubble on jaw & chin (only if recipe.beard > 0)
            let beard_zone = if recipe.beard > 0.01 {
                let jaw = gaussian(du, 0.18)
                    * ((v - 0.605) / 0.06).clamp(0.0, 1.0)
                    * (1.0 - ((v - 0.77) / 0.06).clamp(0.0, 1.0));
                let stach = gaussian(du, 0.068) * gaussian(v - 0.502, 0.018);
                let hair_tex = 0.55 + 0.45 * hash_noise_2d(u * 260.0, v * 260.0, 97);
                ((jaw + stach).min(1.0) * recipe.beard * hair_tex).clamp(0.0, 0.85)
            } else {
                0.0
            };

            let mut r = base[0] + (cheek + nose) * 0.020
                - undereye * 0.028
                - lid_crease * 0.048
                - nostril * 0.075
                + (n1 - 0.5) * 0.032
                + (n2 - 0.5) * 0.028
                + (n3 - 0.5) * 0.020;
            let mut g = base[1]
                - (cheek + nose) * 0.020
                - undereye * 0.034
                - lid_crease * 0.052
                - nostril * 0.078
                + (n1 - 0.5) * 0.024
                + (n2 - 0.5) * 0.032
                + (n3 - 0.5) * 0.022;
            let mut b = base[2]
                - (cheek + nose) * 0.022
                - undereye * 0.018
                - lid_crease * 0.046
                - nostril * 0.068
                + (n1 - 0.5) * 0.022
                + (n2 - 0.5) * 0.030
                + (n3 - 0.5) * 0.020;

            // Natural rosy-terracotta lips + fine vertical lip creases
            let lip_crease = 0.5 + 0.5 * (u * 280.0 + n2 * 3.0).sin();
            let lr = (base[0] * 0.80 + 0.05) - (1.0 - lip_crease) * 0.04;
            let lg = (base[1] * 0.54) - (1.0 - lip_crease) * 0.03;
            let lb = (base[2] * 0.60) - (1.0 - lip_crease) * 0.02;
            r = lerp(r, lr, lip * 0.82) * (1.0 - lip_seam * 0.35);
            g = lerp(g, lg, lip * 0.82) * (1.0 - lip_seam * 0.35);
            b = lerp(b, lb, lip * 0.82) * (1.0 - lip_seam * 0.35);

            // Directional brow hairs + dark lash rim + beard
            let brow_strand = 0.55 + 0.45 * ((v * 340.0 + du * 70.0 + n2 * 2.0).sin() * 0.5 + 0.5);
            let brow_d = (brow * brow_strand).clamp(0.0, 1.0);
            let hair_c = [
                recipe.hair_rgb[0] * 0.72,
                recipe.hair_rgb[1] * 0.72,
                recipe.hair_rgb[2] * 0.72,
            ];
            let cover = (brow_d * 0.88 + beard_zone * 0.82).min(0.92);
            r = lerp(r, hair_c[0], cover);
            g = lerp(g, hair_c[1], cover);
            b = lerp(b, hair_c[2], cover);

            r = lerp(r, 0.08, eye_rim * 0.78);
            g = lerp(g, 0.055, eye_rim * 0.78);
            b = lerp(b, 0.048, eye_rim * 0.78);

            // Inner mouth dark corner at (u < 0.05, v > 0.94)
            let is_mouth_bag = u < 0.05 && v > 0.94;
            if is_mouth_bag {
                r = 0.14;
                g = 0.055;
                b = 0.055;
            }

            diff.put_pixel(x, y, Rgb([to_u8(r), to_u8(g), to_u8(b)]));

            // Sculptural mid-frequency heightfield for `_n`
            let h = 0.5
                + (n2 - 0.5) * 0.24
                + (n3 - 0.5) * 0.30
                + lip * (lip_crease - 0.5) * 0.85
                + brow_d * 0.55
                - lip_seam * 0.65;
            height[(y * size + x) as usize] = h;

            // PBR `_rm`: R=roughness, G=0 metal, B=cavity, A=1-skin_mask
            let mut rough = 0.48 - tzone * 0.12 + (n2 - 0.5) * 0.06;
            rough = lerp(rough, 0.22, lip * 0.85);
            rough = lerp(rough, 0.72, (brow_d + beard_zone + eye_rim).min(1.0));
            let cavity = if is_mouth_bag {
                0.24
            } else {
                (1.0 - lip_seam * 0.35 - eye_rim * 0.25).clamp(0.30, 1.0)
            };
            let rm_a = if is_mouth_bag {
                1.0
            } else {
                (brow_d * 0.90 + eye_rim * 0.92 + beard_zone * 0.85 + neck_fade).clamp(0.0, 1.0)
            };
            rm.put_pixel(x, y, Rgba([to_u8(rough), 0, to_u8(cavity), to_u8(rm_a)]));
        }
    }

    let norm = height_to_normal_image(&height, size, 1.10);
    let diff_p = out_dir.join(format!("{stem}.png"));
    let norm_p = out_dir.join(format!("{stem}_n.png"));
    let rm_p = out_dir.join(format!("{stem}_rm.png"));
    diff.save(&diff_p)
        .map_err(|e| format!("saving {}: {e}", diff_p.display()))?;
    norm.save(&norm_p)
        .map_err(|e| format!("saving {}: {e}", norm_p.display()))?;
    rm.save(&rm_p)
        .map_err(|e| format!("saving {}: {e}", rm_p.display()))?;

    Ok(GeneratedTextureSet {
        stem,
        diffuse_png: diff_p,
        normal_png: Some(norm_p),
        rm_png: rm_p,
        is_alpha_cutout: false,
        rm_txi: Some(
            "skin_sss 0.25; skin_sheen 0.22; skin_micro_scale 28.0; skin_micro_strength 0.42; skin_oil_roughness 0.28; skin_oil_strength 0.42"
                .to_string(),
        ),
    })
}

/// Generates 512px iris/sclera eye diffuse + `_n` + `_rm` (`_rm.a = 255` non-skin!).
pub fn generate_eye_texture_set(
    recipe: &CharacterRecipe,
    stem: &str,
    out_dir: &Path,
) -> Result<GeneratedTextureSet, String> {
    let size = 512u32;
    let (c_in, c_mid, c_out) = recipe.eye_color.iris_inner_mid_outer();
    let mut diff = RgbImage::new(size, size);
    let mut height = vec![0.5f32; (size * size) as usize];
    let mut rm = RgbaImage::new(size, size);

    for y in 0..size {
        let ny = (y as f32 / (size - 1) as f32) * 2.0 - 1.0;
        for x in 0..size {
            let nx = (x as f32 / (size - 1) as f32) * 2.0 - 1.0;
            let r = (nx * nx + ny * ny).sqrt();
            let ang = ny.atan2(nx);
            let n = hash_noise_2d(nx * 14.0 + 20.0, ny * 14.0 + 20.0, 41);

            let sr = (0.90 - ((r - 0.45) * 0.25).clamp(0.0, 0.16)).clamp(0.0, 1.0);
            let sg = (0.87 - ((r - 0.42) * 0.34).clamp(0.0, 0.22)).clamp(0.0, 1.0);
            let sb = (0.84 - ((r - 0.40) * 0.38).clamp(0.0, 0.24)).clamp(0.0, 1.0);

            let fibers = (0.5 * (ang * 38.0 + n * 4.0).sin()
                + 0.3 * (ang * 79.0 - r * 24.0).sin()
                + 0.2 * (ang * 120.0).sin())
                * 0.5
                + 0.5;
            let t = ((r - 0.15) / (0.415 - 0.15)).clamp(0.0, 1.0);
            let mut ir = if t < 0.45 {
                let u = t / 0.45;
                [
                    lerp(c_in[0], c_mid[0], u),
                    lerp(c_in[1], c_mid[1], u),
                    lerp(c_in[2], c_mid[2], u),
                ]
            } else {
                let u = (t - 0.45) / 0.55;
                [
                    lerp(c_mid[0], c_out[0], u),
                    lerp(c_mid[1], c_out[1], u),
                    lerp(c_mid[2], c_out[2], u),
                ]
            };
            let limbus = (-((r - 0.415) / 0.028).powi(2)).exp();
            for c in &mut ir {
                *c = *c * (0.72 + 0.50 * fibers) * (1.0 - limbus * 0.55);
            }

            let w_iris = ((0.448 - r) / 0.032).clamp(0.0, 1.0);
            let w_pupil = ((0.162 - r) / 0.016).clamp(0.0, 1.0);
            let upper_ao = 1.0 - ((-ny - 0.12) / 0.45).clamp(0.0, 1.0) * 0.30;
            let cr = lerp(lerp(sr, ir[0], w_iris), 0.015, w_pupil) * upper_ao;
            let cg = lerp(lerp(sg, ir[1], w_iris), 0.015, w_pupil) * upper_ao;
            let cb = lerp(lerp(sb, ir[2], w_iris), 0.018, w_pupil) * upper_ao;

            diff.put_pixel(x, y, Rgb([to_u8(cr), to_u8(cg), to_u8(cb)]));
            height[(y * size + x) as usize] = 0.5 + w_iris * (1.0 - w_pupil) * fibers * 0.30;
            let rough = lerp(0.11, 0.05, w_iris);
            rm.put_pixel(x, y, Rgba([to_u8(rough), 0, 255, 255]));
        }
    }

    let norm = height_to_normal_image(&height, size, 0.70);
    let diff_p = out_dir.join(format!("{stem}.png"));
    let norm_p = out_dir.join(format!("{stem}_n.png"));
    let rm_p = out_dir.join(format!("{stem}_rm.png"));
    diff.save(&diff_p)
        .map_err(|e| format!("saving {}: {e}", diff_p.display()))?;
    norm.save(&norm_p)
        .map_err(|e| format!("saving {}: {e}", norm_p.display()))?;
    rm.save(&rm_p)
        .map_err(|e| format!("saving {}: {e}", rm_p.display()))?;

    Ok(GeneratedTextureSet {
        stem: stem.to_string(),
        diffuse_png: diff_p,
        normal_png: Some(norm_p),
        rm_png: rm_p,
        is_alpha_cutout: false,
        rm_txi: None,
    })
}

/// Generates 256px dental arch (top half) + moist tongue (bottom half) textures (`_rm.a = 255`).
pub fn generate_teeth_texture_set(
    stem: &str,
    out_dir: &Path,
) -> Result<GeneratedTextureSet, String> {
    let size = 256u32;
    let mut diff = RgbImage::new(size, size);
    let mut rm = RgbaImage::new(size, size);
    let inv = 1.0 / size as f32;
    for y in 0..size {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..size {
            let u = (x as f32 + 0.5) * inv;
            if v < 0.5 {
                let vt = v * 2.0;
                let frac = (u * 12.0).fract();
                let groove = (-((frac.min(1.0 - frac)) / 0.075).powi(2)).exp();
                let scallop = 0.28 + 0.07 * ((frac - 0.5) * std::f32::consts::TAU).cos();
                let is_gum = ((scallop - vt) / 0.06).clamp(0.0, 1.0);
                let shade = 1.0 - 0.35 * (u - 0.5).abs() * 2.0;
                let r = lerp((0.86 - groove * 0.18) * shade, 0.62 * shade, is_gum);
                let g = lerp((0.83 - groove * 0.20) * shade, 0.30 * shade, is_gum);
                let b = lerp((0.76 - groove * 0.20) * shade, 0.31 * shade, is_gum);
                diff.put_pixel(x, y, Rgb([to_u8(r), to_u8(g), to_u8(b)]));
                rm.put_pixel(x, y, Rgba([to_u8(0.22 + is_gum * 0.08), 0, 255, 255]));
            } else {
                let n = hash_noise_2d(u * 32.0, v * 32.0, 71);
                let mid = (-((u - 0.5) / 0.045).powi(2)).exp();
                let r = 0.60 + (n - 0.5) * 0.08 - mid * 0.09;
                let g = 0.27 + (n - 0.5) * 0.06 - mid * 0.07;
                let b = 0.28 + (n - 0.5) * 0.06 - mid * 0.06;
                diff.put_pixel(x, y, Rgb([to_u8(r), to_u8(g), to_u8(b)]));
                rm.put_pixel(x, y, Rgba([to_u8(0.19), 0, 255, 255]));
            }
        }
    }
    let diff_p = out_dir.join(format!("{stem}.png"));
    let rm_p = out_dir.join(format!("{stem}_rm.png"));
    diff.save(&diff_p)
        .map_err(|e| format!("saving {}: {e}", diff_p.display()))?;
    rm.save(&rm_p)
        .map_err(|e| format!("saving {}: {e}", rm_p.display()))?;
    Ok(GeneratedTextureSet {
        stem: stem.to_string(),
        diffuse_png: diff_p,
        normal_png: None,
        rm_png: rm_p,
        is_alpha_cutout: false,
        rm_txi: None,
    })
}

/// Generates 1024px strand-card hair atlas (`DXT5` punchthrough + `_n` + `_rm` with `_rm.a = 255`).
pub fn generate_hair_texture_set(
    recipe: &CharacterRecipe,
    stem: &str,
    out_dir: &Path,
) -> Result<GeneratedTextureSet, String> {
    let size = 1024u32;
    let mut diff = RgbaImage::new(size, size);
    let mut height = vec![0.5f32; (size * size) as usize];
    let mut rm = RgbaImage::new(size, size);
    let inv = 1.0 / size as f32;

    for y in 0..size {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..size {
            let u = (x as f32 + 0.5) * inv;
            let wave = (v * 10.0 + u * 35.0).sin() * 0.008;
            let uw = (u + wave).rem_euclid(1.0);
            let s_hi = hash_noise_1d(uw * 768.0, 17);
            let s_mid = hash_noise_1d(uw * 192.0, 31);
            let s_clump = hash_noise_1d(uw * 44.0, 61);
            let strands = 0.35 * s_hi + 0.40 * s_mid + 0.25 * s_clump;
            let val = (0.58 + 0.68 * strands)
                * (0.65 + 0.35 * (v / 0.22).clamp(0.0, 1.0))
                * (0.85 + 0.22 * (v * std::f32::consts::PI).sin());

            let is_band = (0.45..0.55).contains(&u);
            let band_edge = (v - 0.5).abs() > 0.36;
            let (r, g, b, rough, metal) = if is_band {
                if band_edge {
                    (0.56, 0.43, 0.22, 0.28, 0.78)
                } else {
                    (0.16, 0.11, 0.08, 0.58, 0.0)
                }
            } else {
                (
                    (val * recipe.hair_rgb[0]).clamp(0.03, 0.75),
                    (val * recipe.hair_rgb[1]).clamp(0.02, 0.70),
                    (val * recipe.hair_rgb[2]).clamp(0.02, 0.68),
                    0.36 + (1.0 - strands) * 0.12,
                    0.0,
                )
            };

            let alpha = if u < 0.55 {
                1.0
            } else {
                let uc = ((u - 0.55) / 0.45 * 4.0).fract();
                let u_dist = (uc - 0.5).abs() * 2.0;
                let max_w = (1.0 - ((v - 0.45) / 0.55).clamp(0.0, 1.0).powf(1.25)).clamp(0.0, 1.0);
                let edge_t = ((max_w - u_dist + 0.12) / 0.16).clamp(0.0, 1.0);
                let tip_cut = 0.78 + 0.21 * s_mid + 0.05 * s_hi - 0.26 * u_dist.powf(1.6);
                let tip_t = ((tip_cut - v) / 0.08).clamp(0.0, 1.0);
                let s_mask = ((strands + 0.42 - v * 0.44) / 0.16).clamp(0.0, 1.0);
                (edge_t * tip_t * s_mask).clamp(0.0, 1.0)
            };

            diff.put_pixel(x, y, Rgba([to_u8(r), to_u8(g), to_u8(b), to_u8(alpha)]));
            height[(y * size + x) as usize] = if is_band { 0.5 } else { strands * 0.85 };
            let cavity = if is_band { 0.90 } else { 0.64 + 0.36 * strands };
            rm.put_pixel(x, y, Rgba([to_u8(rough), to_u8(metal), to_u8(cavity), 255]));
        }
    }

    let norm = height_to_normal_image(&height, size, 1.35);
    let diff_p = out_dir.join(format!("{stem}.png"));
    let norm_p = out_dir.join(format!("{stem}_n.png"));
    let rm_p = out_dir.join(format!("{stem}_rm.png"));
    diff.save(&diff_p)
        .map_err(|e| format!("saving {}: {e}", diff_p.display()))?;
    norm.save(&norm_p)
        .map_err(|e| format!("saving {}: {e}", norm_p.display()))?;
    rm.save(&rm_p)
        .map_err(|e| format!("saving {}: {e}", rm_p.display()))?;

    Ok(GeneratedTextureSet {
        stem: stem.to_string(),
        diffuse_png: diff_p,
        normal_png: Some(norm_p),
        rm_png: rm_p,
        is_alpha_cutout: true,
        rm_txi: None,
    })
}

/// Generates 1024px woven Jedi Robe or brushed Republic Armor PBR textures (`_rm.a = 255`).
pub fn generate_equipment_texture_set(
    manifest: &EquipManifest,
    out_dir: &Path,
) -> Result<GeneratedTextureSet, String> {
    let size = 1024u32;
    let stem = manifest.bitmap.clone();
    let mut diff = RgbImage::new(size, size);
    let mut height = vec![0.5f32; (size * size) as usize];
    let mut rm = RgbaImage::new(size, size);
    let inv = 1.0 / size as f32;
    let p_col = manifest.primary_rgb;
    let a_col = manifest.accent_rgb;

    for y in 0..size {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..size {
            let u = (x as f32 + 0.5) * inv;
            let n_mac = hash_noise_2d(u * 14.0, v * 14.0, 103);
            let n_fin = hash_noise_2d(u * 128.0, v * 128.0, 197);

            match manifest.kind {
                EquipKind::Robe => {
                    // Fine woven linen/wool cloth (high-frequency subtle warp/weft, no coarse dots!)
                    // + stitched dark-leather obi belt (`v in 0.46..0.54`) + brushed brass buckle.
                    let warp = (u * 1400.0).sin() * 0.5 + 0.5;
                    let weft = (v * 1400.0).sin() * 0.5 + 0.5;
                    let weave = 0.5 * (warp + weft);
                    let slub = hash_noise_2d(u * 36.0, v * 190.0, 223);
                    let is_belt = (0.46..0.54).contains(&v);
                    let belt_edge = is_belt && ((v - 0.46) < 0.008 || (0.54 - v) < 0.008);
                    let is_buckle = is_belt && (0.465..0.535).contains(&u) && !belt_edge;
                    let is_trim = (0.04..0.07).contains(&v) || (0.93..0.96).contains(&v);
                    let is_tabard = (0.37..0.63).contains(&u) && !is_belt;
                    let (r, g, b, rough, metal, h) = if is_buckle {
                        let sheen = 0.88 + 0.16 * n_fin;
                        (0.64 * sheen, 0.52 * sheen, 0.28 * sheen, 0.30, 0.82, 0.72)
                    } else if is_belt {
                        let leather = 0.84 + 0.20 * n_fin;
                        let trim_k = if belt_edge { 0.72 } else { 1.0 };
                        (
                            0.18 * leather * trim_k,
                            0.11 * leather * trim_k,
                            0.075 * leather * trim_k,
                            0.52,
                            0.0,
                            if belt_edge { 0.52 } else { 0.64 },
                        )
                    } else if is_trim || is_tabard {
                        let w = 0.90 + 0.07 * weave + 0.06 * (slub - 0.5) + (n_mac - 0.5) * 0.09;
                        (
                            a_col[0] * w,
                            a_col[1] * w,
                            a_col[2] * w,
                            0.86,
                            0.0,
                            0.48 + 0.09 * weave + 0.06 * slub,
                        )
                    } else {
                        let w = 0.88 + 0.07 * weave + 0.07 * (slub - 0.5) + (n_mac - 0.5) * 0.11;
                        (
                            p_col[0] * w,
                            p_col[1] * w,
                            p_col[2] * w,
                            0.89,
                            0.0,
                            0.46 + 0.10 * weave + 0.06 * slub,
                        )
                    };
                    diff.put_pixel(x, y, Rgb([to_u8(r), to_u8(g), to_u8(b)]));
                    height[(y * size + x) as usize] = h;
                    rm.put_pixel(
                        x,
                        y,
                        Rgba([to_u8(rough), to_u8(metal), to_u8(0.88 + 0.10 * weave), 255]),
                    );
                }
                EquipKind::Armor => {
                    // Iconic KOTOR Republic battle armor: satin-painted durasteel cuirass & greaves,
                    // brushed titanium chest crest & trim, dark matte tactical undersuit & utility belt,
                    // crisp fine beveled panel seams (zero harsh gridlines or wet mirror gloss!).
                    let is_collar = v < 0.09;
                    let is_belt = (0.44..0.52).contains(&v);
                    let is_belt_buckle = is_belt && (0.46..0.54).contains(&u);
                    let is_undersuit = is_collar
                        || (0.52..0.60).contains(&v)
                        || (0.71..0.77).contains(&v)
                        || (v > 0.52 && (u - 0.5).abs() < 0.07);
                    let is_chest_plate = (0.14..0.41).contains(&v) && (0.34..0.66).contains(&u);
                    let is_center_stripe = (0.16..0.39).contains(&v) && (0.47..0.53).contains(&u);
                    // Subtle anatomical panel seams along plate borders only
                    let seam_h = (v - 0.14).abs() < 0.004
                        || (v - 0.41).abs() < 0.004
                        || (v - 0.44).abs() < 0.004
                        || (v - 0.52).abs() < 0.004
                        || (v - 0.77).abs() < 0.004;
                    let seam_v =
                        is_chest_plate && ((u - 0.34).abs() < 0.004 || (u - 0.66).abs() < 0.004);
                    let is_seam = seam_h || seam_v;
                    let brush = hash_noise_2d(u * 28.0, v * 260.0, 311);
                    let wear = ((n_mac - 0.72) * 2.2).clamp(0.0, 1.0);
                    let (r, g, b, rough, metal, h) = if is_seam {
                        (0.11, 0.11, 0.12, 0.76, 0.20, 0.28)
                    } else if is_belt_buckle {
                        let sc = 0.90 + 0.12 * brush;
                        (0.68 * sc, 0.70 * sc, 0.72 * sc, 0.34, 0.78, 0.72)
                    } else if is_belt {
                        let f = 0.86 + 0.18 * n_fin;
                        (0.15 * f, 0.14 * f, 0.14 * f, 0.62, 0.08, 0.58)
                    } else if is_undersuit {
                        let f = 0.88 + 0.18 * n_fin;
                        (
                            0.14 * f,
                            0.15 * f,
                            0.18 * f,
                            0.78,
                            0.04,
                            0.38 + 0.08 * n_fin,
                        )
                    } else if is_center_stripe {
                        let sc = 0.90 + 0.12 * brush;
                        (
                            a_col[0] * sc,
                            a_col[1] * sc,
                            a_col[2] * sc,
                            0.40,
                            0.72,
                            0.66,
                        )
                    } else {
                        let base_c = if is_chest_plate {
                            p_col
                        } else {
                            // Outer shoulders/thighs/greaves: weathered steel-slate with subtle accent tint
                            [
                                lerp(a_col[0] * 0.72, p_col[0], 0.28),
                                lerp(a_col[1] * 0.72, p_col[1], 0.28),
                                lerp(a_col[2] * 0.72, p_col[2], 0.28),
                            ]
                        };
                        let sc = 0.91 + 0.12 * brush + (n_mac - 0.5) * 0.06;
                        let r = lerp(base_c[0] * sc, 0.64, wear * 0.28);
                        let g = lerp(base_c[1] * sc, 0.65, wear * 0.28);
                        let b = lerp(base_c[2] * sc, 0.67, wear * 0.28);
                        (
                            r,
                            g,
                            b,
                            0.46 + 0.10 * (1.0 - brush),
                            if is_chest_plate { 0.36 } else { 0.52 },
                            0.58 + 0.06 * brush,
                        )
                    };
                    diff.put_pixel(x, y, Rgb([to_u8(r), to_u8(g), to_u8(b)]));
                    height[(y * size + x) as usize] = h;
                    rm.put_pixel(
                        x,
                        y,
                        Rgba([
                            to_u8(rough),
                            to_u8(metal),
                            to_u8(if is_seam { 0.42 } else { 0.94 }),
                            255,
                        ]),
                    );
                }
            }
        }
    }

    let norm = height_to_normal_image(&height, size, 1.40);
    let diff_p = out_dir.join(format!("{stem}.png"));
    let norm_p = out_dir.join(format!("{stem}_n.png"));
    let rm_p = out_dir.join(format!("{stem}_rm.png"));
    diff.save(&diff_p)
        .map_err(|e| format!("saving {}: {e}", diff_p.display()))?;
    norm.save(&norm_p)
        .map_err(|e| format!("saving {}: {e}", norm_p.display()))?;
    rm.save(&rm_p)
        .map_err(|e| format!("saving {}: {e}", rm_p.display()))?;

    Ok(GeneratedTextureSet {
        stem,
        diffuse_png: diff_p,
        normal_png: Some(norm_p),
        rm_png: rm_p,
        is_alpha_cutout: false,
        rm_txi: None,
    })
}

fn height_to_normal_image(height: &[f32], size: u32, strength: f32) -> RgbImage {
    let mut img = RgbImage::new(size, size);
    let s = size as usize;
    for y in 0..s {
        let ym = (y + s - 1) % s;
        let yp = (y + 1) % s;
        for x in 0..s {
            let xm = (x + s - 1) % s;
            let xp = (x + 1) % s;
            let gx = (height[y * s + xp] - height[y * s + xm]) * 0.5 * strength;
            let gy = (height[yp * s + x] - height[ym * s + x]) * 0.5 * strength;
            let nx = -gx;
            let ny = -gy;
            let nz = 1.0f32;
            let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            img.put_pixel(
                x as u32,
                y as u32,
                Rgb([
                    to_u8(nx * inv * 0.5 + 0.5),
                    to_u8(ny * inv * 0.5 + 0.5),
                    to_u8(nz * inv * 0.5 + 0.5),
                ]),
            );
        }
    }
    img
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

#[inline]
fn gaussian(x: f32, sigma: f32) -> f32 {
    (-((x / sigma) * (x / sigma))).exp()
}

fn hash_u32(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn hash_noise_1d(x: f32, seed: u32) -> f32 {
    let i0 = x.floor() as i32;
    let f = x - i0 as f32;
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash_u32((i0 as u32).wrapping_mul(73_856_093) ^ seed);
    let b = hash_u32(((i0 + 1) as u32).wrapping_mul(73_856_093) ^ seed);
    lerp(a, b, u)
}

fn hash_noise_2d(x: f32, y: f32, seed: u32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let h = |gx: i32, gy: i32| {
        hash_u32(
            (gx as u32).wrapping_mul(73_856_093)
                ^ (gy as u32).wrapping_mul(19_349_663)
                ^ seed.wrapping_mul(83_492_791),
        )
    };
    let top = lerp(h(ix, iy), h(ix + 1, iy), ux);
    let bot = lerp(h(ix, iy + 1), h(ix + 1, iy + 1), ux);
    lerp(top, bot, uy)
}
