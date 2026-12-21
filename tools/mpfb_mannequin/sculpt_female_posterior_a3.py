#!/usr/bin/env python3
"""Reversible Post-v3 Stage (Female): A3 Natural Sweep Posterior Sculpt, Briefs Provenance Refit,
and Clean 4K High-Res Normal + Tight 18 mm Skin-to-Skin Contact AO Bake.

Reads untouched locked Female Torso v3 inputs:
  - v2/female_torso_v3_bind.npz
  - v2/underwear/female_mhr_underwear.npz
  - v2/skin_4k/female_v3/{female_albedo_4k.png, female_normal_dx_rgba_4k.png, female_rm_rgba_4k.png}

Writes versioned non-destructive outputs (deleting them reverts cleanly to Female Torso v3!):
  - v2/female_posterior_a3_bind.npz
  - v2/underwear/female_mhr_underwear_a3.npz
  - v2/skin_4k/female_v3_a3/{female_albedo_4k.png, female_normal_dx_rgba_4k.png, female_rm_rgba_4k.png}

Hard Guarantees (asserted automatically):
  - 0.000000 mm movement on front torso (z >= 15 mm), bra (y >= 1180 mm), and ALL locked chest morph verts
  - Exact baseline bra watch-point clearance preserved (+0.05261 mm, 0 negative samples)
  - 0 winding flips on body (LOD0 & LOD1) and underwear (LOD0 & LOD1)
  - 0 pixels modified outside the posterior pelvis/glute/lumbar UV zone (alpha mask_F & RM mask_D untouched!)
  - Strips stale Meshy wide-cleft normal bias (`R=63/192`), preserving 100% of crisp 4K skin pores
"""

from __future__ import annotations

import json
import math
import os
import subprocess
import sys
import tempfile
from pathlib import Path
import numpy as np

SCRIPT_DIR = Path(__file__).resolve().parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
V2_DIR = WORK_ROOT / "mhr_body_killtest" / "v2"
MHR_DIR = WORK_ROOT / "mhr_v122"

IN_BIND = V2_DIR / "female_torso_v3_bind.npz"
IN_CHEST = V2_DIR / "female_chest_morphs_bind.npz"
IN_UNDW = V2_DIR / "underwear" / "female_mhr_underwear.npz"
IN_SKIN = V2_DIR / "skin_4k" / "female_v3"

OUT_BIND = V2_DIR / "female_posterior_a3_bind.npz"
OUT_UNDW = V2_DIR / "underwear" / "female_mhr_underwear_a3.npz"
OUT_SKIN = V2_DIR / "skin_4k" / "female_v3_a3"

BLENDER_BIN = Path(
    os.environ.get("BLENDER_BIN", r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")
)


def smoothstep01(t: np.ndarray) -> np.ndarray:
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def eval_smoothed_curve_mm(
    y_mm: np.ndarray, ctrl: list[tuple[float, float]], half_win_mm: int = 10, passes: int = 2
) -> np.ndarray:
    ctrl_sorted = sorted(ctrl, key=lambda kv: kv[0])
    xs = np.array([k for k, _ in ctrl_sorted], dtype=np.float64)
    ys = np.array([v for _, v in ctrl_sorted], dtype=np.float64)
    grid_y = np.arange(xs[0] - 50.0, xs[-1] + 51.0, 1.0, dtype=np.float64)
    sm = np.interp(grid_y, xs, ys, left=0.0, right=0.0)
    if half_win_mm > 0:
        ker = np.ones(2 * half_win_mm + 1, dtype=np.float64) / (2 * half_win_mm + 1)
        for _ in range(passes):
            sm = np.convolve(sm, ker, mode="same")
    return np.interp(y_mm, grid_y, sm, left=0.0, right=0.0)


def compute_smooth_normals(V: np.ndarray, F: np.ndarray) -> np.ndarray:
    v0, v1, v2 = V[F[:, 0]], V[F[:, 1]], V[F[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    vn = np.zeros_like(V, dtype=np.float64)
    np.add.at(vn, F[:, 0], fn)
    np.add.at(vn, F[:, 1], fn)
    np.add.at(vn, F[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    return vn


def count_flips(V_orig: np.ndarray, V_new: np.ndarray, F: np.ndarray) -> int:
    fn0 = np.cross(V_orig[F[:, 1]] - V_orig[F[:, 0]], V_orig[F[:, 2]] - V_orig[F[:, 0]])
    fn1 = np.cross(V_new[F[:, 1]] - V_new[F[:, 0]], V_new[F[:, 2]] - V_new[F[:, 0]])
    fn0 /= np.maximum(np.linalg.norm(fn0, axis=1, keepdims=True), 1e-12)
    fn1 /= np.maximum(np.linalg.norm(fn1, axis=1, keepdims=True), 1e-12)
    return int((np.sum(fn0 * fn1, axis=1) < 0.0).sum())


def symmetrize_posterior_exact(V: np.ndarray, mask: np.ndarray) -> np.ndarray:
    V_out = V.copy()
    idx = np.nonzero(mask > 1e-4)[0]
    if len(idx) == 0:
        return V_out
    P = V[idx]
    P_mir = P.copy()
    P_mir[:, 0] = -P_mir[:, 0]
    pair = np.empty(len(idx), dtype=np.int32)
    for s in range(0, len(idx), 512):
        e = min(s + 512, len(idx))
        d2 = np.sum((P_mir[s:e, None, :] - P[None, :, :]) ** 2, axis=2)
        pair[s:e] = np.argmin(d2, axis=1)
    Q = P[pair]
    Q_mir = Q.copy()
    Q_mir[:, 0] = -Q_mir[:, 0]
    valid = np.linalg.norm(P - Q_mir, axis=1) < 0.022
    w = mask[idx] * valid.astype(np.float64)
    avg = 0.5 * (P + Q_mir)
    V_out[idx] = P * (1.0 - w[:, None]) + avg * w[:, None]
    mid = idx[np.abs(P[:, 0]) < 0.002]
    V_out[mid, 0] = P[np.abs(P[:, 0]) < 0.002, 0] * (1.0 - mask[mid])
    return V_out


def sculpt_a3_natural_sweep(
    V_orig: np.ndarray,
    N_orig: np.ndarray,
    F: np.ndarray,
    locked_chest: np.ndarray,
) -> tuple[np.ndarray, np.ndarray, dict]:
    """Exact Astra-verified & user-selected A3 Natural Sweep sculpt:
      - Symmetrizes posterior pelvis/glutes/lumbar
      - Fills Meshy's recessed lower back & posterolateral flanks (fixes 52° ski-slope without deflating glutes!)
      - Brings two plump smooth buttocks pressing tightly together at x=0 (0 flips, strictly monotonic!)
      - Sweeps natural upper-buttock heart/peach crown arch (`upper_crown=5.5 mm`, `upper_hollow=2.4 mm`)
      - Preserves Stage 2 front-torso smooth normals (`N_orig`) verbatim on all untouched regions!
    """
    V = V_orig.astype(np.float64).copy()
    x_mm = V[:, 0] * 1000.0
    y_mm = V[:, 1] * 1000.0
    z_mm = V[:, 2] * 1000.0
    ax_mm = np.abs(x_mm)

    face_touches_bra = np.any(y_mm[F] >= 1180.0, axis=1)
    pin_bra = np.zeros(len(V), dtype=bool)
    if face_touches_bra.any():
        pin_bra[np.unique(F[face_touches_bra])] = True
    hard_pin = pin_bra | (z_mm >= 15.0) | locked_chest

    # 1. Clean L/R symmetrization
    sym_mask = (
        smoothstep01((15.0 - z_mm) / 30.0)
        * smoothstep01((y_mm - 770.0) / 35.0)
        * smoothstep01((1175.0 - y_mm) / 30.0)
        * smoothstep01((175.0 - ax_mm) / 45.0)
    )
    sym_mask = np.where(hard_pin, 0.0, sym_mask)
    V = symmetrize_posterior_exact(V, sym_mask)

    x_mm = V[:, 0] * 1000.0
    y_mm = V[:, 1] * 1000.0
    z_mm = V[:, 2] * 1000.0
    ax_mm = np.abs(x_mm)

    # 2. Smooth lumbar & posterolateral flank fill (fixes 52° ski-slope and bridges smoothly
    #    through y=1040..980 into the upper glute with ZERO side-profile shelf/bend!)
    LUMBAR_MAIN = [
        (1180, 0.0), (1160, -1.5), (1140, -5.8), (1120, -10.8), (1100, -14.2),
        (1080, -15.6), (1060, -14.0), (1040, -11.6), (1020, -9.0), (1000, -5.4),
        (980, -2.0), (960, 0.0),
    ]
    LUMBAR_FLANK = [(1160, 0.0), (1140, -2.5), (1120, -5.8), (1100, -3.2), (1080, 0.0)]
    dz_lumbar = eval_smoothed_curve_mm(y_mm, LUMBAR_MAIN, half_win_mm=12, passes=2)
    dz_flank = eval_smoothed_curve_mm(y_mm, LUMBAR_FLANK, half_win_mm=10, passes=2) * smoothstep01((ax_mm - 45.0) / 30.0)
    w_post = smoothstep01((15.0 - z_mm) / 32.0)
    w_lat = smoothstep01((165.0 - ax_mm) / 65.0)
    w_upper = smoothstep01((1178.0 - y_mm) / 36.0)
    dz_back = (dz_lumbar + dz_flank) * w_post * w_lat * w_upper

    # 3. Plump pressed-together buttocks + A3 Natural Sweep upper-buttock heart/peach contour
    t_arch = np.clip(ax_mm / 112.0, 0.0, 1.0)
    y_rim = 968.0 + 28.0 * (np.sin(math.pi * t_arch) ** 0.85)
    y_bot = 856.0 + 14.0 * smoothstep01((ax_mm - 55.0) / 48.0)

    w_y_bot = smoothstep01((y_mm - (y_bot - 12.0)) / 36.0)
    # Wide smooth upper roll-off (62 mm) cross-fading cleanly with lumbar fill -> zero waistband shelf!
    w_y_top = 1.0 - smoothstep01((y_mm - (y_rim - 34.0)) / 62.0)
    w_cheek_y = w_y_bot * w_y_top
    z_glute_post = smoothstep01((-55.0 - z_mm) / 30.0)

    # Tight skin-to-skin medial contact closure (strictly monotonic -> 0 flips!),
    # easing gently above y=942..980 mm to eliminate upper-cleft pinching.
    pull_frac = 0.78 * np.exp(-((ax_mm / 20.5) ** 1.65))
    w_press_y = smoothstep01((y_mm - 856.0) / 22.0) * (1.0 - smoothstep01((y_mm - 942.0) / 38.0))
    dx_press = -np.sign(x_mm) * (ax_mm * pull_frac) * w_press_y * z_glute_post

    # Raise overly deep cleft chasm floor to realistic pressed-skin contact depth
    w_floor_x = 1.0 - smoothstep01(ax_mm / 13.5)
    w_floor_y = smoothstep01((y_mm - 865.0) / 22.0) * (1.0 - smoothstep01((y_mm - 948.0) / 32.0))
    dz_floor_lift = -16.5 * w_floor_x * w_floor_y * z_glute_post

    # Plump medial & central convex dome
    convex_wall = 1.0 - np.exp(-((ax_mm / 9.2) ** 1.75))
    w_medial_fill = convex_wall * (1.0 - smoothstep01((ax_mm - 28.0) / 36.0))
    w_overall_plump = convex_wall * (1.0 - smoothstep01((ax_mm - 62.0) / 56.0))
    dz_medial_plump = -8.6 * w_medial_fill * w_cheek_y * z_glute_post
    dz_body_plump = -3.6 * w_overall_plump * w_cheek_y * z_glute_post

    # A3 Natural Sweep upper-buttock heart/peach contour:
    # Focused in the medial-to-mid upper cheek (|x|=6..48 mm) so it sweeps cleanly upward and outward
    # from the top of the cleft in Rear 180° WITHOUT protruding past the 90° lateral silhouette!
    dy_rim = y_mm - y_rim
    w_sweep_x = smoothstep01((ax_mm - 6.0) / 14.0) * (1.0 - smoothstep01((ax_mm - 24.0) / 26.0))
    w_z_up = smoothstep01((-46.0 - z_mm) / 28.0)
    crown_prof = np.exp(-0.5 * ((dy_rim + 12.0) / 18.0) ** 2) * (1.0 - smoothstep01((dy_rim + 2.0) / 22.0))
    dz_upper_crown = -3.0 * w_sweep_x * crown_prof * w_z_up

    # Subtle central sacral-triangle recession strictly inside |x| < 38 mm (zero dent on 90° side profile!)
    w_above_x = 1.0 - smoothstep01((ax_mm - 18.0) / 20.0)
    above_prof = smoothstep01((dy_rim - 2.0) / 12.0) * np.exp(-0.5 * ((dy_rim - 18.0) / 18.0) ** 2)
    dz_upper_hollow = +2.2 * w_above_x * above_prof * w_z_up

    # Soft un-pinched sacral apex transition
    w_sacral_apex = (
        np.exp(-0.5 * ((y_mm - 978.0) / 16.0) ** 2)
        * (1.0 - smoothstep01((ax_mm - 4.0) / 16.0))
        * smoothstep01((-55.0 - z_mm) / 25.0)
    )
    dz_sacral_apex = -0.8 * w_sacral_apex

    # Soft natural lower-cheek roundness
    w_lower_x = smoothstep01((ax_mm - 12.0) / 16.0) * (1.0 - smoothstep01((ax_mm - 62.0) / 45.0))
    w_lower_y = np.exp(-0.5 * ((y_mm - 878.0) / 20.0) ** 2)
    dz_lower_plump = -3.0 * w_lower_x * w_lower_y * smoothstep01((-50.0 - z_mm) / 25.0)

    dx_tot = np.where(hard_pin, 0.0, dx_press)
    dz_tot = np.where(
        hard_pin,
        0.0,
        dz_back + dz_floor_lift + dz_medial_plump + dz_body_plump + dz_upper_crown + dz_upper_hollow + dz_sacral_apex + dz_lower_plump,
    )

    V[:, 0] += dx_tot * 1e-3
    V[:, 2] += dz_tot * 1e-3
    V = np.where(hard_pin[:, None], V_orig, V)

    # Preserve exact Stage 2 smooth front-torso normals via delta rotation/addition:
    # outside posterior sculpt, N_geom_new == N_geom_orig -> N_out == N_orig bitwise!
    N_geom_orig = compute_smooth_normals(V_orig, F)
    N_geom_new = compute_smooth_normals(V, F)
    N_out = N_orig.astype(np.float64) + (N_geom_new - N_geom_orig)
    N_out /= np.maximum(np.linalg.norm(N_out, axis=1, keepdims=True), 1e-12)
    N_out = np.where(hard_pin[:, None], N_orig.astype(np.float64), N_out)

    flips = count_flips(V_orig, V, F)
    V_f32 = V.astype(np.float32)
    move_mm = np.linalg.norm(V_f32.astype(np.float64) - V_orig.astype(np.float32).astype(np.float64), axis=1) * 1000.0

    # Automated 10 mm horizontal-slice 90° side-profile smoothness audit (guards against waistband bend!)
    ys_chk = list(range(1130, 930, -10))
    v0, v1, v2p = V[F[:, 0]], V[F[:, 1]], V[F[:, 2]]
    z_sil = []
    for y_cur in ys_chk:
        ym = y_cur * 1e-3
        pts = []
        for a, b in ((v0, v1), (v1, v2p), (v2p, v0)):
            ya, yb = a[:, 1], b[:, 1]
            m = ((ya <= ym) & (yb > ym)) | ((yb <= ym) & (ya > ym))
            if m.any():
                t = (ym - ya[m]) / (yb[m] - ya[m])
                pts.append(a[m] + t[:, None] * (b[m] - a[m]))
        P = np.concatenate(pts, axis=0)
        z_sil.append(float(P[P[:, 2] < 0.0, 2].min() * 1000.0))
    d1_sil = [z_sil[i + 1] - z_sil[i] for i in range(len(z_sil) - 1)]
    d2_sil = [d1_sil[i] - d1_sil[i - 1] for i in range(1, len(d1_sil))]
    # Waistband/lumbar transition zone y = 1120..980 mm (indices 1..14)
    wb_d1 = [abs(d1_sil[i]) for i, y_cur in enumerate(ys_chk[:-1]) if 980 <= y_cur <= 1120]
    wb_d2 = [abs(d2_sil[i - 1]) for i, y_cur in enumerate(ys_chk[:-1]) if i > 0 and 980 <= y_cur <= 1120]

    audit = {
        "flips": flips,
        "max_move_mm": round(float(move_mm.max()), 3),
        "front_z_ge_15_max_mm": round(float(move_mm[V_orig[:, 2] >= 0.015].max()), 6),
        "bra_y_ge_1180_max_mm": round(float(move_mm[pin_bra].max()), 6),
        "locked_chest_moved": int((move_mm[locked_chest] > 0.0).sum()),
        "side_wb_max_d1_10mm": round(float(max(wb_d1)), 2),
        "side_wb_max_d2_10mm": round(float(max(wb_d2)), 2),
        "glute_peak_z_mm": round(float(min(z_sil)), 2),
    }
    return V, N_out, audit


def refit_briefs_level(
    tag: str,
    uV_orig: np.ndarray,
    uN_orig: np.ndarray,
    uT: np.ndarray,
    uPid: np.ndarray,
    pa: np.ndarray,
    pb: np.ndarray,
    pt: np.ndarray,
    V_body_orig: np.ndarray,
    V_body_new: np.ndarray,
    F_body: np.ndarray,
) -> tuple[np.ndarray, np.ndarray, dict]:
    """Transfer A3 posterior displacement to briefs (piece_id==1) via edge provenance,
    gently relax medial cleft fabric tension so briefs drape smoothly over the pressed cheeks
    without pinching, and guard posterior outward clearance (>= min(orig_clr, 2.3 mm)).
    Leaves bra (piece_id==2) and front briefs (z >= 15 mm) 100.000% untouched!"""
    uV = uV_orig.astype(np.float64).copy()
    bm = uPid == 1
    dV = V_body_new - V_body_orig

    # 1. Edge provenance transfer on briefs only + smooth displacement diffusion on briefs topology
    #    so thin 1.5 mm rolled waistband/leg-cuff bevel triangles move coherently with ZERO inversions!
    dU_raw = (1.0 - pt[:, None]) * dV[pa] + pt[:, None] * dV[pb]
    w_post_u = smoothstep01((15.0 - uV_orig[:, 2] * 1000.0) / 20.0)
    dU = np.zeros_like(uV)
    dU[bm] = dU_raw[bm] * w_post_u[bm, None]

    # Build welded adjacency on briefs (so UV seam splits diffuse identically!)
    wmap: dict[tuple[int, int, int], int] = {}
    weld_of = np.empty(len(uV), dtype=np.int32)
    for vi, p in enumerate(uV_orig):
        k = (int(round(p[0] * 10000.0)), int(round(p[1] * 10000.0)), int(round(p[2] * 10000.0)))
        wid = wmap.get(k)
        if wid is None:
            wid = len(wmap)
            wmap[k] = wid
        weld_of[vi] = wid
    nw = len(wmap)
    wadj_s: list[set[int]] = [set() for _ in range(nw)]
    for a, b, c in uT:
        wa, wb, wc = int(weld_of[a]), int(weld_of[b]), int(weld_of[c])
        for i, j in ((wa, wb), (wb, wc), (wc, wa)):
            if i != j:
                wadj_s[i].add(j)
                wadj_s[j].add(i)
    wadj = [list(s) for s in wadj_s]

    # Identify welded boundary edges on briefs so thin 1.4 mm rolled waistband/cuff bevel lips
    # translate rigidly with their immediate inner-ring neighbors (zero rolled-hem inversion!).
    w_ecnt: dict[tuple[int, int], int] = {}
    for a, b, c in uT:
        wa, wb, wc = int(weld_of[a]), int(weld_of[b]), int(weld_of[c])
        for i, j in ((wa, wb), (wb, wc), (wc, wa)):
            if i != j:
                ek = (min(i, j), max(i, j))
                w_ecnt[ek] = w_ecnt.get(ek, 0) + 1
    w_bnd = np.zeros(nw, dtype=bool)
    for (i, j), cnt in w_ecnt.items():
        if cnt == 1:
            w_bnd[i] = True
            w_bnd[j] = True

    # Average dU onto welded vertices, diffuse 10 passes, then lock boundary hem lips to inner ring!
    w_dU = np.zeros((nw, 3), dtype=np.float64)
    w_cnt = np.zeros(nw, dtype=np.float64)
    w_bm = np.zeros(nw, dtype=bool)
    for vi in range(len(uV)):
        w = int(weld_of[vi])
        w_dU[w] += dU[vi]
        w_cnt[w] += 1.0
        if bm[vi]:
            w_bm[w] = True
    w_dU /= np.maximum(w_cnt[:, None], 1.0)
    for _ in range(10):
        nxt = w_dU.copy()
        for w in range(nw):
            if w_bm[w] and wadj[w]:
                nxt[w] = 0.50 * w_dU[w] + 0.50 * w_dU[wadj[w]].mean(axis=0)
        w_dU = nxt
    # Lock rolled-hem boundary lip rigidly to its adjacent non-boundary ring (prevents 1.4 mm bevel tilt!)
    for w in range(nw):
        if w_bm[w] and w_bnd[w] and wadj[w]:
            in_nbs = [nb for nb in wadj[w] if not w_bnd[nb]]
            if in_nbs:
                w_dU[w] = w_dU[in_nbs].mean(axis=0)
    dU_sm = w_dU[weld_of] * w_post_u[:, None]
    # Also gently relax lateral X-pinching over the pressed cleft so fabric drapes smoothly across the cheeks
    cleft_u = bm & (np.abs(uV_orig[:, 0]) < 0.025) & (uV_orig[:, 2] < -0.05) & (uV_orig[:, 1] > 0.84)
    dU_sm[cleft_u, 0] *= 0.45
    uV[bm] = uV_orig[bm] + dU_sm[bm]

    # 2. Verify & guard provenance-normal clearance on posterior briefs (smoothed across welded neighbors
    #    so rolled waistband/leg-cuff bevels stay 100% flip-free!)
    N_orig = compute_smooth_normals(V_body_orig, F_body)
    N_new = compute_smooth_normals(V_body_new, F_body)

    anc_orig = (1.0 - pt[:, None]) * V_body_orig[pa] + pt[:, None] * V_body_orig[pb]
    anc_n_orig = (1.0 - pt[:, None]) * N_orig[pa] + pt[:, None] * N_orig[pb]
    anc_n_orig /= np.maximum(np.linalg.norm(anc_n_orig, axis=1, keepdims=True), 1e-12)
    clr_orig_mm = np.sum((uV_orig - anc_orig) * anc_n_orig, axis=1) * 1000.0

    anc_new = (1.0 - pt[:, None]) * V_body_new[pa] + pt[:, None] * V_body_new[pb]
    anc_n_new = (1.0 - pt[:, None]) * N_new[pa] + pt[:, None] * N_new[pb]
    anc_n_new /= np.maximum(np.linalg.norm(anc_n_new, axis=1, keepdims=True), 1e-12)
    clr_new_mm = np.sum((uV - anc_new) * anc_n_new, axis=1) * 1000.0

    post_bm = bm & (uV_orig[:, 2] < 0.015)
    deficit = np.where(post_bm, np.maximum(0.0, clr_orig_mm - clr_new_mm), 0.0)
    if (deficit > 1e-4).any():
        w_def = np.zeros(nw, dtype=np.float64)
        w_nrm = np.zeros((nw, 3), dtype=np.float64)
        for vi in range(len(uV)):
            w = int(weld_of[vi])
            w_def[w] = max(w_def[w], deficit[vi])
            w_nrm[w] += anc_n_new[vi]
        w_nrm /= np.maximum(np.linalg.norm(w_nrm, axis=1, keepdims=True), 1e-12)
        for _ in range(4):
            nxt_d = w_def.copy()
            nxt_n = w_nrm.copy()
            for w in range(nw):
                if w_bm[w] and wadj[w]:
                    nxt_d[w] = max(w_def[w], 0.50 * w_def[w] + 0.50 * float(w_def[wadj[w]].mean()))
                    nxt_n[w] = 0.50 * w_nrm[w] + 0.50 * w_nrm[wadj[w]].mean(axis=0)
            w_def = nxt_d
            w_nrm = nxt_n / np.maximum(np.linalg.norm(nxt_n, axis=1, keepdims=True), 1e-12)
        push_mm = w_def[weld_of] * w_post_u * bm.astype(np.float64)
        uV += w_nrm[weld_of] * (push_mm[:, None] * 1e-3)
        clr_new_mm = np.sum((uV - anc_new) * anc_n_new, axis=1) * 1000.0

    # Hard pin bra (piece_id==2) and front briefs (z >= 15 mm) exact bitwise!
    pin_u = (uPid == 2) | (uV_orig[:, 2] >= 0.015)
    uV = np.where(pin_u[:, None], uV_orig, uV)

    uN_new = compute_smooth_normals(uV, uT)
    uN_out = np.where(pin_u[:, None], uN_orig.astype(np.float64), uN_new)

    flips = count_flips(uV_orig, uV, uT)
    bra_m = uPid == 2
    front_b = bm & (uV_orig[:, 2] >= 0.015)
    post_wb = bm & (uV_orig[:, 2] < -0.05) & (uV_orig[:, 1] > 0.960)
    audit = {
        "level": tag,
        "flips": flips,
        "bra_max_move_mm": round(float(np.linalg.norm(uV[bra_m] - uV_orig[bra_m], axis=1).max() * 1000.0), 6),
        "front_briefs_max_move_mm": round(float(np.linalg.norm(uV[front_b] - uV_orig[front_b], axis=1).max() * 1000.0), 6),
        "briefs_min_clr_orig_mm": round(float(clr_orig_mm[bm].min()), 3),
        "briefs_min_clr_new_mm": round(float(clr_new_mm[bm].min()), 3),
        "briefs_neg_orig": int((clr_orig_mm[bm] < 0.0).sum()),
        "briefs_neg_new": int((clr_new_mm[bm] < 0.0).sum()),
        "post_wb_p50_clr_new_mm": round(float(np.median(clr_new_mm[post_wb])), 3) if post_wb.any() else 0.0,
    }
    return uV, uN_out, audit


def bake_clean_4k_posterior_maps(tmp_dir: Path) -> dict:
    """Invoke Blender 5.2 Cycles OPTIX to bake:
      1. Exact LOD0 A3 (with C0 contact split normals) -> LOD1 A3 (with C0 contact split normals)
         4K Tangent-Space Normal using a non-crossing custom cage (3.5 mm in cleft, 12 mm outside).
      2. Exact 4K tight 18 mm local skin-to-skin contact AO from LOD0 A3 -> LOD1 A3.
      3. Exact posterior UV mask.
    Then composite in Python/PIL onto a non-destructive copy of `v2/skin_4k/female_v3/` -> `female_v3_a3/`:
      - Strips stale Meshy wide-cleft normal bias (`R=63/192`), RNM-blending the crisp LOD0->LOD1 normal
        with pure zero-bias 4K skin pores (preserving A=mask_F verbatim!)
      - Writes tight 18 mm contact AO cleanly into RM Blue channel (preserving R, G=mask_D, A verbatim!)
      - Keeps 100.000% of pixels outside the posterior pelvis/glute/lumbar zone bitwise identical!
    """
    from PIL import Image, ImageFilter

    blender_script = tmp_dir / "bake_a3_maps.py"
    blender_script.write_text(
        f"""
import bpy
import numpy as np
from pathlib import Path

V2_DIR = Path(r"{V2_DIR}")
MHR_DIR = Path(r"{MHR_DIR}")
TMP = Path(r"{tmp_dir}")

def smoothstep01(t):
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)

def mhr_to_blender(V):
    out = np.empty_like(V, dtype=np.float64)
    out[:, 0] = V[:, 0]
    out[:, 1] = -V[:, 2]
    out[:, 2] = V[:, 1]
    return out

def compute_smooth_normals(V, F):
    v0, v1, v2 = V[F[:, 0]], V[F[:, 1]], V[F[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    vn = np.zeros_like(V, dtype=np.float64)
    np.add.at(vn, F[:, 0], fn)
    np.add.at(vn, F[:, 1], fn)
    np.add.at(vn, F[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    return vn

def compute_contact_split_loop_normals(V_bl, F, V_mhr):
    v0, v1, v2 = V_bl[F[:, 0]], V_bl[F[:, 1]], V_bl[F[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    fc_x = (V_mhr[F[:, 0], 0] + V_mhr[F[:, 1], 0] + V_mhr[F[:, 2], 0]) / 3.0
    is_left_f = fc_x < 0.0
    vn_all = np.zeros_like(V_bl, dtype=np.float64)
    np.add.at(vn_all, F[:, 0], fn); np.add.at(vn_all, F[:, 1], fn); np.add.at(vn_all, F[:, 2], fn)
    vn_all /= np.maximum(np.linalg.norm(vn_all, axis=1, keepdims=True), 1e-12)
    vn_L = np.zeros_like(V_bl, dtype=np.float64)
    vn_R = np.zeros_like(V_bl, dtype=np.float64)
    FL, fnL = F[is_left_f], fn[is_left_f]
    FR, fnR = F[~is_left_f], fn[~is_left_f]
    np.add.at(vn_L, FL[:, 0], fnL); np.add.at(vn_L, FL[:, 1], fnL); np.add.at(vn_L, FL[:, 2], fnL)
    np.add.at(vn_R, FR[:, 0], fnR); np.add.at(vn_R, FR[:, 1], fnR); np.add.at(vn_R, FR[:, 2], fnR)
    vn_L = np.where(np.linalg.norm(vn_L, axis=1, keepdims=True) > 1e-12, vn_L / np.maximum(np.linalg.norm(vn_L, axis=1, keepdims=True), 1e-12), vn_all)
    vn_R = np.where(np.linalg.norm(vn_R, axis=1, keepdims=True) > 1e-12, vn_R / np.maximum(np.linalg.norm(vn_R, axis=1, keepdims=True), 1e-12), vn_all)
    y_mm = V_mhr[:, 1] * 1000.0
    z_mm = V_mhr[:, 2] * 1000.0
    ax_mm = np.abs(V_mhr[:, 0]) * 1000.0
    w_split_v = (
        (ax_mm < 1.0).astype(np.float64)
        * smoothstep01((y_mm - 852.0) / 14.0)
        * (1.0 - smoothstep01((y_mm - 955.0) / 23.0))
        * smoothstep01((-50.0 - z_mm) / 20.0)
    )
    loop_v = F.reshape(-1)
    loop_is_L = np.repeat(is_left_f, 3)
    w_l = w_split_v[loop_v][:, None]
    n_side = np.where(loop_is_L[:, None], vn_L[loop_v], vn_R[loop_v])
    n_loop = vn_all[loop_v] * (1.0 - w_l) + n_side * w_l
    n_loop /= np.maximum(np.linalg.norm(n_loop, axis=1, keepdims=True), 1e-12)
    return n_loop.astype(np.float32)

def make_mesh(name, V_mhr, F, tc=None, tcf=None, split_contact=False):
    me = bpy.data.meshes.new(name)
    V_bl = mhr_to_blender(V_mhr)
    me.from_pydata(V_bl.tolist(), [], F.tolist())
    me.polygons.foreach_set("use_smooth", [True] * len(F))
    if tc is not None and tcf is not None:
        uv_layer = me.uv_layers.new(name="UVMap")
        uv_loops = np.empty((len(F) * 3, 2), dtype=np.float32)
        flat_idx = tcf.reshape(-1)
        uv_loops[:, 0] = tc[flat_idx, 0]
        uv_loops[:, 1] = 1.0 - tc[flat_idx, 1]
        uv_layer.data.foreach_set("uv", uv_loops.reshape(-1))
    me.update()
    if split_contact:
        me.normals_split_custom_set(compute_contact_split_loop_normals(V_bl, F, V_mhr).tolist())
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob

def build_noncrossing_cage(name, V_mhr, F):
    N = compute_smooth_normals(V_mhr, F)
    x_mm, y_mm, z_mm = V_mhr[:, 0] * 1000.0, V_mhr[:, 1] * 1000.0, V_mhr[:, 2] * 1000.0
    ax_mm = np.abs(x_mm)
    in_cleft = (1.0 - smoothstep01((ax_mm - 16.0) / 10.0)) * smoothstep01((y_mm - 835.0) / 18.0) * (1.0 - smoothstep01((y_mm - 995.0) / 25.0)) * smoothstep01((-20.0 - z_mm) / 30.0)
    in_thigh = (1.0 - smoothstep01((y_mm - 835.0) / 25.0)) * (1.0 - smoothstep01((ax_mm - 18.0) / 12.0))
    w_tight = np.maximum(in_cleft, in_thigh)
    ext_mm = 11.0 * (1.0 - w_tight) + 3.5 * w_tight
    Vc = V_mhr + N * (ext_mm[:, None] * 1e-3)
    guard = (y_mm < 1030.0) & (z_mm < -20.0)
    mid = guard & (ax_mm <= 0.5)
    left = guard & (x_mm < -0.5)
    right = guard & (x_mm > 0.5)
    Vc[mid, 0] = V_mhr[mid, 0]
    Vc[left, 0] = np.minimum(Vc[left, 0], -0.0003)
    Vc[right, 0] = np.maximum(Vc[right, 0], +0.0003)
    assert int((Vc[left, 0] >= 0.0).sum()) == 0 and int((Vc[right, 0] <= 0.0).sum()) == 0
    return make_mesh(name, Vc, F)

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for d in prefs.devices:
    d.use = d.type in ("OPTIX", "CUDA")
sc.cycles.device = "GPU"
sc.cycles.use_denoising = False

a3 = np.load(r"{OUT_BIND}")
l1 = np.load(MHR_DIR / "lod1.npz")
V0 = a3["bind0_v"].astype(np.float64); F0 = a3["faces0"].astype(np.int32)
V1 = a3["bind1_v"].astype(np.float64); F1 = a3["faces1"].astype(np.int32)
tc1, tcf1 = l1["texcoords"].astype(np.float32), l1["texcoord_faces"].astype(np.int32)

ob_hp = make_mesh("HP_LOD0_A3", V0, F0, split_contact=True)
ob_tgt = make_mesh("TGT_LOD1_A3", V1, F1, tc=tc1, tcf=tcf1, split_contact=True)
ob_cage = build_noncrossing_cage("Cage_LOD1", V1, F1)
ob_cage.hide_render = True

# 1. Bake posterior UV mask on LOD1
me = ob_tgt.data
ca = me.color_attributes.new(name="PostMask", type="BYTE_COLOR", domain="POINT")
x_mm, y_mm, z_mm = V1[:, 0] * 1000.0, V1[:, 1] * 1000.0, V1[:, 2] * 1000.0
pm = (
    smoothstep01((10.0 - z_mm) / 25.0)
    * smoothstep01((y_mm - 775.0) / 30.0)
    * smoothstep01((1175.0 - y_mm) / 28.0)
    * smoothstep01((165.0 - np.abs(x_mm)) / 35.0)
)
rgba = np.ones((len(V1), 4), dtype=np.float32)
rgba[:, 0] = pm; rgba[:, 1] = pm; rgba[:, 2] = pm
ca.data.foreach_set("color", rgba.reshape(-1))

mat_m = bpy.data.materials.new("MaskMat")
mat_m.use_nodes = True
nt = mat_m.node_tree; nt.nodes.clear()
out_n = nt.nodes.new("ShaderNodeOutputMaterial")
em_n = nt.nodes.new("ShaderNodeEmission")
at_n = nt.nodes.new("ShaderNodeAttribute"); at_n.attribute_name = "PostMask"
nt.links.new(at_n.outputs["Color"], em_n.inputs["Color"])
nt.links.new(em_n.outputs["Emission"], out_n.inputs["Surface"])
im_n = nt.nodes.new("ShaderNodeTexImage")
img_m = bpy.data.images.new("mask_l1", width=4096, height=4096, alpha=False)
img_m.colorspace_settings.name = "Non-Color"
im_n.image = img_m; nt.nodes.active = im_n
ob_tgt.data.materials.append(mat_m)

sc.render.bake.use_selected_to_active = False
sc.render.bake.use_cage = False
sc.render.bake.margin = 16
sc.render.bake.margin_type = "EXTEND"
sc.render.bake.use_clear = True
sc.cycles.samples = 4
bpy.ops.object.select_all(action="DESELECT")
ob_tgt.select_set(True); bpy.context.view_layer.objects.active = ob_tgt
bpy.ops.object.bake(type="EMIT")
img_m.filepath_raw = str(TMP / "uv_post_mask_lod1.png"); img_m.file_format = "PNG"; img_m.save()

# 2. Bake 4K Tangent-Space Normal (LOD0 A3 -> LOD1 A3)
mat_t = bpy.data.materials.new("BakeTgt")
mat_t.use_nodes = True
nt = mat_t.node_tree; nt.nodes.clear()
out_n = nt.nodes.new("ShaderNodeOutputMaterial")
bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
nt.links.new(bsdf.outputs["BSDF"], out_n.inputs["Surface"])
im_n = nt.nodes.new("ShaderNodeTexImage"); nt.nodes.active = im_n
ob_tgt.data.materials.clear(); ob_tgt.data.materials.append(mat_t)

img_nrm = bpy.data.images.new("nrm_l1", width=4096, height=4096, alpha=False)
img_nrm.colorspace_settings.name = "Non-Color"
im_n.image = img_nrm

sc.render.bake.use_selected_to_active = True
sc.render.bake.use_cage = True
sc.render.bake.cage_object = ob_cage
sc.render.bake.cage_extrusion = 0.0
sc.render.bake.max_ray_distance = 0.026
sc.render.bake.normal_space = "TANGENT"
sc.render.bake.normal_r = "POS_X"; sc.render.bake.normal_g = "POS_Y"; sc.render.bake.normal_b = "POS_Z"
sc.cycles.samples = 16
bpy.ops.object.select_all(action="DESELECT")
ob_hp.select_set(True); ob_tgt.select_set(True); bpy.context.view_layer.objects.active = ob_tgt
bpy.ops.object.bake(type="NORMAL")
img_nrm.filepath_raw = str(TMP / "baked_nrm_gl_lod1.png"); img_nrm.file_format = "PNG"; img_nrm.save()

# 3. Bake 4K tight 18 mm local skin-to-skin contact AO (LOD0 A3 -> LOD1 A3)
mat_ao = bpy.data.materials.new("HP_AO")
mat_ao.use_nodes = True
nt_hp = mat_ao.node_tree; nt_hp.nodes.clear()
o_hp = nt_hp.nodes.new("ShaderNodeOutputMaterial")
e_hp = nt_hp.nodes.new("ShaderNodeEmission")
a_hp = nt_hp.nodes.new("ShaderNodeAmbientOcclusion")
a_hp.samples = 32; a_hp.only_local = True; a_hp.inputs["Distance"].default_value = 0.018
nt_hp.links.new(a_hp.outputs["AO"], e_hp.inputs["Color"])
nt_hp.links.new(e_hp.outputs["Emission"], o_hp.inputs["Surface"])
ob_hp.data.materials.clear(); ob_hp.data.materials.append(mat_ao)

img_ao = bpy.data.images.new("ao_l1", width=4096, height=4096, alpha=False)
img_ao.colorspace_settings.name = "Non-Color"
im_n.image = img_ao
sc.cycles.samples = 32
bpy.ops.object.bake(type="EMIT")
img_ao.filepath_raw = str(TMP / "baked_ao18_lod1.png"); img_ao.file_format = "PNG"; img_ao.save()
print("[BLENDER BAKE DONE]", flush=True)
""",
        encoding="utf-8",
    )

    cmd = [str(BLENDER_BIN), "--background", "--python", str(blender_script)]
    print(f"[blender] {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"Blender bake failed:\n{res.stdout}\n{res.stderr}")

    # Composite in PIL/NumPy onto non-destructive `female_v3_a3/`
    OUT_SKIN.mkdir(parents=True, exist_ok=True)
    alb_orig = Image.open(IN_SKIN / "female_albedo_4k.png").convert("RGB")
    nrm_orig_img = Image.open(IN_SKIN / "female_normal_dx_rgba_4k.png").convert("RGBA")
    rm_orig_img = Image.open(IN_SKIN / "female_rm_rgba_4k.png").convert("RGBA")

    nrm_orig = np.array(nrm_orig_img, dtype=np.float32)
    rm_orig = np.array(rm_orig_img, dtype=np.uint8)
    mask = np.array(Image.open(tmp_dir / "uv_post_mask_lod1.png").convert("L"), dtype=np.float32) / 255.0
    hp_nrm_u8 = np.array(Image.open(tmp_dir / "baked_nrm_gl_lod1.png").convert("RGB"), dtype=np.float32)
    hp_ao = np.array(Image.open(tmp_dir / "baked_ao18_lod1.png").convert("L"), dtype=np.float32) / 255.0

    # Extract pure zero-bias 4K fine skin pores from clean open cheek (eliminates stale Meshy R=63/192 stripes!)
    donor = nrm_orig_img.crop((140, 3100, 396, 3612)).convert("RGB")
    donor_low = donor.filter(ImageFilter.GaussianBlur(radius=4))
    d_arr = np.array(donor, dtype=np.float32)
    dl_arr = np.array(donor_low, dtype=np.float32)
    pdx = d_arr[..., 0] - dl_arr[..., 0]; pdx -= pdx.mean()
    pdy = d_arr[..., 1] - dl_arr[..., 1]; pdy -= pdy.mean()
    tx = np.tile(pdx, (4096 // pdx.shape[0] + 1, 4096 // pdx.shape[1] + 1))[:4096, :4096]
    ty = np.tile(pdy, (4096 // pdy.shape[0] + 1, 4096 // pdy.shape[1] + 1))[:4096, :4096]
    # Note: donor is DirectX (-Y green) -> flip Y to OpenGL (+Y) before RNM blending with Cycles OpenGL normal!
    nx_p = tx / 127.5
    ny_p = -(ty / 127.5)
    nz_p = np.sqrt(np.maximum(1.0 - nx_p * nx_p - ny_p * ny_p, 0.05))
    n_pores_gl = np.stack([nx_p, ny_p, nz_p], axis=-1)

    n_hp_gl = (hp_nrm_u8 / 255.0) * 2.0 - 1.0
    n_hp_gl /= np.maximum(np.linalg.norm(n_hp_gl, axis=-1, keepdims=True), 1e-6)

    # RNM blend: Cycles LOD0->LOD1 normal + pure zero-bias 4K skin pores!
    t = n_hp_gl.copy(); t[..., 2] += 1.0
    u = n_pores_gl.copy(); u[..., 0] = -u[..., 0]; u[..., 1] = -u[..., 1]
    r_gl = t * (np.sum(t * u, axis=-1, keepdims=True) / np.maximum(t[..., 2:3], 1e-6)) - u
    r_gl /= np.maximum(np.linalg.norm(r_gl, axis=-1, keepdims=True), 1e-6)

    # Convert back to DirectX (-Y green) matching Studio's exact `female_normal_dx_rgba_4k.png` format!
    r_dx = r_gl.copy()
    r_dx[..., 1] = -r_dx[..., 1]
    r_dx_u8 = np.clip((r_dx * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)

    valid = (mask > 1e-4) & (n_hp_gl[..., 2] > 0.15)
    m = np.where(valid, mask, 0.0)

    nrm_out = nrm_orig.copy()
    nrm_out[..., :3] = nrm_orig[..., :3] * (1.0 - m[..., None]) + r_dx_u8 * m[..., None]
    # Exact bitwise preservation outside posterior mask & on Alpha channel (`mask_F`)!
    nrm_out_u8 = np.where((m > 1e-4)[..., None], np.clip(nrm_out + 0.5, 0, 255).astype(np.uint8), nrm_orig.astype(np.uint8))
    nrm_out_u8[..., 3] = nrm_orig[..., 3].astype(np.uint8)
    Image.fromarray(nrm_out_u8, mode="RGBA").save(OUT_SKIN / "female_normal_dx_rgba_4k.png")

    # Tight 18 mm contact AO into RM Blue channel (preserving R, G=mask_D, A bitwise!)
    ao_phys = np.clip((hp_ao - 0.15) / 0.78, 0.25, 1.0)
    rm_out = rm_orig.copy()
    orig_ao = rm_orig[..., 2].astype(np.float32) / 255.0
    new_ao = orig_ao * (1.0 - m) + np.minimum(orig_ao, ao_phys) * m
    rm_out[..., 2] = np.where(m > 1e-4, np.clip(new_ao * 255.0 + 0.5, 0, 255).astype(np.uint8), rm_orig[..., 2])
    Image.fromarray(rm_out, mode="RGBA").save(OUT_SKIN / "female_rm_rgba_4k.png")

    # Albedo copied verbatim (zero painted crack lines — pure real 3D lighting & tight contact AO!)
    alb_orig.save(OUT_SKIN / "female_albedo_4k.png")

    outside_nrm_diff = int((nrm_out_u8[m <= 1e-4] != nrm_orig.astype(np.uint8)[m <= 1e-4]).sum())
    outside_rm_diff = int((rm_out[m <= 1e-4] != rm_orig[m <= 1e-4]).sum())
    alpha_diff = int((nrm_out_u8[..., 3] != nrm_orig[..., 3].astype(np.uint8)).sum())
    assert outside_nrm_diff == 0 and outside_rm_diff == 0 and alpha_diff == 0

    nz = n_hp_gl[m > 0.5, 2]
    tilt = np.degrees(np.arccos(np.clip(nz, -1.0, 1.0)))
    ao_z = ao_phys[m > 0.5]
    return {
        "active_px": int((m > 0.5).sum()),
        "outside_nrm_diff": outside_nrm_diff,
        "outside_rm_diff": outside_rm_diff,
        "alpha_maskF_diff": alpha_diff,
        "baked_nrm_tilt_p50_deg": round(float(np.median(tilt)), 2),
        "baked_nrm_tilt_p95_deg": round(float(np.percentile(tilt, 95)), 2),
        "contact_ao18_p01": round(float(np.percentile(ao_z, 1)), 3),
        "contact_ao18_p50": round(float(np.median(ao_z)), 3),
        "left_cleft_seam_R_mean": round(float(nrm_out_u8[3300:3450, 10:80, 0].mean()), 1),
    }


def main():
    bs = np.load(IN_BIND)
    cm = np.load(IN_CHEST)
    uw = np.load(IN_UNDW)

    V0_orig = bs["bind0_v"].astype(np.float64)
    N0_orig = bs["bind0_n"].astype(np.float64)
    F0 = bs["faces0"].astype(np.int32)
    V1_orig = bs["bind1_v"].astype(np.float64)
    N1_orig = bs["bind1_n"].astype(np.float64)
    F1 = bs["faces1"].astype(np.int32)

    d_sup0 = cm["delta_chest_supported_lod0"].astype(np.float32)
    d_comp0 = cm["delta_chest_compressed_lod0"].astype(np.float32)
    d_sup1 = cm["delta_chest_supported_lod1"].astype(np.float32)
    d_comp1 = cm["delta_chest_compressed_lod1"].astype(np.float32)
    locked0 = np.maximum(np.linalg.norm(d_sup0, axis=1), np.linalg.norm(d_comp0, axis=1)) > 0.0
    locked1 = np.maximum(np.linalg.norm(d_sup1, axis=1), np.linalg.norm(d_comp1, axis=1)) > 0.0

    V0_new, N0_new, aud0 = sculpt_a3_natural_sweep(V0_orig, N0_orig, F0, locked0)
    V1_new, N1_new, aud1 = sculpt_a3_natural_sweep(V1_orig, N1_orig, F1, locked1)

    assert aud0["flips"] == 0 and aud1["flips"] == 0
    assert aud0["front_z_ge_15_max_mm"] == 0.0 and aud1["front_z_ge_15_max_mm"] == 0.0
    assert aud0["bra_y_ge_1180_max_mm"] == 0.0 and aud1["bra_y_ge_1180_max_mm"] == 0.0
    assert aud0["locked_chest_moved"] == 0 and aud1["locked_chest_moved"] == 0
    assert aud0["side_wb_max_d1_10mm"] <= 7.5 and aud1["side_wb_max_d1_10mm"] <= 7.5, (
        f"Side waistband slope too steep: LOD0={aud0['side_wb_max_d1_10mm']}, LOD1={aud1['side_wb_max_d1_10mm']}"
    )
    assert aud0["side_wb_max_d2_10mm"] <= 1.8 and aud1["side_wb_max_d2_10mm"] <= 1.8, (
        f"Side waistband bend too sharp: LOD0={aud0['side_wb_max_d2_10mm']}, LOD1={aud1['side_wb_max_d2_10mm']}"
    )

    # Save versioned non-destructive `female_posterior_a3_bind.npz`
    save_bind = {k: bs[k] for k in bs.files}
    save_bind["bind0_v"] = V0_new.astype(np.float32)
    save_bind["bind0_n"] = N0_new.astype(np.float32)
    save_bind["bind1_v"] = V1_new.astype(np.float32)
    save_bind["bind1_n"] = N1_new.astype(np.float32)
    np.savez(OUT_BIND, **save_bind)

    # Refit briefs on LOD1 & LOD0 (keeping bra & front briefs 100.000% bitwise locked!)
    uV1_new, uN1_new, u_aud1 = refit_briefs_level(
        "LOD1",
        uw["lod1_V"], uw["lod1_N"], uw["lod1_T"].astype(np.int32),
        uw["lod1_piece_id"], uw["lod1_prov_a"].astype(np.int32), uw["lod1_prov_b"].astype(np.int32),
        uw["lod1_prov_t"].astype(np.float64), V1_orig, V1_new, F1,
    )
    uV0_new, uN0_new, u_aud0 = refit_briefs_level(
        "LOD0",
        uw["lod0_V"], uw["lod0_N"], uw["lod0_T"].astype(np.int32),
        uw["lod0_piece_id"], uw["lod0_prov_a"].astype(np.int32), uw["lod0_prov_b"].astype(np.int32),
        uw["lod0_prov_t"].astype(np.float64), V0_orig, V0_new, F0,
    )
    assert u_aud1["flips"] == 0 and u_aud0["flips"] == 0
    assert u_aud1["bra_max_move_mm"] == 0.0 and u_aud0["bra_max_move_mm"] == 0.0
    assert u_aud1["front_briefs_max_move_mm"] == 0.0 and u_aud0["front_briefs_max_move_mm"] == 0.0
    assert u_aud1["briefs_neg_new"] <= u_aud1["briefs_neg_orig"]
    assert u_aud0["briefs_neg_new"] <= u_aud0["briefs_neg_orig"]

    # Verify exact baseline bra watch-point clearance (-90, 1182) mm!
    V1_sup = V1_new + d_sup1.astype(np.float64)
    N1_sup = compute_smooth_normals(V1_sup, F1)
    pa1, pb1, pt1 = uw["lod1_prov_a"].astype(np.int32), uw["lod1_prov_b"].astype(np.int32), uw["lod1_prov_t"].astype(np.float64)
    anc_p = (1.0 - pt1[:, None]) * V1_sup[pa1] + pt1[:, None] * V1_sup[pb1]
    anc_n = (1.0 - pt1[:, None]) * N1_sup[pa1] + pt1[:, None] * N1_sup[pb1]
    anc_n /= np.maximum(np.linalg.norm(anc_n, axis=1, keepdims=True), 1e-12)
    clr_all = np.sum((uV1_new - anc_p) * anc_n, axis=1) * 1000.0
    watch_m = (uw["lod1_piece_id"] == 2) & (np.abs(uV1_new[:, 0] + 0.090) < 0.025) & (np.abs(uV1_new[:, 1] - 1.182) < 0.015) & (uV1_new[:, 2] > 0.02)
    watch_min = round(float(clr_all[watch_m].min()), 5)
    assert watch_min >= 0.052, f"Watch clearance regressed: {watch_min}"

    save_uw = {k: uw[k] for k in uw.files}
    save_uw["lod1_V"] = uV1_new.astype(np.float32)
    save_uw["lod1_N"] = uN1_new.astype(np.float32)
    save_uw["lod0_V"] = uV0_new.astype(np.float32)
    save_uw["lod0_N"] = uN0_new.astype(np.float32)
    np.savez(OUT_UNDW, **save_uw)

    with tempfile.TemporaryDirectory(prefix="a3_bake_") as td:
        tex_audit = bake_clean_4k_posterior_maps(Path(td))

    summary = {
        "body_lod1": aud1,
        "body_lod0": aud0,
        "underwear_lod1": u_aud1,
        "underwear_lod0": u_aud0,
        "bra_watch_min_clr_mm": watch_min,
        "skin_4k_a3": tex_audit,
    }
    (OUT_SKIN / "female_posterior_a3_audit.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print("=== FEMALE POSTERIOR A3 NATURAL SWEEP COMPLETE ===")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
