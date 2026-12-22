"""Synthesizes 4096x4096 physically calibrated skin height (16-bit), OpenGL normal, roughness,
cavity, and thinness maps + notes.json from projected photographic micro-detail and anatomical
zone-specific skin microstructure.

Usage:
  python synthesize_microdetail.py <gender> <guides_dir> <out_dir>
"""
from __future__ import annotations

import argparse
import gc
import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import common as c  # noqa: E402
from skin_surface import SIZE, Surface  # noqa: E402

HEIGHT_SCALE_MM = 0.80  # Total 0..65535 range = 0.80 mm (+/- 0.40 mm around 32768)
BODY_NECK_ROUGH = {"female": 0.461, "male": 0.481}
BODY_NECK_CAVITY = {"female": 0.943, "male": 0.945}


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def fbm_fast(h: int, w: int, octaves: list[tuple[float, float]], rng: np.random.Generator) -> np.ndarray:
    acc = np.zeros((h, w), dtype=np.float32)
    wsum = 0.0
    for scale, weight in octaves:
        gh = max(2, int(round(h / scale)))
        gw = max(2, int(round(w / scale)))
        grid = rng.random((gh, gw), dtype=np.float32)
        acc += weight * cv2.resize(grid, (w, h), interpolation=cv2.INTER_CUBIC)
        wsum += weight
    return acc / max(wsum, 1e-6)


def cellular_skin_tile(tile_size: int, n_cells: int, seed: int, aniso_x: float = 1.0) -> tuple[np.ndarray, np.ndarray]:
    """Generates a 100% isotropic (ZERO grid-axis alignment!) seamless tileable skin microstructure pair
    (pores, sulci_grooves) via periodic blue-noise Poisson-disk Voronoi geometry.

    Returns:
      pores:         [0..1] localized crater pits at organic cellular junctions (0 flat, 1 deep pit center)
      sulci_grooves: [0..1] irregular polygonal primary/secondary skin micro-grooves along cell boundaries
    """
    from scipy.spatial import cKDTree

    rng = np.random.default_rng(seed)
    target_n = n_cells * n_cells
    # True periodic Poisson-disk sampling on [0, 1)^2 (completely free of square-grid horizontal/vertical axes!).
    min_d = 0.72 / float(n_cells)
    min_d2 = min_d * min_d
    pts_x: list[float] = []
    pts_y: list[float] = []
    # Fast batch dart-throwing with periodic toroidal distance check.
    cand = rng.random((target_n * 18, 2), dtype=np.float32)
    for x0, y0 in cand:
        if len(pts_x) >= target_n:
            break
        ok = True
        if pts_x:
            px = np.asarray(pts_x, dtype=np.float32)
            py = np.asarray(pts_y, dtype=np.float32)
            dx = np.abs(px - x0)
            dx = np.minimum(dx, 1.0 - dx)
            dy = np.abs(py - y0)
            dy = np.minimum(dy, 1.0 - dy)
            if float((dx * dx + dy * dy).min()) < min_d2:
                ok = False
        if ok:
            pts_x.append(float(x0))
            pts_y.append(float(y0))
    cx = np.asarray(pts_x, dtype=np.float32)
    cy = np.asarray(pts_y, dtype=np.float32)

    # Wrap points into 3x3 periodic neighborhood for 100% seamless tiling.
    pts = []
    for ox in (-1.0, 0.0, 1.0):
        for oy in (-1.0, 0.0, 1.0):
            pts.append(np.column_stack([(cx + ox) * aniso_x, cy + oy]))
    pts = np.vstack(pts).astype(np.float32)

    tree = cKDTree(pts)
    yy, xx = np.mgrid[0:tile_size, 0:tile_size].astype(np.float32) / float(tile_size)
    # Organic multi-scale domain warp so sulci polygons curve like natural biological skin tiles.
    wx = (fbm_fast(tile_size, tile_size, [(tile_size / 7, 0.55), (tile_size / 18, 0.45)], rng) - 0.5) * (0.70 / n_cells)
    wy = (fbm_fast(tile_size, tile_size, [(tile_size / 7, 0.55), (tile_size / 18, 0.45)], rng) - 0.5) * (0.70 / n_cells)
    qx = ((xx + wx) % 1.0) * aniso_x
    qy = (yy + wy) % 1.0
    query = np.column_stack([qx.ravel(), qy.ravel()])
    dists, _ = tree.query(query, k=3, workers=-1)
    d1 = dists[:, 0].reshape(tile_size, tile_size) * n_cells
    d2 = dists[:, 1].reshape(tile_size, tile_size) * n_cells
    d3 = dists[:, 2].reshape(tile_size, tile_size) * n_cells

    # Polygonal sulci cutis grooves along Voronoi cell edges (d2 - d1 small), naturally varied in strength.
    edge_d = d2 - d1
    e_var = fbm_fast(tile_size, tile_size, [(tile_size / 10, 0.6), (tile_size / 24, 0.4)], rng)
    sulci = (np.exp(-((edge_d / 0.13) ** 2)) * (0.55 + 0.65 * e_var)).astype(np.float32)

    # Organic round/teardrop pores at Voronoi triple junctions (d3 - d1 small) with natural size/depth variation.
    vtx_d = d3 - d1
    var = fbm_fast(tile_size, tile_size, [(tile_size / (n_cells * 0.6), 0.65), (tile_size / (n_cells * 1.3), 0.35)], rng)
    pore_pit = np.exp(-((vtx_d / 0.21) ** 2.2)) * smoothstep(0.22, 0.74, var)
    pores = np.clip(pore_pit, 0.0, 1.0).astype(np.float32)
    return pores, sulci


def tile_sample(tile: np.ndarray, u_coord: np.ndarray, v_coord: np.ndarray) -> np.ndarray:
    """Bilinearly samples a periodic tile at floating-point tile coordinates (u_coord, v_coord)."""
    ts = tile.shape[0]
    mx = np.mod(u_coord * ts, ts).astype(np.float32)
    my = np.mod(v_coord * ts, ts).astype(np.float32)
    return cv2.remap(tile, mx, my, cv2.INTER_LINEAR, borderMode=cv2.BORDER_WRAP)


def dilate_scalar_gutter(img: np.ndarray, valid: np.ndarray, iters: int = 40) -> np.ndarray:
    out = img.copy()
    mask = valid.copy()
    k = np.ones((3, 3), np.uint8)
    for _ in range(iters):
        grown = cv2.dilate(mask.astype(np.uint8), k) > 0
        ring = grown & ~mask
        if not ring.any():
            break
        num = cv2.boxFilter(out * mask.astype(np.float32), -1, (3, 3), normalize=False)
        den = cv2.boxFilter(mask.astype(np.float32), -1, (3, 3), normalize=False)
        out[ring] = num[ring] / np.maximum(den[ring], 1e-6)
        mask = grown
    return out


def dilate_rgb_gutter(rgb: np.ndarray, valid: np.ndarray, iters: int = 40) -> np.ndarray:
    out = rgb.copy()
    mask = valid.copy()
    k = np.ones((3, 3), np.uint8)
    for _ in range(iters):
        grown = cv2.dilate(mask.astype(np.uint8), k) > 0
        ring = grown & ~mask
        if not ring.any():
            break
        den = cv2.boxFilter(mask.astype(np.float32), -1, (3, 3), normalize=False)
        for ch in range(3):
            num = cv2.boxFilter(out[:, :, ch] * mask.astype(np.float32), -1, (3, 3), normalize=False)
            out[:, :, ch][ring] = num[ring] / np.maximum(den[ring], 1e-6)
        mask = grown
    return out


def synthesize_maps(gender: str, guides_dir: Path, out_dir: Path) -> dict:
    is_female = gender == "female"
    surf = Surface(gender, guides_dir)
    shape = np.load(guides_dir / "shape.npz")
    g = c.gnm()
    valid = surf.tri >= 0

    # Key 3D anatomical anchors in millimetres (Y up, +Z forward, +X left).
    v_mm = shape["v"] * 1000.0
    eye_y = float(v_mm[g.group("eyes"), 1].mean())
    eye_x = float(abs(v_mm[g.group("left_eye"), 0].mean()))
    eye_z = float(v_mm[g.group("left_eye"), 2].mean())
    nose_tip = v_mm[g.group("nose_region")][np.argmax(v_mm[g.group("nose_region"), 2])]
    mouth_y = float(0.5 * (v_mm[g.group("upper_lip"), 1].mean() + v_mm[g.group("lower_lip"), 1].mean()))
    mouth_z = float(v_mm[g.group("upper_lip"), 2].max())
    lip_w = float(v_mm[g.group("upper_lip"), 0].max())
    chin_y = float(v_mm[g.group("chin_region"), 1].min())
    brow_y = float(v_mm[g.group("left_brow_region"), 1].mean())
    ear_l = v_mm[g.group("ears") & g.group("left")].mean(0)
    neck_y = float(surf.ring_xyz[:, 1].mean())

    # Load photographic high-frequency relief & geometric AO if available from align_and_project.
    photo_hf_p = out_dir / "_photo_hf.npy"
    geom_ao_p = out_dir / "_geom_ao.npy"
    photo_hf = np.load(photo_hf_p).astype(np.float32) if photo_hf_p.is_file() else np.zeros((SIZE, SIZE), np.float32)
    geom_ao = np.load(geom_ao_p).astype(np.float32) if geom_ao_p.is_file() else np.ones((SIZE, SIZE), np.float32)

    # Robustly normalize photographic HF relief to [-1, +1] micro-relief without turning freckles into pits!
    if photo_hf_p.is_file():
        hf_std = max(float(np.percentile(np.abs(photo_hf[valid]), 75)), 0.8)
        photo_relief = np.tanh(photo_hf / (2.4 * hf_std)).astype(np.float32)
    else:
        photo_relief = np.zeros((SIZE, SIZE), dtype=np.float32)

    # Pre-build seamless anatomical Voronoi cellular skin microstructure tiles (512x512 -> ultra-fast!).
    seed_base = 7001 if is_female else 9001
    print(f"[{gender}] Building cellular skin microstructure tiles...", flush=True)
    # 1. Isotropic fine/medium sebaceous pores + primary polygonal sulci cutis (nose, inner cheek, forehead).
    pore_iso, sulci_iso = cellular_skin_tile(512, 26, seed_base + 1, aniso_x=1.0)
    # 2. Elongated anisotropic Langer's-line polygons + oval pores (cheeks, temples, jaw, forehead).
    pore_aniso, sulci_aniso = cellular_skin_tile(512, 24, seed_base + 2, aniso_x=1.65)
    # 3. Ultra-fine micro-grain tile (secondary sulci cutis, eyelids, ears, neck transition).
    pore_fine, sulci_fine = cellular_skin_tile(512, 34, seed_base + 3, aniso_x=1.2)
    # 4. Macro organic sebum & micro-variation field.
    rng = np.random.default_rng(seed_base + 10)
    sebum_var = fbm_fast(1024, 1024, [(96, 0.45), (32, 0.35), (12, 0.20)], rng)
    sebum_var = cv2.resize(sebum_var, (SIZE, SIZE), interpolation=cv2.INTER_LINEAR)

    # Allocate 4K output buffers in float32 (4 * 64MB = 256 MB total — very low RAM!).
    height_mm = np.zeros((SIZE, SIZE), dtype=np.float32)
    rough = np.full((SIZE, SIZE), BODY_NECK_ROUGH[gender], dtype=np.float32)
    cavity = np.full((SIZE, SIZE), BODY_NECK_CAVITY[gender], dtype=np.float32)
    thin = np.full((SIZE, SIZE), 0.35, dtype=np.float32)

    # Gender relief scaling (calibrated sweet spot: crisp authentic pores without harsh sandpaper!).
    g_scale = 0.98 if is_female else 1.18
    photo_amp_mm = 0.056 if is_female else 0.068

    STRIP = 512
    print(f"[{gender}] Synthesizing zone-aware height, roughness, cavity, and thinness at 4096x4096...", flush=True)
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = k >= 0
        if not m.any():
            continue

        data = surf.sample(slice(y0, y1))
        x, y, z = data[0], data[1], data[2]
        ax = np.abs(x)
        ears_f, ul_f, ll_f, ext_f, es_f, ms_f = data[3], data[4], data[5], data[6], data[7], data[8]
        lip_f = np.clip(ul_f + ll_f, 0.0, 1.0) * (1.0 - smoothstep(0.15, 0.65, ms_f))

        # Distance above body neck ring (for seamless neck fade).
        dist_neck = np.full((y1 - y0, SIZE), 200.0, dtype=np.float32)
        dist_m, _ = surf.collar(x[m], y[m], z[m])
        dist_neck[m] = dist_m
        neck_fade = smoothstep(3.0, 52.0, dist_neck)  # 0 at neck ring/strip, 1 above 52 mm

        # Anatomical zone weights (smooth physical 3D mm masks!).
        w_nose = (
            np.exp(-0.5 * (ax / 15.5) ** 2)
            * np.exp(-0.5 * ((y - (nose_tip[1] + 2.0)) / 14.5) ** 2)
            * smoothstep(nose_tip[2] - 32.0, nose_tip[2] - 10.0, z)
        )
        w_nose_wings = (
            np.exp(-0.5 * ((ax - 12.0) / 8.5) ** 2)
            * np.exp(-0.5 * ((y - (nose_tip[1] - 4.0)) / 8.0) ** 2)
            * smoothstep(nose_tip[2] - 28.0, nose_tip[2] - 12.0, z)
        )
        w_inner_cheek = (
            np.exp(-0.5 * ((ax - 28.0) / 17.0) ** 2)
            * np.exp(-0.5 * ((y - (eye_y - 25.0)) / 18.0) ** 2)
            * smoothstep(eye_z - 32.0, eye_z - 4.0, z)
        )
        w_outer_cheek = (
            np.exp(-0.5 * ((ax - 52.0) / 22.0) ** 2)
            * np.exp(-0.5 * ((y - (eye_y - 32.0)) / 26.0) ** 2)
            * smoothstep(ear_l[2] + 5.0, eye_z - 15.0, z)
        )
        w_forehead = (
            np.exp(-0.5 * (ax / 52.0) ** 2)
            * smoothstep(brow_y - 4.0, brow_y + 10.0, y)
            * smoothstep(brow_y + 68.0, brow_y + 42.0, y)
            * smoothstep(eye_z - 38.0, eye_z - 8.0, z)
        )
        w_eyelid = (
            np.exp(-0.5 * ((ax - eye_x) / 18.0) ** 2)
            * np.exp(-0.5 * ((y - eye_y) / 11.5) ** 2)
            * smoothstep(eye_z - 16.0, eye_z - 2.0, z)
        )
        w_chin = (
            np.exp(-0.5 * (ax / 24.0) ** 2)
            * np.exp(-0.5 * ((y - (chin_y + 13.0)) / 15.0) ** 2)
            * smoothstep(mouth_z - 32.0, mouth_z - 10.0, z)
        )
        w_ear = np.clip(ears_f, 0.0, 1.0)
        w_lip = np.clip(lip_f, 0.0, 1.0)
        w_scalp = np.maximum(smoothstep(brow_y + 38.0, brow_y + 65.0, y), smoothstep(ear_l[2] + 5.0, ear_l[2] - 25.0, z)) * (1.0 - w_ear)
        w_neck_zone = (1.0 - smoothstep(neck_y + 25.0, mouth_y - 45.0, y)) * (1.0 - w_ear)

        # ---- 1. TRUE-MM ANATOMICAL MICRO-STRUCTURE SAMPLING ----
        # Use 3D cylindrical/planar surface coordinates in millimetres so pore scale is physically uniform!
        # Cylindrical angle-arc around head center for seamless horizontal coordinate around sides/back/neck.
        ang_cyl = np.arctan2(x, z - ear_l[2])
        # Front planar coords (mm) for front face, blending smoothly to cylindrical arc on sides/back.
        s_front = smoothstep(ear_l[2] - 10.0, ear_l[2] + 40.0, z)
        # Curvilinear mm coordinates (approx 1 tile = 16 mm -> ~0.62 mm per cell!).
        u_mm = s_front * x + (1.0 - s_front) * (ang_cyl * 88.0)
        v_mm_c = y

        # Langer's tension line rotation for cheeks/jaw (~28 deg outward sweep).
        sign_x = np.where(x >= 0.0, 1.0, -1.0)
        rot_ang = 0.46 * sign_x * (w_outer_cheek + 0.7 * w_inner_cheek)
        ca, sa = np.cos(rot_ang), np.sin(rot_ang)
        u_lang = u_mm * ca - v_mm_c * sa
        v_lang = u_mm * sa + v_mm_c * ca

        # Sample tiles at calibrated physical millimetre pitches with rotated secondary coordinates (zero axis alignment!):
        u_rot = u_mm * 0.7986 - v_mm_c * 0.6018  # 37 deg rotation
        v_rot = u_mm * 0.6018 + v_mm_c * 0.7986
        # Nose / inner cheek sebaceous pores: 1 tile = 16.5 mm (~0.64 mm organic Poisson spacing)
        p_nose = tile_sample(pore_iso, u_rot / 16.5, v_rot / 16.5)
        s_nose = tile_sample(sulci_iso, u_rot / 16.5, v_rot / 16.5)
        # Cheek / forehead Langer's-line polygons & oval pores: 1 tile = 18.0 mm
        p_cheek = tile_sample(pore_aniso, u_lang / 18.0, v_lang / 18.0)
        s_cheek = tile_sample(sulci_aniso, u_lang / 18.0, v_lang / 18.0)
        # Fine secondary micro-relief rotated at 23 deg (0.35 mm irregular polygons everywhere!)
        u_rot2 = u_mm * 0.9205 + v_mm_c * 0.3907
        v_rot2 = -u_mm * 0.3907 + v_mm_c * 0.9205
        p_fine = tile_sample(pore_fine, u_rot2 / 12.0, v_rot2 / 12.0)
        s_fine = tile_sample(sulci_fine, u_rot2 / 12.0, v_rot2 / 12.0)

        # ---- ZONE-SPECIFIC STRUCTURES ----
        # A. Lips: realistic vertical/radial vermilion creases (NO cheek pores!).
        # Slight domain warp along x so lip creases branch naturally instead of looking ruled.
        lip_warp = (s_fine - 0.5) * 1.4
        # Vertical lip lines spaced ~1.1 mm apart, stronger near center of lip, fading cleanly at border!
        lip_phase = (x + lip_warp) * (2.0 * np.pi / 1.15)
        lip_grooves_1 = (0.5 - 0.5 * np.cos(lip_phase)) ** 2.2
        lip_grooves_2 = (0.5 - 0.5 * np.cos(lip_phase * 2.1 + 1.3 + lip_warp)) ** 2.0
        # Slight pillowing curvature on upper/lower lip body; deepen grooves near mid-vermilion.
        lip_y_dist = np.abs(y - mouth_y)
        lip_mid_env = np.exp(-0.5 * (lip_y_dist / 5.5) ** 2) * smoothstep(lip_w + 1.0, lip_w - 6.0, ax)
        h_lips = -(0.072 * lip_grooves_1 + 0.028 * lip_grooves_2) * (0.45 + 0.55 * lip_mid_env)
        # Add subtle fine micro-stipple on lips.
        h_lips -= 0.014 * s_fine

        # B. Eyelids: ultra-fine concentric curved eyelid folds (NO coarse pores!).
        lid_curve_y = (y - eye_y) + 0.011 * ((ax - eye_x) ** 2) * np.where(y > eye_y, 1.0, -1.0)
        lid_folds = (0.5 - 0.5 * np.cos((lid_curve_y + (s_fine - 0.5) * 0.45) * (2.0 * np.pi / 0.72))) ** 2.4
        # Natural upper eyelid crease fold ~6.5 mm above eye center.
        upper_crease = np.exp(-0.5 * ((y - (eye_y + 6.8 - 0.010 * (ax - eye_x) ** 2)) / 0.95) ** 2) * np.exp(
            -0.5 * ((ax - eye_x) / 13.5) ** 2
        )
        h_eyelid = -(0.026 * lid_folds + 0.055 * upper_crease + 0.015 * s_fine)

        # C. Forehead: subtle natural horizontal micro-lines + fine forehead pores & sulci.
        fh_arch = (y - brow_y) - 0.0020 * (ax**2) + (s_cheek - 0.5) * 1.2
        fh_lines = (0.5 - 0.5 * np.cos(fh_arch * (2.0 * np.pi / 2.2))) ** 3.0 * (0.45 + 0.55 * sebum_var[y0:y1])
        h_forehead = -(0.044 * p_cheek + 0.024 * s_cheek + 0.022 * fh_lines + 0.014 * s_fine) * g_scale

        # D. Nose: distinct sebaceous pores + tight sulci.
        h_nose = -(0.088 * p_nose + 0.032 * s_nose + 0.018 * p_fine) * g_scale
        # Nose alar crease subtle groove.
        h_nose -= 0.022 * w_nose_wings * p_nose * g_scale

        # E. Cheeks & Chin: Langer's-line polygons + medium-to-fine pores (stronger inner cheek, finer outer).
        h_inner_cheek = -(0.068 * p_cheek + 0.032 * s_cheek + 0.018 * s_fine) * g_scale
        h_outer_cheek = -(0.044 * p_cheek + 0.026 * s_cheek + 0.016 * s_fine) * g_scale
        h_chin = -(0.058 * p_nose + 0.028 * s_cheek + 0.016 * s_fine) * g_scale

        # F. Ears: smooth fine cartilage skin grain (no large pores).
        h_ear = -(0.018 * s_fine + 0.012 * p_fine) * g_scale

        # G. Neck: subtle horizontal circumferential creases + body-compatible fine grain.
        neck_ring_lines = (0.5 - 0.5 * np.cos((y + (s_fine - 0.5) * 1.8) * (2.0 * np.pi / 2.6))) ** 3.0
        h_neck = -(0.020 * s_fine + 0.016 * p_fine + 0.018 * neck_ring_lines) * (0.28 + 0.72 * neck_fade) * g_scale

        # H. Scalp: clean fine skin & delicate follicle texture.
        h_scalp = -(0.022 * s_fine + 0.020 * p_fine) * g_scale

        # Blend all anatomical height zones smoothly!
        h_base = h_outer_cheek.copy()
        h_base = h_base * (1.0 - w_inner_cheek) + h_inner_cheek * w_inner_cheek
        h_base = h_base * (1.0 - w_nose) + h_nose * w_nose
        h_base = h_base * (1.0 - w_forehead) + h_forehead * w_forehead
        h_base = h_base * (1.0 - w_chin) + h_chin * w_chin
        h_base = h_base * (1.0 - w_scalp) + h_scalp * w_scalp
        h_base = h_base * (1.0 - w_neck_zone) + h_neck * w_neck_zone
        h_base = h_base * (1.0 - w_eyelid) + h_eyelid * w_eyelid
        h_base = h_base * (1.0 - w_ear) + h_ear * w_ear
        h_base = h_base * (1.0 - w_lip) + h_lips * w_lip

        # Blend in real photographic micro-relief from our aligned high-res close-ups!
        # Suppress photographic relief on mouth interior, eye socket interior, and lowest neck strip.
        photo_gate = (1.0 - smoothstep(0.15, 0.55, ms_f)) * (1.0 - smoothstep(0.35, 0.75, es_f)) * (0.20 + 0.80 * neck_fade)
        # Slightly attenuate photo relief on smooth eyelids/ears so they stay delicate.
        photo_gate *= 1.0 - 0.40 * w_eyelid - 0.30 * w_ear
        h_total = h_base + (photo_amp_mm * photo_relief[y0:y1] * photo_gate)

        # Smooth mouth_sock and inner eye socket interior to zero relief.
        interior_cut = (1.0 - smoothstep(0.15, 0.65, ms_f)) * (1.0 - smoothstep(0.55, 0.90, es_f))
        h_total *= interior_cut
        # Center around 0 mm (remove tiny DC offset so height_mm has zero mean bias).
        height_mm[y0:y1] = np.where(m, h_total, 0.0)

        # ---- 2. PHYSICALLY CALIBRATED ROUGHNESS MAP ----
        # Base roughness by zone: ~0.35 on nose & lids, ~0.32 on lips, ~0.55-0.60 on cheeks, matching body at neck!
        r_cheek = 0.555 if is_female else 0.575
        r_map = np.full((y1 - y0, SIZE), r_cheek, dtype=np.float32)
        # T-zone forehead center slightly oilier (~0.43), temples rougher (~0.56).
        w_tzone_fh = w_forehead * np.exp(-0.5 * (ax / 34.0) ** 2)
        r_map = r_map * (1.0 - w_tzone_fh) + (0.435 if is_female else 0.450) * w_tzone_fh
        # Chin center (~0.45).
        r_map = r_map * (1.0 - w_chin) + 0.455 * w_chin
        # Nose bridge, tip & wings (~0.34-0.37).
        r_map = r_map * (1.0 - w_nose) + (0.345 if is_female else 0.360) * w_nose
        # Eyelids (~0.35-0.37).
        r_map = r_map * (1.0 - w_eyelid) + 0.355 * w_eyelid
        # Inner wet eyelid margin (~0.24).
        w_es = smoothstep(0.35, 0.85, es_f)
        r_map = r_map * (1.0 - w_es) + 0.240 * w_es
        # Lips vermilion (~0.31 female, ~0.35 male; inner mucosa ~0.22).
        r_map = r_map * (1.0 - w_lip) + (0.315 if is_female else 0.350) * w_lip
        w_ms = smoothstep(0.15, 0.70, ms_f)
        r_map = r_map * (1.0 - w_ms) + 0.220 * w_ms
        # Ears (~0.47).
        r_map = r_map * (1.0 - w_ear) + 0.470 * w_ear
        # Scalp (~0.51).
        r_map = r_map * (1.0 - w_scalp * 0.65) + 0.515 * (w_scalp * 0.65)
        # Organic sebum patch variation (+/- 0.035) + crisp micro-pore roughness breakup (pores rougher, ridges glossier!).
        r_map += (sebum_var[y0:y1] - 0.5) * 0.072 * neck_fade
        pore_rough_delta = np.clip(-h_total / 0.085, -0.45, 1.0) * 0.075
        r_map += pore_rough_delta * (1.0 - w_ms)
        # Smooth neck transition to exact body roughness!
        r_map = r_map * neck_fade + BODY_NECK_ROUGH[gender] * (1.0 - neck_fade)
        rough[y0:y1] = np.where(m, np.clip(r_map, 0.18, 0.78), BODY_NECK_ROUGH[gender])

        # ---- 3. CAVITY MAP (delicate micro-shadow in pores, creases, nostrils, ear folds) ----
        # Keep pores natural & subtle (never black dots!): h_total=-0.10mm -> ~0.78 cavity.
        micro_cav = np.clip(1.0 + h_total * 2.25, 0.64, 1.0)
        # Blend subtle macro geometric AO ONLY in tight anatomical crevices (ears, nostrils, lip crease, upper lid fold).
        ao_sub = geom_ao[y0:y1]
        crevice_w = np.clip(0.55 * w_ear + 0.45 * w_nose_wings + 0.35 * w_lip + 0.28 * w_eyelid + 0.12, 0.0, 0.70)
        macro_cav = 1.0 - crevice_w * np.clip(1.0 - ao_sub, 0.0, 0.85) * 0.55
        # Deepen inside nostrils & mouth interior cleanly.
        in_nos = (np.abs(x) < 19.0) & (y > nose_tip[1] - 22.0) & (y < nose_tip[1] + 4.0) & (z > nose_tip[2] - 36.0)
        w_nos_in = smoothstep(0.60, 0.15, ext_f) * in_nos.astype(np.float32) * (1.0 - w_ms)
        c_map = micro_cav * macro_cav
        c_map = c_map * (1.0 - 0.55 * w_nos_in) + 0.38 * (0.55 * w_nos_in)
        c_map = c_map * (1.0 - 0.35 * w_ms) + 0.55 * (0.35 * w_ms)
        # Match body neck cavity cleanly at neck ring!
        c_map = c_map * neck_fade + BODY_NECK_CAVITY[gender] * (1.0 - neck_fade)
        cavity[y0:y1] = np.where(m, np.clip(c_map, 0.30, 1.0), BODY_NECK_CAVITY[gender])

        # ---- 4. THINNESS / SSS TRANSMISSION MAP ----
        # Physically calibrated light transmission: highest at thin cartilage (ears 0.84-0.96, nose wings 0.72-0.84),
        # moderate-high at thin vascular lids (0.62-0.70) & lips (0.52-0.62 — avoids chalky over-scattering!),
        # medium cheeks (0.40), low scalp/jaw/neck (0.20-0.32).
        t_map = np.full((y1 - y0, SIZE), 0.32, dtype=np.float32)
        t_map = t_map * (1.0 - w_scalp) + 0.20 * w_scalp
        t_map = t_map * (1.0 - w_forehead * 0.7) + 0.28 * (w_forehead * 0.7)
        t_map = t_map * (1.0 - (w_inner_cheek + 0.6 * w_outer_cheek).clip(0, 1)) + 0.42 * (w_inner_cheek + 0.6 * w_outer_cheek).clip(0, 1)
        t_map = np.maximum(t_map, 0.82 * w_nose_wings + 0.70 * w_nose * smoothstep(nose_tip[2] - 18.0, nose_tip[2] - 3.0, z))
        t_map = np.maximum(t_map, 0.68 * w_eyelid)
        w_lip_ext = w_lip * (1.0 - smoothstep(0.05, 0.30, ms_f))
        t_map = np.maximum(t_map, 0.60 * w_lip_ext)
        # Ears: highest transmission on thin outer helix & earlobe.
        ear_outer = smoothstep(abs(ear_l[0]) - 8.0, abs(ear_l[0]) + 8.0, ax)
        t_ear = (0.80 + 0.16 * ear_outer) * w_ear
        t_map = np.maximum(t_map, t_ear)
        # Clean mouth_sock interior (no bright border rim!).
        t_map = t_map * (1.0 - w_ms) + 0.42 * w_ms
        t_map += (sebum_var[y0:y1] - 0.5) * 0.035
        thin[y0:y1] = np.where(m, np.clip(t_map, 0.14, 0.98), 0.32)

    # Remove mean height bias over valid UV texels so 32768 = exact 0.0 mm neutral plane.
    mean_h = float(height_mm[valid].mean())
    height_mm[valid] -= mean_h
    # Dilate height into UV gutters BEFORE computing finite-difference normals so UV seam borders stay artifact-free!
    height_dil = dilate_scalar_gutter(height_mm, valid, iters=32)

    # ---- 5. EXACT OPENGL TANGENT-SPACE NORMAL MAP FROM HEIGHT + MESH UV METRIC ----
    print(f"[{gender}] Computing exact OpenGL tangent-space normal map from height...", flush=True)
    # Scharr derivatives give superior rotational isotropy over Sobel for micro-pores!
    dh_dx = cv2.Scharr(height_dil, cv2.CV_32F, 1, 0) / 32.0  # mm / px_x (+u right)
    dh_dy = cv2.Scharr(height_dil, cv2.CV_32F, 0, 1) / 32.0  # mm / px_y (-v down)

    normal_rgb = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    normal_rgb[:, :, 0] = 127.5
    normal_rgb[:, :, 1] = 127.5
    normal_rgb[:, :, 2] = 255.0

    # Smooth metric across triangles slightly so triangle edges never create normal facets.
    m0_map = np.zeros((SIZE, SIZE), dtype=np.float32)
    m1_map = np.zeros((SIZE, SIZE), dtype=np.float32)
    sh_map = np.zeros((SIZE, SIZE), dtype=np.float32)
    k_all = surf.tri
    m0_map[valid] = surf.metric[k_all[valid], 0]
    m1_map[valid] = surf.metric[k_all[valid], 1]
    sh_map[valid] = surf.metric[k_all[valid], 2]
    m0_map = cv2.GaussianBlur(dilate_scalar_gutter(m0_map, valid, iters=8), (0, 0), 2.5)
    m1_map = cv2.GaussianBlur(dilate_scalar_gutter(m1_map, valid, iters=8), (0, 0), 2.5)
    sh_map = cv2.GaussianBlur(dilate_scalar_gutter(sh_map, valid, iters=8), (0, 0), 2.5)

    # OpenGL tangent space (+X = +u right, +Y = +v UP, +Z = out of surface):
    #   slope_u  = dh_dx * m0
    #   slope_+v = -(dh_dy - shear * dh_dx) * m1
    #   normal   = normalize(-slope_u, -slope_+v, 1.0)
    #            = normalize(-dh_dx * m0, +(dh_dy - shear * dh_dx) * m1, 1.0)
    # Clamp extreme grazing triangle metric spikes so normals stay crisp and physical.
    m0_c = np.clip(m0_map, 0.5, 25.0)
    m1_c = np.clip(m1_map, 0.5, 25.0)
    sh_c = np.clip(sh_map, -2.0, 2.0)

    nx = -dh_dx * m0_c
    ny = (dh_dy - sh_c * dh_dx) * m1_c
    nz = np.ones_like(nx)
    inv_len = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    nx *= inv_len
    ny *= inv_len
    nz *= inv_len

    normal_rgb[:, :, 0] = (nx * 0.5 + 0.5) * 255.0
    normal_rgb[:, :, 1] = (ny * 0.5 + 0.5) * 255.0
    normal_rgb[:, :, 2] = (nz * 0.5 + 0.5) * 255.0
    normal_dil = dilate_rgb_gutter(normal_rgb, valid, iters=40)
    normal_u8 = np.clip(np.rint(normal_dil), 0, 255).astype(np.uint8)
    cv2.imwrite(str(out_dir / "face_normal.png"), normal_u8[:, :, ::-1])  # OpenCV writes BGR!

    # Write 16-bit PNG `face_height.png` (32768 = 0 mm, full 0..65535 = HEIGHT_SCALE_MM).
    h_norm = np.clip(height_dil / HEIGHT_SCALE_MM + 0.5, 0.0, 1.0)
    h_u16 = np.clip(np.rint(h_norm * 65535.0), 0, 65535).astype(np.uint16)
    cv2.imwrite(str(out_dir / "face_height.png"), h_u16)

    # Write 8-bit `face_rough.png`, `face_cavity.png`, `face_thin.png` (dilated for clean mipmaps).
    rough_dil = dilate_scalar_gutter(rough, valid, iters=40)
    cavity_dil = dilate_scalar_gutter(cavity, valid, iters=40)
    thin_dil = dilate_scalar_gutter(thin, valid, iters=40)

    cv2.imwrite(str(out_dir / "face_rough.png"), np.clip(np.rint(rough_dil * 255.0), 0, 255).astype(np.uint8))
    cv2.imwrite(str(out_dir / "face_cavity.png"), np.clip(np.rint(cavity_dil * 255.0), 0, 255).astype(np.uint8))
    cv2.imwrite(str(out_dir / "face_thin.png"), np.clip(np.rint(thin_dil * 255.0), 0, 255).astype(np.uint8))

    # Merge projection metadata + microdetail metrics into `notes.json`.
    proj_meta = {}
    pm_p = out_dir / "_proj_meta.json"
    if pm_p.is_file():
        proj_meta = json.load(open(pm_p, encoding="utf-8"))

    neck_rgb = proj_meta.get("neck_rgb")
    if neck_rgb is None:
        hm = proj_meta.get("neck_audit", {}).get("head_mean")
        if hm is not None:
            neck_rgb = [round(float(x), 2) for x in hm]

    notes = {
        "gender": gender,
        "prefix": c.PREFIX[gender],
        "resolution": SIZE,
        "neck_rgb": neck_rgb,
        "keep_neck_color": bool(proj_meta.get("keep_neck_color", False)),
        "uv_convention": "v pointing up (OpenGL / Blender / GNM v4 Tile 0)",
        "normal_convention": "OpenGL tangent space (+X = +u right, +Y = +v up, +Z = surface normal)",
        "height_bit_depth": 16,
        "height_zero_value": 32768,
        "height_scale_mm": HEIGHT_SCALE_MM,
        "height_range_mm": [-0.5 * HEIGHT_SCALE_MM, 0.5 * HEIGHT_SCALE_MM],
        "height_stats_mm": {
            "p01": round(float(np.percentile(height_mm[valid], 1)), 4),
            "p50": round(float(np.percentile(height_mm[valid], 50)), 4),
            "p99": round(float(np.percentile(height_mm[valid], 99)), 4),
            "std": round(float(height_mm[valid].std()), 4),
        },
        "roughness_stats": {
            "min": round(float(rough[valid].min()), 3),
            "median": round(float(np.median(rough[valid])), 3),
            "max": round(float(rough[valid].max()), 3),
            "body_neck_target": BODY_NECK_ROUGH[gender],
        },
        "cavity_stats": {
            "p05": round(float(np.percentile(cavity[valid], 5)), 3),
            "median": round(float(np.median(cavity[valid])), 3),
            "body_neck_target": BODY_NECK_CAVITY[gender],
        },
        "thinness_stats": {
            "p10": round(float(np.percentile(thin[valid], 10)), 3),
            "p50": round(float(np.percentile(thin[valid], 50)), 3),
            "p95": round(float(np.percentile(thin[valid], 95)), 3),
        },
        "uv_cheek_px_per_cm_p10_median_p90": [round(float(x), 2) for x in surf.density],
        "photo_cheek_px_per_cm_weighted_p10_median_p90": proj_meta.get("cheek_photo_px_per_cm_weighted_p10_median_p90"),
        "photo_cheek_px_per_cm_peak_p10_median_p90": proj_meta.get("cheek_photo_px_per_cm_peak_p10_median_p90"),
        "views_used": proj_meta.get("views_used", []),
        "hf_donor_used": bool(proj_meta.get("hf_donor_used", False)),
        "alignment": proj_meta.get("alignment", []),
        "neck_audit": proj_meta.get("neck_audit", {}),
        "layers": {
            "resolution": 2048,
            "symmetric": [
                "redness", "blush", "lipstick", "eyeshadow", "eyeliner", "eye_socket_dark",
                "scalp_hair", "wrinkles_forehead", "wrinkles_eyes", "wrinkles_mouth",
            ],
            "asymmetric_not_mirrored": ["freckles", "moles", "stubble", "scar_brow"],
        },
    }
    with open(out_dir / "notes.json", "w", encoding="utf-8") as f:
        json.dump(notes, f, indent=2)
    print(f"[{gender}] Wrote face_height, face_normal, face_rough, face_cavity, face_thin, notes.json to {out_dir}", flush=True)
    del height_mm, height_dil, normal_rgb, normal_dil
    gc.collect()
    return notes


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("gender", choices=("female", "male"))
    ap.add_argument("guides_dir", type=Path)
    ap.add_argument("out_dir", type=Path)
    args = ap.parse_args()
    synthesize_maps(args.gender, args.guides_dir, args.out_dir)


if __name__ == "__main__":
    main()
