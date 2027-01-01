"""High-definition anatomical texture synthesis for the Slice 2 MHR Bastila kill-test.

Generates:
- 2048x2048 anatomical face skin maps (`p_bastilah04`, `_n`, `_rm`) aligned directly to
  MHR's 3D vertex coordinates, 3D cavity AO, and FACS facial masks via exact barycentric
  UV rasterization (zero guessed ellipses, zero clay-like flat albedo).
- 1024x1024 detailed hazel-amber iris + sclera eye maps (`p_bastil_eye`, `_n`, `_rm`).
- 512x512 sculpted teeth + gumline + tongue maps (`p_bastil_tth`, `_rm`).
- 2048x2048 anisotropic warm-auburn hair-card maps (`p_bastil_hair`, `_n`, `_rm`).
"""

from __future__ import annotations

import os
import numpy as np
from PIL import Image, ImageFilter


def _value_noise_2d(h: int, w: int, grid: int, rng: np.random.Generator) -> np.ndarray:
    """Smooth tileable bilinear value noise in [0, 1]."""
    g = rng.random((grid, grid), dtype=np.float32)
    ys = np.linspace(0, grid, h, endpoint=False, dtype=np.float32)
    xs = np.linspace(0, grid, w, endpoint=False, dtype=np.float32)
    y0 = np.floor(ys).astype(np.int32) % grid
    x0 = np.floor(xs).astype(np.int32) % grid
    y1 = (y0 + 1) % grid
    x1 = (x0 + 1) % grid
    fy = ys - np.floor(ys)
    fx = xs - np.floor(xs)
    # Hermite smoothstep
    fy = fy * fy * (3.0 - 2.0 * fy)
    fx = fx * fx * (3.0 - 2.0 * fx)
    top = g[y0[:, None], x0[None, :]] * (1.0 - fx[None, :]) + g[y0[:, None], x1[None, :]] * fx[None, :]
    bot = g[y1[:, None], x0[None, :]] * (1.0 - fx[None, :]) + g[y1[:, None], x1[None, :]] * fx[None, :]
    return top * (1.0 - fy[:, None]) + bot * fy[:, None]


def fbm_2d(h: int, w: int, octaves: list[tuple[int, float]], seed: int) -> np.ndarray:
    """Multi-octave smooth 2D noise normalized to [0, 1]."""
    rng = np.random.default_rng(seed)
    acc = np.zeros((h, w), dtype=np.float32)
    wsum = 0.0
    for grid, weight in octaves:
        acc += _value_noise_2d(h, w, grid, rng) * weight
        wsum += weight
    return acc / max(wsum, 1e-6)


def gaussian_blur_array(arr: np.ndarray, radius: float) -> np.ndarray:
    """Fast Gaussian blur via PIL on float32 2D array."""
    if radius <= 0.1:
        return arr
    lo = float(arr.min())
    hi = float(arr.max())
    if hi - lo < 1e-7:
        return arr.copy()
    norm = np.clip((arr - lo) / (hi - lo) * 255.0, 0, 255).astype(np.uint8)
    blurred = np.asarray(Image.fromarray(norm, mode="L").filter(ImageFilter.GaussianBlur(radius=radius)), dtype=np.float32)
    return blurred / 255.0 * (hi - lo) + lo


def dilate_uv_islands(img_f: np.ndarray, mask: np.ndarray, iterations: int = 18) -> np.ndarray:
    """Bleed valid texels outward across UV borders so mipmaps never sample black edges."""
    out = img_f.copy()
    valid = mask.copy()
    h, w = valid.shape
    for _ in range(iterations):
        # 4-neighbor average of valid pixels into invalid pixels
        acc = np.zeros_like(out)
        cnt = np.zeros((h, w), dtype=np.float32)
        for dy, dx in ((-1, 0), (1, 0), (0, -1), (0, 1)):
            sy0 = max(0, -dy)
            sy1 = h - max(0, dy)
            sx0 = max(0, -dx)
            sx1 = w - max(0, dx)
            ty0 = max(0, dy)
            ty1 = h - max(0, -dy)
            tx0 = max(0, dx)
            tx1 = w - max(0, -dx)
            v = valid[sy0:sy1, sx0:sx1]
            if out.ndim == 3:
                acc[ty0:ty1, tx0:tx1] += out[sy0:sy1, sx0:sx1] * v[:, :, None]
            else:
                acc[ty0:ty1, tx0:tx1] += out[sy0:sy1, sx0:sx1] * v
            cnt[ty0:ty1, tx0:tx1] += v
        fill = (~valid) & (cnt > 0.5)
        if not fill.any():
            break
        if out.ndim == 3:
            out[fill] = acc[fill] / cnt[fill, None]
        else:
            out[fill] = acc[fill] / cnt[fill]
        valid[fill] = True
    return out


def rasterize_uv_attributes(
    uvs: np.ndarray,
    tris: np.ndarray,
    attrs: np.ndarray,
    size: int = 1024,
) -> tuple[np.ndarray, np.ndarray]:
    """Rasterizes per-vertex attributes `(V, C)` into a `(size, size, C)` UV image.

    UVs follow glTF top-left origin (`u in [0,1] -> x`, `v in [0,1] -> y`).
    Returns `(image, valid_mask)`.
    """
    c = attrs.shape[1]
    out = np.zeros((size, size, c), dtype=np.float32)
    mask = np.zeros((size, size), dtype=bool)

    px = uvs[:, 0] * (size - 1)
    py = uvs[:, 1] * (size - 1)

    p0x = px[tris[:, 0]]; p0y = py[tris[:, 0]]
    p1x = px[tris[:, 1]]; p1y = py[tris[:, 1]]
    p2x = px[tris[:, 2]]; p2y = py[tris[:, 2]]

    min_x = np.maximum(0, np.floor(np.minimum(np.minimum(p0x, p1x), p2x)).astype(np.int32))
    max_x = np.minimum(size - 1, np.ceil(np.maximum(np.maximum(p0x, p1x), p2x)).astype(np.int32))
    min_y = np.maximum(0, np.floor(np.minimum(np.minimum(p0y, p1y), p2y)).astype(np.int32))
    max_y = np.minimum(size - 1, np.ceil(np.maximum(np.maximum(p0y, p1y), p2y)).astype(np.int32))

    area = (p1x - p0x) * (p2y - p0y) - (p2x - p0x) * (p1y - p0y)

    for ti in range(len(tris)):
        a = float(area[ti])
        if abs(a) < 1e-6:
            continue
        x0, x1 = int(min_x[ti]), int(max_x[ti])
        y0, y1 = int(min_y[ti]), int(max_y[ti])
        if x1 < x0 or y1 < y0:
            continue
        xs = np.arange(x0, x1 + 1, dtype=np.float32)[None, :] + 0.5
        ys = np.arange(y0, y1 + 1, dtype=np.float32)[:, None] + 0.5
        inv_a = 1.0 / a
        w0 = ((p1x[ti] - xs) * (p2y[ti] - ys) - (p2x[ti] - xs) * (p1y[ti] - ys)) * inv_a
        w1 = ((p2x[ti] - xs) * (p0y[ti] - ys) - (p0x[ti] - xs) * (p2y[ti] - ys)) * inv_a
        w2 = 1.0 - w0 - w1
        inside = (w0 >= -1e-4) & (w1 >= -1e-4) & (w2 >= -1e-4)
        if not inside.any():
            continue
        i0, i1, i2 = tris[ti]
        val = (
            w0[inside, None] * attrs[i0]
            + w1[inside, None] * attrs[i1]
            + w2[inside, None] * attrs[i2]
        )
        sub_y, sub_x = np.where(inside)
        out[y0 + sub_y, x0 + sub_x] = val
        mask[y0 + sub_y, x0 + sub_x] = True

    return out, mask


def height_to_normal(height: np.ndarray, strength: float = 1.0) -> np.ndarray:
    """Converts top-down heightfield `H(y, x)` into `kjk` tangent-space RGB normal map.

    Matches `odyssey_material_maps.wesl::compute_shading_normal`:
    `tangent` follows `+u` (`+x`), `bitangent` follows `+v` (`+y` downward),
    `perturbed = normalize(tangent * tn.x + bitangent * tn.y + geom_n * tn.z)`.
    A raised bump (`dH/dx > 0` on left slope) tilts `-tangent` -> `tn.x = -dH/dx`.
    """
    gx = (np.roll(height, -1, axis=1) - np.roll(height, 1, axis=1)) * 0.5 * strength
    gy = (np.roll(height, -1, axis=0) - np.roll(height, 1, axis=0)) * 0.5 * strength
    nx = -gx
    ny = -gy
    nz = np.ones_like(height, dtype=np.float32)
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-12)
    rgb = np.stack([nx * inv * 0.5 + 0.5, ny * inv * 0.5 + 0.5, nz * inv * 0.5 + 0.5], axis=-1)
    return np.clip(rgb * 255.0 + 0.5, 0, 255).astype(np.uint8)


def _upsample_f32(arr: np.ndarray, size: int) -> np.ndarray:
    """Bilinear upsample of 2D or 3D float32 image via PIL."""
    if arr.shape[0] == size and arr.shape[1] == size:
        return arr
    if arr.ndim == 2:
        lo, hi = float(arr.min()), float(arr.max())
        if hi - lo < 1e-7:
            return np.full((size, size), lo, dtype=np.float32)
        u8 = np.clip((arr - lo) / (hi - lo) * 255.0, 0, 255).astype(np.uint8)
        up = np.asarray(Image.fromarray(u8, mode="L").resize((size, size), Image.Resampling.BILINEAR), dtype=np.float32)
        return up / 255.0 * (hi - lo) + lo
    chans = [_upsample_f32(arr[:, :, k], size) for k in range(arr.shape[2])]
    return np.stack(chans, axis=-1)


def generate_skin_textures(
    uvs: np.ndarray,
    tris: np.ndarray,
    pos_gltf: np.ndarray,
    normals_gltf: np.ndarray,
    ao_vert: np.ndarray,
    masks_vert: dict[str, np.ndarray],
    landmarks_gltf: dict[str, np.ndarray],
    out_dir: str,
    stem: str = "p_bastilah04",
    size: int = 2048,
) -> dict[str, str]:
    """Synthesizes 2K diffuse, `_n`, and `_rm` skin maps directly from 3D MHR geometry."""
    raster_res = 512  # fast exact 3D raster, then smoothly upsampled to 2048 for high-freq synthesis
    mask_names = [
        "lip_upper",
        "lip_lower",
        "lip_seam",
        "brow_l",
        "brow_r",
        "eye_rim",
        "nostril",
        "inner_mouth",
        "ear",
        "neck",
        "neck_seam",
    ]
    # Pack [px, py, pz, nx, ny, nz, ao, *masks]
    attr_list = [pos_gltf, normals_gltf, ao_vert[:, None]] + [
        masks_vert[k][:, None] for k in mask_names
    ]
    attrs = np.concatenate(attr_list, axis=1).astype(np.float32)

    rast, valid = rasterize_uv_attributes(uvs, tris, attrs, size=raster_res)
    rast = dilate_uv_islands(rast, valid, iterations=20)
    up = _upsample_f32(rast, size)

    P = up[:, :, 0:3]
    N = up[:, :, 3:6]
    ao_3d = np.clip(up[:, :, 6], 0.25, 1.0)
    M = {name: np.clip(up[:, :, 7 + i], 0.0, 1.0) for i, name in enumerate(mask_names)}

    # Key anatomical landmarks in glTF headhook space (+X right, +Y up, -Z forward)
    l_eye = landmarks_gltf["l_eye"]
    r_eye = landmarks_gltf["r_eye"]
    eye_mid = 0.5 * (l_eye + r_eye)
    nose_tip = landmarks_gltf["nose_tip"]
    mouth_c = landmarks_gltf["mouth_center"]
    chin = landmarks_gltf["chin"]

    # Multi-scale organic dermis noise (breaks up any smooth/clay look!)
    n_macro = fbm_2d(size, size, [(8, 0.5), (16, 0.35), (32, 0.15)], seed=101)
    n_mid = fbm_2d(size, size, [(32, 0.4), (64, 0.35), (128, 0.25)], seed=202)
    n_fine = fbm_2d(size, size, [(128, 0.45), (256, 0.35), (512, 0.20)], seed=303)
    n_freckle = fbm_2d(size, size, [(96, 0.35), (192, 0.40), (384, 0.25)], seed=404)

    # --- 1. Base fair-warm skin tone balanced across neutral studio, danm14aa sun, and ebo_m12aa interior ---
    base = np.zeros((size, size, 3), dtype=np.float32)
    base[:, :, 0] = 0.822
    base[:, :, 1] = 0.646
    base[:, :, 2] = 0.530

    # Anatomical melanin/hemoglobin regional color zones (subtle & lifelike — never sunburnt red!)
    dx_mid = np.abs(P[:, :, 0] - eye_mid[0])
    dz_front = -(P[:, :, 2] - eye_mid[2])

    w_forehead = np.clip((P[:, :, 1] - (eye_mid[1] + 0.015)) / 0.045, 0.0, 1.0) * np.clip(
        (dz_front + 0.03) / 0.05, 0.0, 1.0
    )
    cheek_l = np.exp(-(((P[:, :, 0] - (l_eye[0] - 0.008)) / 0.028) ** 2 + ((P[:, :, 1] - (eye_mid[1] - 0.026)) / 0.022) ** 2 + ((P[:, :, 2] - (eye_mid[2] - 0.010)) / 0.030) ** 2))
    cheek_r = np.exp(-(((P[:, :, 0] - (r_eye[0] + 0.008)) / 0.028) ** 2 + ((P[:, :, 1] - (eye_mid[1] - 0.026)) / 0.022) ** 2 + ((P[:, :, 2] - (eye_mid[2] - 0.010)) / 0.030) ** 2))
    w_cheek = np.clip(cheek_l + cheek_r, 0.0, 1.0)

    w_nose = np.exp(-(((P[:, :, 0] - nose_tip[0]) / 0.016) ** 2 + ((P[:, :, 1] - nose_tip[1]) / 0.018) ** 2 + ((P[:, :, 2] - nose_tip[2]) / 0.022) ** 2))

    ue_l = np.exp(-(((P[:, :, 0] - l_eye[0]) / 0.016) ** 2 + ((P[:, :, 1] - (l_eye[1] - 0.011)) / 0.0065) ** 2 + ((P[:, :, 2] - (l_eye[2] - 0.012)) / 0.016) ** 2))
    ue_r = np.exp(-(((P[:, :, 0] - r_eye[0]) / 0.016) ** 2 + ((P[:, :, 1] - (r_eye[1] - 0.011)) / 0.0065) ** 2 + ((P[:, :, 2] - (r_eye[2] - 0.012)) / 0.016) ** 2))
    w_undereye = np.clip(ue_l + ue_r, 0.0, 1.0)

    ul_l = np.exp(-(((P[:, :, 0] - l_eye[0]) / 0.017) ** 2 + ((P[:, :, 1] - (l_eye[1] + 0.007)) / 0.0055) ** 2 + ((P[:, :, 2] - (l_eye[2] - 0.012)) / 0.016) ** 2))
    ul_r = np.exp(-(((P[:, :, 0] - r_eye[0]) / 0.017) ** 2 + ((P[:, :, 1] - (r_eye[1] + 0.007)) / 0.0055) ** 2 + ((P[:, :, 2] - (r_eye[2] - 0.012)) / 0.016) ** 2))
    w_upperlid = np.clip(ul_l + ul_r, 0.0, 1.0)

    w_jaw = np.clip(((mouth_c[1] - 0.008) - P[:, :, 1]) / 0.045, 0.0, 1.0) * (1.0 - M["neck"])

    # Gentle, lifelike anatomical color zones (half previous blush intensity so sunlight never turns orange!)
    base[:, :, 0] += w_forehead * 0.010 + w_cheek * 0.012 + w_nose * 0.012 + M["ear"] * 0.014 - w_undereye * 0.026 - w_upperlid * 0.044 - w_jaw * 0.014
    base[:, :, 1] += w_forehead * 0.008 - w_cheek * 0.020 - w_nose * 0.018 - M["ear"] * 0.015 - w_undereye * 0.032 - w_upperlid * 0.052 - w_jaw * 0.010
    base[:, :, 2] -= w_forehead * 0.006 + w_cheek * 0.022 + w_nose * 0.020 + M["ear"] * 0.016 + w_undereye * 0.012 + w_upperlid * 0.044 + w_jaw * 0.006

    # Organic dermis hemoglobin/melanin blotchiness (subtle realistic skin grain)
    mottle_r = (n_macro - 0.5) * 0.030 + (n_mid - 0.5) * 0.028 + (n_fine - 0.5) * 0.018
    mottle_g = (n_macro - 0.5) * 0.024 + (n_mid - 0.5) * 0.034 + (n_fine - 0.5) * 0.022
    mottle_b = (n_macro - 0.5) * 0.022 + (n_mid - 0.5) * 0.032 + (n_fine - 0.5) * 0.020
    base[:, :, 0] += mottle_r
    base[:, :, 1] += mottle_g
    base[:, :, 2] += mottle_b

    # Very subtle natural micro-freckles across nose bridge & upper cheeks
    freckle_zone = np.clip(w_cheek * 0.70 + w_nose * 0.85, 0.0, 1.0)
    freckles = np.clip((n_freckle - 0.70) / 0.14, 0.0, 1.0) * freckle_zone * 0.20
    base[:, :, 0] -= freckles * 0.09
    base[:, :, 1] -= freckles * 0.12
    base[:, :, 2] -= freckles * 0.13

    # Neck seamlessly blends toward p_bastilaba01 median [0.878, 0.675, 0.549]
    neck_t = M["neck"] * 0.55
    base[:, :, 0] = base[:, :, 0] * (1.0 - neck_t) + 0.868 * neck_t
    base[:, :, 1] = base[:, :, 1] * (1.0 - neck_t) + 0.678 * neck_t
    base[:, :, 2] = base[:, :, 2] * (1.0 - neck_t) + 0.555 * neck_t

    # --- 2. Natural anatomical lips (vermilion + fine vertical lip creases!) ---
    lip_mask = np.clip(M["lip_upper"] + M["lip_lower"], 0.0, 1.0)
    lip_soft = gaussian_blur_array(lip_mask, 3.0)
    # Fine vertical lip creases aligned with horizontal X coordinate
    u_grid = np.linspace(0.0, 1.0, size, dtype=np.float32)[None, :]
    v_grid = np.linspace(0.0, 1.0, size, dtype=np.float32)[:, None]
    lip_crease_wave = (
        0.55 * np.sin((P[:, :, 0] * 1700.0) + n_mid * 4.5)
        + 0.45 * np.sin((P[:, :, 0] * 3100.0) - n_fine * 3.5)
    )
    lip_creases = np.clip(lip_crease_wave * 0.5 + 0.5, 0.0, 1.0)
    # Natural sculpted rosewood-coral lip color (matching Bastila's iconic look!)
    lip_col_r = 0.680 - M["lip_upper"] * 0.050 - (1.0 - lip_creases) * 0.050
    lip_col_g = 0.360 - M["lip_upper"] * 0.038 - (1.0 - lip_creases) * 0.042
    lip_col_b = 0.335 - M["lip_upper"] * 0.028 - (1.0 - lip_creases) * 0.032
    for ci, lc in enumerate((lip_col_r, lip_col_g, lip_col_b)):
        base[:, :, ci] = base[:, :, ci] * (1.0 - lip_soft * 0.90) + lc * (lip_soft * 0.90)
    lip_seam_soft = gaussian_blur_array(M["lip_seam"], 2.0)
    base *= (1.0 - lip_seam_soft[:, :, None] * 0.42)

    # --- 3. Sculpted arched espresso-brown eyebrows ---
    brow_mask = np.clip(M["brow_l"] + M["brow_r"], 0.0, 1.0)
    brow_along = dx_mid * 45.0
    brow_across = (P[:, :, 1] - (eye_mid[1] + 0.019)) * 220.0 - brow_along * 0.35
    hair_freq_1 = np.sin(brow_across * 10.5 + np.sin(brow_along * 2.5) * 1.2 + n_fine * 2.2)
    hair_freq_2 = np.sin(brow_across * 18.0 - brow_along * 1.8 + n_mid * 2.8)
    brow_strands = np.clip((0.6 * hair_freq_1 + 0.4 * hair_freq_2) * 0.5 + 0.58, 0.0, 1.0)
    brow_density = np.clip(brow_mask * (0.50 + 0.72 * brow_strands), 0.0, 1.0)
    brow_col = np.array([0.145, 0.088, 0.065], dtype=np.float32)
    base = base * (1.0 - brow_density[:, :, None] * 0.90) + brow_col[None, None, :] * (brow_density[:, :, None] * 0.90)

    # --- 4. Rich natural dark lash line & subtle smoky upper eye-rim definition ---
    lash_soft = gaussian_blur_array(M["eye_rim"], 2.4)
    lash_col = np.array([0.075, 0.050, 0.042], dtype=np.float32)
    base = base * (1.0 - lash_soft[:, :, None] * 0.88) + lash_col[None, None, :] * (lash_soft[:, :, None] * 0.88)

    # --- 5. Nostril interior & inner mouth cavity darkening ---
    nostril_soft = gaussian_blur_array(M["nostril"], 2.5)
    base *= (1.0 - nostril_soft[:, :, None] * 0.65)
    mouth_in_soft = gaussian_blur_array(M["inner_mouth"], 1.5)
    inner_mouth_col = np.array([0.19, 0.075, 0.075], dtype=np.float32)
    base = base * (1.0 - mouth_in_soft[:, :, None]) + inner_mouth_col[None, None, :] * mouth_in_soft[:, :, None]

    # Continuous smooth hairline matching build_bastila_mhr.py (zero step jump at temples/ears!)
    z_rel_uv = P[:, :, 2] - eye_mid[2]
    t_side = np.clip((z_rel_uv + 0.015) / 0.075, 0.0, 1.0)
    t_side_s = t_side * t_side * (3.0 - 2.0 * t_side)
    hairline_uv = (eye_mid[1] + 0.048) * (1.0 - t_side_s) + (eye_mid[1] - 0.068) * t_side_s - 0.010 * np.clip(dx_mid / 0.055, 0.0, 1.0)
    scalp_mask = np.clip((P[:, :, 1] - hairline_uv) / 0.014, 0.0, 1.0) * (1.0 - M["ear"]) * (1.0 - M["neck"])
    scalp_mask = gaussian_blur_array(scalp_mask, 5.0)
    scalp_col = np.array([0.13, 0.076, 0.052], dtype=np.float32)
    base = base * (1.0 - scalp_mask[:, :, None] * 0.90) + scalp_col[None, None, :] * (scalp_mask[:, :, None] * 0.90)

    # Subtle 3D cavity AO baked gently into diffuse (stronger AO lives in `_rm.B`)
    ao_diffuse = 0.78 + 0.22 * ao_3d
    base *= ao_diffuse[:, :, None]

    diff_u8 = np.clip(base * 255.0 + 0.5, 0, 255).astype(np.uint8)

    # --- 6. Sculpted Tangent-Space Normal Map (`_n`) ---
    # Mid-frequency organic dermis grain + lip creases + brow hair elevation + eyelid crease
    height = (
        (n_mid - 0.5) * 0.22
        + (n_fine - 0.5) * 0.34
        + lip_soft * (lip_creases - 0.5) * 1.15
        + brow_density * 0.65
        - lip_seam_soft * 0.85
        - nostril_soft * 0.60
    )
    normal_u8 = height_to_normal(height, strength=1.15)

    # --- 7. Anatomical PBR `_rm` Map (R=roughness, G=metalness, B=cavity AO, A=1-skin_mask) ---
    # T-zone (nose + center forehead + chin center) is glossier (`0.36`); cheeks/neck matte (`0.49`)
    w_tzone = np.clip(
        w_nose * 0.95
        + np.exp(-((dx_mid / 0.032) ** 2)) * w_forehead * 0.75
        + np.exp(-(((P[:, :, 0] - chin[0]) / 0.018) ** 2 + ((P[:, :, 1] - chin[1]) / 0.016) ** 2)) * 0.60,
        0.0,
        1.0,
    )
    rough = 0.49 - w_tzone * 0.13 + (n_mid - 0.5) * 0.07 + (n_fine - 0.5) * 0.05
    # Moist lips have tighter specular (`0.22`)
    rough = rough * (1.0 - lip_soft * 0.85) + 0.22 * (lip_soft * 0.85)
    # Eyebrows & scalp & lashes are rougher (`0.72`)
    non_skin_hair = np.clip(brow_density * 0.95 + lash_soft * 0.90 + scalp_mask * 0.85, 0.0, 1.0)
    rough = rough * (1.0 - non_skin_hair) + 0.72 * non_skin_hair
    # Inner mouth wet dark cavity
    rough = rough * (1.0 - mouth_in_soft) + 0.20 * mouth_in_soft
    rough = np.clip(rough, 0.15, 0.92)

    metal = np.zeros((size, size), dtype=np.float32)
    cavity = np.clip(ao_3d * (1.0 - nostril_soft * 0.55) * (1.0 - lip_seam_soft * 0.35), 0.22, 1.0)

    # `_rm.A` = `1 - skin_mask`: 0 = full skin SSS/pores/oil (INCLUDING lips!),
    # 255 = non-skin (brows/lashes/scalp/inner-mouth + smooth bottom neck collar fade into stock body!)
    rm_alpha = np.clip(
        brow_density * 0.92
        + lash_soft * 0.96
        + scalp_mask * 0.95
        + mouth_in_soft * 1.0
        + M["neck_seam"] * 1.0,
        0.0,
        1.0,
    )

    rm_rgba = np.stack([rough, metal, cavity, rm_alpha], axis=-1)
    rm_u8 = np.clip(rm_rgba * 255.0 + 0.5, 0, 255).astype(np.uint8)

    diff_path = os.path.join(out_dir, f"{stem}.png")
    norm_path = os.path.join(out_dir, f"{stem}_n.png")
    rm_path = os.path.join(out_dir, f"{stem}_rm.png")

    Image.fromarray(diff_u8, mode="RGB").save(diff_path)
    Image.fromarray(normal_u8, mode="RGB").save(norm_path)
    Image.fromarray(rm_u8, mode="RGBA").save(rm_path)
    return {"diffuse": diff_path, "normal": norm_path, "rm": rm_path}


def generate_eye_textures(out_dir: str, stem: str = "p_bastil_eye", size: int = 1024) -> dict[str, str]:
    """Generates a 1K hyper-detailed hazel-amber iris + sclera texture with glossy wet cornea."""
    ys = np.linspace(-1.0, 1.0, size, dtype=np.float32)[:, None]
    xs = np.linspace(-1.0, 1.0, size, dtype=np.float32)[None, :]
    r = np.sqrt(xs * xs + ys * ys)
    ang = np.arctan2(ys, xs)

    n_rad = fbm_2d(size, size, [(16, 0.4), (32, 0.35), (64, 0.25)], seed=511)
    n_cap = fbm_2d(size, size, [(12, 0.4), (24, 0.35), (48, 0.25)], seed=512)

    # UV planar projection centered on cornea pole: larger natural iris (`0.42`) eliminates startled stare!
    r_pupil = 0.150
    r_iris = 0.415
    r_limbus = 0.448

    # Sclera: warm off-white with subtle outer pink/vascular shading
    sclera = np.zeros((size, size, 3), dtype=np.float32)
    sclera[:, :, 0] = 0.90 - np.clip((r - 0.45) * 0.25, 0.0, 0.16)
    sclera[:, :, 1] = 0.87 - np.clip((r - 0.42) * 0.36, 0.0, 0.24)
    sclera[:, :, 2] = 0.84 - np.clip((r - 0.40) * 0.40, 0.0, 0.26)
    # Faint fine capillaries near outer sclera
    veins = np.clip((np.abs(np.sin(ang * 11.0 + n_cap * 6.0)) - 0.95) / 0.05, 0.0, 1.0) * np.clip((r - 0.46) / 0.35, 0.0, 1.0)
    sclera[:, :, 0] += veins * 0.08
    sclera[:, :, 1] -= veins * 0.08
    sclera[:, :, 2] -= veins * 0.08

    # Iris radial fibers (Bastila's warm hazel-amber-olive eyes)
    fibers = (
        0.50 * np.sin(ang * 42.0 + n_rad * 4.0)
        + 0.30 * np.sin(ang * 87.0 - r * 28.0 + n_rad * 3.0)
        + 0.20 * np.sin(ang * 140.0 + r * 18.0)
    ) * 0.5 + 0.5
    t_iris = np.clip((r - r_pupil) / (r_iris - r_pupil), 0.0, 1.0)
    # Inner golden-amber collarette -> mid warm hazel-green -> outer deep slate-brown limbal ring
    c_inner = np.array([0.62, 0.44, 0.16], dtype=np.float32)
    c_mid = np.array([0.36, 0.34, 0.18], dtype=np.float32)
    c_outer = np.array([0.14, 0.13, 0.09], dtype=np.float32)
    iris_col = np.where(
        (t_iris < 0.45)[:, :, None],
        c_inner * (1.0 - (t_iris / 0.45)[:, :, None]) + c_mid * (t_iris / 0.45)[:, :, None],
        c_mid * (1.0 - ((t_iris - 0.45) / 0.55)[:, :, None]) + c_outer * ((t_iris - 0.45) / 0.55)[:, :, None],
    )
    iris_col *= (0.72 + 0.52 * fibers[:, :, None])
    # Subtle dark crypts & limbal ring
    limbus = np.exp(-(((r - r_iris) / 0.028) ** 2))
    iris_col *= (1.0 - limbus[:, :, None] * 0.55)

    # Composite sclera -> iris -> pupil
    w_iris = np.clip((r_limbus - r) / 0.030, 0.0, 1.0)
    w_pupil = np.clip((r_pupil + 0.012 - r) / 0.016, 0.0, 1.0)
    rgb = sclera * (1.0 - w_iris[:, :, None]) + iris_col * w_iris[:, :, None]
    rgb = rgb * (1.0 - w_pupil[:, :, None]) + np.array([0.015, 0.015, 0.018], dtype=np.float32) * w_pupil[:, :, None]

    # Subtle upper-lid cast AO shadow over top of eyeball (gives instant lifelike depth!)
    upper_ao = 1.0 - np.clip((-ys - 0.12) / 0.45, 0.0, 1.0) * 0.32
    rgb *= upper_ao[:, :, None]

    diff_u8 = np.clip(rgb * 255.0 + 0.5, 0, 255).astype(np.uint8)
    # Normal map: subtle iris stroma fiber relief
    h_eye = w_iris * (1.0 - w_pupil) * fibers * 0.35
    norm_u8 = height_to_normal(h_eye, strength=0.75)

    # `_rm`: ultra-glossy wet cornea (`R=0.05` on iris/cornea, `0.11` sclera), `A=255` (non-skin!)
    rough = 0.11 * (1.0 - w_iris) + 0.05 * w_iris
    rm = np.stack([rough, np.zeros_like(rough), np.ones_like(rough), np.ones_like(rough)], axis=-1)
    rm_u8 = np.clip(rm * 255.0 + 0.5, 0, 255).astype(np.uint8)

    diff_path = os.path.join(out_dir, f"{stem}.png")
    norm_path = os.path.join(out_dir, f"{stem}_n.png")
    rm_path = os.path.join(out_dir, f"{stem}_rm.png")
    Image.fromarray(diff_u8, mode="RGB").save(diff_path)
    Image.fromarray(norm_u8, mode="RGB").save(norm_path)
    Image.fromarray(rm_u8, mode="RGBA").save(rm_path)
    return {"diffuse": diff_path, "normal": norm_path, "rm": rm_path}


def generate_teeth_tongue_textures(out_dir: str, stem: str = "p_bastil_tth", size: int = 512) -> dict[str, str]:
    """Generates 512x512 teeth (top half v in [0, 0.5]) + tongue (bottom half v in [0.5, 1.0])."""
    u = np.linspace(0.0, 1.0, size, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, size, dtype=np.float32)[:, None]
    n = fbm_2d(size, size, [(16, 0.5), (48, 0.5)], seed=601)

    rgb = np.zeros((size, size, 3), dtype=np.float32)
    rough = np.full((size, size), 0.22, dtype=np.float32)

    # Top half: dental arch (u along arch 0..1 -> 12 teeth; v=0 gumline, v=0.5 biting edge)
    top = v < 0.5
    vt = np.clip(v / 0.5, 0.0, 1.0)
    # 12 individual tooth grooves along u
    tooth_phase = u * 12.0
    tooth_frac = tooth_phase - np.floor(tooth_phase)
    groove = np.exp(-((np.minimum(tooth_frac, 1.0 - tooth_frac) / 0.075) ** 2))
    # Gumline scallop at top (`vt < 0.30`)
    scallop = 0.28 + 0.07 * np.cos((tooth_frac - 0.5) * 2.0 * np.pi)
    is_gum = np.clip((scallop - vt) / 0.06, 0.0, 1.0)
    # Natural ivory enamel (warmer near gum, slightly brighter at edge, subtly darker at back molars)
    back_shade = 1.0 - 0.35 * np.abs(u - 0.5) * 2.0
    enamel_r = (0.86 - groove * 0.18) * back_shade
    enamel_g = (0.83 - groove * 0.20) * back_shade
    enamel_b = (0.76 - groove * 0.20) * back_shade
    gum_r, gum_g, gum_b = 0.62 * back_shade, 0.30 * back_shade, 0.31 * back_shade
    top_r = enamel_r * (1.0 - is_gum) + gum_r * is_gum
    top_g = enamel_g * (1.0 - is_gum) + gum_g * is_gum
    top_b = enamel_b * (1.0 - is_gum) + gum_b * is_gum

    # Bottom half: moist organic pink tongue with subtle papillae & midline sulcus
    midline = np.exp(-(((u - 0.5) / 0.045) ** 2))
    tong_r = 0.60 + (n - 0.5) * 0.08 - midline * 0.09
    tong_g = 0.27 + (n - 0.5) * 0.06 - midline * 0.07
    tong_b = 0.28 + (n - 0.5) * 0.06 - midline * 0.06

    rgb[:, :, 0] = np.where(top, top_r, tong_r)
    rgb[:, :, 1] = np.where(top, top_g, tong_g)
    rgb[:, :, 2] = np.where(top, top_b, tong_b)
    rough = np.where(top, 0.22 + is_gum * 0.08, 0.19)

    diff_u8 = np.clip(rgb * 255.0 + 0.5, 0, 255).astype(np.uint8)
    rm = np.stack([rough, np.zeros_like(rough), np.ones_like(rough), np.ones_like(rough)], axis=-1)
    rm_u8 = np.clip(rm * 255.0 + 0.5, 0, 255).astype(np.uint8)

    diff_path = os.path.join(out_dir, f"{stem}.png")
    rm_path = os.path.join(out_dir, f"{stem}_rm.png")
    Image.fromarray(diff_u8, mode="RGB").save(diff_path)
    Image.fromarray(rm_u8, mode="RGBA").save(rm_path)
    return {"diffuse": diff_path, "rm": rm_path}


def generate_hair_textures(out_dir: str, stem: str = "p_bastil_hair", size: int = 2048) -> dict[str, str]:
    """Generates 2K anisotropic warm-auburn hair-card atlas (opaque scalp left half, alpha cards right half).

    UV layout:
    - `u in [0.0, 0.45]`: dense opaque combed scalp / crown / hairband wrap (`alpha = 255`).
    - `u in [0.45, 0.55]`: dark bronze/leather hair-tie band (`alpha = 255`).
    - `u in [0.55, 1.00]`: layered tapered hair-card strands (`v=0` root -> `v=1` wispy tips, clean alpha cutout!).
    """
    u = np.linspace(0.0, 1.0, size, dtype=np.float32)[None, :]
    v = np.linspace(0.0, 1.0, size, dtype=np.float32)[:, None]

    # High-frequency vertical hair strand noise
    rng = np.random.default_rng(777)
    strand_1d_hi = rng.random(size, dtype=np.float32)
    strand_1d_mid = np.interp(
        np.linspace(0, 256, size, endpoint=False),
        np.arange(256),
        rng.random(256, dtype=np.float32),
    ).astype(np.float32)
    strand_1d_clump = np.interp(
        np.linspace(0, 48, size, endpoint=False),
        np.arange(48),
        rng.random(48, dtype=np.float32),
    ).astype(np.float32)

    # Slight natural wave down length `v`
    wave = np.sin(v * 10.0 + u * 35.0) * 0.008
    u_w = (u + wave) % 1.0
    idx = np.clip((u_w * (size - 1)).astype(np.int32), 0, size - 1)
    s_hi = strand_1d_hi[idx]
    s_mid = strand_1d_mid[idx]
    s_clump = strand_1d_clump[idx]

    strands = 0.35 * s_hi + 0.40 * s_mid + 0.25 * s_clump
    # Root-to-tip shading (rich dark root, warm chestnut-auburn mid, subtle golden-copper sheen)
    root_dark = 0.62 + 0.38 * np.clip(v / 0.22, 0.0, 1.0)
    tip_var = 0.85 + 0.25 * np.sin(v * np.pi)
    val = (0.55 + 0.72 * strands) * root_dark * tip_var

    # Bastila's iconic rich deep espresso-chestnut brown (matching Stock Bastila, not bright orange-red!)
    r = np.clip(val * 0.215, 0.035, 0.38)
    g = np.clip(val * 0.132, 0.022, 0.24)
    b = np.clip(val * 0.088, 0.016, 0.17)

    # Hairband strip in u in [0.45, 0.55]: dark espresso leather + subtle antique gold edge trim
    is_band = (u >= 0.45) & (u < 0.55)
    band_edge = np.abs(v - 0.5) > 0.36
    r = np.where(is_band, np.where(band_edge, 0.56, 0.16), r)
    g = np.where(is_band, np.where(band_edge, 0.43, 0.11), g)
    b = np.where(is_band, np.where(band_edge, 0.22, 0.08), b)

    # Alpha channel: 1.0 on scalp + band (`u < 0.55`), clean strand-cutout taper on cards (`u >= 0.55`)
    alpha = np.ones((size, size), dtype=np.float32)
    is_card = u >= 0.55
    # 4 sub-cards across u in [0.55, 1.00]
    u_card = ((u - 0.55) / 0.45 * 4.0) % 1.0
    # Sharp organic tapered lock tips (never blunt square card ends above 0.35 punchthrough!)
    u_center_dist = np.abs(u_card - 0.5) * 2.0  # 0 at center, 1 at side edges
    # Tip narrows to a sleek V-point toward v=1.0
    max_width_at_v = np.clip(1.0 - np.clip((v - 0.45) / 0.55, 0.0, 1.0) ** 1.25, 0.0, 1.0)
    edge_taper = np.clip((max_width_at_v - u_center_dist + 0.12) / 0.16, 0.0, 1.0)
    tip_cutoff = 0.76 + 0.23 * s_mid + 0.06 * s_hi - 0.28 * (u_center_dist ** 1.6)
    tip_taper = np.clip((tip_cutoff - v) / 0.08, 0.0, 1.0)
    strand_mask = np.clip((strands + 0.42 - v * 0.44) / 0.16, 0.0, 1.0)
    card_alpha = np.clip(edge_taper * tip_taper * strand_mask, 0.0, 1.0)
    alpha = np.where(is_card, card_alpha, 1.0)

    rgba = np.stack([r, g, b, alpha], axis=-1)
    diff_u8 = np.clip(rgba * 255.0 + 0.5, 0, 255).astype(np.uint8)

    # Hair normal map: horizontal strand grooves
    h_hair = np.where(is_band, 0.5, strands * 0.85)
    norm_u8 = height_to_normal(h_hair, strength=1.45)

    # `_rm`: glossy anisotropic-feel hair (`R=0.35..0.44`), gold band trim metallic, `A=255` non-skin!
    rough = np.where(is_band, np.where(band_edge, 0.28, 0.58), 0.35 + (1.0 - strands) * 0.12)
    metal = np.where(is_band & band_edge, 0.78, 0.0)
    cavity = np.where(is_band, 0.90, 0.62 + 0.38 * strands)
    rm = np.stack([rough, metal, cavity, np.ones_like(rough)], axis=-1)
    rm_u8 = np.clip(rm * 255.0 + 0.5, 0, 255).astype(np.uint8)

    diff_path = os.path.join(out_dir, f"{stem}.png")
    norm_path = os.path.join(out_dir, f"{stem}_n.png")
    rm_path = os.path.join(out_dir, f"{stem}_rm.png")
    Image.fromarray(diff_u8, mode="RGBA").save(diff_path)
    Image.fromarray(norm_u8, mode="RGB").save(norm_path)
    Image.fromarray(rm_u8, mode="RGBA").save(rm_path)
    return {"diffuse": diff_path, "normal": norm_path, "rm": rm_path}
