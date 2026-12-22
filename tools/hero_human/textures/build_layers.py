"""Builds the 14 customization masks (2048x2048 8-bit PNG) for a hero head in GNM UV layout.

Usage:
  python build_layers.py <gender> <guides_dir> <out_layers_dir> [--seed N]

Symmetric masks (mirrored across u=0.5 on the main skin island):
  redness, blush, lipstick, eyeshadow, eyeliner, eye_socket_dark,
  scalp_hair, wrinkles_forehead, wrinkles_eyes, wrinkles_mouth
Asymmetric (non-mirrored) masks:
  freckles, moles, stubble, scar_brow
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
from neck import NeckJoin  # noqa: E402

LSIZE = 2048


def uv_to_px(uv: np.ndarray, size: int = LSIZE) -> np.ndarray:
    return uv * np.array([size, -size], dtype=np.float64) + np.array([-0.5, size - 0.5], dtype=np.float64)


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def fbm_2d(h: int, w: int, octaves: list[tuple[float, float]], rng: np.random.Generator) -> np.ndarray:
    """Fast multi-scale band-limited 2D value noise in [0, 1]."""
    acc = np.zeros((h, w), dtype=np.float32)
    wsum = 0.0
    for scale, weight in octaves:
        gh = max(2, int(round(h / scale)))
        gw = max(2, int(round(w / scale)))
        grid = rng.random((gh, gw), dtype=np.float32)
        up = cv2.resize(grid, (w, h), interpolation=cv2.INTER_CUBIC)
        acc += weight * up
        wsum += weight
    return np.clip(acc / max(wsum, 1e-6), 0.0, 1.0)


def dilate_gutter(img: np.ndarray, valid: np.ndarray, iters: int = 24) -> np.ndarray:
    """Dilates valid UV pixels outward into empty gutters so mipmaps stay clean."""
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


def rasterize_fields(gender: str, guides_dir: Path):
    """Rasterizes 3D mm coordinates and GNM region flags at 2048x2048."""
    shape = np.load(guides_dir / "shape.npz")
    join = NeckJoin(gender, np.load(c.HERO / f"base_{gender}.npz")["placed"])
    g = c.gnm()
    q = join.quads
    uv = shape["uvs"][: len(q)]
    v = shape["v"] * 1000.0  # mm: +X left, +Y up, +Z forward
    ring = join.body["v"][join.loop] * 1000.0

    idx = np.r_[join.cut, len(v) + np.arange(len(ring))]
    strip = idx[join.strip]
    tris = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]], strip])
    xy = uv_to_px(np.concatenate([uv[:, [0, 1, 2]], uv[:, [0, 2, 3]], join.strip_uv]), LSIZE)

    inv = np.linalg.inv(xy[:, 1:] - xy[:, :1]).astype(np.float32)
    origin = xy[:, 0].astype(np.float32)
    pos = np.concatenate([v, ring])

    tri_img = np.full((LSIZE, LSIZE), -1, dtype=np.int32)
    for k, poly in enumerate(np.int32(np.rint(xy * 16))):
        cv2.fillConvexPoly(tri_img, poly, k, shift=4)
    valid = tri_img >= 0

    group_names = (
        "ears",
        "upper_lip",
        "lower_lip",
        "skin_exterior",
        "eye_sockets",
        "mouth_sock",
        "nose_region",
        "forehead_region",
        "chin_region",
        "left_cheek_region",
        "right_cheek_region",
        "left_zygomatic_region",
        "right_zygomatic_region",
        "left_orbital_region",
        "right_orbital_region",
        "left_infraorbital_region",
        "right_infraorbital_region",
        "left_brow_region",
        "right_brow_region",
        "middle_brow_region",
        "left_temple_region",
        "right_temple_region",
        "left_parotid_region",
        "right_parotid_region",
    )
    n_ring = len(ring)
    flags = [np.r_[g.group(name).astype(np.float32), np.zeros(n_ring, np.float32)] for name in group_names]
    vert_data = np.column_stack([pos.astype(np.float32), *flags])

    # Interpolate in row chunks to keep RAM tiny.
    n_ch = vert_data.shape[1]
    out = np.zeros((n_ch, LSIZE, LSIZE), dtype=np.float32)
    tri_data = vert_data[tris]  # (nt, 3, n_ch)
    for y0 in range(0, LSIZE, 256):
        y1 = min(LSIZE, y0 + 256)
        k = tri_img[y0:y1]
        m = k >= 0
        if not m.any():
            continue
        yy, xx = np.mgrid[y0:y1, 0:LSIZE].astype(np.float32)
        ks = k[m]
        delta = np.stack([xx[m], yy[m]], axis=-1) - origin[ks]
        bc = np.einsum("ni,nij->nj", delta, inv[ks])
        a0 = tri_data[ks, 0]
        a1 = tri_data[ks, 1] - a0
        a2 = tri_data[ks, 2] - a0
        vals = a0 + bc[:, 0:1] * a1 + bc[:, 1:2] * a2
        out[:, y0:y1][:, m] = vals.T

    fields = {"x": out[0], "y": out[1], "z": out[2], "valid": valid}
    for i, name in enumerate(group_names):
        fields[name] = out[3 + i]

    # Exact landmark points in 3D mm and 2048 UV space.
    v_uv = {}
    for quad, quv in zip(q, uv):
        for vi, t in zip(quad, quv):
            if vi not in v_uv and t[0] < 0.85:
                v_uv[int(vi)] = t

    lash_l_ids = [566, 605, 1274, 1275, 1276, 1156, 1157, 1158, 1159, 1160, 1171, 1168, 1167, 1293, 1294, 1297]
    lash_l_uv = np.array([uv_to_px(v_uv[i], LSIZE) for i in lash_l_ids], dtype=np.float64)
    lash_l_3d = v[lash_l_ids]

    landmarks = {
        "eye_y": float(v[g.group("eyes"), 1].mean()),
        "eye_l": v[g.group("left_eye")].mean(0),
        "eye_r": v[g.group("right_eye")].mean(0),
        "nose_tip": v[g.group("nose_region")][np.argmax(v[g.group("nose_region"), 2])],
        "nose_c": v[g.group("nose_region")].mean(0),
        "mouth_y": float(0.5 * (v[g.group("upper_lip"), 1].mean() + v[g.group("lower_lip"), 1].mean())),
        "mouth_z": float(v[g.group("upper_lip"), 2].max()),
        "lip_w": float(v[g.group("upper_lip"), 0].max()),
        "chin": v[g.group("chin_region")].mean(0),
        "chin_y": float(v[g.group("chin_region"), 1].min()),
        "brow_y": float(v[g.group("left_brow_region"), 1].mean()),
        "forehead_top": float(v[g.group("forehead_region"), 1].max()),
        "head_top": float(v[g.group("skin"), 1].max()),
        "ear_l": v[g.group("ears") & g.group("left")].mean(0),
        "neck_y": float(ring[:, 1].mean()),
        "lash_l_uv": lash_l_uv,
        "lash_l_3d": lash_l_3d,
        "ring_c": ring.mean(0),
    }

    # Precompute pixel-to-mm scale (approx) across UV using spatial gradients of (x,y,z).
    gx_x = cv2.Sobel(fields["x"], cv2.CV_32F, 1, 0, ksize=3) / 8.0
    gy_x = cv2.Sobel(fields["x"], cv2.CV_32F, 0, 1, ksize=3) / 8.0
    gx_y = cv2.Sobel(fields["y"], cv2.CV_32F, 1, 0, ksize=3) / 8.0
    gy_y = cv2.Sobel(fields["y"], cv2.CV_32F, 0, 1, ksize=3) / 8.0
    gx_z = cv2.Sobel(fields["z"], cv2.CV_32F, 1, 0, ksize=3) / 8.0
    gy_z = cv2.Sobel(fields["z"], cv2.CV_32F, 0, 1, ksize=3) / 8.0
    du_mm = np.sqrt(gx_x**2 + gx_y**2 + gx_z**2)
    dv_mm = np.sqrt(gy_x**2 + gy_y**2 + gy_z**2)
    fields["mm_per_px"] = np.clip(0.5 * (du_mm + dv_mm), 0.04, 1.5)
    fields["tx"] = np.stack([gx_x, gx_y, gx_z], axis=-1) / np.maximum(du_mm[..., None], 1e-4)
    fields["ty"] = np.stack([gy_x, gy_y, gy_z], axis=-1) / np.maximum(dv_mm[..., None], 1e-4)

    return fields, landmarks


def symmetrize_main_island(mask: np.ndarray, main_island: np.ndarray) -> np.ndarray:
    """Enforces exact mirror symmetry across u=0.5 on the main head/face UV island."""
    flipped = mask[:, ::-1]
    both = main_island & main_island[:, ::-1]
    out = mask.copy()
    out[both] = 0.5 * (mask[both] + flipped[both])
    out[~main_island] = 0.0
    return out


def build_all_layers(gender: str, guides_dir: Path, out_dir: Path, seed: int | None = None) -> dict[str, dict]:
    out_dir.mkdir(parents=True, exist_ok=True)
    if seed is None:
        seed = 104729 if gender == "female" else 224737
    rng = np.random.default_rng(seed)

    f, lm = rasterize_fields(gender, guides_dir)
    valid = f["valid"]
    yy, xx = np.mgrid[0:LSIZE, 0:LSIZE].astype(np.float32)
    u = (xx + 0.5) / LSIZE
    v_uv = 1.0 - (yy + 0.5) / LSIZE

    # Exclude ONLY the actual disconnected mouth_sock UV island (top-right corner where mouth_sock > 0.05),
    # never cutting into the top-right scalp UV lobe!
    mouth_island = (cv2.dilate(((f["mouth_sock"] > 0.05) & (u > 0.84) & (v_uv > 0.88)).astype(np.uint8), np.ones((7, 7), np.uint8)) > 0)
    main_island = valid & ~mouth_island

    x = f["x"]
    ax = np.abs(x)
    y = f["y"]
    z = f["z"]

    eye_y = lm["eye_y"]
    eye_x = abs(float(lm["eye_l"][0]))
    eye_z = float(lm["eye_l"][2])
    nose_tip = lm["nose_tip"]
    mouth_y = lm["mouth_y"]
    mouth_z = lm["mouth_z"]
    lip_w = lm["lip_w"]
    chin_y = lm["chin_y"]
    brow_y = lm["brow_y"]
    head_top = lm["head_top"]
    ear_l = lm["ear_l"]
    neck_y = lm["neck_y"]

    # Clean interior eye-opening and interior mouth-opening cutouts.
    eye_open_cut = smoothstep(0.35, 0.85, f["eye_sockets"])
    not_eye = 1.0 - eye_open_cut
    lip_raw = np.clip(f["upper_lip"] + f["lower_lip"], 0.0, 1.0) * main_island
    not_lip = 1.0 - smoothstep(0.15, 0.65, lip_raw)
    ext_skin = smoothstep(0.3, 0.8, f["skin_exterior"]) * main_island
    above_neck = smoothstep(neck_y + 4.0, neck_y + 28.0, y)

    # Helpful shared 3D coordinates relative to key anchors (in mm).
    dy_eye = y - eye_y
    dy_mouth = y - mouth_y
    dx_eye = ax - eye_x

    stats: dict[str, dict] = {}

    def save_mask(name: str, arr: np.ndarray, symmetric: bool) -> None:
        m = np.clip(arr, 0.0, 1.0).astype(np.float32)
        if symmetric:
            m = symmetrize_main_island(m, main_island)
        else:
            m[~main_island] = 0.0
        # Dilate into empty UV gutters for clean mipmapping, while keeping mouth_island 0.
        m_dil = dilate_gutter(m, valid, iters=20)
        m_dil[mouth_island] = 0.0
        u8 = np.clip(np.rint(m_dil * 255.0), 0, 255).astype(np.uint8)
        cv2.imwrite(str(out_dir / f"{name}.png"), u8)
        # Check mirror diff on main island for QA logging.
        both = main_island & main_island[:, ::-1]
        sym_diff = float(np.abs(m[both] - m[:, ::-1][both]).mean())
        stats[name] = {
            "symmetric_expected": symmetric,
            "mirror_mae": round(sym_diff, 5),
            "coverage_pct": round(float((m[main_island] > 0.05).mean() * 100.0), 2),
            "max": int(u8.max()),
        }

    # ------------------------------------------------------------------
    # 1. LIPSTICK (symmetric, exact lip vermilion with soft inner edge)
    # ------------------------------------------------------------------
    # Compute distance inward toward mouth opening / mouth_sock so the inner lip edge fades smoothly.
    lip_bin = (lip_raw > 0.25) & main_island
    # Outer vermilion border is crisp; inner mouth slit lies along the central crease where upper meets lower
    # and recesses in Z / approaches mouth_sock.
    # Identify the inner lip slit: texels in lip_raw close to the inner mouth edge (low z or touching mouth_sock).
    lip_inner_edge = ((f["mouth_sock"] > 0.05) | ((lip_raw > 0.2) & (z < mouth_z - 14.0))) & main_island
    # Also find the inner boundary of the lip island where upper_lip and lower_lip meet inside the mouth.
    # Specifically, along the mouth opening, `skin_exterior` transitions or z drops sharply inward.
    lip_exterior = smoothstep(0.15, 0.65, lip_raw)
    # Crisp outer contour via slight anti-aliased blur (1.2 px), then soften ONLY the inner recess.
    lip_outer = cv2.GaussianBlur(lip_exterior, (0, 0), 1.4)
    lip_outer = smoothstep(0.22, 0.72, lip_outer)
    # Inner fade: compute where mouth slit dives inside (recessed relative to outer vermilion curve).
    # For each column u inside lip width, the outer vermilion sits forward in z; inner edge recesses backward.
    # Use smoothstep on Z relative to the local lip-corner-curved Z surface!
    z_curve = mouth_z - 0.0115 * (ax**2)  # natural dental-arch curvature across mouth width
    inner_recess = smoothstep(z_curve - 7.5, z_curve - 2.2, z)
    # Also soften immediately around the wet mouth seam (within ~1.6 mm of the horizontal lip parting line).
    seam_dist_y = np.abs(y - (mouth_y - 1.2 + 0.002 * (ax**2)))
    seam_soft = 0.65 + 0.35 * smoothstep(0.0, 2.2, seam_dist_y)
    # Fade smoothly near mouth corners where vermilion tapers.
    corner_taper = smoothstep(lip_w + 1.5, lip_w - 4.5, ax)
    lipstick = lip_outer * (0.20 + 0.80 * inner_recess) * seam_soft * (0.35 + 0.65 * corner_taper)
    lipstick *= 1.0 - smoothstep(0.02, 0.25, cv2.GaussianBlur(lip_inner_edge.astype(np.float32), (0, 0), 8.0))
    lipstick = cv2.GaussianBlur(lipstick, (0, 0), 0.9)
    save_mask("lipstick", lipstick, symmetric=True)

    # ------------------------------------------------------------------
    # 2. EYELINER (symmetric, clean crisp upper lash line + short wing)
    # ------------------------------------------------------------------
    eyeliner_l = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    pts_uv = lm["lash_l_uv"].copy()  # ordered from inner canthus (low u) to outer canthus (high u)
    # Sort strictly by u ascending so inner -> outer is guaranteed.
    order = np.argsort(pts_uv[:, 0])
    pts_uv = pts_uv[order]
    # Add refined short wing extending smoothly past the outer canthus, gently lifting upward (lower y in image).
    p_end = pts_uv[-1]
    p_prev = pts_uv[-3]
    tangent = p_end - p_prev
    tangent = tangent / max(np.linalg.norm(tangent), 1e-6)
    # Wing rises gently upward (-y in image space, +u outward).
    wing_dir = np.array([0.88, -0.47], dtype=np.float64)
    wing_len_px = 26.0  # ~4.5 mm short refined classic wing at 2048 UV
    wing_pts = np.array(
        [
            p_end + wing_dir * (wing_len_px * 0.33) + np.array([0.0, 0.8]),
            p_end + wing_dir * (wing_len_px * 0.68) + np.array([0.0, 0.3]),
            p_end + wing_dir * wing_len_px,
        ],
        dtype=np.float64,
    )
    # Slightly offset the lash line 1.2 px upward onto the visible exterior upper lid margin so it sits
    # cleanly on skin right above the lash roots without falling inside the eyeball socket.
    lid_curve = pts_uv.copy()
    lid_curve[:, 1] -= 1.8
    full_curve = np.vstack([lid_curve, wing_pts])

    # Densify with cubic Catmull-Rom / quadratic spline sampling and compute exact signed distance field.
    t_orig = np.linspace(0.0, 1.0, len(full_curve))
    t_dense = np.linspace(0.0, 1.0, 320)
    cx = np.interp(t_dense, t_orig, full_curve[:, 0])
    cy = np.interp(t_dense, t_orig, full_curve[:, 1])
    # Smooth polyline gently.
    k_sm = np.array([0.15, 0.2, 0.3, 0.2, 0.15])
    cx[2:-2] = np.convolve(cx, k_sm, mode="valid")
    cy[2:-2] = np.convolve(cy, k_sm, mode="valid")

    # Compute distance to variable-width stroke in a local bounding box around left eye.
    x0 = max(0, int(cx.min() - 40))
    x1 = min(LSIZE, int(cx.max() + 40))
    y0 = max(0, int(cy.min() - 40))
    y1 = min(LSIZE, int(cy.max() + 40))
    # Width profile in pixels: thin at inner corner (2.0 px), fuller at outer 2/3 lid (5.5 px), crisp taper at wing tip (0.8 px).
    t_wing_start = (len(lid_curve) - 1) / (len(full_curve) - 1)
    width = np.where(
        t_dense <= t_wing_start,
        2.0 + 3.6 * np.sin(np.clip(t_dense / t_wing_start, 0.0, 1.0) * 0.68 * np.pi) ** 1.1,
        5.2 * (1.0 - np.clip((t_dense - t_wing_start) / max(1.0 - t_wing_start, 1e-5), 0.0, 1.0)) ** 1.25 + 0.5,
    )
    # Render stroke by taking smooth max over dense segments.
    gx = xx[y0:y1, x0:x1]
    gy = yy[y0:y1, x0:x1]
    sub = np.zeros_like(gx)
    for i in range(len(cx) - 1):
        ax0, ay0 = cx[i], cy[i]
        bx0, by0 = cx[i + 1], cy[i + 1]
        dx_, dy_ = bx0 - ax0, by0 - ay0
        seg2 = max(dx_ * dx_ + dy_ * dy_, 1e-6)
        proj = np.clip(((gx - ax0) * dx_ + (gy - ay0) * dy_) / seg2, 0.0, 1.0)
        d = np.sqrt((gx - (ax0 + proj * dx_)) ** 2 + (gy - (ay0 + proj * dy_)) ** 2)
        r = 0.5 * (width[i] + width[i + 1])
        val = 1.0 - smoothstep(r - 1.1, r + 1.1, d)
        sub = np.maximum(sub, val)
    eyeliner_l[y0:y1, x0:x1] = sub
    # Keep eyeliner cleanly out of the eyeball interior socket.
    eyeliner_l *= 1.0 - smoothstep(0.55, 0.92, f["eye_sockets"])
    # Mirror cleanly to both eyes!
    eyeliner = np.maximum(eyeliner_l, eyeliner_l[:, ::-1])
    save_mask("eyeliner", eyeliner, symmetric=True)

    # ------------------------------------------------------------------
    # 3. EYESHADOW (symmetric: upper mobile lid + orbital crease + soft outer wing)
    # ------------------------------------------------------------------
    # Distance above upper eye arch in 3D mm.
    eye_arch_y = eye_y + 4.5 - 0.015 * ((ax - eye_x) ** 2)
    upper_lid_band = np.exp(-0.5 * ((ax - (eye_x + 2.5)) / 14.5) ** 2) * np.exp(
        -0.5 * ((y - (eye_arch_y + 4.0)) / 5.8) ** 2
    )
    outer_wing = np.exp(-0.5 * ((ax - (eye_x + 12.5)) / 9.5) ** 2) * np.exp(
        -0.5 * ((y - (eye_y + 6.5)) / 6.2) ** 2
    )
    lower_whisper = 0.32 * np.exp(-0.5 * ((ax - (eye_x + 5.5)) / 11.0) ** 2) * np.exp(
        -0.5 * ((y - (eye_y - 7.0)) / 2.6) ** 2
    )
    eyeshadow = np.clip(1.05 * upper_lid_band + 0.55 * outer_wing + lower_whisper, 0.0, 1.0)
    # Keep strictly on front face and outside inner eye socket, tapering softly below brow.
    eyeshadow *= smoothstep(eye_z - 16.0, eye_z - 2.0, z)
    eyeshadow *= smoothstep(brow_y + 5.0, brow_y - 4.0, y)
    eyeshadow *= not_eye
    eyeshadow = cv2.GaussianBlur(eyeshadow, (0, 0), 3.0)
    save_mask("eyeshadow", eyeshadow, symmetric=True)

    # ------------------------------------------------------------------
    # 4. EYE_SOCKET_DARK (symmetric: tear trough + orbital crease shadow)
    # ------------------------------------------------------------------
    tear_trough = np.exp(-0.5 * ((ax - (eye_x - 3.0)) / 15.0) ** 2) * np.exp(
        -0.5 * ((y - (eye_y - 10.5)) / 5.5) ** 2
    )
    inner_corner = np.exp(-0.5 * ((ax - (eye_x - 14.0)) / 6.5) ** 2) * np.exp(
        -0.5 * ((y - (eye_y - 1.5)) / 5.5) ** 2
    )
    upper_crease = 0.72 * np.exp(-0.5 * ((ax - eye_x) / 14.5) ** 2) * np.exp(
        -0.5 * ((y - (eye_y + 7.5)) / 4.2) ** 2
    )
    eye_socket_dark = np.clip(0.85 * tear_trough + 0.55 * inner_corner + upper_crease, 0.0, 1.0)
    eye_socket_dark *= smoothstep(eye_z - 18.0, eye_z - 4.0, z)
    eye_socket_dark *= 1.0 - 0.65 * eye_open_cut
    eye_socket_dark = cv2.GaussianBlur(eye_socket_dark, (0, 0), 4.0)
    save_mask("eye_socket_dark", eye_socket_dark, symmetric=True)

    # ------------------------------------------------------------------
    # 5. REDNESS (symmetric: nose wings/tip, inner cheeks, chin, ears + capillary noise)
    # ------------------------------------------------------------------
    cap_noise = fbm_2d(LSIZE, LSIZE, [(96, 0.45), (32, 0.35), (10, 0.20)], rng)
    cap_noise = 0.5 * (cap_noise + cap_noise[:, ::-1])
    nose_red = np.exp(-0.5 * (ax / 15.5) ** 2) * np.exp(-0.5 * ((y - (nose_tip[1] + 2.0)) / 13.0) ** 2) * smoothstep(
        nose_tip[2] - 32.0, nose_tip[2] - 12.0, z
    )
    malar_red = np.exp(-0.5 * ((ax - 35.0) / 22.0) ** 2) * np.exp(-0.5 * ((y - (eye_y - 26.0)) / 18.0) ** 2) * smoothstep(
        eye_z - 35.0, eye_z - 8.0, z
    )
    chin_red = 0.55 * np.exp(-0.5 * (ax / 18.0) ** 2) * np.exp(-0.5 * ((y - (chin_y + 11.0)) / 12.0) ** 2) * smoothstep(
        mouth_z - 30.0, mouth_z - 10.0, z
    )
    ear_red = 0.72 * cv2.GaussianBlur(f["ears"], (0, 0), 8.0)
    forehead_red = 0.22 * np.exp(-0.5 * (ax / 36.0) ** 2) * np.exp(-0.5 * ((y - (brow_y + 16.0)) / 18.0) ** 2) * smoothstep(
        eye_z - 30.0, eye_z - 5.0, z
    )
    redness = np.clip(0.92 * nose_red + 0.75 * malar_red + chin_red + ear_red + forehead_red, 0.0, 1.0)
    redness *= (0.72 + 0.48 * cap_noise) * not_eye * not_lip * above_neck
    redness = np.clip(cv2.GaussianBlur(redness, (0, 0), 3.0), 0.0, 1.0)
    save_mask("redness", redness, symmetric=True)

    # ------------------------------------------------------------------
    # 6. BLUSH (symmetric: cosmetic cheek sweep along zygomatic arch)
    # ------------------------------------------------------------------
    # Rotated elliptical sweep from cheek apple (ax=37, y=eye_y-27) up toward outer temple (ax=58, y=eye_y-14).
    u_b = (ax - 44.0) * 0.88 + (y - (eye_y - 22.0)) * 0.47
    v_b = -(ax - 44.0) * 0.47 + (y - (eye_y - 22.0)) * 0.88
    blush = np.exp(-0.5 * (u_b / 24.0) ** 2 - 0.5 * (v_b / 13.5) ** 2)
    blush *= smoothstep(14.0, 26.0, ax) * smoothstep(eye_z - 42.0, eye_z - 15.0, z)
    blush *= not_eye * not_lip * (1.0 - smoothstep(0.2, 0.7, f["ears"]))
    blush = cv2.GaussianBlur(blush, (0, 0), 6.0)
    save_mask("blush", blush, symmetric=True)

    # ------------------------------------------------------------------
    # 7. FRECKLES (ASYMMETRIC / NOT MIRRORED)
    # ------------------------------------------------------------------
    # Zone probability map (nose bridge, cheeks, upper temples, sparse forehead/chin).
    freck_zone = (
        1.00 * np.exp(-0.5 * (ax / 48.0) ** 2) * np.exp(-0.5 * ((y - (eye_y - 22.0)) / 18.0) ** 2)
        + 0.85 * np.exp(-0.5 * (ax / 14.0) ** 2) * np.exp(-0.5 * ((y - (eye_y - 10.0)) / 14.0) ** 2)
        + 0.30 * np.exp(-0.5 * (ax / 52.0) ** 2) * np.exp(-0.5 * ((y - (brow_y + 18.0)) / 18.0) ** 2)
        + 0.22 * np.exp(-0.5 * (ax / 24.0) ** 2) * np.exp(-0.5 * ((y - (chin_y + 12.0)) / 14.0) ** 2)
    )
    freck_zone = np.clip(freck_zone, 0.0, 1.0) * smoothstep(eye_z - 55.0, eye_z - 15.0, z) * not_eye * not_lip * above_neck
    # Scatter organic non-mirrored freckles in UV space, scaled to true mm radii (0.5..1.8 mm).
    freckles = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    cand_y, cand_x = np.nonzero((freck_zone > 0.08) & main_island)
    probs = freck_zone[cand_y, cand_x].astype(np.float64)
    probs /= probs.sum()
    n_frecks = 620 if gender == "female" else 480
    picks = rng.choice(len(cand_y), size=n_frecks, replace=False, p=probs)
    mm_px = f["mm_per_px"]
    for idx_p in picks:
        py = int(cand_y[idx_p])
        px = int(cand_x[idx_p])
        # Physical radius 0.45..1.65 mm (skewed toward smaller delicate freckles).
        r_mm = float(0.45 + 1.20 * (rng.random() ** 2.0))
        r_px = max(1.3, r_mm / max(float(mm_px[py, px]), 0.06))
        strength = float(0.32 + 0.68 * (rng.random() ** 0.9)) * float(0.45 + 0.55 * freck_zone[py, px])
        # Slight organic elliptical eccentricity & rotation.
        aspect = float(rng.uniform(0.75, 1.35))
        ang = float(rng.uniform(0, np.pi))
        rad_box = int(np.ceil(r_px * 2.2)) + 2
        y0, y1 = max(0, py - rad_box), min(LSIZE, py + rad_box + 1)
        x0, x1 = max(0, px - rad_box), min(LSIZE, px + rad_box + 1)
        dy_ = (yy[y0:y1, x0:x1] - py)
        dx_ = (xx[y0:y1, x0:x1] - px)
        ca, sa = np.cos(ang), np.sin(ang)
        rx_ = (dx_ * ca + dy_ * sa) / (r_px * aspect)
        ry_ = (-dx_ * sa + dy_ * ca) / r_px
        spot = strength * np.exp(-1.5 * (rx_**2 + ry_**2) ** 1.15)
        freckles[y0:y1, x0:x1] = np.maximum(freckles[y0:y1, x0:x1], spot)
    freckles *= not_eye * not_lip * main_island
    save_mask("freckles", freckles, symmetric=False)

    # ------------------------------------------------------------------
    # 8. MOLES (ASYMMETRIC / NOT MIRRORED — 13 realistic small nevi)
    # ------------------------------------------------------------------
    moles = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    # Place natural, asymmetric 3D target locations (offset from landmarks in mm, never mirrored!).
    if gender == "female":
        mole_specs = [
            (36.0, eye_y - 24.0, 1.05, 0.95),   # left cheek beauty mark
            (-48.0, eye_y - 38.0, 0.85, 0.82),  # right lower cheek
            (-26.0, brow_y + 24.0, 0.90, 0.78), # right forehead
            (18.0, mouth_y - 16.0, 0.75, 0.88), # left chin/jaw
            (54.0, eye_y + 4.0, 0.95, 0.80),    # left temple
            (-58.0, eye_y - 62.0, 1.10, 0.85),  # right jaw angle
            (34.0, neck_y + 38.0, 1.15, 0.90),  # left side neck
            (-22.0, neck_y + 28.0, 0.85, 0.72), # right front neck
            (62.0, eye_y - 22.0, 0.80, 0.75),   # left outer cheek
            (-14.0, eye_y - 16.0, 0.65, 0.68),  # right inner cheek
            (41.0, brow_y + 32.0, 0.80, 0.70),  # left upper forehead
            (-42.0, neck_y + 52.0, 0.95, 0.76), # right upper neck
        ]
    else:
        mole_specs = [
            (-38.0, eye_y - 29.0, 1.15, 0.95),  # right cheek
            (46.0, eye_y - 44.0, 0.95, 0.85),   # left lower cheek
            (29.0, brow_y + 21.0, 1.00, 0.82),  # left forehead
            (-19.0, mouth_y - 18.0, 0.80, 0.88),# right chin
            (-55.0, eye_y + 6.0, 1.05, 0.84),   # right temple
            (56.0, eye_y - 65.0, 1.15, 0.80),   # left jawline
            (-36.0, neck_y + 42.0, 1.20, 0.90), # right side neck
            (24.0, neck_y + 30.0, 0.90, 0.75),  # left front neck
            (-60.0, eye_y - 18.0, 0.85, 0.74),  # right outer cheek
            (15.0, eye_y - 19.0, 0.70, 0.70),   # left inner cheek
            (-35.0, brow_y + 34.0, 0.85, 0.72), # right upper forehead
            (48.0, neck_y + 55.0, 1.00, 0.78),  # left upper neck
        ]
    # Keep front-facing hemisphere for facial moles (z > ring_c[2]).
    front_face = main_island & (z > lm["ring_c"][2] - 10.0) & (f["ears"] < 0.2) & (f["eye_sockets"] < 0.2) & (lip_raw < 0.2)
    for mx, my, r_mm, strength in mole_specs:
        d2 = (x - mx) ** 2 + (y - my) ** 2
        d2[~front_face] = 1e9
        flat_i = int(np.argmin(d2))
        py, px = divmod(flat_i, LSIZE)
        if d2[py, px] > 64.0:
            continue
        r_px = max(2.2, r_mm / max(float(mm_px[py, px]), 0.06))
        rad_box = int(np.ceil(r_px * 2.5)) + 3
        y0, y1 = max(0, py - rad_box), min(LSIZE, py + rad_box + 1)
        x0, x1 = max(0, px - rad_box), min(LSIZE, px + rad_box + 1)
        dist = np.sqrt((xx[y0:y1, x0:x1] - px) ** 2 + (yy[y0:y1, x0:x1] - py) ** 2)
        # Crisp flat-topped nevus core with tight soft biological edge.
        spot = strength * (1.0 - smoothstep(r_px * 0.55, r_px * 1.25, dist))
        moles[y0:y1, x0:x1] = np.maximum(moles[y0:y1, x0:x1], spot)
    save_mask("moles", moles, symmetric=False)

    # ------------------------------------------------------------------
    # 9. STUBBLE (ASYMMETRIC / NOT MIRRORED — dense single-hair male beard zone)
    # ------------------------------------------------------------------
    # Realistic cheekline: curves smoothly from sideburn/tragus (~ear_l.y) down across mid-cheek toward mouth corner.
    cheekline_y = (
        (mouth_y + 11.0)
        + 0.36 * np.clip(ax - 22.0, 0.0, 60.0)
        + 0.0045 * np.clip(ax - 35.0, 0.0, 50.0) ** 2
    )
    # Mustache upper border sits just below nose base.
    mustache_top = nose_tip[1] - 6.5
    upper_border = np.where(ax < 25.0, mustache_top - 0.14 * ax, cheekline_y)
    # Blend smoothly across ax = 20..30 mm.
    w_stache = smoothstep(28.0, 18.0, ax)
    beard_top = w_stache * mustache_top + (1.0 - w_stache) * cheekline_y
    below_top = smoothstep(beard_top + 7.5, beard_top - 4.5, y)

    # Rear boundary: front of ears down behind jaw angle to side neck.
    rear_z = ear_l[2] + 10.0 + 0.15 * np.maximum(mouth_y - y, 0.0)
    in_front_of_ear = smoothstep(rear_z - 10.0, rear_z + 10.0, z)

    # Lower neckline: follows natural Adam's-apple / submental neckline well above the body seam.
    neckline_y = neck_y + 34.0 + 0.18 * ax
    above_neckline = smoothstep(neckline_y - 12.0, neckline_y + 12.0, y)

    # Natural bare patches below mouth corners (leaving clean soul-patch under lower lip center!).
    bare_under_corner = 1.0 - 0.78 * np.exp(-0.5 * ((ax - 15.0) / 7.5) ** 2) * np.exp(
        -0.5 * ((y - (mouth_y - 13.5)) / 6.5) ** 2
    )
    # Tight lip cutout so hairs stop right at vermilion border.
    lip_dil = cv2.GaussianBlur((lip_raw > 0.18).astype(np.float32), (0, 0), 4.0)
    outside_lips = 1.0 - smoothstep(0.08, 0.38, lip_dil)
    # Nostril/nose cutout.
    nose_cut = 1.0 - smoothstep(0.15, 0.65, cv2.GaussianBlur(f["nose_region"], (0, 0), 4.0))

    beard_density = below_top * in_front_of_ear * above_neckline * bare_under_corner * outside_lips * nose_cut
    beard_density *= (1.0 - smoothstep(0.1, 0.5, f["ears"])) * main_island
    # Slight natural density increase on chin/mustache, softer on upper cheek edge.
    beard_density *= 0.78 + 0.22 * np.exp(-0.5 * (ax / 32.0) ** 2) * np.exp(-0.5 * ((y - (mouth_y - 18.0)) / 30.0) ** 2)
    # Add slight asymmetric patchiness.
    patch_noise = fbm_2d(LSIZE, LSIZE, [(64, 0.5), (24, 0.5)], rng)
    beard_density = np.clip(beard_density * (0.82 + 0.28 * patch_noise), 0.0, 1.0)

    # Draw ~28,000 crisp individual short directional stubble hairs (NOT mirrored!).
    stubble = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    sy_idx, sx_idx = np.nonzero(beard_density > 0.06)
    p_hair = beard_density[sy_idx, sx_idx].astype(np.float64)
    p_hair /= p_hair.sum()
    n_hairs = 32000
    chosen = rng.choice(len(sy_idx), size=n_hairs, replace=True, p=p_hair)
    tx_arr, ty_arr = f["tx"], f["ty"]
    for ci in chosen:
        py = int(sy_idx[ci])
        px = int(sx_idx[ci])
        dens = float(beard_density[py, px])
        # Anatomical 3D growth direction (unit vector in Y-up +Z-fwd +X-left):
        # Downward (-Y) with slight outward sweep along cheeks/jaw and slight swirl on lower neck.
        hx = float(x[py, px])
        hy = float(y[py, px])
        dir3 = np.array(
            [
                np.sign(hx) * (0.22 if abs(hx) > 15.0 else 0.12) + rng.normal(0, 0.12),
                -0.94 + rng.normal(0, 0.08),
                -0.18 if hy < mouth_y - 25.0 else 0.08,
            ],
            dtype=np.float32,
        )
        # Project 3D growth direction into UV pixel step (du_px, dv_px).
        du_dir = float(np.dot(dir3, tx_arr[py, px]))
        dv_dir = float(np.dot(dir3, ty_arr[py, px]))
        norm2 = max(np.hypot(du_dir, dv_dir), 1e-4)
        du_dir /= norm2
        dv_dir /= norm2
        # Hair physical length 0.65..1.35 mm -> pixels.
        len_mm = float(rng.uniform(0.65, 1.35)) * (0.75 + 0.35 * dens)
        len_px = max(1.8, min(8.0, len_mm / max(float(mm_px[py, px]), 0.07)))
        x_end = int(round(px + du_dir * len_px))
        y_end = int(round(py + dv_dir * len_px))
        intensity = float(rng.uniform(0.55, 1.0)) * (0.45 + 0.55 * dens)
        cv2.line(stubble, (px, py), (x_end, y_end), intensity, thickness=1, lineType=cv2.LINE_AA)
    # Add tiny root-follicle shadow base (very faint) so dense areas read naturally at distance too.
    follicle_base = 0.16 * beard_density * (0.5 + 0.5 * fbm_2d(LSIZE, LSIZE, [(8, 0.6), (3, 0.4)], rng))
    stubble = np.clip(np.maximum(stubble, follicle_base), 0.0, 1.0)
    save_mask("stubble", stubble, symmetric=False)

    # ------------------------------------------------------------------
    # 10. SCALP_HAIR (symmetric natural hairline + fine shaved buzzed follicles)
    # ------------------------------------------------------------------
    # Natural hairline curve across forehead, temples, sideburn tabs, behind ears, and nape!
    # Angle around head center in X-Z plane (0 = front midline, pi/2 = side, pi = back midline).
    cx_h = 0.0
    cz_h = float(ear_l[2]) + 15.0
    ang_h = np.arctan2(ax, z - cz_h)  # [0, pi], symmetric in ax!
    # Front hairline height: gentle arch at forehead top, subtle temporal recession around ax=45..62,
    # sweeping down into temporal peak and sideburn tab in front of ear, curving above/behind ear to nape.
    front_h = brow_y + (50.0 if gender == "female" else 54.0)
    # Smooth hairline height as a function of azimuth angle ang_h in [0, pi]:
    # 0.00 (center forehead): front_h
    # 0.35 (outer forehead): front_h - 4 (female) or +2 (male mild recession)
    # 0.70 (temple): front_h - 14
    # 1.08 (sideburn tab in front of ear): ear_l.y + 4
    # 1.48 (above ear): ear_l.y + 30
    # 1.95 (behind ear mastoid): ear_l.y - 26
    # 2.55 (nape side): neck_y + 48
    # 3.14 (nape center): neck_y + 52
    knots_a = np.array([0.0, 0.32, 0.62, 0.92, 1.15, 1.45, 1.85, 2.30, 2.75, np.pi], dtype=np.float32)
    if gender == "female":
        knots_y = np.array(
            [
                front_h,
                front_h - 2.0,
                front_h - 11.0,
                eye_y + 18.0,
                ear_l[1] + 5.0,
                ear_l[1] + 29.0,
                ear_l[1] - 22.0,
                neck_y + 56.0,
                neck_y + 52.0,
                neck_y + 54.0,
            ],
            dtype=np.float32,
        )
    else:
        knots_y = np.array(
            [
                front_h,
                front_h + 3.0,
                front_h - 5.0,
                eye_y + 16.0,
                ear_l[1] - 6.0,
                ear_l[1] + 28.0,
                ear_l[1] - 25.0,
                neck_y + 52.0,
                neck_y + 46.0,
                neck_y + 48.0,
            ],
            dtype=np.float32,
        )
    hairline_y = np.interp(ang_h, knots_a, knots_y).astype(np.float32)
    # Add fine organic hairline waviness (symmetric so scalp_hair stays symmetric).
    wave_n = fbm_2d(LSIZE, LSIZE, [(48, 0.55), (16, 0.30), (6, 0.15)], rng)
    wave_n = 0.5 * (wave_n + wave_n[:, ::-1])
    hairline_y += (wave_n - 0.5) * 7.0

    scalp_zone = smoothstep(hairline_y - 3.5, hairline_y + 9.0, y)
    # Exclude ears completely (with soft margin around ear root).
    ear_cut = 1.0 - smoothstep(0.05, 0.45, cv2.GaussianBlur(f["ears"], (0, 0), 7.0))
    scalp_zone *= ear_cut * main_island

    # Render crisp, natural short shaved hair follicles inside scalp_zone (symmetric!).
    # Combine very fine follicle dots (~1.4-2.2 px at 2048 = ~0.25mm hair stubble) with subtle scalp shadow base.
    fol_fine = fbm_2d(LSIZE, LSIZE, [(2.0, 0.55), (1.1, 0.45)], rng)
    fol_med = fbm_2d(LSIZE, LSIZE, [(7.0, 0.6), (3.5, 0.4)], rng)
    fol_fine = 0.5 * (fol_fine + fol_fine[:, ::-1])
    fol_med = 0.5 * (fol_med + fol_med[:, ::-1])
    fol_dots = smoothstep(0.36, 0.72, fol_fine) * (0.75 + 0.25 * fol_med)
    # Feathered soft hairline transition with crisp individual short hairs right at the hairline fringe.
    scalp_hair = scalp_zone * (0.64 + 0.36 * fol_dots)
    edge_band = scalp_zone * (1.0 - scalp_zone) * 4.0
    scalp_hair = np.clip(scalp_hair * (1.0 - 0.35 * edge_band) + 0.42 * edge_band * fol_dots, 0.0, 1.0)
    save_mask("scalp_hair", scalp_hair, symmetric=True)

    # ------------------------------------------------------------------
    # 11. WRINKLES_FOREHEAD (symmetric: smooth C1 horizontal frontalis lines + glabellar 11s)
    # ------------------------------------------------------------------
    wf_noise = fbm_2d(LSIZE, LSIZE, [(96, 0.65), (32, 0.35)], rng)
    wf_noise = 0.5 * (wf_noise + wf_noise[:, ::-1])
    # Smooth C1 horizontal frontalis arch across midline (slight gentle downward curve at temples, ZERO center cusp!).
    y_arch = y - brow_y + 0.0014 * (ax**2) + (wf_noise - 0.5) * 1.8
    wf = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    # 4 natural horizontal frontalis expression lines spaced ~8.5 mm apart.
    line_ys = [12.5, 21.0, 29.5, 38.0]
    line_ws = [0.82, 1.00, 0.90, 0.62]
    line_spans = [40.0, 46.0, 43.0, 34.0]
    for ly, lw, lspan in zip(line_ys, line_ws, line_spans):
        # Smooth double-bell gentle brow-lift wave (C1 symmetric across ax=0!).
        wave = 1.4 * (1.0 - np.exp(-0.5 * (ax / 18.0) ** 2)) * np.exp(-0.5 * (ax / 44.0) ** 2)
        d = np.abs(y_arch - (ly + wave))
        span_w = np.exp(-0.5 * (ax / lspan) ** 2.4)
        crease = lw * np.exp(-0.5 * (d / 0.95) ** 2) * span_w
        wf = np.maximum(wf, crease)
    # Vertical glabellar "11" frown lines between inner brows (at ax ~ 7.5 mm, gently curved).
    glab_d = np.abs(ax - (7.5 + 0.06 * np.maximum(y - brow_y, 0.0) + (wf_noise - 0.5) * 0.9))
    glab = 0.72 * np.exp(-0.5 * (glab_d / 1.05) ** 2) * np.exp(-0.5 * ((y - (brow_y + 2.5)) / 8.5) ** 2)
    wf = np.maximum(wf, glab)
    wf *= smoothstep(eye_z - 35.0, eye_z - 8.0, z) * smoothstep(brow_y - 5.0, brow_y + 3.0, y) * (1.0 - scalp_zone)
    save_mask("wrinkles_forehead", wf, symmetric=True)

    # ------------------------------------------------------------------
    # 12. WRINKLES_EYES (symmetric: soft-origin radial crow's feet + lower eyelid creases)
    # ------------------------------------------------------------------
    we_noise = fbm_2d(LSIZE, LSIZE, [(48, 0.6), (16, 0.4)], rng)
    we_noise = 0.5 * (we_noise + we_noise[:, ::-1])
    oc_x = float(lm["lash_l_3d"][-1, 0])
    oc_y = float(lm["lash_l_3d"][-1, 1])
    oc_z = float(lm["lash_l_3d"][-1, 2])
    rx = ax - oc_x
    ry = y - oc_y
    rad = np.sqrt(rx**2 + ry**2)
    ang = np.arctan2(ry, np.maximum(rx, 1e-3))

    we = np.zeros((LSIZE, LSIZE), dtype=np.float32)
    # 4 natural radiating crow's-feet creases starting smoothly outside outer canthus (no bright pinch!).
    for target_deg, length_mm, strength in [(25.0, 18.0, 0.72), (3.0, 22.0, 0.95), (-18.0, 21.0, 0.90), (-38.0, 16.0, 0.65)]:
        ta = np.radians(target_deg)
        curved_ang = ta + 0.011 * rad * np.sign(target_deg - 2.0) + (we_noise - 0.5) * 0.07
        d_perp = np.abs(np.sin(ang - curved_ang)) * rad
        along = smoothstep(2.5, 7.5, rad) * smoothstep(length_mm, length_mm * 0.35, rad) * smoothstep(0.5, 4.5, rx)
        we = np.maximum(we, strength * np.exp(-0.5 * (d_perp / 0.80) ** 2) * along)

    # 2 fine concentric under-eye creases strictly beneath each eye (ZERO bleed onto nose bridge!).
    for offset_y, strength in [(-7.5, 0.68), (-11.2, 0.48)]:
        lid_c = eye_y + offset_y + 0.014 * ((ax - eye_x) ** 2) + (we_noise - 0.5) * 0.8
        d_low = np.abs(y - lid_c)
        span = (
            np.exp(-0.5 * ((ax - (eye_x + 1.5)) / 10.5) ** 2)
            * smoothstep(eye_x - 13.0, eye_x - 6.0, ax)
            * smoothstep(oc_x + 6.0, oc_x - 2.0, ax)
        )
        we = np.maximum(we, strength * np.exp(-0.5 * (d_low / 0.80) ** 2) * span)

    we *= smoothstep(oc_z - 25.0, oc_z - 5.0, z) * not_eye
    save_mask("wrinkles_eyes", we, symmetric=True)

    # ------------------------------------------------------------------
    # 13. WRINKLES_MOUTH (symmetric: smooth tapered nasolabial folds + marionette + soft chin)
    # ------------------------------------------------------------------
    wm_noise = fbm_2d(LSIZE, LSIZE, [(56, 0.6), (20, 0.4)], rng)
    wm_noise = 0.5 * (wm_noise + wm_noise[:, ::-1])
    y_nl_top = nose_tip[1] - 4.0
    y_nl_bot = mouth_y - 11.0
    t_nl = np.clip((y_nl_top - y) / max(y_nl_top - y_nl_bot, 10.0), 0.0, 1.25)
    nl_x = 16.5 + (lip_w + 10.0 - 16.5) * (t_nl**0.72) + (wm_noise - 0.5) * 1.4
    d_nl = np.abs(ax - nl_x)
    # Smooth tapered fade at both alar top and lower cheek bottom (no flat top cap!).
    nl_span = smoothstep(y_nl_top + 4.0, y_nl_top - 9.0, y) * smoothstep(y_nl_bot - 10.0, y_nl_bot + 7.0, y)
    nl_fold = 0.92 * np.exp(-0.5 * (d_nl / 1.85) ** 2) * nl_span

    # Marionette lines curving downward from mouth corners toward chin sides.
    t_mar = np.clip((mouth_y - 1.5 - y) / 27.0, 0.0, 1.2)
    mar_x = (lip_w + 1.8) + 4.2 * t_mar + (wm_noise - 0.5) * 1.1
    d_mar = np.abs(ax - mar_x)
    mar_span = smoothstep(mouth_y + 1.0, mouth_y - 6.0, y) * smoothstep(chin_y + 5.0, chin_y + 17.0, y)
    mar_line = 0.62 * np.exp(-0.5 * (d_mar / 1.55) ** 2) * mar_span

    # Subtle curved mentolabial (chin) crease below lower lip.
    ml_y = mouth_y - 16.0 - 0.010 * (ax**2) + (wm_noise - 0.5) * 0.9
    ml_line = 0.42 * np.exp(-0.5 * ((y - ml_y) / 1.75) ** 2) * np.exp(-0.5 * (ax / 11.5) ** 2)

    wm = np.maximum.reduce([nl_fold, mar_line, ml_line])
    wm *= smoothstep(mouth_z - 35.0, mouth_z - 12.0, z) * not_lip
    save_mask("wrinkles_mouth", wm, symmetric=True)

    # ------------------------------------------------------------------
    # 14. SCAR_BROW (ASYMMETRIC / NOT MIRRORED — healed diagonal brow scar on left side)
    # ------------------------------------------------------------------
    sc_noise = fbm_2d(LSIZE, LSIZE, [(32, 0.6), (10, 0.4)], rng)
    # Diagonal line crossing the left brow ridge (x > 0): centered at (x = eye_x + 4, y = brow_y + 2),
    # angled ~22 degrees off vertical, length ~23 mm, organic slight curve and tapered ends.
    sx0 = eye_x + 4.0
    sy0 = brow_y + 3.0
    ang_s = np.radians(22.0)
    dx_s = x - sx0
    dy_s = y - sy0
    along_s = dx_s * np.sin(ang_s) + dy_s * np.cos(ang_s)
    perp_s = dx_s * np.cos(ang_s) - dy_s * np.sin(ang_s)
    # Gentle organic wiggle along the scar path.
    wiggle = 1.1 * np.sin(along_s * 0.22) + (sc_noise - 0.5) * 1.2
    half_len = 11.5
    # Taper width smoothly toward both ends.
    taper = np.clip(1.0 - (along_s / half_len) ** 2, 0.0, 1.0) ** 0.75
    width_mm = (0.35 + 1.05 * taper) * (0.85 + 0.30 * sc_noise)
    scar = np.exp(-0.5 * ((perp_s - wiggle) / np.maximum(width_mm, 0.15)) ** 2) * smoothstep(
        half_len + 1.5, half_len - 3.5, np.abs(along_s)
    )
    scar *= smoothstep(0.0, 8.0, x) * smoothstep(eye_z - 22.0, eye_z - 5.0, z) * not_eye
    save_mask("scar_brow", scar, symmetric=False)

    return stats


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("gender", choices=("female", "male"))
    ap.add_argument("guides_dir", type=Path)
    ap.add_argument("out_dir", type=Path)
    ap.add_argument("--seed", type=int, default=None)
    args = ap.parse_args()
    stats = build_all_layers(args.gender, args.guides_dir, args.out_dir, args.seed)
    for k, v in stats.items():
        print(f"  layer {k:20s}: sym={v['symmetric_expected']} mirror_mae={v['mirror_mae']:.5f} cov={v['coverage_pct']:5.1f}% max={v['max']}", flush=True)


if __name__ == "__main__":
    main()
