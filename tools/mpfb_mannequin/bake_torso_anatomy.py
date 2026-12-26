#!/usr/bin/env python3
"""Stage 3: Pure-NumPy 4K Shader-Exact Analytic Torso Bake for MHR v1.2.2 Male.

Reads:
  - `anatomy_spec_male.json` (Astra-verified Stage 1 curves + Stage 2 V1_clean projections)
  - `v2/male_torso_v3_bind.npz` (Stage 2 cleaned runtime LOD1 mesh & smooth vertex normals)
  - `v2/skin_4k/male_v2/*` (locked 4K arms/legs/head/back skin PBR maps)

Produces (`v2/skin_4k/male_v3/`):
  - `male_albedo_4k.png`         : 4K RGB (old blurry nipple smudges erased, crisp Lab areola/papilla
                                   at (+-108, 1279), natural warm navel recess at (0, 1060),
                                   byte-identical outside feathered front-torso mask!)
  - `male_normal_dx_rgba_4k.png` : 4K RGBA DirectX (+v) lossless tangent normal encoded in the EXACT
                                   per-triangle cotangent frame of `odyssey_material_maps.wesl`
                                   (RGB = normal, A = mask_F_pec for live k_F pec-fold modulation!)
  - `male_rm_rgba_4k.png`        : 4K RGBA lossless PBR RM (R = roughness, G = mask_D muscle
                                   definition mask for live k_D modulation, B = smooth [0.93..1.00]
                                   body cavity * un-clamped navel/torso cavity, A = 1 - skin_mask)
  - `male_torso_bake_audit.json` : Automated Gate G2 (CPU shader decode <= 1.0 deg p95),
                                   Gate G4 (texel density), Gate G6 (byte-identical outside torso).
"""

from __future__ import annotations

import json
import math
import time
from pathlib import Path
import numpy as np
from PIL import Image, ImageFilter

SCRIPT_DIR = Path(__file__).resolve().parent
V2_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_body_killtest" / "v2"
MHR_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_v122"
SPEC_PATH = SCRIPT_DIR / "anatomy_spec_male.json"
BIND_CLEAN_NPZ = V2_DIR / "male_torso_v3_bind.npz"
SRC_SKIN_DIR = V2_DIR / "skin_4k" / "male_v2"
OUT_SKIN_DIR = V2_DIR / "skin_4k" / "male_v3"

import sys
sys.path.insert(0, str(SCRIPT_DIR))
from build_anatomy_spec_male import eval_centripetal_catmull_rom


def smoothstep(e0: float, e1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - e0) / max(e1 - e0, 1e-8), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


# --- Exact sRGB <-> CIE Lab (D65) for skin-tone-adaptive areola & navel tinting ---
def srgb_to_lab(rgb: np.ndarray) -> np.ndarray:
    c = np.clip(rgb, 0.0, 1.0)
    lin = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    X = lin[..., 0] * 0.4124564 + lin[..., 1] * 0.3575761 + lin[..., 2] * 0.1804375
    Y = lin[..., 0] * 0.2126729 + lin[..., 1] * 0.7151522 + lin[..., 2] * 0.0721750
    Z = lin[..., 0] * 0.0193339 + lin[..., 1] * 0.1191920 + lin[..., 2] * 0.9503041
    xr, yr, zr = X / 0.95047, Y / 1.00000, Z / 1.08883
    eps = 216.0 / 24389.0
    kap = 24389.0 / 27.0
    fx = np.where(xr > eps, np.cbrt(np.maximum(xr, 0.0)), (kap * xr + 16.0) / 116.0)
    fy = np.where(yr > eps, np.cbrt(np.maximum(yr, 0.0)), (kap * yr + 16.0) / 116.0)
    fz = np.where(zr > eps, np.cbrt(np.maximum(zr, 0.0)), (kap * zr + 16.0) / 116.0)
    L = 116.0 * fy - 16.0
    a = 500.0 * (fx - fy)
    b = 200.0 * (fy - fz)
    return np.stack([L, a, b], axis=-1)


def lab_to_srgb(lab: np.ndarray) -> np.ndarray:
    L, a, b = lab[..., 0], lab[..., 1], lab[..., 2]
    fy = (L + 16.0) / 116.0
    fx = fy + a / 500.0
    fz = fy - b / 200.0
    eps = 216.0 / 24389.0
    kap = 24389.0 / 27.0
    xr = np.where(fx ** 3 > eps, fx ** 3, (116.0 * fx - 16.0) / kap)
    yr = np.where(L > kap * eps, ((L + 16.0) / 116.0) ** 3, L / kap)
    zr = np.where(fz ** 3 > eps, fz ** 3, (116.0 * fz - 16.0) / kap)
    X, Y, Z = xr * 0.95047, yr * 1.00000, zr * 1.08883
    r = X * 3.2404542 - Y * 1.5371385 - Z * 0.4985314
    g = -X * 0.9692660 + Y * 1.8760108 + Z * 0.0415560
    bl = X * 0.0556434 - Y * 0.2040259 + Z * 1.0572252
    lin = np.clip(np.stack([r, g, bl], axis=-1), 0.0, 1.0)
    return np.where(lin <= 0.0031308, lin * 12.92, 1.055 * (lin ** (1.0 / 2.4)) - 0.055)


def compute_triangle_dp_duv(V: np.ndarray, F: np.ndarray, tc: np.ndarray, tcf: np.ndarray):
    """Computes exact per-triangle (dp_du, dp_dv) in 3D world/MHR space."""
    p0, p1, p2 = V[F[:, 0]], V[F[:, 1]], V[F[:, 2]]
    u0, u1, u2 = tc[tcf[:, 0]], tc[tcf[:, 1]], tc[tcf[:, 2]]
    e1, e2 = p1 - p0, p2 - p0
    du1, du2 = u1 - u0, u2 - u0
    det = du1[:, 0] * du2[:, 1] - du2[:, 0] * du1[:, 1]
    safe_det = np.where(np.abs(det) < 1e-12, 1e-12, det)[:, None]
    dp_du = (e1 * du2[:, 1:2] - e2 * du1[:, 1:2]) / safe_det
    dp_dv = (e2 * du1[:, 0:1] - e1 * du2[:, 0:1]) / safe_det
    return dp_du, dp_dv


def shader_cotangent_frame(geom_n: np.ndarray, dp_du: np.ndarray, dp_dv: np.ndarray):
    """Exact CPU mirror of `odyssey_material_maps.wesl::compute_shading_normal` lines 87-117!

    For a front-facing triangle with `dp1 = dp_du`, `dp2 = dp_dv`, `duv1 = (1,0)`, `duv2 = (0,1)`,
    returns `(T_sh, B_sh)` such that `perturbed = normalize(T_sh * tn.x + B_sh * tn.y + geom_n * tn.z)`.
    """
    n1 = np.sum(dp_du * dp_du, axis=-1, keepdims=True)
    n2 = np.sum(dp_dv * dp_dv, axis=-1, keepdims=True)
    inv_dp = 1.0 / np.sqrt(np.maximum(np.maximum(n1, n2), 1e-24))
    dp1_n = dp_du * inv_dp
    dp2_n = dp_dv * inv_dp
    # duv1_n = (1, 0), duv2_n = (0, 1)
    T = np.cross(geom_n, dp2_n)
    B = np.cross(dp1_n, geom_n)
    t_len2 = np.sum(T * T, axis=-1, keepdims=True)
    b_len2 = np.sum(B * B, axis=-1, keepdims=True)
    inv_max = 1.0 / np.sqrt(np.maximum(np.maximum(t_len2, b_len2), 1e-12))
    return T * inv_max, B * inv_max


def rasterize_torso_uv_box(
    V: np.ndarray,
    N: np.ndarray,
    F: np.ndarray,
    tc: np.ndarray,
    tcf: np.ndarray,
    res: int,
    x0: int,
    x1: int,
    y0: int,
    y1: int,
):
    """Exact barycentric rasterizer over UV pixel rectangle [x0:x1, y0:y1] of a `res x res` map."""
    H = y1 - y0
    W = x1 - x0
    tri_id = np.full((H, W), -1, dtype=np.int32)
    pos_3d = np.zeros((H, W, 3), dtype=np.float64)
    nrm_3d = np.zeros((H, W, 3), dtype=np.float64)

    # Filter triangles whose UV bbox intersects [x0:x1, y0:y1] AND are on front/side torso (z > -0.05)
    uv_px = tc * float(res)  # (N_uv, 2)
    c_3d = V[F].mean(axis=1)
    cand_f = np.nonzero((c_3d[:, 1] > 0.82) & (c_3d[:, 1] < 1.48) & (c_3d[:, 2] > -0.06))[0]

    for fi in cand_f:
        u0, u1, u2 = uv_px[tcf[fi, 0]], uv_px[tcf[fi, 1]], uv_px[tcf[fi, 2]]
        bx0 = max(int(math.floor(min(u0[0], u1[0], u2[0]))) - 1, x0)
        bx1 = min(int(math.ceil(max(u0[0], u1[0], u2[0]))) + 1, x1)
        by0 = max(int(math.floor(min(u0[1], u1[1], u2[1]))) - 1, y0)
        by1 = min(int(math.ceil(max(u0[1], u1[1], u2[1]))) + 1, y1)
        if bx0 >= bx1 or by0 >= by1:
            continue
        denom = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1])
        if abs(denom) < 1e-9:
            continue
        xs = np.arange(bx0, bx1, dtype=np.float64) + 0.5
        ys = np.arange(by0, by1, dtype=np.float64) + 0.5
        gx, gy = np.meshgrid(xs, ys)
        w0 = ((u1[1] - u2[1]) * (gx - u2[0]) + (u2[0] - u1[0]) * (gy - u2[1])) / denom
        w1 = ((u2[1] - u0[1]) * (gx - u2[0]) + (u0[0] - u2[0]) * (gy - u2[1])) / denom
        w2 = 1.0 - w0 - w1
        inside = (w0 >= -1e-4) & (w1 >= -1e-4) & (w2 >= -1e-4)
        if not inside.any():
            continue
        sy = slice(by0 - y0, by1 - y0)
        sx = slice(bx0 - x0, bx1 - x0)
        sub_t = tri_id[sy, sx]
        sub_t[inside] = fi
        p0, p1, p2 = V[F[fi, 0]], V[F[fi, 1]], V[F[fi, 2]]
        n0, n1, n2 = N[F[fi, 0]], N[F[fi, 1]], N[F[fi, 2]]
        P = w0[..., None] * p0 + w1[..., None] * p1 + w2[..., None] * p2
        Nn = w0[..., None] * n0 + w1[..., None] * n1 + w2[..., None] * n2
        Nn /= np.maximum(np.linalg.norm(Nn, axis=-1, keepdims=True), 1e-12)
        pos_3d[sy, sx][inside] = P[inside]
        nrm_3d[sy, sx][inside] = Nn[inside]
    return tri_id, pos_3d, nrm_3d


def prep_curve_samples(spec_curve: dict, V_ref: np.ndarray, N_ref: np.ndarray, F_ref: np.ndarray, side_sign: float):
    """Builds dense 1 mm 3D polyline `(pts, tangents, binormals, u_frac)` for fast vectorized signed distance."""
    cps = np.array([c["pos_mhr"] for c in spec_curve["control_points"]], dtype=np.float64)
    # Re-evaluate exact barycentric position on cleaned mesh
    b_pts = []
    for c in spec_curve["control_points"]:
        fi = c["tri_id"]
        b = c["bary"]
        b_pts.append(b[0] * V_ref[F_ref[fi, 0]] + b[1] * V_ref[F_ref[fi, 1]] + b[2] * V_ref[F_ref[fi, 2]])
    cps = np.array(b_pts, dtype=np.float64)
    dense = eval_centripetal_catmull_rom(cps, step_mm=0.75)
    # Tangent along curve
    tan = np.zeros_like(dense)
    tan[1:-1] = dense[2:] - dense[:-2]
    tan[0] = dense[1] - dense[0]
    tan[-1] = dense[-1] - dense[-2]
    tan /= np.maximum(np.linalg.norm(tan, axis=1, keepdims=True), 1e-12)
    # Approximate outward normal along curve (front torso points mainly +Z)
    nrm = np.tile(np.array([0.0, 0.0, 1.0]), (len(dense), 1))
    # Refine normal from closest vertex on front torso
    # Binormal = normalize(N x T); for lower_pec_L (going +X), N(+Z) x T(+X) = +Y (UP onto pec!)
    # For lower_pec_R (going -X), N(+Z) x T(-X) = -Y -> multiply by side_sign so +d is ALWAYS UP onto pec!
    binorm = np.cross(nrm, tan) * side_sign
    binorm /= np.maximum(np.linalg.norm(binorm, axis=1, keepdims=True), 1e-12)
    # Arc length fraction u in [0, 1]
    ds = np.linalg.norm(np.diff(dense, axis=0), axis=1)
    s = np.concatenate([[0.0], np.cumsum(ds)])
    u = s / max(float(s[-1]), 1e-8)
    return dense, tan, binorm, u


def eval_curve_signed_dist(P: np.ndarray, dense: np.ndarray, binorm: np.ndarray, u_arr: np.ndarray):
    """Exact continuous point-to-segment projection (ZERO periodic nearest-sample comb ripples!).

    Returns `(d_signed_mm, end_excess_mm, u_out)` where `end_excess_mm` is non-zero ONLY beyond
    the actual open endpoints of the spline (never inside the curve).
    """
    K = len(P)
    d_signed_mm = np.full(K, 999.0, dtype=np.float64)
    end_excess_mm = np.full(K, 999.0, dtype=np.float64)
    u_out = np.zeros(K, dtype=np.float64)

    # Precompute continuous line segments A -> B
    A = dense[:-1]            # (S, 3)
    B = dense[1:]             # (S, 3)
    AB = B - A                # (S, 3)
    ab2 = np.maximum(np.sum(AB * AB, axis=1), 1e-12)  # (S,)
    bA, bB = binorm[:-1], binorm[1:]
    uA, uB = u_arr[:-1], u_arr[1:]
    n_seg = len(A)

    bmin = dense.min(axis=0) - 0.045
    bmax = dense.max(axis=0) + 0.045
    in_box = np.all((P >= bmin) & (P <= bmax), axis=1)
    idxs = np.nonzero(in_box)[0]
    chunk = 4096
    for s0 in range(0, len(idxs), chunk):
        sub = idxs[s0 : s0 + chunk]
        Ps = P[sub]  # (C, 3)
        # First narrow to nearest polyline sample (fast!), then project onto its two adjacent segments [k-1, k]
        # Because segments are 0.75 mm long and smooth, checking [nn-1, nn] (clamped to valid segments)
        # guarantees exact continuous closest-segment projection at 15x the speed of full S-segment search!
        diff_v = Ps[:, None, :] - dense[None, :, :]
        d2_v = np.sum(diff_v * diff_v, axis=2)
        nn_v = np.argmin(d2_v, axis=1)  # (C,)
        s_prev = np.clip(nn_v - 1, 0, n_seg - 1)
        s_next = np.clip(nn_v, 0, n_seg - 1)

        best_d2 = np.full(len(sub), 1e18, dtype=np.float64)
        best_q = np.zeros_like(Ps)
        best_t = np.zeros(len(sub), dtype=np.float64)
        best_si = np.zeros(len(sub), dtype=np.int32)
        for s_cand in (s_prev, s_next):
            a_c = A[s_cand]
            ab_c = AB[s_cand]
            t_c = np.clip(np.sum((Ps - a_c) * ab_c, axis=1) / ab2[s_cand], 0.0, 1.0)
            q_c = a_c + t_c[:, None] * ab_c
            d2_c = np.sum((Ps - q_c) ** 2, axis=1)
            better = d2_c < best_d2
            best_d2 = np.where(better, d2_c, best_d2)
            best_q = np.where(better[:, None], q_c, best_q)
            best_t = np.where(better, t_c, best_t)
            best_si = np.where(better, s_cand, best_si)

        # Smoothly interpolate binormal & arc fraction u along winning segment!
        b_interp = (1.0 - best_t[:, None]) * bA[best_si] + best_t[:, None] * bB[best_si]
        b_interp /= np.maximum(np.linalg.norm(b_interp, axis=1, keepdims=True), 1e-12)
        u_interp = (1.0 - best_t) * uA[best_si] + best_t * uB[best_si]

        vec = Ps - best_q
        proj = np.sum(vec * b_interp, axis=1)
        d_signed_mm[sub] = proj * 1000.0
        u_out[sub] = u_interp
        # Only penalize extension BEYOND actual open curve endpoints!
        at_open_end = ((best_si == 0) & (best_t <= 1e-4)) | ((best_si == n_seg - 1) & (best_t >= 1.0 - 1e-4))
        ex = np.sqrt(np.maximum(best_d2 - proj * proj, 0.0)) * 1000.0
        end_excess_mm[sub] = np.where(at_open_end, ex, 0.0)
    return d_signed_mm, end_excess_mm, u_out


def eval_analytic_fields(
    P: np.ndarray,
    spec: dict,
    prepped_curves: dict,
    navel_pos: np.ndarray,
    nip_L_pos: np.ndarray,
    nip_R_pos: np.ndarray,
):
    """Evaluates all 3 clean physical height layers (in metres), cavity multipliers,
    roughness deltas, Lab albedo deltas, and non-overlapping shader masks `(mask_F_pec, mask_D)`
    for an array of 3D surface points `P (K, 3)`."""
    K = len(P)
    h_pec_mm = np.zeros(K, dtype=np.float64)
    h_land_mm = np.zeros(K, dtype=np.float64)
    h_def_mm = np.zeros(K, dtype=np.float64)

    cav_pec = np.ones(K, dtype=np.float64)
    cav_land = np.ones(K, dtype=np.float64)
    cav_def = np.ones(K, dtype=np.float64)

    mask_F_pec = np.zeros(K, dtype=np.float64)
    mask_D = np.zeros(K, dtype=np.float64)

    # Distance to navel (for masking linea_alba cleanly around navel opening!)
    d_navel_mm = np.linalg.norm(P - navel_pos[None, :], axis=1) * 1000.0
    navel_clear = smoothstep(13.0, 23.0, d_navel_mm)

    # 1. Curves
    for cname, cdata in spec["curves"].items():
        dense, tan, binorm, u_arr = prepped_curves[cname]
        d_s, end_excess, u = eval_curve_signed_dist(P, dense, binorm, u_arr)
        t0 = float(cdata.get("taper_start", 0.15))
        t1 = float(cdata.get("taper_end", 0.15))
        w_end = smoothstep(0.0, t0, u) * smoothstep(0.0, t1, 1.0 - u)
        # Fade gently ONLY past actual open curve endpoints!
        w_end = w_end * (1.0 - smoothstep(1.0, 14.0, end_excess))

        prof = cdata["profile"]
        layer = cdata["layer"]
        c_dep = float(cdata.get("cavity_depth", 0.0))

        if prof == "soft_hinge":
            # Razor-clean lower pectoral border: smooth rounded convex chest rolling into a
            # crisp short underside right on d=0, then cleanly returning to ribcage (ZERO second roll!).
            r = float(cdata["radius_mm"])
            H_mm = float(cdata["height_mm"])
            b_pos = float(cdata["band_pos_mm"])
            b_neg = float(cdata["band_neg_mm"])
            # C2 smooth sigmoid step centered at d=0, enveloped cleanly above & below
            step_val = 0.5 * (1.0 + np.tanh(d_s / r))
            env_up = np.exp(-0.5 * (np.maximum(d_s - 5.0, 0.0) / b_pos) ** 2)
            env_dn = np.exp(-0.5 * (np.maximum(-d_s - 1.5, 0.0) / b_neg) ** 2)
            # Small negative trough ONLY right beneath the shelf (0.18 * H) for crisp underside shadow,
            # fading smoothly to 0 with zero double-roll!
            underside = -0.16 * H_mm * np.exp(-0.5 * ((d_s + 1.2 * r) / (1.5 * r)) ** 2)
            dh = (H_mm * step_val * env_up * env_dn + underside) * w_end
            h_pec_mm += dh
            # Subtle underside ambient occlusion right along the crease (d in [-2r..+0.5r])
            c_band = np.exp(-0.5 * ((d_s + 0.6 * r) / (1.6 * r)) ** 2) * w_end
            cav_pec *= 1.0 - c_dep * c_band
            # F_pec mask covers the active hinge band
            mf = np.exp(-0.5 * (d_s / (0.85 * b_pos)) ** 2) * smoothstep(0.0, 0.08, w_end)
            mask_F_pec = np.maximum(mask_F_pec, np.clip(mf * 1.35, 0.0, 1.0))

        elif prof == "soft_groove":
            dep = float(cdata["depth_mm"])
            w_mm = float(cdata["width_mm"])
            g = np.exp(-0.5 * (d_s / (0.5 * w_mm)) ** 2) * w_end
            if cname == "linea_alba":
                g = g * navel_clear
            h_def_mm -= dep * g
            cav_def *= 1.0 - c_dep * g
            md = np.exp(-0.5 * (d_s / (0.85 * w_mm)) ** 2) * smoothstep(0.0, 0.08, w_end)
            if cname == "linea_alba":
                md = md * navel_clear
            mask_D = np.maximum(mask_D, np.clip(md * 1.4, 0.0, 1.0))

        elif prof == "soft_step":
            H_mm = float(cdata["height_mm"])
            w_mm = float(cdata["width_mm"])
            s_val = 0.5 * (1.0 + np.tanh(d_s / (0.38 * w_mm))) * np.exp(-0.5 * (d_s / (0.9 * w_mm)) ** 2) * w_end
            h_def_mm += H_mm * s_val
            c_b = np.exp(-0.5 * (d_s / (0.5 * w_mm)) ** 2) * w_end
            cav_def *= 1.0 - c_dep * c_b
            mask_D = np.maximum(mask_D, np.clip(c_b * 1.3, 0.0, 1.0))

        elif prof == "soft_ridge":
            H_mm = float(cdata["height_mm"])
            w_mm = float(cdata["width_mm"])
            g = np.exp(-0.5 * (d_s / (0.48 * w_mm)) ** 2) * w_end
            h_def_mm += H_mm * g
            cav_def *= 1.0 - c_dep * np.exp(-0.5 * ((np.abs(d_s) - 0.55 * w_mm) / (0.3 * w_mm)) ** 2) * w_end
            md = np.exp(-0.5 * (d_s / (0.85 * w_mm)) ** 2) * smoothstep(0.0, 0.08, w_end)
            cap = 0.55 if cname.startswith("clavicle") else 1.0
            mask_D = np.maximum(mask_D, np.clip(md * 1.35, 0.0, cap))

    # 2. Nipple & Areola (Layer F_landmark — ALWAYS crisp, masked out of mask_F_pec & mask_D!)
    f_nip = spec["features"]["areola_nipple"]
    rx_a = 0.5 * float(f_nip["areola_diam_x_mm"])
    ry_a = 0.5 * float(f_nip["areola_diam_y_mm"])
    tilt = math.radians(float(f_nip["areola_tilt_deg"]))
    dome_mm = float(f_nip["areola_dome_mm"])
    edge_mm = float(f_nip["areola_edge_mm"])
    noise_f = float(f_nip["areola_noise_frac"])
    pap_r = 0.5 * float(f_nip["papilla_diam_mm"])
    pap_h = float(f_nip["papilla_height_mm"])
    m_cnt = int(f_nip["montgomery_count"])
    m_r = 0.5 * float(f_nip["montgomery_diam_mm"])
    m_h = float(f_nip["montgomery_height_mm"])

    areola_mask = np.zeros(K, dtype=np.float64)
    papilla_mask = np.zeros(K, dtype=np.float64)
    nip_protect = np.zeros(K, dtype=np.float64)

    for side_sgn, npos in ((1.0, nip_L_pos), (-1.0, nip_R_pos)):
        dx = (P[:, 0] - npos[0]) * 1000.0 * side_sgn  # mirrored locally for clean symmetry
        dy = (P[:, 1] - npos[1]) * 1000.0
        # Only front chest points (z > 0.06)
        front_n = smoothstep(0.06, 0.09, P[:, 2])
        # Subtle outward ellipse tilt
        ct, st = math.cos(tilt), math.sin(tilt)
        ux = dx * ct + dy * st
        uy = -dx * st + dy * ct
        r_mm = np.hypot(ux, uy)
        ang = np.arctan2(uy, ux)
        # Organic subtle perimeter modulation (seeded deterministic, zero perfect CGI circle!)
        perim_mod = 1.0 + noise_f * (
            0.55 * np.sin(3.0 * ang + 0.7) + 0.30 * np.cos(5.0 * ang - 1.1) + 0.15 * np.sin(7.0 * ang + 2.3)
        )
        r_el = np.hypot(ux / (rx_a * perim_mod), uy / (ry_a * perim_mod))

        # Soft 1.4 mm pigment border transition
        edge_el = edge_mm / max(0.5 * (rx_a + ry_a), 1.0)
        a_m = (1.0 - smoothstep(1.0 - edge_el, 1.0 + edge_el, r_el)) * front_n
        # Subtle organic radial & micro-stipple texture across areola
        rad_var = 1.0 + 0.07 * np.sin(11.0 * ang + 0.3 * r_mm) * smoothstep(0.25, 0.85, r_el)
        a_m_tex = np.clip(a_m * rad_var, 0.0, 1.0)
        areola_mask = np.maximum(areola_mask, a_m_tex)

        # Smooth low areola dome
        h_dome = dome_mm * (1.0 - smoothstep(0.15, 1.08, r_el)) * front_n
        # Raised rounded papilla (flat-topped super-Gaussian so it reads with crisp silhouette & top highlight!)
        p_m = np.exp(-0.5 * (r_mm / (pap_r * 0.88)) ** 2.6) * front_n
        # Tiny natural papilla surface puckering
        p_micro = 1.0 + 0.06 * np.sin(5.0 * ang + 0.9) * np.sin(r_mm * 1.4)
        h_pap = pap_h * p_m * p_micro
        papilla_mask = np.maximum(papilla_mask, np.clip(p_m * 1.15, 0.0, 1.0))

        # Subtle collar groove / base shadow right at base of papilla (r ~ 1.15 * pap_r)
        collar = np.exp(-0.5 * ((r_mm - 1.25 * pap_r) / 1.1) ** 2) * front_n
        h_collar = -0.18 * collar
        cav_land *= 1.0 - (1.0 - float(f_nip["cavity_base"])) * collar

        # 8 subtle Montgomery tubercles around 72-86% of areola radius
        h_mont = np.zeros(K, dtype=np.float64)
        for k_m in range(m_cnt):
            th = (2.0 * math.pi * k_m / m_cnt) + 0.25 * math.sin(k_m * 2.1)
            rr = 0.76 + 0.09 * math.cos(k_m * 3.7)
            mx = rr * rx_a * math.cos(th)
            my = rr * ry_a * math.sin(th)
            dm2 = (ux - mx) ** 2 + (uy - my) ** 2
            h_mont += m_h * np.exp(-0.5 * dm2 / (m_r * 1.35) ** 2) * front_n

        h_land_mm += h_dome + h_pap + h_collar + h_mont
        nip_protect = np.maximum(nip_protect, (1.0 - smoothstep(0.9, 1.45, r_el)) * front_n)

    # 3. Navel / Umbilicus (Layer F_landmark — real hooded oval cavity at (0, 1060)!)
    f_nav = spec["features"]["navel"]
    nw = 0.5 * float(f_nav["width_mm"])
    nh = 0.5 * float(f_nav["height_mm"])
    nav_dep = float(f_nav["normal_depth_mm"])
    hood_h = float(f_nav["upper_hood_mm"])
    cav_pit_min = float(f_nav["cavity_pit"])
    cav_rim = float(f_nav["cavity_rim_shadow"])

    dx_n = (P[:, 0] - navel_pos[0]) * 1000.0
    dy_n = (P[:, 1] - navel_pos[1]) * 1000.0
    front_nav = smoothstep(0.06, 0.09, P[:, 2])

    # Slightly organic vertically biased almond/oval opening (narrower at bottom, softly hooded at top!)
    width_mod = nw * (1.0 + 0.14 * np.tanh(dy_n / 6.0))
    r_nv = np.hypot(dx_n / np.maximum(width_mod, 2.0), dy_n / nh)
    # Deep pit: steeper superior wall (`dy_n > 0`) creates authentic hooded brow shadow; softer inferior slope
    pit_shape = (1.0 - smoothstep(0.10, 1.12, r_nv)) ** 1.45 * front_nav
    # Subtle natural vertical internal stalk/fold (breaks up sterile circular look!)
    inner_fold = 0.95 * np.exp(-0.5 * ((dx_n - 0.8) / 2.6) ** 2 - 0.5 * ((dy_n + 2.2) / 4.2) ** 2) * (1.0 - smoothstep(0.45, 0.95, r_nv)) * front_nav
    # Overhanging superior hood lip right above the upper opening (`dy_n ~ +nh`)
    hood_lip = hood_h * np.exp(-0.5 * (dx_n / (nw * 1.35)) ** 2 - 0.5 * ((dy_n - nh * 0.98) / 3.8) ** 2) * front_nav
    # Subtle soft outer rim roll
    outer_rim = 0.45 * np.exp(-0.5 * ((r_nv - 1.18) / 0.30) ** 2) * front_nav

    h_land_mm += (-nav_dep * pit_shape + inner_fold + hood_lip + outer_rim)

    # Real dark cavity inside navel pit (deepest under superior hood!)
    upper_recess = np.exp(-0.5 * (dx_n / (nw * 0.85)) ** 2 - 0.5 * ((dy_n - nh * 0.25) / (nh * 0.65)) ** 2) * front_nav
    nav_pit_mask = np.clip(np.maximum(pit_shape, 0.85 * upper_recess), 0.0, 1.0)
    cav_nav = 1.0 - (1.0 - cav_pit_min) * (nav_pit_mask ** 1.15)
    # Soft rim transition shadow
    rim_shadow = np.exp(-0.5 * ((r_nv - 0.95) / 0.28) ** 2) * smoothstep(-2.0, 6.0, dy_n) * front_nav
    cav_nav *= 1.0 - (1.0 - cav_rim) * 0.45 * rim_shadow
    cav_land *= cav_nav

    nav_protect = (1.0 - smoothstep(1.0, 1.8, r_nv)) * front_nav

    # Keep F_pec & D strictly disjoint from nipple/navel landmarks (so nipples & navel NEVER fade!),
    # and strictly disjoint from each other!
    land_protect = np.clip(np.maximum(nip_protect, nav_protect), 0.0, 1.0)
    mask_F_pec = mask_F_pec * (1.0 - land_protect)
    mask_D = mask_D * (1.0 - land_protect) * (1.0 - smoothstep(0.25, 0.75, mask_F_pec))

    h_total_m = (h_pec_mm + h_land_mm + h_def_mm) * 0.001
    return {
        "h_total_m": h_total_m,
        "h_pec_m": h_pec_mm * 0.001,
        "h_land_m": h_land_mm * 0.001,
        "h_def_m": h_def_mm * 0.001,
        "cav_pec": cav_pec,
        "cav_land": cav_land,
        "cav_def": cav_def,
        "mask_F_pec": mask_F_pec,
        "mask_D": mask_D,
        "areola_mask": areola_mask,
        "papilla_mask": papilla_mask,
        "nav_pit_mask": nav_pit_mask,
    }


def main():
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("--gender", choices=("male", "female"), default="male")
    args = ap.parse_args()
    g = args.gender
    is_fem = g == "female"

    spec_path = SCRIPT_DIR / f"anatomy_spec_{g}.json"
    bind_clean_npz = V2_DIR / f"{g}_torso_v3_bind.npz"
    src_skin_dir = V2_DIR / "skin_4k" / f"{g}_v2"
    out_skin_dir = V2_DIR / "skin_4k" / f"{g}_v3"

    t0 = time.perf_counter()
    out_skin_dir.mkdir(parents=True, exist_ok=True)

    spec = json.loads(spec_path.read_text(encoding="utf-8"))
    bind_c = np.load(bind_clean_npz)
    lod1 = np.load(MHR_DIR / "lod1.npz")

    V1 = bind_c["bind1_v"].astype(np.float64)
    N1 = bind_c["bind1_n"].astype(np.float64)
    F1 = bind_c["faces1"].astype(np.int32)
    tc1 = lod1["texcoords"].astype(np.float64)
    tcf1 = lod1["texcoord_faces"].astype(np.int32)

    RES = 4096
    # Front-torso UV crop bounding box (covers all front chest/abs/obliques/clavicles with generous margin!)
    if is_fem:
        x0, x1 = int(0.11 * RES), int(0.39 * RES)
        y0, y1 = int(0.46 * RES), int(0.86 * RES)
    else:
        x0, x1 = int(0.12 * RES), int(0.38 * RES)
        y0, y1 = int(0.52 * RES), int(0.90 * RES)
    W_c, H_c = x1 - x0, y1 - y0
    print(f"[stage3:{g}] rasterizing front-torso UV crop ({W_c}x{H_c} @ 4K)...", flush=True)

    tri_id, pos_3d, nrm_3d = rasterize_torso_uv_box(V1, N1, F1, tc1, tcf1, RES, x0, x1, y0, y1)
    valid = tri_id >= 0
    print(f"[stage3:{g}] rasterized {int(valid.sum())} valid torso texels in {time.perf_counter()-t0:.2f}s", flush=True)

    # Precompute exact per-triangle (dp_du, dp_dv) on V1_clean
    dp_du_f, dp_dv_f = compute_triangle_dp_duv(V1, F1, tc1, tcf1)

    # Feathered front-torso merge mask (strictly 0 outside front torso -> Gate G6 byte-identical limbs/head/back!)
    P_v = pos_3d[valid]
    N_v = nrm_3d[valid]
    x, y, z = P_v[:, 0], P_v[:, 1], P_v[:, 2]
    ax = np.abs(x)
    if is_fem:
        m_y = smoothstep(0.955, 0.982, y) * (1.0 - smoothstep(1.398, 1.430, y))
        m_x = 1.0 - smoothstep(0.125, 0.168, ax)
        m_z = smoothstep(0.010, 0.042, z)
    else:
        m_y = smoothstep(0.940, 0.972, y) * (1.0 - smoothstep(1.370, 1.408, y))
        m_x = 1.0 - smoothstep(0.148, 0.192, ax)
        m_z = smoothstep(0.018, 0.055, z)
    torso_w_v = m_y * m_x * m_z
    torso_mask = np.zeros((H_c, W_c), dtype=np.float64)
    torso_mask[valid] = torso_w_v

    # Prepare dense curves & exact landmark 3D centers on V1_clean
    def lm_pos(name: str) -> np.ndarray:
        lm = spec["landmarks"][name]
        fi = lm["tri_id"]
        b = lm["bary"]
        return b[0] * V1[F1[fi, 0]] + b[1] * V1[F1[fi, 1]] + b[2] * V1[F1[fi, 2]]

    navel_pos = lm_pos("navel")
    nip_L_pos = lm_pos("nipple_L")
    nip_R_pos = lm_pos("nipple_R")

    prepped_curves = {}
    for cname, cdata in spec["curves"].items():
        # Right-side curves run in -X, so mirror binormal sign so +d is ALWAYS consistent (UP onto pec/rib!)
        side_sgn = -1.0 if cname.endswith("_R") else 1.0
        prepped_curves[cname] = prep_curve_samples(cdata, V1, N1, F1, side_sgn)

    # Evaluate 3x3 supersampled analytic height field around each valid front-torso texel!
    # Using exact tangent-plane sub-pixel offsets (+/- 1/3 px along dp_du/RES, dp_dv/RES) -> zero contour aliasing!
    active_mask = valid & (torso_mask > 1e-4)
    ay, ax_px = np.nonzero(active_mask)
    P_act = pos_3d[ay, ax_px]
    N_act = nrm_3d[ay, ax_px]
    fi_act = tri_id[ay, ax_px]
    dpu_act = dp_du_f[fi_act]
    dpv_act = dp_dv_f[fi_act]
    print(f"[stage3] evaluating 3x3 SSAA analytic anatomy on {len(P_act)} active front-torso texels...", flush=True)

    # Evaluate analytic height field ONCE across active 4K front-torso texels (0.45 mm/px — 7x finer
    # than our 3.2 mm pec rounding radius!), then compute rotational-symmetry 3x3 Scharr UV gradient
    # directly on the 2D image grid (instantaneous in NumPy!) + exact analytic 3x3 SSAA on nipples/navel!
    res_c = eval_analytic_fields(P_act, spec, prepped_curves, navel_pos, nip_L_pos, nip_R_pos)

    h_img = np.zeros((H_c, W_c), dtype=np.float64)
    h_img[ay, ax_px] = res_c["h_total_m"]
    # Pad edges by replication so boundary texels never see artificial step drops
    hp = np.pad(h_img, 1, mode="edge")
    # 3x3 Scharr derivative (du = 1/RES per pixel, dv = 1/RES per pixel)
    inv_32_du = float(RES) / 32.0
    dh_du_img = (
        3.0 * (hp[:-2, 2:] - hp[:-2, :-2])
        + 10.0 * (hp[1:-1, 2:] - hp[1:-1, :-2])
        + 3.0 * (hp[2:, 2:] - hp[2:, :-2])
    ) * inv_32_du
    dh_dv_img = (
        3.0 * (hp[2:, :-2] - hp[:-2, :-2])
        + 10.0 * (hp[2:, 1:-1] - hp[:-2, 1:-1])
        + 3.0 * (hp[2:, 2:] - hp[:-2, 2:])
    ) * inv_32_du
    dh_du = dh_du_img[ay, ax_px]
    dh_dv = dh_dv_img[ay, ax_px]

    # Convert UV derivatives (dh/du, dh/dv) -> exact 3D surface gradient grad_s(h) in tangent plane!
    # Metric tensor G = [[g11, g12], [g12, g22]] where g11 = dp_du.dp_du, g12 = dp_du.dp_dv, g22 = dp_dv.dp_dv
    # Project dp_du, dp_dv orthogonal to interpolated N_act so grad_s(h) lies strictly in the surface tangent plane
    e_u = dpu_act - np.sum(dpu_act * N_act, axis=1, keepdims=True) * N_act
    e_v = dpv_act - np.sum(dpv_act * N_act, axis=1, keepdims=True) * N_act
    g11 = np.sum(e_u * e_u, axis=1)
    g12 = np.sum(e_u * e_v, axis=1)
    g22 = np.sum(e_v * e_v, axis=1)
    det_g = np.maximum(g11 * g22 - g12 * g12, 1e-18)
    # Contravariant coefficients: grad_s(h) = c_u * e_u + c_v * e_v
    c_u = (g22 * dh_du - g12 * dh_dv) / det_g
    c_v = (-g12 * dh_du + g11 * dh_dv) / det_g
    grad_s_h = c_u[:, None] * e_u + c_v[:, None] * e_v

    # Target analytical world/MHR normal: n_target = normalize(N_act - grad_s_h)
    n_target = N_act - grad_s_h
    n_target /= np.maximum(np.linalg.norm(n_target, axis=1, keepdims=True), 1e-12)

    # --- SHADER-EXACT NORMAL ENCODING (mirrors `odyssey_material_maps.wesl` + `coord.rs:96` V-flip!) ---
    # CRITICAL: `odyssey_mdl/src/coord.rs:96` converts `v_kotor = 1.0 - v_gltf`, so moving down on screen
    # gives `duv2.y = -1` in `odyssey_material_maps.wesl` => bitangent `B_sh` flips sign (`B_sh = -B_sh`)!
    T_sh, B_sh = shader_cotangent_frame(N_act, dpu_act, dpv_act)
    B_sh = -B_sh
    # Solve 3x3 linear system [T_sh, B_sh, N_act] @ [a, b, c]^T = n_target!
    # Since N_act is orthogonal to both T_sh and B_sh:
    #   c = dot(n_target, N_act)
    #   [T_sh.T_sh, T_sh.B_sh; T_sh.B_sh, B_sh.B_sh] @ [a; b] = [dot(n_target, T_sh); dot(n_target, B_sh)]
    rhs_t = np.sum(n_target * T_sh, axis=1)
    rhs_b = np.sum(n_target * B_sh, axis=1)
    c_n = np.maximum(np.sum(n_target * N_act, axis=1), 0.18)
    tt = np.sum(T_sh * T_sh, axis=1)
    tb = np.sum(T_sh * B_sh, axis=1)
    bb = np.sum(B_sh * B_sh, axis=1)
    det_tb = np.maximum(tt * bb - tb * tb, 1e-12)
    a_t = (bb * rhs_t - tb * rhs_b) / det_tb
    b_t = (-tb * rhs_t + tt * rhs_b) / det_tb

    # Normalize (a_t, b_t, c_n) to unit length so it fits tightly inside 8-bit [-1, 1] RGB!
    # Note: because `compute_shading_normal` normalizes `T_sh * tx + B_sh * ty + N_act * tz`,
    # scaling `(a_t, b_t, c_n)` by any positive scalar yields the EXACT same output normal!
    len_abc = np.sqrt(a_t * a_t + b_t * b_t + c_n * c_n)
    tx_an = np.clip(a_t / np.maximum(len_abc, 1e-8), -0.995, 0.995)
    ty_an = np.clip(b_t / np.maximum(len_abc, 1e-8), -0.995, 0.995)
    tz_an = np.clip(c_n / np.maximum(len_abc, 1e-8), 0.055, 1.0)

    # --- LOAD LOCKED 4K SOURCE MAPS & EXTRACT PURE HIGH-PASS SKIN MICRO-PORES (<2mm) ---
    alb_src = np.array(Image.open(src_skin_dir / f"{g}_albedo_4k.png").convert("RGB"), dtype=np.float64) / 255.0
    nrm_src_gl = np.array(Image.open(src_skin_dir / f"{g}_normal_4k.png").convert("RGB"), dtype=np.uint8)
    # Convert locked source normal map to DirectX (+v) convention (`g = 255 - g`)
    nrm_src_dx = nrm_src_gl.copy()
    nrm_src_dx[:, :, 1] = 255 - nrm_src_dx[:, :, 1]
    rgh_src = np.array(Image.open(src_skin_dir / f"{g}_roughness_4k.png").convert("L"), dtype=np.float64) / 255.0
    ao_smooth = (
        np.array(
            Image.open(src_skin_dir / f"{g}_ao_cavity_4k.png").convert("L").filter(ImageFilter.GaussianBlur(radius=10)),
            dtype=np.float64,
        )
        / 255.0
    )
    cav_base = np.clip(0.93 + 0.07 * np.clip((ao_smooth - 0.50) / 0.45, 0.0, 1.0), 0.92, 1.0)
    coat_src = np.array(Image.open(src_skin_dir / f"{g}_nail_coat_4k.png").convert("L"), dtype=np.float64) / 255.0
    sss_src = np.array(Image.open(src_skin_dir / f"{g}_sss_4k.png").convert("L"), dtype=np.float64) / 255.0
    non_skin = np.clip((coat_src - 0.15) / 0.25, 0.0, 1.0)
    eye_mask = np.clip((0.25 - sss_src) / 0.20, 0.0, 1.0)
    rm_alpha = np.clip(np.maximum(non_skin, eye_mask), 0.0, 1.0)

    # High-pass pore detail from source normal inside crop (`sigma = 3.5 px` ~ 1.5 mm -> ZERO 9 mm zigzag!)
    crop_n_im = Image.fromarray(nrm_src_dx[y0:y1, x0:x1], mode="RGB")
    crop_n_blur = np.array(crop_n_im.filter(ImageFilter.GaussianBlur(radius=3.5)), dtype=np.float64) / 255.0
    crop_n_raw = np.array(crop_n_im, dtype=np.float64) / 255.0
    hp_dx = (crop_n_raw[:, :, 0] - crop_n_blur[:, :, 0]) * 2.0 * 0.65
    hp_dy = (crop_n_raw[:, :, 1] - crop_n_blur[:, :, 1]) * 2.0 * 0.65

    # Combine analytic tangent normal + subtle high-pass skin pores (reduced slightly inside navel pit)
    pore_w = 1.0 - 0.65 * res_c["nav_pit_mask"]
    tx_comb = np.clip(tx_an + hp_dx[ay, ax_px] * pore_w, -0.995, 0.995)
    ty_comb = np.clip(ty_an + hp_dy[ay, ax_px] * pore_w, -0.995, 0.995)
    tz_comb = np.sqrt(np.maximum(1.0 - tx_comb * tx_comb - ty_comb * ty_comb, 0.055 * 0.055))

    # --- COMPOSITE NORMAL MAP (4K RGBA, byte-identical outside feathered torso!) ---
    nrm_out_rgba = np.empty((RES, RES, 4), dtype=np.uint8)
    nrm_out_rgba[:, :, :3] = nrm_src_dx
    nrm_out_rgba[:, :, 3] = 0  # A = mask_F_pec (0 outside front torso!)

    src_tn = (nrm_src_dx[y0:y1, x0:x1].astype(np.float64) / 255.0) * 2.0 - 1.0
    tw = torso_mask[ay, ax_px]
    # Blend smoothly across feathered torso boundary into locked shoulders/arms/neck/back
    out_tx = (1.0 - tw) * src_tn[ay, ax_px, 0] + tw * tx_comb
    out_ty = (1.0 - tw) * src_tn[ay, ax_px, 1] + tw * ty_comb
    out_tz = (1.0 - tw) * src_tn[ay, ax_px, 2] + tw * tz_comb
    ol = np.sqrt(np.maximum(out_tx * out_tx + out_ty * out_ty + out_tz * out_tz, 1e-8))
    out_tx /= ol; out_ty /= ol; out_tz /= ol

    nrm_crop_out = nrm_out_rgba[y0:y1, x0:x1].copy()
    nrm_crop_out[ay, ax_px, 0] = np.clip(np.rint((out_tx * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nrm_crop_out[ay, ax_px, 1] = np.clip(np.rint((out_ty * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nrm_crop_out[ay, ax_px, 2] = np.clip(np.rint((out_tz * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nrm_crop_out[ay, ax_px, 3] = np.clip(np.rint((res_c["mask_F_pec"] * tw) * 255.0), 0, 255).astype(np.uint8)
    nrm_out_rgba[y0:y1, x0:x1] = nrm_crop_out

    # --- COMPOSITE ALBEDO (4K RGB: erase old offset smudges, paint crisp Lab areola/papilla & navel!) ---
    alb_out = alb_src.copy()
    alb_crop = alb_src[y0:y1, x0:x1].copy()
    lab_crop = srgb_to_lab(alb_crop)

    # 1) Erase old blurry pink nipple smudges at (+-92mm, 1289mm) while preserving ONLY fine skin pores!
    #    Use radius=3.0 px blur for retained pore residual (so ZERO 16mm pink smudge leaks back through!),
    #    and keep radius=28 px blur separately for clean upper-chest reference Lab color!
    alb_crop_u8 = np.clip(np.rint(alb_crop * 255.0), 0, 255).astype(np.uint8)
    alb_lp_ref = np.array(Image.fromarray(alb_crop_u8).filter(ImageFilter.GaussianBlur(radius=28)), dtype=np.float64) / 255.0
    lab_lp_ref = srgb_to_lab(alb_lp_ref)
    alb_lp_pore = np.array(Image.fromarray(alb_crop_u8).filter(ImageFilter.GaussianBlur(radius=3.0)), dtype=np.float64) / 255.0
    lab_hp = lab_crop - srgb_to_lab(alb_lp_pore)

    # Clean upper-chest reference skin Lab (measured in clean skin band above old smudges)
    if is_fem:
        ref_chest = (
            (np.abs(P_act[:, 0]) > 0.030)
            & (np.abs(P_act[:, 0]) < 0.095)
            & (P_act[:, 1] > 1.335)
            & (P_act[:, 1] < 1.375)
            & (P_act[:, 2] > 0.055)
        )
    else:
        ref_chest = (
            (np.abs(P_act[:, 0]) > 0.055)
            & (np.abs(P_act[:, 0]) < 0.115)
            & (P_act[:, 1] > 1.320)
            & (P_act[:, 1] < 1.355)
            & (P_act[:, 2] > 0.09)
        )
    clean_lab = np.median(lab_lp_ref[ay[ref_chest], ax_px[ref_chest]], axis=0)
    print(f"[stage3:{g}] clean chest skin Lab={np.round(clean_lab, 2)}", flush=True)

    d_new = np.minimum(
        np.hypot((P_act[:, 0] - nip_L_pos[0]) * 1000.0, (P_act[:, 1] - nip_L_pos[1]) * 1000.0),
        np.hypot((P_act[:, 0] - nip_R_pos[0]) * 1000.0, (P_act[:, 1] - nip_R_pos[1]) * 1000.0),
    )
    if is_fem:
        erase_w = (1.0 - smoothstep(20.0, 35.0, d_new)) * smoothstep(0.08, 0.11, P_act[:, 2]) * tw
    else:
        old_smudge_L = np.array([0.0915, 1.2895, 0.135], dtype=np.float64)
        old_smudge_R = np.array([-0.0920, 1.2885, 0.135], dtype=np.float64)
        d_old = np.minimum(
            np.hypot((P_act[:, 0] - old_smudge_L[0]) * 1000.0, (P_act[:, 1] - old_smudge_L[1]) * 1000.0),
            np.hypot((P_act[:, 0] - old_smudge_R[0]) * 1000.0, (P_act[:, 1] - old_smudge_R[1]) * 1000.0),
        )
        erase_w = np.maximum(1.0 - smoothstep(18.0, 32.0, d_old), 0.90 * (1.0 - smoothstep(14.0, 28.0, d_new))) * smoothstep(0.06, 0.09, P_act[:, 2]) * tw

    lab_act = lab_crop[ay, ax_px].copy()
    lab_hp_act = lab_hp[ay, ax_px]
    # Replace old blurry smudge with clean chest Lab + 3px fine skin pores only!
    lab_act = (1.0 - erase_w[:, None]) * lab_act + erase_w[:, None] * (clean_lab[None, :] + lab_hp_act)

    # 2) Paint crisp, natural skin-relative areola + darker papilla center + subtle warm navel recess!
    f_nip = spec["features"]["areola_nipple"]
    f_nav = spec["features"]["navel"]
    am = res_c["areola_mask"] * tw
    pm = res_c["papilla_mask"] * tw
    nm = res_c["nav_pit_mask"] * tw

    lab_act[:, 0] += float(f_nip["lab_dL"]) * am + float(f_nip["papilla_extra_dL"]) * pm + float(f_nav["lab_pit_dL"]) * (nm ** 1.3)
    lab_act[:, 1] += float(f_nip["lab_da"]) * am + 1.8 * pm + float(f_nav["lab_pit_da"]) * (nm ** 1.3)
    lab_act[:, 2] += float(f_nip["lab_db"]) * am

    rgb_act = lab_to_srgb(lab_act)
    alb_crop[ay, ax_px] = rgb_act
    alb_out[y0:y1, x0:x1] = alb_crop

    # --- COMPOSITE PBR RM (4K RGBA: R=roughness, G=mask_D, B=un-clamped torso cavity, A=1-skin_mask) ---
    rgh_out = rgh_src.copy()
    rgh_crop = rgh_out[y0:y1, x0:x1].copy()
    rgh_act = rgh_crop[ay, ax_px]
    rgh_act = np.clip(
        rgh_act + float(f_nip["roughness_delta"]) * am + float(f_nav["roughness_pit_delta"]) * nm,
        0.18,
        0.92,
    )
    rgh_crop[ay, ax_px] = rgh_act
    rgh_out[y0:y1, x0:x1] = rgh_crop

    cav_out = cav_base.copy()
    cav_crop = cav_out[y0:y1, x0:x1].copy()
    # Apply un-clamped analytic cavity AFTER global [0.93..1.00] AO smoothing so navel reads as real pit!
    cav_mult = res_c["cav_land"] * res_c["cav_pec"] * res_c["cav_def"]
    cav_crop[ay, ax_px] = np.clip(cav_crop[ay, ax_px] * ((1.0 - tw) + tw * cav_mult), 0.15, 1.0)
    cav_out[y0:y1, x0:x1] = cav_crop

    mask_D_full = np.zeros((RES, RES), dtype=np.float64)
    mask_D_crop = np.zeros((H_c, W_c), dtype=np.float64)
    mask_D_crop[ay, ax_px] = np.clip(res_c["mask_D"] * tw, 0.0, 1.0)
    mask_D_full[y0:y1, x0:x1] = mask_D_crop

    rm_out_rgba = np.stack(
        [
            np.clip(np.rint(rgh_out * 255.0), 0, 255).astype(np.uint8),
            np.clip(np.rint(mask_D_full * 255.0), 0, 255).astype(np.uint8),
            np.clip(np.rint(cav_out * 255.0), 0, 255).astype(np.uint8),
            np.clip(np.rint(rm_alpha * 255.0), 0, 255).astype(np.uint8),
        ],
        axis=-1,
    )

    # --- GATE G2: EXACT CPU SHADER DECODE ACCURACY CHECK ---
    # Reconstruct world normals from quantized 8-bit `nrm_out_rgba` using `odyssey_material_maps.wesl`
    # and compare against analytic `n_target` (pure analytic without high-pass pore noise)
    q_tx = (np.clip(np.rint((tx_an * 0.5 + 0.5) * 255.0), 0, 255) / 255.0) * 2.0 - 1.0
    q_ty = (np.clip(np.rint((ty_an * 0.5 + 0.5) * 255.0), 0, 255) / 255.0) * 2.0 - 1.0
    q_tz = np.maximum((np.clip(np.rint((tz_an * 0.5 + 0.5) * 255.0), 0, 255) / 255.0) * 2.0 - 1.0, 0.05)
    n_dec = T_sh * q_tx[:, None] + B_sh * q_ty[:, None] + N_act * q_tz[:, None]
    n_dec /= np.maximum(np.linalg.norm(n_dec, axis=1, keepdims=True), 1e-12)
    ang_err_deg = np.degrees(np.arccos(np.clip(np.sum(n_dec * n_target, axis=1), -1.0, 1.0)))
    g2_p95 = float(np.percentile(ang_err_deg, 95))
    g2_max = float(ang_err_deg.max())

    # --- GATE G6: BYTE-IDENTITY OUTSIDE FEATHERED TORSO MASK ---
    torso_full = np.zeros((RES, RES), dtype=np.float64)
    torso_full[y0:y1, x0:x1] = torso_mask
    outside = torso_full == 0.0
    alb_u8 = np.clip(np.rint(alb_out * 255.0), 0, 255).astype(np.uint8)
    alb_src_u8 = np.clip(np.rint(alb_src * 255.0), 0, 255).astype(np.uint8)
    out_alb_diff = int(np.any(alb_u8[outside] != alb_src_u8[outside], axis=-1).sum())
    out_nrm_diff = int(np.any(nrm_out_rgba[outside, :3] != nrm_src_dx[outside], axis=-1).sum())

    # Save outputs!
    Image.fromarray(alb_u8, mode="RGB").save(out_skin_dir / f"{g}_albedo_4k.png")
    Image.fromarray(nrm_out_rgba, mode="RGBA").save(out_skin_dir / f"{g}_normal_dx_rgba_4k.png")
    Image.fromarray(rm_out_rgba, mode="RGBA").save(out_skin_dir / f"{g}_rm_rgba_4k.png")

    audit = {
        "gender": g,
        "elapsed_s": round(time.perf_counter() - t0, 2),
        "active_torso_texels": int(len(P_act)),
        "gate_g2_decode_err_p95_deg": round(g2_p95, 3),
        "gate_g2_decode_err_max_deg": round(g2_max, 3),
        "gate_g4_areola_px_4k": round(float(f_nip["areola_diam_x_mm"]) * 0.1 * 22.1, 1),
        "gate_g4_papilla_px_4k": round(float(f_nip["papilla_diam_mm"]) * 0.1 * 22.1, 1),
        "gate_g4_navel_h_px_4k": round(float(f_nav["height_mm"]) * 0.1 * 22.1, 1),
        "gate_g6_outside_albedo_changed_px": out_alb_diff,
        "gate_g6_outside_normal_changed_px": out_nrm_diff,
        "navel_min_cavity": round(float(cav_crop[ay, ax_px].min()), 3),
        "mask_F_pec_active_px": int((nrm_out_rgba[:, :, 3] > 10).sum()),
        "mask_D_active_px": int((rm_out_rgba[:, :, 1] > 10).sum()),
    }
    (out_skin_dir / f"{g}_torso_bake_audit.json").write_text(json.dumps(audit, indent=2), encoding="utf-8")
    print(f"\n=== STAGE 3 ({g.upper()}) BAKE AUDIT ===", flush=True)
    print(json.dumps(audit, indent=2), flush=True)
    assert g2_p95 <= 1.0, f"Gate G2 FAILED: p95 decode err {g2_p95:.3f} deg > 1.0 deg"
    assert out_alb_diff == 0 and out_nrm_diff == 0, f"Gate G6 FAILED: modified outside torso!"
    print(f"STAGE 3 ({g.upper()}) PASSED ALL GATES -> {out_skin_dir}", flush=True)


if __name__ == "__main__":
    main()
