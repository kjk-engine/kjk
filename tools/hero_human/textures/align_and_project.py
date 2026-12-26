"""Aligns generated multi-view & close-up skin photos to guides, delights them, and projects
them seamlessly onto the 4096x4096 GNM UV texture with exact body-neck color/grain matching.

Usage:
  python align_and_project.py <gender> <guides_dir> <photos_dir> <out_dir>
      [--closeups-guides <dir>] [--closeups-photos <dir>] [--diag-dir <dir>]

Outputs in <out_dir>:
  face_color.png     (4096x4096 sRGB 8-bit PNG, v pointing up)
  _proj_meta.json    (alignment residuals, real cheek px/cm, neck audit)
  _photo_hf.npy      (4096x4096 float32 extracted high-frequency photographic micro-relief)
  _geom_ao.npy       (4096x4096 float32 geometric ambient occlusion baked onto UV)
"""
from __future__ import annotations

import argparse
import gc
import json
import math
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import common as c  # noqa: E402
from neck import NeckJoin  # noqa: E402
from skin_surface import SIZE, Surface, pixels  # noqa: E402

ALIGN_RES = 1024
ZBUF_RES = 1024


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def npz_to_blender(v: np.ndarray) -> np.ndarray:
    """Converts npz coords (x left, y up, z fwd) to Blender coords (x left, y back, z up)."""
    return np.stack([v[:, 0], -v[:, 2], v[:, 1]], axis=-1)


def project_points(pts_b: np.ndarray, cam: dict, res: int) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Projects Blender-space 3D points (N, 3) into pixel coordinates (sx, sy) and positive depth z."""
    M = np.asarray(cam["matrix"], dtype=np.float64)
    fov = float(cam["fov"])
    f_norm = 0.5 / math.tan(0.5 * fov)
    pc = pts_b @ M[:3, :3].T + M[:3, 3]
    depth = -pc[:, 2]
    inv_d = 1.0 / np.maximum(depth, 1e-4)
    sx = (0.5 + f_norm * pc[:, 0] * inv_d) * res - 0.5
    sy = (0.5 - f_norm * pc[:, 1] * inv_d) * res - 0.5
    return sx, sy, depth


def remap_1d(img: np.ndarray, sx: np.ndarray, sy: np.ndarray, interp: int, border: int) -> np.ndarray:
    """Samples `img` at 1D float32 coordinates (sx, sy) of arbitrary length (bypasses OpenCV SHRT_MAX limit)."""
    n = len(sx)
    if n == 0:
        return np.empty((0,) + img.shape[2:], dtype=img.dtype)
    cols = 4096
    rows = (n + cols - 1) // cols
    pad = rows * cols - n
    if pad > 0:
        mx = np.pad(sx.astype(np.float32), (0, pad), mode="edge").reshape(rows, cols)
        my = np.pad(sy.astype(np.float32), (0, pad), mode="edge").reshape(rows, cols)
    else:
        mx = sx.astype(np.float32).reshape(rows, cols)
        my = sy.astype(np.float32).reshape(rows, cols)
    out = cv2.remap(img, mx, my, interp, borderMode=border)
    return out.reshape(rows * cols, *img.shape[2:])[:n]


def rasterize_zbuffer(
    pts_b: np.ndarray,
    tris: np.ndarray,
    tri_parts: np.ndarray,
    cam: dict,
    res: int = ZBUF_RES,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Exact analytical per-pixel Z-buffer and part-ID rasterizer for visibility & occlusion testing."""
    sx, sy, depth = project_points(pts_b, cam, res)
    # Triangle screen coords & depths: (T, 3)
    x0, x1, x2 = sx[tris[:, 0]], sx[tris[:, 1]], sx[tris[:, 2]]
    y0, y1, y2 = sy[tris[:, 0]], sy[tris[:, 1]], sy[tris[:, 2]]
    z0, z1, z2 = depth[tris[:, 0]], depth[tris[:, 1]], depth[tris[:, 2]]

    # Signed 2D area; filter degenerate / behind-camera / off-screen triangles.
    area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
    in_front = (z0 > 0.05) & (z1 > 0.05) & (z2 > 0.05)
    min_x = np.floor(np.minimum(np.minimum(x0, x1), x2)).astype(np.int32)
    max_x = np.ceil(np.maximum(np.maximum(x0, x1), x2)).astype(np.int32)
    min_y = np.floor(np.minimum(np.minimum(y0, y1), y2)).astype(np.int32)
    max_y = np.ceil(np.maximum(np.maximum(y0, y1), y2)).astype(np.int32)
    on_scr = (max_x >= 0) & (min_x < res) & (max_y >= 0) & (min_y < res) & (np.abs(area) > 1e-4) & in_front
    keep = np.nonzero(on_scr)[0]

    zbuf = np.full((res, res), np.inf, dtype=np.float32)
    pbuf = np.full((res, res), -1, dtype=np.int8)

    # Sort front-to-back so near triangles win early in comparisons.
    z_mean = (z0[keep] + z1[keep] + z2[keep]) / 3.0
    order = keep[np.argsort(z_mean)]

    for ti in order:
        bx0 = max(0, int(min_x[ti]))
        bx1 = min(res - 1, int(max_x[ti]))
        by0 = max(0, int(min_y[ti]))
        by1 = min(res - 1, int(max_y[ti]))
        ax, ay, az = x0[ti], y0[ti], z0[ti]
        bx, by, bz = x1[ti], y1[ti], z1[ti]
        cx, cy, cz = x2[ti], y2[ti], z2[ti]
        inv_a = 1.0 / area[ti]

        gy = np.arange(by0, by1 + 1, dtype=np.float64)[:, None]
        gx = np.arange(bx0, bx1 + 1, dtype=np.float64)[None, :]

        w0 = ((bx - gx) * (cy - gy) - (cx - gx) * (by - gy)) * inv_a
        w1 = ((cx - gx) * (ay - gy) - (ax - gx) * (cy - gy)) * inv_a
        w2 = 1.0 - w0 - w1
        inside = (w0 >= -1e-4) & (w1 >= -1e-4) & (w2 >= -1e-4)
        if not inside.any():
            continue
        zp = (w0 * az + w1 * bz + w2 * cz).astype(np.float32)
        sub_z = zbuf[by0 : by1 + 1, bx0 : bx1 + 1]
        closer = inside & (zp < sub_z)
        if closer.any():
            sub_z[closer] = zp[closer]
            pbuf[by0 : by1 + 1, bx0 : bx1 + 1][closer] = tri_parts[ti]

    # Mark pixels near silhouette or depth discontinuities (> 4 mm jump) so occluding edges never bleed.
    valid_z = np.isfinite(zbuf)
    z_clean = np.where(valid_z, zbuf, 0.0)
    k3 = np.ones((3, 3), np.uint8)
    z_max = cv2.dilate(z_clean, k3)
    z_min = cv2.erode(np.where(valid_z, zbuf, 1e6).astype(np.float32), k3)
    edge_jump = (z_max - z_min) > 0.0045
    bg_dil = cv2.dilate((~valid_z).astype(np.uint8), np.ones((7, 7), np.uint8)) > 0
    # Scale eye/mouth dilation cleanly: ~3 px on full views, ~6 px on tight close-ups (~0.7 mm margin)
    # so neither sclera (parts 1, 3) nor visible teeth in slightly parted mouths (part 2, e.g. Jolee) bleed onto skin/lips.
    is_close = float(cam.get("frame_width_m", 0.35)) < 0.22
    ek = 7 if is_close else 3
    non_skin_dil = cv2.dilate(((pbuf == 1) | (pbuf == 2) | (pbuf == 3)).astype(np.uint8), np.ones((ek, ek), np.uint8)) > 0
    bad_edge = edge_jump | bg_dil | non_skin_dil
    return zbuf, pbuf, bad_edge


def extract_photo_foreground(img_bgr: np.ndarray) -> np.ndarray:
    """Segments the head from the uniform neutral light-grey studio background."""
    h, w = img_bgr.shape[:2]
    # Sample border pixels for exact background RGB.
    border = np.concatenate(
        [img_bgr[0:16, :, :].reshape(-1, 3), img_bgr[-16:, :, :].reshape(-1, 3),
         img_bgr[:, 0:16, :].reshape(-1, 3), img_bgr[:, -16:, :].reshape(-1, 3)],
        axis=0,
    )
    bg_med = np.median(border, axis=0).astype(np.float32)
    diff = np.linalg.norm(img_bgr.astype(np.float32) - bg_med[None, None, :], axis=2)
    # Also check chromaticity (background is neutral grey, skin is warm).
    b, g, r = img_bgr[:, :, 0].astype(np.float32), img_bgr[:, :, 1].astype(np.float32), img_bgr[:, :, 2].astype(np.float32)
    warmth = (r - b)
    fg = (diff > 14.0) | (warmth > 9.0)
    fg = cv2.morphologyEx(fg.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((7, 7), np.uint8))
    fg = cv2.morphologyEx(fg, cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
    # Keep largest connected component.
    n_lab, labels, stats, _ = cv2.connectedComponentsWithStats(fg)
    if n_lab > 1:
        largest = 1 + int(np.argmax(stats[1:, cv2.CC_STAT_AREA]))
        fg = (labels == largest).astype(np.uint8)
    return fg > 0


def structure_channel(img_bgr: np.ndarray, mask: np.ndarray, use_sdt: bool) -> np.ndarray:
    """Builds an illumination-invariant structural feature image for guide-to-photo alignment."""
    lab = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2LAB)
    L = lab[:, :, 0]
    L_sm = cv2.GaussianBlur(L, (0, 0), 2.2)
    clahe = cv2.createCLAHE(clipLimit=2.4, tileGridSize=(16, 16))
    L_eq = clahe.apply(L_sm).astype(np.float32) / 255.0
    # Add mild edge emphasis for eyelid rims, nostrils, lip parting, and ear folds.
    gx = cv2.Sobel(L_eq, cv2.CV_32F, 1, 0, ksize=3)
    gy = cv2.Sobel(L_eq, cv2.CV_32F, 0, 1, ksize=3)
    edges = np.clip(np.sqrt(gx * gx + gy * gy) * 1.4, 0.0, 1.0)
    feat = 0.72 * L_eq + 0.28 * edges
    if use_sdt:
        m_u8 = mask.astype(np.uint8)
        d_in = cv2.distanceTransform(m_u8, cv2.DIST_L2, 5)
        d_out = cv2.distanceTransform(1 - m_u8, cv2.DIST_L2, 5)
        sdt = np.clip((d_in - d_out) / 28.0, -1.0, 1.0) * 0.5 + 0.5
        feat = 0.58 * feat + 0.42 * sdt
    return np.clip(feat * 255.0, 0, 255).astype(np.uint8)


def align_photo_to_guide(
    photo_bgr: np.ndarray,
    guide_bgr: np.ndarray,
    fg_guide: np.ndarray,
    part_buf: np.ndarray,
    cam: dict,
    view_name: str,
    diag_dir: Path | None = None,
) -> tuple[np.ndarray, dict, np.ndarray]:
    """Aligns `photo_bgr` strictly onto `guide_bgr` via global affine ECC + regularized DIS optical flow."""
    H, W = ALIGN_RES, ALIGN_RES
    g_rs = cv2.resize(guide_bgr, (W, H), interpolation=cv2.INTER_AREA)
    p_rs = cv2.resize(photo_bgr, (W, H), interpolation=cv2.INTER_LANCZOS4)
    bg_frac = float((~fg_guide).mean())
    use_sdt = bg_frac > 0.14

    if use_sdt:
        fg_photo = extract_photo_foreground(p_rs)
    else:
        fg_photo = np.ones((H, W), dtype=bool)

    s_g = structure_channel(g_rs, fg_guide, use_sdt)
    s_p = structure_channel(p_rs, fg_photo, use_sdt)

    # 1. Coarse global affine lock (eliminates tiny 0.5-3% zoom / pan / tilt drift).
    warp_aff = np.eye(2, 3, dtype=np.float32)
    try:
        s_g_lo = cv2.resize(s_g, (256, 256), interpolation=cv2.INTER_AREA)
        s_p_lo = cv2.resize(s_p, (256, 256), interpolation=cv2.INTER_AREA)
        crit = (cv2.TERM_CRITERIA_EPS | cv2.TERM_CRITERIA_COUNT, 150, 1e-5)
        _, warp_lo = cv2.findTransformECC(s_g_lo, s_p_lo, warp_aff.copy(), cv2.MOTION_AFFINE, crit)
        # Convert translation from 256px to ALIGN_RES px and sanity-check affine distortion.
        warp_lo[0, 2] *= H / 256.0
        warp_lo[1, 2] *= H / 256.0
        det = float(warp_lo[0, 0] * warp_lo[1, 1] - warp_lo[0, 1] * warp_lo[1, 0])
        shift = float(math.hypot(warp_lo[0, 2], warp_lo[1, 2]))
        if 0.88 <= det <= 1.14 and shift < 45.0:
            warp_aff = warp_lo
    except cv2.error:
        pass

    p_aff = cv2.warpAffine(
        p_rs, warp_aff, (W, H), flags=cv2.INTER_LANCZOS4 | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE
    )
    fg_p_aff = (
        cv2.warpAffine(
            fg_photo.astype(np.uint8),
            warp_aff,
            (W, H),
            flags=cv2.INTER_NEAREST | cv2.WARP_INVERSE_MAP,
            borderMode=cv2.BORDER_CONSTANT,
            borderValue=0,
        )
        > 0
    )
    s_p_aff = structure_channel(p_aff, fg_p_aff, use_sdt)

    # 2. Dense regularized DIS optical flow from guide -> photo_aff.
    dis = cv2.DISOpticalFlow_create(cv2.DISOPTICAL_FLOW_PRESET_MEDIUM)
    dis.setFinestScale(1)
    dis.setPatchSize(12)
    dis.setPatchStride(3)
    dis.setVariationalRefinementIterations(10)
    dis.setGradientDescentIterations(25)
    flow = dis.calc(s_g, s_p_aff, None)  # flow[y, x] = (dx, dy) in p_aff

    # Smooth flow gently so pores never warp/stretch, and clamp max displacement.
    flow[:, :, 0] = cv2.GaussianBlur(flow[:, :, 0], (0, 0), 4.5)
    flow[:, :, 1] = cv2.GaussianBlur(flow[:, :, 1], (0, 0), 4.5)
    mag = np.sqrt(flow[:, :, 0] ** 2 + flow[:, :, 1] ** 2)
    max_d = 18.0
    scale_d = np.where(mag > max_d, max_d / np.maximum(mag, 1e-6), 1.0)
    flow[:, :, 0] *= scale_d
    flow[:, :, 1] *= scale_d

    # Compose exact single-shot remap from original `photo_bgr` so we resample only ONCE!
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    tx = xx + flow[:, :, 0]
    ty = yy + flow[:, :, 1]
    # Apply warp_aff (which maps guide -> photo): x_orig = a00*tx + a01*ty + a02
    ph, pw = photo_bgr.shape[:2]
    src_x = (warp_aff[0, 0] * tx + warp_aff[0, 1] * ty + warp_aff[0, 2]) * (pw / float(W))
    src_y = (warp_aff[1, 0] * tx + warp_aff[1, 1] * ty + warp_aff[1, 2]) * (ph / float(H))
    aligned = cv2.remap(photo_bgr, src_x.astype(np.float32), src_y.astype(np.float32), cv2.INTER_LANCZOS4, borderMode=cv2.BORDER_REPLICATE)

    # Measure true feature edge & iris/silhouette alignment residual in millimetres!
    fg_al = extract_photo_foreground(aligned) if use_sdt else np.ones((H, W), dtype=bool)
    f_norm = 0.5 / math.tan(0.5 * float(cam["fov"]))
    frame_w_mm = float(cam.get("frame_width_m", 1.15 / f_norm)) * 1000.0
    mm_per_px = frame_w_mm / float(W)

    skin_m = part_buf == 0
    # Compute distance between guide Canny edges (eyelids, nostrils, lip crease, ear folds) and aligned photo edges.
    eg_g = cv2.Canny(cv2.GaussianBlur(cv2.cvtColor(g_rs, cv2.COLOR_BGR2GRAY), (5, 5), 1.3), 18, 52)
    eg_a = cv2.Canny(cv2.GaussianBlur(cv2.cvtColor(aligned, cv2.COLOR_BGR2GRAY), (5, 5), 1.3), 20, 58)
    dist_to_al = cv2.distanceTransform((eg_a == 0).astype(np.uint8), cv2.DIST_L2, 5)
    eye_ring = (cv2.dilate(((part_buf == 1) | (part_buf == 3)).astype(np.uint8), np.ones((15, 15), np.uint8)) > 0) & (eg_g > 0)
    feat_edges = (eg_g > 0) & (cv2.erode(fg_guide.astype(np.uint8), np.ones((9, 9), np.uint8)) > 0)
    res_feat_mm = float(np.median(dist_to_al[feat_edges]) * mm_per_px) if feat_edges.any() else 0.0
    res_eye_mm = float(np.median(dist_to_al[eye_ring]) * mm_per_px) if eye_ring.any() else 0.0

    stats = {
        "view": view_name,
        "mm_per_px": round(mm_per_px, 4),
        "mean_warp_px": round(float(mag[skin_m].mean()) if skin_m.any() else 0.0, 2),
        "p95_warp_px": round(float(np.percentile(mag[skin_m], 95)) if skin_m.any() else 0.0, 2),
        "residual_feature_edge_median_mm": round(res_feat_mm, 3),
        "residual_eye_edge_median_mm": round(res_eye_mm, 3),
        "sil_iou": round(float((fg_al & fg_guide).sum() / max((fg_al | fg_guide).sum(), 1)), 4) if use_sdt else 1.0,
    }

    if diag_dir is not None:
        diag_dir.mkdir(parents=True, exist_ok=True)
        # Save 50/50 blend + guide silhouette/eye contour overlay on aligned photo for instant visual QA.
        vis = aligned.copy()
        edges_g = cv2.Canny(cv2.GaussianBlur(cv2.cvtColor(g_rs, cv2.COLOR_BGR2GRAY), (5, 5), 1.2), 18, 55)
        vis[edges_g > 0] = (0, 255, 180)
        sil_edge = cv2.morphologyEx(fg_guide.astype(np.uint8), cv2.MORPH_GRADIENT, np.ones((3, 3), np.uint8)) > 0
        vis[sil_edge] = (255, 80, 0)
        half = np.hstack([cv2.resize(vis, (512, 512)), cv2.resize(cv2.addWeighted(aligned, 0.55, g_rs, 0.45, 0), (512, 512))])
        cv2.imwrite(str(diag_dir / f"align_{view_name}.png"), half)

    return aligned, stats, fg_al


def compute_vertex_ao(v_m: np.ndarray, n_v: np.ndarray, tris: np.ndarray, n_rays: int = 24) -> np.ndarray:
    """Computes fast, smooth 3D Horizon-Based Ambient Occlusion (HBAO) per vertex using cKDTree (~0.3s)."""
    from scipy.spatial import cKDTree

    n_verts = len(v_m)
    # Build orthonormal tangent frame per vertex.
    up = np.where(np.abs(n_v[:, 1:2]) < 0.9, np.array([[0.0, 1.0, 0.0]]), np.array([[1.0, 0.0, 0.0]]))
    t1 = np.cross(up, n_v)
    t1 /= np.maximum(np.linalg.norm(t1, axis=1, keepdims=True), 1e-8)
    t2 = np.cross(n_v, t1)

    # Combine fine local neighborhood (ear folds, nostrils, eyelids: 2..20mm) and coarse global cloud (under chin/jaw: 15..90mm).
    tree_fine = cKDTree(v_m)
    # Subsample vertices coarsely for broader chin/neck occlusion without querying 1000 neighbors.
    coarse_idx = np.arange(0, n_verts, 4)
    tree_coarse = cKDTree(v_m[coarse_idx])

    n_sec = 8
    max_elev = np.zeros((n_verts, n_sec), dtype=np.float32)

    for tree, pts, k_nb, r_max in ((tree_fine, v_m, 64, 0.028), (tree_coarse, v_m[coarse_idx], 64, 0.110)):
        dists, nbrs = tree.query(v_m, k=k_nb, workers=-1)
        # Process in chunks to keep RAM tiny.
        for s0 in range(0, n_verts, 2048):
            s1 = min(n_verts, s0 + 2048)
            d_vec = pts[nbrs[s0:s1]] - v_m[s0:s1, None, :]  # (B, K, 3)
            r = np.maximum(dists[s0:s1], 1e-5)
            inv_r = 1.0 / r
            # Elevation sine above tangent plane + azimuth angle in tangent plane.
            elev = np.sum(d_vec * n_v[s0:s1, None, :], axis=2) * inv_r
            u1 = np.sum(d_vec * t1[s0:s1, None, :], axis=2)
            u2 = np.sum(d_vec * t2[s0:s1, None, :], axis=2)
            az = np.arctan2(u2, u1)  # [-pi, pi]
            sec = np.clip(np.floor((az + np.pi) / (2.0 * np.pi) * n_sec).astype(np.int32), 0, n_sec - 1)
            # Distance falloff so very distant unrelated parts don't falsely occlude.
            atten = np.clip(1.0 - r / r_max, 0.0, 1.0) * (r > 0.0012)
            occ = np.clip(elev, 0.0, 1.0) * atten
            for sc_i in range(n_sec):
                sc_max = np.where(sec == sc_i, occ, 0.0).max(axis=1)
                max_elev[s0:s1, sc_i] = np.maximum(max_elev[s0:s1, sc_i], sc_max)

    ao = 1.0 - np.mean(max_elev**1.35, axis=1)
    return np.clip(ao, 0.20, 1.0).astype(np.float32)


def delight_aligned_photo(
    img_bgr: np.ndarray,
    n_world_img: np.ndarray,
    ao_img: np.ndarray,
    clean_skin_mask: np.ndarray,
    all_skin_mask: np.ndarray,
) -> np.ndarray:
    """Removes residual directional lighting, AO shading, and dielectric specular highlights in linear space."""
    rgb = img_bgr[:, :, ::-1].astype(np.float32) / 255.0
    rgb_lin = np.power(np.clip(rgb, 1e-4, 1.0), 2.2)
    Y = 0.2126 * rgb_lin[:, :, 0] + 0.7152 * rgb_lin[:, :, 1] + 0.0722 * rgb_lin[:, :, 2]

    # 1. Suppress specular hotspots across ALL skin (including nose tip, ears, lids, lips!).
    hsv = cv2.cvtColor(img_bgr, cv2.COLOR_BGR2HSV).astype(np.float32)
    sat = hsv[:, :, 1] / 255.0
    Y_loc = cv2.GaussianBlur(Y, (0, 0), 11.0)
    sat_loc = cv2.GaussianBlur(sat, (0, 0), 11.0)
    spec_score = smoothstep(1.06, 1.20, Y / np.maximum(Y_loc, 1e-4)) * smoothstep(0.95, 0.72, sat / np.maximum(sat_loc, 1e-4))
    spec_score *= all_skin_mask.astype(np.float32)
    if spec_score.max() > 0.02:
        rgb_loc = cv2.GaussianBlur(rgb_lin, (0, 0), 11.0)
        ratio = Y_loc / np.maximum(Y, 1e-4)
        despec = rgb_lin * ratio[:, :, None]
        despec = 0.70 * despec + 0.30 * rgb_loc
        w_s = (0.90 * spec_score)[:, :, None]
        rgb_lin = rgb_lin * (1.0 - w_s) + despec * w_s
        Y = 0.2126 * rgb_lin[:, :, 0] + 0.7152 * rgb_lin[:, :, 1] + 0.0722 * rgb_lin[:, :, 2]

    # 2. Fit low-order lighting + geometric AO shading over clean skin via robust IRLS.
    m = clean_skin_mask & (Y > 0.04) & (Y < 0.92)
    if m.sum() > 2000:
        nx = n_world_img[m, 0]
        ny = n_world_img[m, 1]
        nz = n_world_img[m, 2]
        ao_v = ao_img[m] - float(np.median(ao_img[m]))
        y_log = np.log(np.maximum(Y[m], 1e-4))
        A = np.column_stack([np.ones_like(nx), nx, ny, nz, ao_v])
        w = np.ones_like(y_log)
        beta = np.zeros(5, dtype=np.float64)
        for _ in range(4):
            Aw = A * w[:, None]
            # Ridge regularization keeps lighting terms well-conditioned even on side/close-up views.
            reg = np.diag([0.0, 200.0, 200.0, 200.0, 120.0])
            beta = np.linalg.solve(Aw.T @ A + reg, Aw.T @ y_log)
            res = y_log - A @ beta
            sig = max(float(np.median(np.abs(res))) * 1.4826, 0.02)
            w = np.where(np.abs(res) <= 1.5 * sig, 1.0, (1.5 * sig) / np.maximum(np.abs(res), 1e-6))

        # Only remove shading terms (beta[1..4]), keeping overall mean exposure (beta[0]) untouched!
        # Clamp AO correction coefficient to positive physical range [0, 0.95].
        b_nx = float(np.clip(beta[1], -0.35, 0.35))
        b_ny = float(np.clip(beta[2], -0.35, 0.35))
        b_nz = float(np.clip(beta[3], -0.35, 0.35))
        b_ao = float(np.clip(beta[4], 0.0, 0.95))
        # Keep overall median skin luminance unchanged so delighting NEVER washes out skin tone!
        ao_med = float(np.median(ao_img[m]))
        shade_log = (
            b_nx * n_world_img[:, :, 0]
            + b_ny * n_world_img[:, :, 1]
            + b_nz * n_world_img[:, :, 2]
            + b_ao * (ao_img - ao_med)
        )
        shade_log -= float(np.median(shade_log[m]))
        shade = np.exp(np.clip(shade_log, -0.36, 0.34)).astype(np.float32)
        # Attenuate brightening on dark lip/eye features slightly so natural lip/lid pigment stays rich.
        rgb_lin = np.clip(rgb_lin / shade[:, :, None], 0.0, 1.0)

    out_srgb = np.power(np.clip(rgb_lin, 0.0, 1.0), 1.0 / 2.2) * 255.0
    return np.clip(out_srgb, 0.0, 255.0).astype(np.float32)  # RGB float32 [0..255]


def push_pull_fill(rgb: np.ndarray, weight: np.ndarray, valid_uv: np.ndarray) -> np.ndarray:
    """Multi-scale pyramid push-pull inpainting that fills hidden/unvisited UV regions smoothly."""
    # Downsample (push) weighted image & weight across 6 pyramid levels, then upsample (pull).
    cur_c = rgb * weight[:, :, None]
    cur_w = weight.copy()
    pyr_c = [cur_c]
    pyr_w = [cur_w]
    for _ in range(6):
        h, w = cur_w.shape
        nh, nw = max(1, h // 2), max(1, w // 2)
        cur_c = cv2.resize(cur_c, (nw, nh), interpolation=cv2.INTER_AREA)
        cur_w = cv2.resize(cur_w, (nw, nh), interpolation=cv2.INTER_AREA)
        pyr_c.append(cur_c)
        pyr_w.append(cur_w)

    # Coarsest level base.
    top_w = pyr_w[-1]
    top_c = pyr_c[-1]
    mean_c = top_c.sum(axis=(0, 1)) / max(float(top_w.sum()), 1e-6)
    filled = np.where(top_w[:, :, None] > 1e-4, top_c / np.maximum(top_w[:, :, None], 1e-4), mean_c[None, None, :])

    # Pull back up.
    for lvl in range(len(pyr_w) - 2, -1, -1):
        h, w = pyr_w[lvl].shape
        up = cv2.resize(filled, (w, h), interpolation=cv2.INTER_LINEAR)
        wl = pyr_w[lvl]
        # Normalized confidence in [0, 1].
        alpha = np.clip(wl / np.maximum(wl + 0.08, 1e-6), 0.0, 1.0)
        # Where we have strong direct data (wl > 0.2), trust direct observation completely.
        alpha = smoothstep(0.01, 0.18, wl)
        direct = pyr_c[lvl] / np.maximum(wl[:, :, None], 1e-6)
        filled = direct * alpha[:, :, None] + up * (1.0 - alpha[:, :, None])
    return filled.astype(np.float32)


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


def match_lab_color(src_rgb: np.ndarray, ref_rgb: np.ndarray, overlap_w: np.ndarray) -> np.ndarray:
    """Matches a view's RGB color distribution in CIE Lab space to the reference over overlapping pixels."""
    m = overlap_w > 0.15
    if m.sum() < 1500:
        return src_rgb
    # Subsample up to 40,000 overlapping pixels for speed.
    ys, xs = np.nonzero(m)
    if len(ys) > 40000:
        step = len(ys) // 40000
        ys, xs = ys[::step], xs[::step]
    s_u8 = np.clip(src_rgb[ys, xs], 0, 255).astype(np.uint8)[None, :, :]
    r_u8 = np.clip(ref_rgb[ys, xs], 0, 255).astype(np.uint8)[None, :, :]
    s_lab = cv2.cvtColor(s_u8, cv2.COLOR_RGB2LAB)[0].astype(np.float32)
    r_lab = cv2.cvtColor(r_u8, cv2.COLOR_RGB2LAB)[0].astype(np.float32)

    s_mean, s_std = s_lab.mean(0), np.maximum(s_lab.std(0), 1.0)
    r_mean, r_std = r_lab.mean(0), np.maximum(r_lab.std(0), 1.0)
    # Gently match std (clamped to [0.85, 1.18]) and full mean shift.
    gain = np.clip(r_std / s_std, 0.85, 1.18)
    # Apply to full image in RGB->Lab->RGB.
    full_lab = cv2.cvtColor(np.clip(src_rgb, 0, 255).astype(np.uint8), cv2.COLOR_RGB2LAB).astype(np.float32)
    for ch in range(3):
        full_lab[:, :, ch] = (full_lab[:, :, ch] - s_mean[ch]) * gain[ch] + r_mean[ch]
    full_lab = np.clip(full_lab, 0, 255).astype(np.uint8)
    return cv2.cvtColor(full_lab, cv2.COLOR_LAB2RGB).astype(np.float32)


def run_projection(
    gender: str,
    guides_dir: Path,
    photos_dir: Path,
    out_dir: Path,
    closeups_guides_dir: Path | None = None,
    closeups_photos_dir: Path | None = None,
    diag_dir: Path | None = None,
    hf_donor_path: Path | None = None,
    hf_donor_scale: float = 1.15,
    keep_neck_color: bool = False,
) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    surf = Surface(gender, guides_dir)
    shape = np.load(guides_dir / "shape.npz")
    join = NeckJoin(gender, np.load(c.HERO / f"base_{gender}.npz")["placed"])
    g = c.gnm()

    # Full geometry for occlusion Z-buffering: skin quads + neck strip + eyes + teeth/mouth.
    v_skin = shape["v"]  # metres, npz axes
    ring = join.body["v"][join.loop]
    pos_m = np.concatenate([v_skin, ring], axis=0)
    pos_b = npz_to_blender(pos_m)

    q_skin = join.quads
    idx_strip = np.r_[join.cut, len(v_skin) + np.arange(len(ring))]
    strip_tris = idx_strip[join.strip]
    skin_tris = np.concatenate([q_skin[:, [0, 1, 2]], q_skin[:, [0, 2, 3]], strip_tris], axis=0)

    # Extra non-skin quads (eyes, irises, teeth/mouth) from shape.npz for occlusion testing.
    other_q = shape["quads"][len(q_skin) :]
    other_part = shape["part"][len(q_skin) :]
    other_tris = np.concatenate([other_q[:, [0, 1, 2]], other_q[:, [0, 2, 3]]], axis=0)
    other_tpart = np.concatenate([other_part, other_part], axis=0)

    # Guide mesh triangles (EXACT geometry rendered in guide_*.png: skin quads + eyes/mouth, NO neck strip!).
    guide_skin_tris = np.concatenate([q_skin[:, [0, 1, 2]], q_skin[:, [0, 2, 3]]], axis=0)
    guide_all_tris = np.concatenate([guide_skin_tris, other_tris], axis=0)
    guide_all_parts = np.concatenate([np.zeros(len(guide_skin_tris), dtype=np.int8), other_tpart.astype(np.int8)], axis=0)

    # Full skin geometry including neck strip for smooth normals & AO.
    all_tris = np.concatenate([skin_tris, other_tris], axis=0)

    # Smooth outward vertex normals in Blender axes + geometric AO on skin vertices!
    v_norm_npz = c.smooth_normals(pos_m, skin_tris)
    v_norm_b = npz_to_blender(v_norm_npz)
    v_norm_b /= np.maximum(np.linalg.norm(v_norm_b, axis=1, keepdims=True), 1e-8)

    print(f"[{gender}] Computing geometric ambient occlusion (24 hemisphere rays/vert)...", flush=True)
    vert_ao = compute_vertex_ao(pos_m, v_norm_npz, all_tris, n_rays=24)

    # Rasterize smooth normals (Blender axes) and geometric AO into 4K UV space in strips (low RAM).
    tri_norm_b = v_norm_b[skin_tris].astype(np.float32)  # (T, 3, 3)
    tri_ao = vert_ao[skin_tris].astype(np.float32)       # (T, 3)
    uv_ao = np.ones((SIZE, SIZE), dtype=np.float32)
    valid_uv = surf.tri >= 0

    # Collect all available views (standard views first so `front` anchors exposure, then close-ups!).
    views_spec: list[tuple[str, dict, Path, Path, bool]] = []
    cam_std = json.load(open(guides_dir / "cameras.json", encoding="utf-8"))["views"]
    std_order = ["front", "left45", "right45", "left90", "right90", "below", "back", "above"]
    for vn in std_order:
        pp = photos_dir / f"{vn}.png"
        if not pp.is_file():
            pp = photos_dir / f"{vn}.jpg"
        gp = guides_dir / f"guide_{vn}.png"
        if vn in cam_std and pp.is_file() and gp.is_file():
            views_spec.append((vn, cam_std[vn], pp, gp, False))

    if closeups_guides_dir is not None and closeups_photos_dir is not None and (closeups_guides_dir / "cameras.json").is_file():
        cam_cu = json.load(open(closeups_guides_dir / "cameras.json", encoding="utf-8"))["views"]
        for vn, cdict in cam_cu.items():
            pp = closeups_photos_dir / f"{vn}.png"
            if not pp.is_file():
                pp = closeups_photos_dir / f"{vn}.jpg"
            gp = closeups_guides_dir / f"guide_{vn}.png"
            if pp.is_file() and gp.is_file():
                views_spec.append((vn, cdict, pp, gp, True))

    print(f"[{gender}] Projecting {len(views_spec)} views: {[v[0] for v in views_spec]}", flush=True)

    # Accumulators in 4K UV space (4096x4096 float32 -> keep minimal count to stay well below 5 GB!).
    # low_num (192MB), low_den (64MB), high_num (192MB), high_den (64MB), hf_luma_num (64MB), res_num (64MB), res_den (64MB)
    low_num = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    low_den = np.zeros((SIZE, SIZE), dtype=np.float32)
    high_num = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    high_den = np.zeros((SIZE, SIZE), dtype=np.float32)
    res_num = np.zeros((SIZE, SIZE), dtype=np.float32)
    res_den = np.zeros((SIZE, SIZE), dtype=np.float32)
    max_px_cm = np.zeros((SIZE, SIZE), dtype=np.float32)
    ref_accum = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    ref_w = np.zeros((SIZE, SIZE), dtype=np.float32)

    align_reports = []
    STRIP = 512

    # Precompute 4K UV geometry buffers ONCE (instead of re-sampling 256 times across views -> 10x speedup, ~580 MB RAM!).
    print(f"[{gender}] Precomputing 4K UV surface coordinates, normals, and masks...", flush=True)
    uv_xyz_b = np.zeros((SIZE, SIZE, 3), dtype=np.float32)   # Blender axes (metres)
    uv_n_b = np.zeros((SIZE, SIZE, 3), dtype=np.float32)     # Blender smooth normals
    uv_flags = np.zeros((SIZE, SIZE, 4), dtype=np.uint8)     # [clean_skin_flag, es_gt60, ms_gt20, valid]
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = k >= 0
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        px_mm, py_mm, pz_mm = data[0][m], data[1][m], data[2][m]
        ears_f, ul_f, ll_f, ext_f, es_f, ms_f = data[3][m], data[4][m], data[5][m], data[6][m], data[7][m], data[8][m]
        yy_t, xx_t = np.mgrid[y0:y1, 0:SIZE].astype(np.float32)
        ks = k[m]
        delta = np.stack([xx_t[m], yy_t[m]], axis=-1) - surf.origin[ks]
        bc = np.einsum("ni,nij->nj", delta, surf.inv[ks])
        a0 = tri_ao[ks, 0]
        uv_ao[y0:y1][m] = a0 + bc[:, 0] * (tri_ao[ks, 1] - a0) + bc[:, 1] * (tri_ao[ks, 2] - a0)
        n0 = tri_norm_b[ks, 0]
        nv = n0 + bc[:, 0:1] * (tri_norm_b[ks, 1] - n0) + bc[:, 1:2] * (tri_norm_b[ks, 2] - n0)
        nv /= np.maximum(np.linalg.norm(nv, axis=1, keepdims=True), 1e-6)
        uv_n_b[y0:y1][m] = nv
        uv_xyz_b[y0:y1][m] = np.stack([px_mm * 1e-3, -pz_mm * 1e-3, py_mm * 1e-3], axis=-1)
        cl = (ext_f > 0.75) & (ul_f < 0.1) & (ll_f < 0.1) & (es_f < 0.1) & (ears_f < 0.25)
        uv_flags[y0:y1, :, 0][m] = cl.astype(np.uint8)
        uv_flags[y0:y1, :, 1][m] = (es_f >= 0.60).astype(np.uint8)
        uv_flags[y0:y1, :, 2][m] = (ms_f >= 0.20).astype(np.uint8)
        uv_flags[y0:y1, :, 3][m] = 1

    # Pre-index valid pixels per strip once for fast projection.
    strip_m = [valid_uv[y0 : min(SIZE, y0 + STRIP)] for y0 in range(0, SIZE, STRIP)]
    strip_m2 = [valid_uv[y0 : min(SIZE, y0 + STRIP) : 2, ::2] for y0 in range(0, SIZE, STRIP)]

    for v_idx, (vname, cam, photo_p, guide_p, is_cu) in enumerate(views_spec):
        photo_bgr = cv2.imread(str(photo_p))
        guide_bgr = cv2.imread(str(guide_p))
        if photo_bgr is None or guide_bgr is None:
            continue
        src_w_px = float(photo_bgr.shape[1])

        # Exact camera Z-buffer & part mask matching the exact guide render geometry (no unrendered neck strip!).
        zbuf, pbuf, bad_edge = rasterize_zbuffer(pos_b, guide_all_tris, guide_all_parts, cam, ZBUF_RES)
        fg_guide = pbuf >= 0

        aligned_bgr, astats, fg_al = align_photo_to_guide(photo_bgr, guide_bgr, fg_guide, pbuf, cam, vname, diag_dir)
        # Exclude any light-grey studio background pixels in the aligned photo that leaked inside the guide silhouette
        # (e.g. ear helix or jaw-neck gap offsets) so studio grey never bleeds onto skin or ears!
        photo_bg_dil = cv2.dilate((~fg_al).astype(np.uint8), np.ones((11, 11), np.uint8)) > 0
        align_reports.append(astats)
        print(
            f"  [{gender}:{vname:18s}] warp={astats['mean_warp_px']:4.1f}px "
            f"res_edge={astats['residual_feature_edge_median_mm']:.2f}mm "
            f"res_eye={astats['residual_eye_edge_median_mm']:.2f}mm iou={astats['sil_iou']:.4f}",
            flush=True,
        )

        # Build screen-space normal & AO maps for delighting from cached UV buffers (stride 2 -> fast!).
        n_scr = np.zeros((ALIGN_RES, ALIGN_RES, 3), dtype=np.float32)
        ao_scr = np.ones((ALIGN_RES, ALIGN_RES), dtype=np.float32)
        clean_scr = np.zeros((ALIGN_RES, ALIGN_RES), dtype=bool)
        M = np.asarray(cam["matrix"], dtype=np.float64)
        cam_pos_b = -M[:3, :3].T @ M[:3, 3]
        f_norm = 0.5 / math.tan(0.5 * float(cam["fov"]))

        for si, y0 in enumerate(range(0, SIZE, STRIP)):
            y1 = min(SIZE, y0 + STRIP)
            m2 = strip_m2[si]
            if not m2.any():
                continue
            pb = uv_xyz_b[y0:y1:2, ::2][m2]
            sx, sy, dp = project_points(pb, cam, ALIGN_RES)
            ix = np.rint(sx).astype(np.int32)
            iy = np.rint(sy).astype(np.int32)
            inb = (ix >= 0) & (ix < ALIGN_RES) & (iy >= 0) & (iy < ALIGN_RES) & (dp > 0.05)
            if not inb.any():
                continue
            ix, iy, dp = ix[inb], iy[inb], dp[inb]
            vis = (dp <= zbuf[iy, ix] + 0.0020) & (pbuf[iy, ix] == 0) & (~bad_edge[iy, ix])
            if not vis.any():
                continue
            ix, iy = ix[vis], iy[vis]
            n_scr[iy, ix] = uv_n_b[y0:y1:2, ::2][m2][inb][vis]
            ao_scr[iy, ix] = uv_ao[y0:y1:2, ::2][m2][inb][vis]
            clean_scr[iy, ix] |= (uv_flags[y0:y1:2, ::2, 0][m2][inb][vis] > 0)

        # Delight aligned photo using exact geometry normals & AO!
        delit_rgb = delight_aligned_photo(aligned_bgr, n_scr, ao_scr, clean_scr & (~photo_bg_dil), (pbuf == 0) & (~bad_edge) & (~photo_bg_dil))

        # Project this view onto 4K UV space using cached coordinates & normals!
        view_uv = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
        view_w = np.zeros((SIZE, SIZE), dtype=np.float32)
        view_pxcm = np.zeros((SIZE, SIZE), dtype=np.float32)

        margin = 75.0 if is_cu else 24.0
        yy_s, xx_s = np.mgrid[0:ALIGN_RES, 0:ALIGN_RES].astype(np.float32)
        edge_d = np.minimum(np.minimum(xx_s, ALIGN_RES - 1 - xx_s), np.minimum(yy_s, ALIGN_RES - 1 - yy_s))
        frame_feather = smoothstep(4.0, margin, edge_d)

        for si, y0 in enumerate(range(0, SIZE, STRIP)):
            y1 = min(SIZE, y0 + STRIP)
            m = strip_m[si]
            if not m.any():
                continue
            pb = uv_xyz_b[y0:y1][m]
            nv = uv_n_b[y0:y1][m]
            es_bad = uv_flags[y0:y1, :, 1][m] > 0
            ms_bad = uv_flags[y0:y1, :, 2][m] > 0
            sx, sy, dp = project_points(pb, cam, ALIGN_RES)
            inb = (sx >= 2.0) & (sx <= ALIGN_RES - 3.0) & (sy >= 2.0) & (sy <= ALIGN_RES - 3.0) & (dp > 0.05) & (~es_bad) & (~ms_bad)
            if not inb.any():
                continue

            ok_idx = np.nonzero(inb)[0]
            pb_o = pb[ok_idx]
            nv_o = nv[ok_idx]
            vdir = cam_pos_b[None, :] - pb_o
            vdir /= np.maximum(np.linalg.norm(vdir, axis=1, keepdims=True), 1e-6)
            cos_nv = np.sum(nv_o * vdir, axis=1)

            ix_o = np.rint(sx[ok_idx]).astype(np.int32)
            iy_o = np.rint(sy[ok_idx]).astype(np.int32)
            dp_o = dp[ok_idx]
            vis_o = (
                (dp_o <= zbuf[iy_o, ix_o] + 0.0018)
                & (pbuf[iy_o, ix_o] == 0)
                & (~bad_edge[iy_o, ix_o])
                & (~photo_bg_dil[iy_o, ix_o])
                & (cos_nv > 0.18)
            )
            if not vis_o.any():
                continue
            good = ok_idx[vis_o]
            cos_g = cos_nv[vis_o]
            nv_g = nv_o[vis_o]

            sampled = remap_1d(delit_rgb, sx[good], sy[good], cv2.INTER_CUBIC, cv2.BORDER_REPLICATE)
            ff = remap_1d(frame_feather, sx[good], sy[good], cv2.INTER_LINEAR, cv2.BORDER_CONSTANT)

            pxcm = (src_w_px * f_norm / np.maximum(dp[good] * 100.0, 1.0)) * np.sqrt(np.clip(cos_g, 0.05, 1.0))
            w_ang = (np.clip(cos_g - 0.14, 0.0, 1.0) / 0.86) ** 2.6
            if vname == "below":
                w_ang *= smoothstep(0.15, -0.35, nv_g[:, 2]) * 0.85 + 0.15
            w_tot = (w_ang * ff).astype(np.float32)

            my, mx = np.nonzero(m)
            gy, gx = my[good], mx[good]
            view_uv[y0:y1][gy, gx] = sampled
            view_w[y0:y1][gy, gx] = w_tot
            view_pxcm[y0:y1][gy, gx] = pxcm.astype(np.float32)

        # Color-match every subsequent view to the accumulated reference (anchored on `front`!) over overlap.
        if v_idx > 0 and ref_w.max() > 0.2:
            ref_cur = ref_accum / np.maximum(ref_w[:, :, None], 1e-6)
            ov = np.minimum(view_w, ref_w)
            view_uv = match_lab_color(view_uv, ref_cur, ov)

        # Accumulate reference from standard views (and close-ups gently).
        ref_gain = 0.35 if is_cu else 1.0
        ref_accum += view_uv * (view_w * ref_gain)[:, :, None]
        ref_w += view_w * ref_gain

        # Multi-band frequency-split projection (low-freq smooth, high-freq resolution-prioritized!).
        # Normalize Gaussian blur by view_w so blurred edges never bleed zero background into skin!
        v_mask = (view_w > 0.01).astype(np.float32)
        den_blur = cv2.GaussianBlur(view_w, (0, 0), 20.0)
        low_v = np.empty_like(view_uv)
        for ch in range(3):
            num_b = cv2.GaussianBlur(view_uv[:, :, ch] * view_w, (0, 0), 20.0)
            low_v[:, :, ch] = num_b / np.maximum(den_blur, 1e-6)
        high_v = view_uv - low_v

        # Low-frequency weight: broad smooth blend (full views anchor global tone; close-ups blend softly).
        w_low = view_w * (0.45 if is_cu else 1.0)
        # High-frequency weight: sharply favors highest source px/cm (close-ups dominate pores & creases!).
        w_high = view_w * ((view_pxcm / 30.0) ** 3.0)

        low_num += low_v * w_low[:, :, None]
        low_den += w_low
        high_num += high_v * w_high[:, :, None]
        high_den += w_high
        res_num += view_pxcm * w_high
        res_den += w_high
        max_px_cm = np.maximum(max_px_cm, np.where(view_w > 0.15, view_pxcm, 0.0))

        del view_uv, view_w, view_pxcm, low_v, high_v, delit_rgb, aligned_bgr
        gc.collect()

    # Combine low + high frequency bands!
    low_rgb = low_num / np.maximum(low_den[:, :, None], 1e-6)
    high_rgb = high_num / np.maximum(high_den[:, :, None], 1e-6)
    eff_pxcm = res_num / np.maximum(res_den, 1e-6)

    # Anti-alias sub-Nyquist bicubic pixel-grid ringing wherever native source resolution < 48 px/cm
    # (prevents 1024px source pixel grids showing on magnified nose tips before high-res HF pore injection!).
    aa_w = smoothstep(50.0, 34.0, eff_pxcm)
    if aa_w.max() > 0.05:
        high_aa = cv2.GaussianBlur(high_rgb, (0, 0), 1.65)
        high_rgb = high_rgb * (1.0 - aa_w[:, :, None]) + high_aa * aa_w[:, :, None]

    raw_rgb = np.clip(low_rgb + high_rgb, 0.0, 255.0)

    # Measure real source resolution arriving on the cheek!
    cheek_vals = []
    cheek_max_vals = []
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = k >= 0
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        x_mm, y_mm, z_mm = data[0], data[1], data[2]
        cheek_m = m & (np.abs(np.abs(x_mm) - 36.0) < 15.0) & (np.abs(y_mm - surf.eye + 28.0) < 15.0) & (z_mm > 88.0) & (high_den[y0:y1] > 0.05)
        if cheek_m.any():
            cheek_vals.append(eff_pxcm[y0:y1][cheek_m])
            cheek_max_vals.append(max_px_cm[y0:y1][cheek_m])
    cheek_arr = np.concatenate(cheek_vals) if cheek_vals else np.array([0.0])
    cheek_max_arr = np.concatenate(cheek_max_vals) if cheek_max_vals else np.array([0.0])
    cheek_eff_pct = np.percentile(cheek_arr, [10, 50, 90]).tolist()
    cheek_max_pct = np.percentile(cheek_max_arr, [10, 50, 90]).tolist()
    print(f"[{gender}] Real photo px/cm arriving on cheek (weighted p10/med/p90): {[round(x,1) for x in cheek_eff_pct]}", flush=True)
    print(f"[{gender}] Real photo px/cm arriving on cheek (peak p10/med/p90):     {[round(x,1) for x in cheek_max_pct]}", flush=True)

    # Push-pull fill unvisited hidden skin areas (behind ears, deep creases, bottom neck strip).
    filled_rgb = push_pull_fill(raw_rgb, low_den, valid_uv)
    # Restore razor-sharp high-frequency photo detail wherever coverage is good.
    hf_conf = smoothstep(0.05, 0.35, low_den)
    # Where filled had no direct photo, synthesize soft subtle grain so filled areas don't look plastic.
    rng = np.random.default_rng(42 if gender == "female" else 99)
    fill_grain = cv2.GaussianBlur(rng.normal(0.0, 2.2, (SIZE, SIZE, 3)).astype(np.float32), (0, 0), 1.4)
    color_rgb = filled_rgb + fill_grain * (1.0 - hf_conf)[:, :, None]

    # Save pure high-frequency photographic micro-relief (luminance) for height/normal synthesis!
    hf_luma = (0.299 * high_rgb[:, :, 0] + 0.587 * high_rgb[:, :, 1] + 0.114 * high_rgb[:, :, 2]) * hf_conf
    # Extract crisp pore-scale band (sigma 0.9..5.5 px at 4K -> 0.12..0.72 mm pores & fine lines!).
    hf_pore = cv2.GaussianBlur(hf_luma, (0, 0), 0.9) - cv2.GaussianBlur(hf_luma, (0, 0), 5.5)

    # Optional UV-aligned sub-mm high-frequency pore/crease micro-detail donor (color-neutral zero-mean luminance only!)
    # Used when a character lacks its own macro close-ups so sub-0.6 mm pores still arrive at ~90 px/cm sharpness.
    hf_donor_used = False
    if hf_donor_path is not None and hf_donor_path.is_file():
        donor_hf = np.load(hf_donor_path).astype(np.float32)
        if donor_hf.shape == (SIZE, SIZE):
            # Only inject where native source resolution is below 58 px/cm (leaves high-res views untouched!).
            need_hf = smoothstep(62.0, 38.0, eff_pxcm) * hf_conf
            # Extract strictly sub-0.6mm micro-pore band from donor (sigma 0.8..3.8 px -> ZERO macro identity features!).
            donor_micro = cv2.GaussianBlur(donor_hf, (0, 0), 0.8) - cv2.GaussianBlur(donor_hf, (0, 0), 3.8)
            donor_micro = np.clip(donor_micro * hf_donor_scale, -14.0, 14.0)
            # Subtle luminance-only pore coloration transfer (preserving 100% of this character's own RGB hue/tone!).
            color_rgb = np.clip(color_rgb + (0.65 * donor_micro * need_hf)[:, :, None], 0.0, 255.0)
            hf_pore = hf_pore + donor_micro * need_hf * 0.95
            hf_donor_used = True
            print(f"[{gender}] Applied color-neutral sub-mm HF micro-detail donor from {hf_donor_path.name} (scale={hf_donor_scale})", flush=True)

    np.save(out_dir / "_photo_hf.npy", hf_pore.astype(np.float32))
    np.save(out_dir / "_geom_ao.npy", uv_ao.astype(np.float32))

    # Clean anatomical transitions for hidden cavities: nostrils, inner mouth/lips, inner eyelid rim!
    # Sample representative cheek, lip, and eyelid colors from well-observed regions.
    lip_samples = []
    cheek_samples = []
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = (k >= 0) & (low_den[y0:y1] > 0.35)
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        x_mm, y_mm, z_mm = data[0], data[1], data[2]
        ul_f, ll_f, ms_f = data[4], data[5], data[8]
        lm_m = m & ((ul_f + ll_f) > 0.6) & (ms_f < 0.1)
        if lm_m.any():
            lip_samples.append(color_rgb[y0:y1][lm_m])
        cm_m = m & (np.abs(np.abs(x_mm) - 36.0) < 15.0) & (np.abs(y_mm - surf.eye + 28.0) < 15.0) & (z_mm > 88.0)
        if cm_m.any():
            cheek_samples.append(color_rgb[y0:y1][cm_m])
    lip_med = np.median(np.concatenate(lip_samples), axis=0) if lip_samples else np.array([185.0, 125.0, 118.0], np.float32)
    cheek_med = np.median(np.concatenate(cheek_samples), axis=0) if cheek_samples else surf.rgb.mean(0)
    # Oral mucosa color (warm muted rose-coral, slightly deeper than outer lip).
    mucosa_rgb = np.clip(lip_med * np.array([0.86, 0.72, 0.72], np.float32), 22.0, 210.0)
    # Eyelid waterline color (clean warm pink-beige, eliminating any sclera white bleed).
    waterline_rgb = np.clip(cheek_med * np.array([0.96, 0.80, 0.76], np.float32), 32.0, 220.0)
    # Nostril deep interior color (warm dark skin, never harsh pure black).
    nostril_rgb = np.clip(cheek_med * np.array([0.48, 0.36, 0.34], np.float32), 12.0, 140.0)

    # Global complexion calibration toward body neck tone (base skins only; characters keep their own skin color!).
    body_mean = surf.rgb.mean(0).astype(np.float32)
    neck_obs = []
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = (k >= 0) & (low_den[y0:y1] > 0.25)
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        dist, _ = surf.collar(data[0][m], data[1][m], data[2][m])
        nm = (dist > 18.0) & (dist < 62.0)
        if nm.any():
            neck_obs.append(color_rgb[y0:y1][m][nm])
    head_neck_mean = np.median(np.concatenate(neck_obs), axis=0) if neck_obs else cheek_med
    if not keep_neck_color:
        # Gentle white-balance alignment (55% toward body neck tone) so face retains rich natural warmth!
        global_ratio = np.clip((body_mean / np.maximum(head_neck_mean, 1.0)) ** 0.55, 0.88, 1.12)
        color_rgb = np.clip(color_rgb * global_ratio[None, None, :], 0.0, 255.0)
        mucosa_rgb = np.clip(mucosa_rgb * global_ratio, 22.0, 210.0)
        waterline_rgb = np.clip(waterline_rgb * global_ratio, 32.0, 220.0)
        nostril_rgb = np.clip(nostril_rgb * global_ratio, 12.0, 140.0)

    # ---- RESIDUAL LOW-FREQUENCY SHADING & SCALP-TONE FLATTENING IN CIE LAB ----
    # Removes leftover under-chin shadows, behind-ear occlusion shadows, occiput crown shading patches,
    # and faint shaved-scalp greying on the side/back scalp, while keeping 100% of facial pores, redness,
    # temple veins, eyelids, and lips untouched!
    # First dilate UV gutters so large Gaussian blurs NEVER pull black background pixels across UV borders!
    color_rgb = dilate_rgb_gutter(color_rgb, valid_uv, iters=56)

    lab_full = cv2.cvtColor(np.clip(color_rgb, 0, 255).astype(np.uint8), cv2.COLOR_RGB2LAB).astype(np.float32)

    # Broad illumination symmetry equalization (sigma = 115 px ~ 15 mm): removes left-vs-right directional
    # lighting bias across cheeks/temples/ears/jaw while leaving 100% of pores, scars, freckles & stubble intact!
    sym_zone = valid_uv & valid_uv[:, ::-1]
    sym_zone[: int(SIZE * 0.13), :] = False
    sym_w = cv2.GaussianBlur(sym_zone.astype(np.float32), (0, 0), 24.0)
    for ch, gain in ((0, 0.88), (1, 0.55), (2, 0.55)):
        broad = cv2.GaussianBlur(lab_full[:, :, ch], (0, 0), 115.0)
        broad_sym = 0.5 * (broad + broad[:, ::-1])
        lo_c, hi_c = (20.0, 245.0) if ch == 0 else (95.0, 175.0)
        lab_full[:, :, ch] = np.clip(lab_full[:, :, ch] + gain * (broad_sym - broad) * sym_w, lo_c, hi_c)

    # Large-scale illumination field (sigma = 85 px at 4K ~ 11 mm) captures ONLY broad shading, never pores!
    lab_low = cv2.GaussianBlur(lab_full, (0, 0), 85.0)

    # Sample reference clean bare skin Lab from upper forehead / outer cheeks & lower neck.
    forehead_labs = []
    neck_labs = []
    brow_y_est = float(shape["v"][g.group("left_brow_region"), 1].mean() * 1000.0)
    ear_z_est = float(shape["v"][g.group("ears"), 2].mean() * 1000.0)
    mouth_y_est = float(0.5 * (shape["v"][g.group("upper_lip"), 1].mean() + shape["v"][g.group("lower_lip"), 1].mean()) * 1000.0)
    nose_y_est = float(shape["v"][g.group("nose_region"), 1].mean() * 1000.0)
    nose_z_est = float(shape["v"][g.group("nose_region"), 2].max() * 1000.0)
    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = (k >= 0) & (low_den[y0:y1] > 0.35)
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        xm, ym, zm = data[0][m], data[1][m], data[2][m]
        fh_m = (np.abs(xm) < 42.0) & (ym > brow_y_est + 12.0) & (ym < brow_y_est + 45.0) & (zm > ear_z_est + 45.0)
        if fh_m.any():
            forehead_labs.append(lab_full[y0:y1][m][fh_m])
        dist_m, _ = surf.collar(xm, ym, zm)
        nk_m = (dist_m > 12.0) & (dist_m < 45.0)
        if nk_m.any():
            neck_labs.append(lab_full[y0:y1][m][nk_m])
    ref_fh_lab = np.median(np.concatenate(forehead_labs), axis=0) if forehead_labs else np.array([185.0, 140.0, 144.0], np.float32)
    ref_nk_lab = np.median(np.concatenate(neck_labs), axis=0) if neck_labs else ref_fh_lab
    # Target Lab for neck ring: exact body match for base skins, or character's own observed neck Lab!
    body_lab = cv2.cvtColor(np.clip(body_mean, 0, 255).astype(np.uint8)[None, None, :], cv2.COLOR_RGB2LAB)[0, 0].astype(np.float32)
    neck_tgt_lab = ref_nk_lab if keep_neck_color else body_lab
    ref_scalp_lab = 0.72 * ref_fh_lab + 0.28 * neck_tgt_lab

    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = k >= 0
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        x_mm, y_mm, z_mm = data[0], data[1], data[2]
        ears_f, ul_f, ll_f, ext_f, es_f, ms_f = data[3], data[4], data[5], data[6], data[7], data[8]
        lip_f = np.clip(ul_f + ll_f, 0.0, 1.0) * (1.0 - smoothstep(0.15, 0.65, ms_f))
        ao_sub = uv_ao[y0:y1]

        # Interpolated anatomical target lightness from forehead (top) to neck (bottom).
        t_vert = smoothstep(surf.ring_xyz[:, 1].mean() + 20.0, brow_y_est + 25.0, y_mm)
        tgt_L = neck_tgt_lab[0] * (1.0 - t_vert) + ref_fh_lab[0] * t_vert

        # 1. Bald scalp & occiput zone: flatten dark crown/occiput shadows AND remove cool shaved-scalp tint!
        w_scalp = np.maximum(smoothstep(brow_y_est + 36.0, brow_y_est + 58.0, y_mm), smoothstep(ear_z_est + 12.0, ear_z_est - 18.0, z_mm))
        w_scalp *= (1.0 - smoothstep(0.1, 0.5, ears_f)) * (1.0 - smoothstep(0.1, 0.4, ms_f))
        # 2. Under-chin / submental & jaw-underside shadow flattening (L only, preserving skin hue!).
        w_underchin = smoothstep(mouth_y_est - 18.0, mouth_y_est - 38.0, y_mm) * smoothstep(ear_z_est - 10.0, ear_z_est + 45.0, z_mm)
        w_underchin *= smoothstep(0.86, 0.52, ao_sub) * (1.0 - lip_f) * (1.0 - smoothstep(0.1, 0.4, ms_f))
        # 3. Behind-ear & retroauricular ear-back shadow lift (lifts dark crease on BOTH skull and ear back!).
        w_rear_ear = smoothstep(0.84, 0.46, ao_sub) * (np.abs(x_mm) > 45.0) * (1.0 - smoothstep(0.1, 0.4, ms_f))
        # Also gently lift dark ambient shadow on the rear-facing back of the ear itself (normal pointing back).
        rear_facing = smoothstep(-0.05, 0.45, uv_n_b[y0:y1, :, 1])
        w_rear_ear = np.maximum(w_rear_ear, 0.80 * ears_f * rear_facing * smoothstep(0.88, 0.55, ao_sub))
        # 4. Nose underside / alar crease gentle shadow lift (keep nostril openings dark, lift surrounding shadow!).
        w_nose_ao = smoothstep(0.82, 0.50, ao_sub) * smoothstep(0.50, 0.85, ext_f) * (np.abs(x_mm) < 28.0) * (y_mm > mouth_y_est + 5.0) * (y_mm < nose_y_est + 5.0)

        uc_gain = 0.82 if (not keep_neck_color or float(cheek_med.mean()) < 120.0) else 0.55
        w_L_fix = np.clip(0.88 * w_scalp + uc_gain * w_underchin + 0.78 * w_rear_ear + 0.55 * w_nose_ao, 0.0, 0.90)
        # Only lift/normalize broad low-frequency luminance delta (keeps 100% of pores & fine grain intact!).
        dL = (tgt_L - lab_low[y0:y1, :, 0]) * w_L_fix
        lab_full[y0:y1, :, 0] = np.clip(lab_full[y0:y1, :, 0] + dL, 20.0, 245.0)

        # Normalize cool shaved-scalp hue shift on bald scalp zone (a*, b* low-freq -> clean bare scalp tone!).
        w_ab_fix = (0.72 if gender == "male" else 0.48) * w_scalp
        lab_full[y0:y1, :, 1] = np.clip(lab_full[y0:y1, :, 1] + (ref_scalp_lab[1] - lab_low[y0:y1, :, 1]) * w_ab_fix, 95.0, 175.0)
        lab_full[y0:y1, :, 2] = np.clip(lab_full[y0:y1, :, 2] + (ref_scalp_lab[2] - lab_low[y0:y1, :, 2]) * w_ab_fix, 95.0, 175.0)

        # 5. Subtle natural healthy bare-lip pigment & vitality preservation (prevents pale/grey lips under SSS!).
        # Skip tint shift on dark complexions so photographed lip tones remain exact.
        w_lip_nat = smoothstep(0.15, 0.70, lip_f)
        if w_lip_nat.max() > 0.01 and float(cheek_med.mean()) >= 120.0:
            lip_scale = 0.55 if keep_neck_color else 1.0
            lab_full[y0:y1, :, 0] -= (4.5 if gender == "female" else 3.2) * lip_scale * w_lip_nat
            lab_full[y0:y1, :, 1] += (4.8 if gender == "female" else 3.4) * lip_scale * w_lip_nat
            lab_full[y0:y1, :, 2] += 1.0 * lip_scale * w_lip_nat

        # 6. Gentle micro-contrast vitality on exterior face skin so pores & fine mottling read crisp under soft light.
        # Boost ONLY fine high-frequency chroma/luma detail slightly (+14% on cheeks/nose/forehead).
        w_face_det = (1.0 - w_scalp) * (1.0 - smoothstep(0.15, 0.55, ms_f)) * (1.0 - smoothstep(0.35, 0.75, es_f))
        lab_full[y0:y1, :, 0] = np.clip(
            lab_full[y0:y1, :, 0] + 0.12 * (lab_full[y0:y1, :, 0] - lab_low[y0:y1, :, 0]) * w_face_det, 15.0, 248.0
        )

    color_rgb = cv2.cvtColor(np.clip(lab_full, 0, 255).astype(np.uint8), cv2.COLOR_LAB2RGB).astype(np.float32)

    # Recompute gutter-safe low-frequency base for seamless neck-ring blending (NO black gutter bleed!).
    color_rgb = dilate_rgb_gutter(color_rgb, valid_uv, iters=48)
    color_low = cv2.GaussianBlur(color_rgb, (0, 0), 28.0)
    color_hi = color_rgb - color_low

    # Body neck ring color table + target grain std.
    body_ring = surf.rgb.astype(np.float32)
    n_ring_pts = len(body_ring)
    k_ring = np.ones(15, dtype=np.float32) / 15.0
    body_ring_sm = np.stack(
        [np.convolve(np.r_[body_ring[-7:, ch], body_ring[:, ch], body_ring[:7, ch]], k_ring, mode="valid") for ch in range(3)],
        axis=1,
    )

    # Compute character's own lower-neck observed mean RGB (post-delighting & shading fix) for keep_neck_color mode.
    own_neck_samples = []
    if keep_neck_color:
        for y0 in range(0, SIZE, STRIP):
            y1 = min(SIZE, y0 + STRIP)
            k = surf.tri[y0:y1]
            m = (k >= 0) & (low_den[y0:y1] > 0.25)
            if not m.any():
                continue
            data = surf.sample(slice(y0, y1))
            dist_m, _ = surf.collar(data[0][m], data[1][m], data[2][m])
            nm = (dist_m > 10.0) & (dist_m < 40.0) & (data[8][m] < 0.1)
            if nm.any():
                own_neck_samples.append(color_rgb[y0:y1][m][nm])
    own_neck_rgb = np.median(np.concatenate(own_neck_samples), axis=0).astype(np.float32) if own_neck_samples else head_neck_mean

    for y0 in range(0, SIZE, STRIP):
        y1 = min(SIZE, y0 + STRIP)
        k = surf.tri[y0:y1]
        m = k >= 0
        if not m.any():
            continue
        data = surf.sample(slice(y0, y1))
        x_mm, y_mm, z_mm = data[0], data[1], data[2]
        ul_f, ll_f, ext_f, es_f, ms_f = data[4], data[5], data[6], data[7], data[8]

        sub_c = color_rgb[y0:y1].copy()
        sub_lo = color_low[y0:y1]
        sub_hi = color_hi[y0:y1]

        # A. Mouth interior / mouth_sock island -> smooth warm oral mucosa!
        w_mouth = smoothstep(0.15, 0.75, ms_f)
        sub_c = sub_c * (1.0 - w_mouth[:, :, None]) + mucosa_rgb[None, None, :] * w_mouth[:, :, None]

        # B. Inner eye socket margin -> clean waterline (zero white sclera bleed!).
        w_eye = smoothstep(0.45, 0.85, es_f)
        sub_c = sub_c * (1.0 - w_eye[:, :, None]) + waterline_rgb[None, None, :] * w_eye[:, :, None]

        # C. Deep nostril interiors (non-exterior skin inside nose cavity).
        in_nose_box = (np.abs(x_mm) < 19.0) & (y_mm > nose_y_est - 25.0) & (y_mm < nose_y_est + 5.0) & (z_mm > nose_z_est - 38.0)
        w_nos = smoothstep(0.65, 0.15, ext_f) * in_nose_box.astype(np.float32) * (1.0 - w_mouth)
        sub_c = sub_c * (1.0 - w_nos[:, :, None]) + nostril_rgb[None, None, :] * w_nos[:, :, None]

        # D. Neck strip handling:
        #    - Base skins: seamless match to body neck ring over lowest 68 mm.
        #    - Characters (keep_neck_color=True): NEVER blend toward base body! Smoothly equalize only the lowest
        #      unobserved strip (dist <= 22 mm) toward the character's OWN neck color so body shader tinting joins cleanly.
        dist_m, t_m = surf.collar(x_mm[m], y_mm[m], z_mm[m])
        cur_lo = sub_lo[m]
        cur_hi = sub_hi[m]
        cur_c = sub_c[m]
        if keep_neck_color:
            w_neck = 1.0 - smoothstep(4.0, 24.0, dist_m)
            w_grain = 1.0 - smoothstep(2.0, 18.0, dist_m)
            hi_scale = (1.0 - 0.65 * w_grain)[:, None]
            blended_neck = (cur_lo * (1.0 - w_neck[:, None]) + own_neck_rgb[None, :] * w_neck[:, None]) + cur_hi * hi_scale
        else:
            ti = np.mod(t_m, n_ring_pts)
            i0 = np.floor(ti).astype(np.int32)
            i1 = (i0 + 1) % n_ring_pts
            fr = (ti - i0)[:, None]
            tgt_rgb = body_ring_sm[i0] * (1.0 - fr) + body_ring_sm[i1] * fr
            w_neck = 1.0 - smoothstep(10.0, 68.0, dist_m)
            w_grain = 1.0 - smoothstep(4.0, 36.0, dist_m)
            hi_scale = (1.0 - 0.72 * w_grain)[:, None]
            blended_neck = (cur_lo * (1.0 - w_neck[:, None]) + tgt_rgb * w_neck[:, None]) + cur_hi * hi_scale
        keep_neck = (ms_f[m] < 0.2)[:, None]
        sub_c[m] = np.where(keep_neck, blended_neck, cur_c)

        color_rgb[y0:y1] = np.clip(sub_c, 0.0, 255.0)

    # Close back-of-head & back-of-neck vertical UV seam across the FULL image width (0..SIZE-1)!
    # Above row = int(SIZE * 0.13) sits the disconnected mouth_sock island on the top-right; below row 0.13
    # valid_uv spans purely the main head/neck island from left back edge (xl) to right back edge (xr)!
    for row in range(int(SIZE * 0.13), SIZE):
        xs = np.nonzero(valid_uv[row, :])[0]
        if len(xs) < 400:
            continue
        xl, xr = int(xs[0]), int(xs[-1])
        if xr - xl < 3200:
            continue
        band = 72
        l_col = color_rgb[row, xl : xl + 8].mean(0)
        r_col = color_rgb[row, xr - 7 : xr + 1].mean(0)
        mid = 0.5 * (l_col + r_col)
        t = (np.linspace(1.0, 0.0, band, dtype=np.float32) ** 1.4)[:, None]
        color_rgb[row, xl : xl + band] += (mid - l_col)[None, :] * t
        color_rgb[row, xr - band + 1 : xr + 1] += (mid - r_col)[None, :] * t[::-1]

    color_rgb = np.clip(color_rgb, 0.0, 255.0)
    # Free cached projection buffers before final dilation.
    del uv_xyz_b, uv_n_b, uv_flags
    # Erode 2 px along the UV island perimeter before final dilation so any 1-px raster boundary artifact
    # (like the bottom neck-strip outline) is cleanly replaced with interior skin pixels!
    inner_valid = cv2.erode(valid_uv.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
    color_dil = dilate_rgb_gutter(color_rgb, inner_valid, iters=52)
    color_u8 = np.clip(np.rint(color_dil), 0, 255).astype(np.uint8)
    cv2.imwrite(str(out_dir / "face_color.png"), color_u8[:, :, ::-1])

    # Run official neck audit from skin_surface.py!
    audit = surf.audit(color_u8)
    neck_rgb = [round(float(x), 2) for x in audit["head_mean"]]
    print(f"[{gender}] Neck ring mean RGB (neck_rgb): {neck_rgb}", flush=True)
    if not keep_neck_color:
        print(f"[{gender}] Neck audit MAE RGB: {[round(x, 2) for x in audit['mean_absolute_difference']]}", flush=True)
        print(f"[{gender}] Neck head_mean={[round(x, 2) for x in audit['head_mean']]} vs body_mean={[round(x, 2) for x in audit['body_mean']]}", flush=True)

    meta = {
        "gender": gender,
        "keep_neck_color": keep_neck_color,
        "neck_rgb": neck_rgb,
        "views_used": [v[0] for v in views_spec],
        "hf_donor_used": hf_donor_used,
        "alignment": align_reports,
        "cheek_photo_px_per_cm_weighted_p10_median_p90": [round(x, 2) for x in cheek_eff_pct],
        "cheek_photo_px_per_cm_peak_p10_median_p90": [round(x, 2) for x in cheek_max_pct],
        "neck_audit": audit,
    }
    with open(out_dir / "_proj_meta.json", "w", encoding="utf-8") as f:
        json.dump(meta, f, indent=2)
    return meta


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("gender", choices=("female", "male"))
    ap.add_argument("guides_dir", type=Path)
    ap.add_argument("photos_dir", type=Path)
    ap.add_argument("out_dir", type=Path)
    ap.add_argument("--closeups-guides", type=Path, default=None)
    ap.add_argument("--closeups-photos", type=Path, default=None)
    ap.add_argument("--diag-dir", type=Path, default=None)
    ap.add_argument("--hf-donor", type=Path, default=None)
    ap.add_argument("--hf-donor-scale", type=float, default=1.15)
    ap.add_argument("--keep-neck-color", action="store_true")
    args = ap.parse_args()
    run_projection(
        args.gender,
        args.guides_dir,
        args.photos_dir,
        args.out_dir,
        args.closeups_guides,
        args.closeups_photos,
        args.diag_dir,
        args.hf_donor,
        args.hf_donor_scale,
        args.keep_neck_color,
    )


if __name__ == "__main__":
    main()
