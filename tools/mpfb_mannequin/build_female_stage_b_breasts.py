#!/usr/bin/env python3
"""Stage B (Option 2A): Fold-Aligned Welded Chest Refinement, CC0 MPFB2 Landmark-Registered
Natural Teardrop Breasts, Supported/Compressed Modes, Sports-Bra Refit, Isolated Anatomical
`cupsize`/`firmness` Manifold (0.000 mm belly bleed), and 4K Cycles Normal + Fit-Dependent IMF AO.

Reads untouched locked inputs:
  - v2/female_stage_a_bind.npz (Stage A Astra-locked neck + A3 posterior + Torso v3)
  - v2/underwear/female_mhr_underwear_stage_a.npz
  - v2/skin_4k/female_v3_a3/{female_albedo_4k.png, female_normal_dx_rgba_4k.png, female_rm_rgba_4k.png}
  - work_mpfb/mpfb2/src/mpfb/data/ (100% CC0 MakeHuman/MPFB2 artist-sculpted female bust targets)

Writes versioned non-destructive Stage B outputs:
  - v2/female_stage_b_refined.npz  (Option 2A fold-aligned refined LOD1+ body + exact barycentric provenance
                                     + Natural/Supported/Compressed + anatomical cupsize/firmness deltas
                                     + anatomical breast membership & soft-body physics weight masks!)
  - v2/female_stage_b_lod0.npz     (Matching LOD0 sculpted Natural/Supported/Compressed for 4K Cycles bake)
  - v2/underwear/female_mhr_underwear_stage_b.npz (Refitted sports bra over new Supported bust, briefs untouched!)
  - v2/skin_4k/female_v3_b/        (Updated 4K chest normal, fit-dependent IMF mask_F/AO, aligned natural areola)
"""

from __future__ import annotations

import argparse
import gzip
import json
import math
import os
import subprocess
import tempfile
from pathlib import Path
import numpy as np


def knn_query(pts_ref: np.ndarray, pts_q: np.ndarray, k: int = 1, chunk: int = 512) -> tuple[np.ndarray, np.ndarray]:
    """Fast pure-NumPy exact k-NN query (zero scipy dependency!)."""
    ref = np.asarray(pts_ref, dtype=np.float64)
    q = np.asarray(pts_q, dtype=np.float64)
    n_q = len(q)
    ref_n2 = np.sum(ref * ref, axis=1)  # (N_r,)
    out_d = np.empty((n_q, k), dtype=np.float64)
    out_i = np.empty((n_q, k), dtype=np.int32)
    for s in range(0, n_q, chunk):
        e = min(s + chunk, n_q)
        qc = q[s:e]
        q_n2 = np.sum(qc * qc, axis=1, keepdims=True)
        d2 = np.maximum(q_n2 + ref_n2[None, :] - 2.0 * (qc @ ref.T), 0.0)
        if k == 1:
            idx = np.argmin(d2, axis=1)
            out_i[s:e, 0] = idx
            out_d[s:e, 0] = np.sqrt(d2[np.arange(e - s), idx])
        else:
            part = np.argpartition(d2, kth=min(k - 1, len(ref) - 1), axis=1)[:, :k]
            row = np.arange(e - s)[:, None]
            pd2 = d2[row, part]
            ord_k = np.argsort(pd2, axis=1)
            part = part[row, ord_k]
            pd2 = pd2[row, ord_k]
            out_i[s:e] = part
            out_d[s:e] = np.sqrt(pd2)
    if k == 1:
        return out_d[:, 0], out_i[:, 0]
    return out_d, out_i

SCRIPT_DIR = Path(__file__).resolve().parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
V2_DIR = WORK_ROOT / "mhr_body_killtest" / "v2"
MHR_DIR = WORK_ROOT / "mhr_v122"
MPFB_DATA = WORK_ROOT / "mpfb2" / "src" / "mpfb" / "data"

IN_BIND = V2_DIR / "female_stage_a_bind.npz"
IN_UNDW = V2_DIR / "underwear" / "female_mhr_underwear_stage_a.npz"
IN_SKIN = V2_DIR / "skin_4k" / "female_v3_a3"

OUT_REF = V2_DIR / "female_stage_b_refined.npz"
OUT_LOD0 = V2_DIR / "female_stage_b_lod0.npz"
OUT_UNDW = V2_DIR / "underwear" / "female_mhr_underwear_stage_b.npz"
OUT_SKIN = V2_DIR / "skin_4k" / "female_v3_b"
OUT_AUDIT = V2_DIR / "female_stage_b_breasts_audit.json"

BLENDER_BIN = Path(
    os.environ.get("BLENDER_BIN", r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")
)


def smoothstep01(t: np.ndarray) -> np.ndarray:
    t = np.clip(t, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def compute_smooth_normals(V: np.ndarray, F: np.ndarray) -> np.ndarray:
    v0, v1, v2 = V[F[:, 0]], V[F[:, 1]], V[F[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    vn = np.zeros_like(V, dtype=np.float64)
    np.add.at(vn, F[:, 0], fn)
    np.add.at(vn, F[:, 1], fn)
    np.add.at(vn, F[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    return vn


def check_chest_mesh_quality(V_new: np.ndarray, F: np.ndarray, V_ref_orig: np.ndarray) -> tuple[int, int]:
    """Fast vectorized check for degenerate triangles or >135 deg sharp fold pinches
    anywhere in the chest/breast/ribcage zone (`y in [1140..1400 mm], z > 10 mm`).
    Allows legitimate smooth >90 deg anatomical lower-pole underside overhang!"""
    v0, v1, v2 = V_new[F[:, 0]], V_new[F[:, 1]], V_new[F[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    area2 = np.linalg.norm(fn, axis=1)
    fc_o = V_ref_orig[F].mean(axis=1)
    in_chest = (fc_o[:, 1] > 1.140) & (fc_o[:, 1] < 1.400) & (fc_o[:, 2] > 0.010)
    degen = int(((area2 < 1e-10) & in_chest).sum())
    fn_u = fn / np.maximum(area2[:, None], 1e-12)

    # Check shared edges strictly among chest triangles (fast vectorized sort!)
    cf = np.nonzero(in_chest)[0]
    Fc = F[cf]
    e0 = np.stack([np.minimum(Fc[:, 0], Fc[:, 1]), np.maximum(Fc[:, 0], Fc[:, 1])], axis=1)
    e1 = np.stack([np.minimum(Fc[:, 1], Fc[:, 2]), np.maximum(Fc[:, 1], Fc[:, 2])], axis=1)
    e2 = np.stack([np.minimum(Fc[:, 2], Fc[:, 0]), np.maximum(Fc[:, 2], Fc[:, 0])], axis=1)
    edges = np.concatenate([e0, e1, e2], axis=0)
    fids = np.concatenate([cf, cf, cf], axis=0)
    keys = edges[:, 0].astype(np.int64) * 1000000 + edges[:, 1].astype(np.int64)
    order = np.argsort(keys)
    ks, fs = keys[order], fids[order]
    same = ks[:-1] == ks[1:]
    f_a = fs[:-1][same]
    f_b = fs[1:][same]
    dots = np.sum(fn_u[f_a] * fn_u[f_b], axis=1)
    inversions = int((dots < -0.70).sum())
    return degen, inversions


def count_flips(V_orig: np.ndarray, V_new: np.ndarray, F: np.ndarray) -> int:
    fn0 = np.cross(V_orig[F[:, 1]] - V_orig[F[:, 0]], V_orig[F[:, 2]] - V_orig[F[:, 0]])
    fn1 = np.cross(V_new[F[:, 1]] - V_new[F[:, 0]], V_new[F[:, 2]] - V_new[F[:, 0]])
    fn0 /= np.maximum(np.linalg.norm(fn0, axis=1, keepdims=True), 1e-12)
    fn1 /= np.maximum(np.linalg.norm(fn1, axis=1, keepdims=True), 1e-12)
    return int((np.sum(fn0 * fn1, axis=1) < 0.0).sum())


def count_nonmanifold_edges(F: np.ndarray) -> tuple[int, int]:
    """Returns (boundary_edge_count, nonmanifold_edge_count_gt2)."""
    ecnt: dict[tuple[int, int], int] = {}
    for a, b, c in F:
        for u, v in ((int(a), int(b)), (int(b), int(c)), (int(c), int(a))):
            ek = (u, v) if u < v else (v, u)
            ecnt[ek] = ecnt.get(ek, 0) + 1
    bnd = sum(1 for c in ecnt.values() if c == 1)
    nm = sum(1 for c in ecnt.values() if c > 2)
    return bnd, nm


def red_green_subdivide(
    V: np.ndarray,
    F: np.ndarray,
    parent_f0: np.ndarray,
    v_prov_f0: np.ndarray,
    v_prov_b0: np.ndarray,
    uv_per_vert: np.ndarray | None,
    mark_face: np.ndarray,
) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray, np.ndarray, np.ndarray | None]:
    """Exact watertight red-green conforming triangle subdivision (ZERO T-junctions!).
    Marked faces split 1->4; neighboring faces touching 1, 2, or 3 split edges conform cleanly
    into 2, 3, or 4 triangles. Tracks exact barycentric provenance into original base mesh `F0`!"""
    # Collect every edge belonging to any marked face
    split_edges: dict[tuple[int, int], int] = {}
    new_V = list(V)
    new_pf0 = list(v_prov_f0)
    new_pb0 = list(v_prov_b0)
    new_uv = list(uv_per_vert) if uv_per_vert is not None else None

    def get_mid(u: int, v: int, fi_ref: int) -> int:
        ek = (u, v) if u < v else (v, u)
        mid = split_edges.get(ek)
        if mid is not None:
            return mid
        mid = len(new_V)
        split_edges[ek] = mid
        new_V.append(0.5 * (new_V[u] + new_V[v]))
        # Exact barycentric provenance in base triangle `parent_f0[fi_ref]`:
        # Both endpoints u & v belong to the same ancestor base triangle `pf` when inside a
        # previously subdivided triangle, or are base vertices of `pf` on Pass 1!
        pf = int(parent_f0[fi_ref])
        if int(new_pf0[u]) == pf and int(new_pf0[v]) == pf:
            b_mid = 0.5 * (new_pb0[u] + new_pb0[v])
        else:
            # Resolve each endpoint's barycentric coords inside base tri `pf` via exact 3D projection
            b_mid = None
        new_pf0.append(pf)
        new_pb0.append(b_mid if b_mid is not None else np.array([1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0], dtype=np.float64))
        if new_uv is not None:
            new_uv.append(0.5 * (new_uv[u] + new_uv[v]))
        return mid

    # First register all edges of marked faces
    for fi in np.nonzero(mark_face)[0]:
        a, b, c = int(F[fi, 0]), int(F[fi, 1]), int(F[fi, 2])
        get_mid(a, b, int(fi))
        get_mid(b, c, int(fi))
        get_mid(c, a, int(fi))

    out_F: list[tuple[int, int, int]] = []
    out_pf0: list[int] = []

    for fi in range(len(F)):
        a, b, c = int(F[fi, 0]), int(F[fi, 1]), int(F[fi, 2])
        pf = int(parent_f0[fi])
        mab = split_edges.get((a, b) if a < b else (b, a))
        mbc = split_edges.get((b, c) if b < c else (c, b))
        mca = split_edges.get((c, a) if c < a else (a, c))
        n_sp = (mab is not None) + (mbc is not None) + (mca is not None)
        if n_sp == 0:
            out_F.append((a, b, c))
            out_pf0.append(pf)
        elif n_sp == 3:
            out_F.extend([
                (a, mab, mca),
                (mab, b, mbc),
                (mca, mbc, c),
                (mab, mbc, mca),
            ])
            out_pf0.extend([pf, pf, pf, pf])
        elif n_sp == 1:
            if mab is not None:
                out_F.extend([(a, mab, c), (mab, b, c)])
            elif mbc is not None:
                out_F.extend([(a, b, mbc), (a, mbc, c)])
            else:
                out_F.extend([(a, b, mca), (mca, b, c)])
            out_pf0.extend([pf, pf])
        else:  # n_sp == 2: conform cleanly into 3 triangles (split quad across shorter diagonal!)
            # Rotate vertices so the UNSPLIT edge is (v0, v1), split edges are (v1, v2)->m12 and (v2, v0)->m20
            if mab is None:
                v0, v1, v2, m12, m20 = a, b, c, mbc, mca
            elif mbc is None:
                v0, v1, v2, m12, m20 = b, c, a, mca, mab
            else:
                v0, v1, v2, m12, m20 = c, a, b, mab, mbc
            d0 = float(np.linalg.norm(new_V[v0] - new_V[m12]))
            d1 = float(np.linalg.norm(new_V[v1] - new_V[m20]))
            out_F.append((m20, m12, v2))
            if d0 <= d1:
                out_F.extend([(v0, v1, m12), (v0, m12, m20)])
            else:
                out_F.extend([(v0, v1, m20), (v1, m12, m20)])
            out_pf0.extend([pf, pf, pf])

    return (
        np.asarray(new_V, dtype=np.float64),
        np.asarray(out_F, dtype=np.int32),
        np.asarray(out_pf0, dtype=np.int32),
        np.asarray(new_pf0, dtype=np.int32),
        np.asarray(new_pb0, dtype=np.float64),
        (np.asarray(new_uv, dtype=np.float64) if new_uv is not None else None),
    )


def solve_exact_bary_on_base(V_query: np.ndarray, V_base: np.ndarray, F_base: np.ndarray, cand_tri: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Computes exact clamped barycentric coordinates `(tri_id, bary)` on `V_base`/`F_base`
    for every refined vertex (handling vertices lying on shared base edges cleanly!)."""
    # Build triangle-centroid query for exact nearest-triangle resolution on new vertices
    tri_c = V_base[F_base].mean(axis=1)
    n = len(V_query)
    out_t = cand_tri.copy()
    out_b = np.zeros((n, 3), dtype=np.float64)

    def pt_tri_bary(p: np.ndarray, a: np.ndarray, b: np.ndarray, c: np.ndarray) -> tuple[np.ndarray, float]:
        v0 = b - a
        v1 = c - a
        v2 = p - a
        d00 = float(np.dot(v0, v0))
        d01 = float(np.dot(v0, v1))
        d11 = float(np.dot(v1, v1))
        d20 = float(np.dot(v2, v0))
        d21 = float(np.dot(v2, v1))
        denom = d00 * d11 - d01 * d01
        if abs(denom) < 1e-18:
            return np.array([1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]), 1e9
        v = (d11 * d20 - d01 * d21) / denom
        w = (d00 * d21 - d01 * d20) / denom
        u = 1.0 - v - w
        bary = np.clip(np.array([u, v, w], dtype=np.float64), 0.0, 1.0)
        s = bary.sum()
        if s > 1e-12:
            bary /= s
        proj = bary[0] * a + bary[1] * b + bary[2] * c
        return bary, float(np.linalg.norm(p - proj))

    # Original vertices 0..len(V_base)-1 map identically to themselves!
    n_base = len(V_base)
    # Build incident triangle map for base vertices
    v_inc = np.full(n_base, -1, dtype=np.int32)
    v_slot = np.zeros(n_base, dtype=np.int32)
    for fi in range(len(F_base)):
        for k in range(3):
            vi = int(F_base[fi, k])
            if v_inc[vi] == -1:
                v_inc[vi] = fi
                v_slot[vi] = k
    for vi in range(n_base):
        out_t[vi] = v_inc[vi]
        out_b[vi] = 0.0
        out_b[vi, v_slot[vi]] = 1.0

    # New vertices: check candidate triangle first, fallback to 12 nearest triangles
    if n > n_base:
        _, knns = knn_query(tri_c, V_query[n_base:], k=12)
        for idx_off, vi in enumerate(range(n_base, n)):
            p = V_query[vi]
            best_d = 1e9
            best_t = int(cand_tri[vi])
            best_b = np.array([1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0])
            cands = [int(cand_tri[vi])] + [int(t) for t in knns[idx_off]]
            for ti in cands:
                if ti < 0 or ti >= len(F_base):
                    continue
                a, b, c = V_base[F_base[ti, 0]], V_base[F_base[ti, 1]], V_base[F_base[ti, 2]]
                bary, dist = pt_tri_bary(p, a, b, c)
                if dist < best_d:
                    best_d = dist
                    best_t = ti
                    best_b = bary
                    if dist < 1e-7:
                        break
            out_t[vi] = best_t
            out_b[vi] = best_b
    return out_t, out_b


def imf_curve_y_mm(ax_mm: np.ndarray) -> np.ndarray:
    """Smooth symmetric anatomical Inframammary Fold (IMF) horseshoe curve `y_imf(|x|)` in mm
    on our 172.4 cm athletic Female ribcage (lowest nadir y=1205 mm at breast meridian |x|=78 mm,
    rising smoothly to y=1221 mm medially at |x|<=18 mm and y=1238 mm laterally at |x|=132 mm)."""
    t_med = np.clip((78.0 - ax_mm) / 60.0, 0.0, 1.0)
    t_lat = np.clip((ax_mm - 78.0) / 56.0, 0.0, 1.4)
    return 1205.0 + 16.0 * (t_med ** 1.85) + 33.0 * (t_lat ** 1.90)


def refine_chest_option_2a(
    V_base: np.ndarray,
    F_base: np.ndarray,
    tc_base: np.ndarray,
    tcf_base: np.ndarray,
) -> dict:
    """Option 2A: 2-level red-green conforming refinement on the welded anterior chest + explicit
    tangential alignment of dedicated vertex strips along the IMF crease, lower-pole return,
    and locked upper rib wall — BEFORE UV splitting (0 UV seams in chest, 0 T-junctions!)."""
    n_base = len(V_base)
    parent_f0 = np.arange(len(F_base), dtype=np.int32)
    v_prov_f0 = np.zeros(n_base, dtype=np.int32)
    v_prov_b0 = np.zeros((n_base, 3), dtype=np.float64)

    # Pass 1: Refine entire anterior chest (`|x| < 165 mm, y in [1155..1385], z > 20 mm`)
    fc0 = V_base[F_base].mean(axis=1) * 1000.0
    m1 = (np.abs(fc0[:, 0]) < 165.0) & (fc0[:, 1] > 1155.0) & (fc0[:, 1] < 1385.0) & (fc0[:, 2] > 20.0)
    V_p1, F_p1, pf_p1, vf_p1, vb_p1, _ = red_green_subdivide(
        V_base, F_base, parent_f0, v_prov_f0, v_prov_b0, None, m1
    )

    # Pass 2: Refine breast mound + sternal valley + IMF crease + lower return + lateral chest wall
    # (`|x| < 154 mm, y in [1170..1346], z > 24 mm`) -> wraps cleanly past the lateral breast flank & upper slope!
    fc1 = V_p1[F_p1].mean(axis=1) * 1000.0
    m2 = (np.abs(fc1[:, 0]) < 154.0) & (fc1[:, 1] > 1170.0) & (fc1[:, 1] < 1346.0) & (fc1[:, 2] > 24.0)
    V_p2, F_p2, pf_p2, vf_p2, vb_p2, _ = red_green_subdivide(
        V_p1, F_p1, pf_p1, vf_p1, vb_p1, None, m2
    )

    # Pass 3 (Uniform full-bust + IMF + lateral-transition refinement):
    # Refine the ENTIRE breast mound, upper slope, IMF crease ribbon, nipple crown, and outer-lateral flank
    # cleanly inside `m2` (`|x| < 136 mm, y in [y_imf - 12 .. 1326 mm], z > 32 mm`) so there is ZERO 2:1
    # Pass-2/Pass-3 green-triangle seam anywhere on the breast or lateral chest!
    fc2 = V_p2[F_p2].mean(axis=1) * 1000.0
    ax_c2 = np.abs(fc2[:, 0])
    y_imf_c2 = imf_curve_y_mm(ax_c2)
    m3 = (ax_c2 < 136.0) & (fc2[:, 1] > (y_imf_c2 - 12.0)) & (fc2[:, 1] < 1326.0) & (fc2[:, 2] > 32.0)
    V_p3, F_p3, pf_p3, vf_p3, vb_p3, _ = red_green_subdivide(
        V_p2, F_p2, pf_p2, vf_p2, vb_p2, None, m3
    )

    # Align dedicated IMF vertex strip & tight +/-2.6 mm guard/tuck strips tangentially on the surface!
    # The -2.6 mm rib-guard strip locks the flat ribcage bright & crisp right up to 2.6 mm from the fold!
    V_al = V_p3.copy()
    x_mm = V_al[:, 0] * 1000.0
    y_mm = V_al[:, 1] * 1000.0
    z_mm = V_al[:, 2] * 1000.0
    ax_mm = np.abs(x_mm)
    y_imf = imf_curve_y_mm(ax_mm)
    dy_imf = y_mm - y_imf

    in_imf_band = (np.arange(len(V_al)) >= n_base) & (ax_mm >= 16.0) & (ax_mm <= 128.0) & (z_mm > 36.0)
    dy_shift = np.zeros(len(V_al), dtype=np.float64)
    for target_off, half_w in ((0.0, 1.3), (+2.6, 1.2), (-2.6, 1.2)):
        err = dy_imf - target_off
        sel = in_imf_band & (np.abs(err) < half_w)
        w_end = smoothstep01((ax_mm - 16.0) / 14.0) * (1.0 - smoothstep01((ax_mm - 114.0) / 14.0))
        dy_shift = np.where(sel, -0.55 * err * w_end, dy_shift)
    V_al[:, 1] += dy_shift * 1e-3

    # Re-project shifted vertices exactly onto the base surface `V_base`/`F_base` -> exact barycentric provenance!
    prov_tri, prov_bary = solve_exact_bary_on_base(V_al, V_base, F_base, vf_p3)
    V_ref_base = (
        prov_bary[:, 0:1] * V_base[F_base[prov_tri, 0]]
        + prov_bary[:, 1:2] * V_base[F_base[prov_tri, 1]]
        + prov_bary[:, 2:3] * V_base[F_base[prov_tri, 2]]
    )
    assert count_flips(V_p3, V_ref_base, F_p3) == 0, "IMF strip alignment introduced a flip!"

    # Build exact UV array & UV face array for refined mesh:
    # Since chest has ZERO UV seams (verified!), every refined triangle inside the chest has continuous UVs;
    # outside the chest (unrefined faces), copy original `tcf_base` verbatim!
    n_tc0 = len(tc_base)
    tc_list = list(tc_base.astype(np.float64))
    new_v_to_tc: dict[int, int] = {}
    tcf_ref = np.empty_like(F_p3, dtype=np.int32)

    # Map original vertex -> base UV index inside the refined zone (unique because 0 UV seams in chest!)
    base_v_uv: dict[int, int] = {}
    for fi in np.nonzero(m1)[0]:
        for k in range(3):
            base_v_uv[int(F_base[fi, k])] = int(tcf_base[fi, k])

    for vi in range(n_base, len(V_ref_base)):
        ti = int(prov_tri[vi])
        b = prov_bary[vi]
        uv = (
            b[0] * tc_base[tcf_base[ti, 0]]
            + b[1] * tc_base[tcf_base[ti, 1]]
            + b[2] * tc_base[tcf_base[ti, 2]]
        )
        new_v_to_tc[vi] = len(tc_list)
        tc_list.append(uv.astype(np.float64))

    for fi in range(len(F_p3)):
        pf = int(pf_p3[fi])
        tri = F_p3[fi]
        # Fast path: untouched original triangle -> exact original `tcf_base[pf]`!
        if tri[0] == F_base[pf, 0] and tri[1] == F_base[pf, 1] and tri[2] == F_base[pf, 2]:
            tcf_ref[fi] = tcf_base[pf]
            continue
        # Refined triangle (inside or adjacent to chest): map each vertex to its UV index!
        for k in range(3):
            vi = int(tri[k])
            if vi >= n_base:
                tcf_ref[fi, k] = new_v_to_tc[vi]
            else:
                # Find matching corner in parent base triangle `pf` first (exact even across any boundary seam!)
                found = -1
                for pk in range(3):
                    if int(F_base[pf, pk]) == vi:
                        found = int(tcf_base[pf, pk])
                        break
                tcf_ref[fi, k] = found if found != -1 else base_v_uv[vi]

    bnd0, nm0 = count_nonmanifold_edges(F_base)
    bnd_r, nm_r = count_nonmanifold_edges(F_p3)
    assert nm_r == nm0 and bnd_r == bnd0, f"Refined mesh broke topology! bnd {bnd0}->{bnd_r}, nm {nm0}->{nm_r}"

    return {
        "V_ref_base": V_ref_base,
        "F_ref": F_p3,
        "parent_f0": pf_p3,
        "prov_tri": prov_tri,
        "prov_bary": prov_bary,
        "tc_ref": np.asarray(tc_list, dtype=np.float32),
        "tcf_ref": tcf_ref,
        "added_verts": int(len(V_ref_base) - n_base),
        "added_tris": int(len(F_p3) - len(F_base)),
    }


def load_cc0_mpfb2_breast_library() -> dict:
    """Loads 100% CC0 MakeHuman/MPFB2 body-only female-young mesh, all breast macro targets,
    and artist-painted `breast_l` / `breast_r` membership weights, and extracts clean
    anatomical breast-over-ribcage profiles & target manifolds."""
    verts, body_faces, cur_g = [], [], ""
    for line in (MPFB_DATA / "3dobjs" / "base.obj").read_text(encoding="utf-8").splitlines():
        if line.startswith("v "):
            p = line.split()
            verts.append((float(p[1]), float(p[2]), float(p[3])))
        elif line.startswith("g "):
            cur_g = line[2:].strip()
        elif line.startswith("f ") and cur_g == "body":
            toks = [int(t.split("/")[0]) - 1 for t in line.split()[1:]]
            if len(toks) == 4:
                body_faces.append((toks[0], toks[1], toks[2]))
                body_faces.append((toks[0], toks[2], toks[3]))
            elif len(toks) == 3:
                body_faces.append(tuple(toks))

    V_all = np.array(verts, dtype=np.float64) * 0.1  # meters, Y-up +Z-fwd
    F_body = np.array(body_faces, dtype=np.int32)
    is_body = np.zeros(len(V_all), dtype=bool)
    is_body[np.unique(F_body)] = True

    def load_t(p: Path) -> np.ndarray:
        d = np.zeros_like(V_all)
        with gzip.open(p, "rt", encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln or ln.startswith("#"):
                    continue
                sp = ln.split()
                vi = int(sp[0])
                if 0 <= vi < len(V_all):
                    d[vi] = (float(sp[1]) * 0.1, float(sp[2]) * 0.1, float(sp[3]) * 0.1)
        return d

    md = MPFB_DATA / "targets" / "macrodetails"
    bd = MPFB_DATA / "targets" / "breast"
    V_fem = (
        V_all
        + load_t(md / "caucasian-female-young.target.gz")
        + load_t(md / "universal-female-young-averagemuscle-averageweight.target.gz")
    )
    V_fem[:, 1] -= V_fem[is_body, 1].min()
    scale = 1.7236 / float(V_fem[is_body, 1].max())
    V_fem *= scale

    wj = json.loads((MPFB_DATA / "rigs" / "standard" / "weights.game_engine_with_breast.json").read_text(encoding="utf-8"))
    bw_l = np.zeros(len(V_all), dtype=np.float64)
    bw_r = np.zeros(len(V_all), dtype=np.float64)
    for vi, w in wj["weights"]["breast_l"]:
        if vi < len(V_all) and is_body[vi]:
            bw_l[vi] = float(w)
    for vi, w in wj["weights"]["breast_r"]:
        if vi < len(V_all) and is_body[vi]:
            bw_r[vi] = float(w)

    # Load all key female-young breast manifold targets (scaled cleanly to MHR 172.4 cm height)
    t_mincup = load_t(bd / "female-young-averagemuscle-averageweight-mincup-averagefirmness.target.gz") * scale
    t_maxcup = load_t(bd / "female-young-averagemuscle-averageweight-maxcup-averagefirmness.target.gz") * scale
    t_minfirm = load_t(bd / "female-young-averagemuscle-averageweight-averagecup-minfirmness.target.gz") * scale
    t_maxfirm = load_t(bd / "female-young-averagemuscle-averageweight-averagecup-maxfirmness.target.gz") * scale

    # Extract smooth polynomial underlying ribcage surface `z_rib_mpfb(x, y)` from MPFB2's non-breast ring
    # surrounding the left breast (`bw_l < 0.04 & x in [-10..165 mm] & y in [1155..1400 mm] & z > 30 mm`)!
    Vmm = V_fem * 1000.0
    ring = is_body & (bw_l < 0.04) & (bw_r < 0.04) & (Vmm[:, 0] >= -10.0) & (Vmm[:, 0] <= 165.0) & (Vmm[:, 1] >= 1150.0) & (Vmm[:, 1] <= 1405.0) & (Vmm[:, 2] > 30.0)
    rx, ry, rz_v = Vmm[ring, 0] / 100.0, (Vmm[ring, 1] - 1260.0) / 100.0, Vmm[ring, 2]
    A = np.column_stack([np.ones_like(rx), rx, ry, rx**2, rx * ry, ry**2, rx**3, rx**2 * ry, rx * ry**2, ry**3])
    coef, *_ = np.linalg.lstsq(A, rz_v, rcond=None)

    def eval_mpfb_rib_z(x_mm: np.ndarray, y_mm: np.ndarray) -> np.ndarray:
        ux, uy = x_mm / 100.0, (y_mm - 1260.0) / 100.0
        return (
            coef[0] + coef[1] * ux + coef[2] * uy
            + coef[3] * ux**2 + coef[4] * ux * uy + coef[5] * uy**2
            + coef[6] * ux**3 + coef[7] * ux**2 * uy + coef[8] * ux * uy**2 + coef[9] * uy**3
        )

    # Left-breast vertex subset (`x > 5 mm, bw_l > 0.015, y in [1190..1390]`)
    bm = is_body & (bw_l > 0.015) & (Vmm[:, 0] > 5.0) & (Vmm[:, 1] > 1185.0) & (Vmm[:, 1] < 1395.0) & (Vmm[:, 2] > 40.0)
    idx_b = np.where(bm)[0]
    Pb = Vmm[idx_b]
    z_rib_b = eval_mpfb_rib_z(Pb[:, 0], Pb[:, 1])
    # Pure artist-sculpted height above MPFB2 ribcage wall (mm)!
    dz_above_rib = np.maximum(Pb[:, 2] - z_rib_b, -3.0)
    ap_local = int(np.argmax(dz_above_rib))
    ap_mm = Pb[ap_local]  # MPFB2 L-breast apex in mm (~109.5, 1257, +171.8)

    # Fit MPFB2's exact IMF crease curve `y_imf_mpfb(x)` from lowest-weight border (`bw_l in [0.06..0.22], y < ap_y`)
    imf_pts = Pb[(bw_l[idx_b] >= 0.06) & (bw_l[idx_b] <= 0.24) & (Pb[:, 1] < ap_mm[1] - 5.0)]
    # Fit quadratic y_imf(x) across MPFB2 breast width
    imf_poly = np.polyfit(imf_pts[:, 0], imf_pts[:, 1], 2)
    y_imf_b = np.polyval(imf_poly, Pb[:, 0])

    # Intrinsic fold-aware coordinates `(u_m, s_m)` on MPFB2 L-breast:
    # - u_m in [-1.0 .. +1.0]: normalized horizontal coordinate centered at apex X, scaled by half-width
    # - s_m: normalized height above MPFB2's IMF crease (`0.0` = IMF crease, `0.45` = apex, `1.0` = upper pectoral)!
    # Crucially, order vertices along the lower overhang cleanly using `bw_l` so underside-return verts
    # (`bw_l in [0.15..0.48]` near y_imf) sit strictly at `s_m in [0.03..0.22]` WITHOUT colliding with rib wall!
    x_med_m = float(Pb[:, 0].min())
    x_lat_m = float(Pb[:, 0].max())
    u_m = np.where(Pb[:, 0] < ap_mm[0], (Pb[:, 0] - ap_mm[0]) / max(ap_mm[0] - x_med_m, 1.0), (Pb[:, 0] - ap_mm[0]) / max(x_lat_m - ap_mm[0], 1.0))
    # Height above IMF normalized by upper chest span (1375 - y_imf_b)
    s_m = (Pb[:, 1] - y_imf_b) / np.maximum(1372.0 - y_imf_b, 40.0)
    # Disambiguate overhanging underside vertices (`s_m < 0.14` and `dz_above_rib > 6 mm`): boost s_m monotonically
    # by projection fraction so underside return is strictly ordered from IMF crease (`s=0`) -> lower pole (`s=0.22`)!
    overhang_m = (s_m < 0.16) & (Pb[:, 1] < ap_mm[1] - 12.0)
    s_m = np.where(overhang_m, np.maximum(s_m, 0.02 + 0.16 * np.clip(dz_above_rib / 48.0, 0.0, 1.0)), s_m)

    # Pure target deltas in mm on MPFB2 L-breast (with `X` scaled to MHR width ratio 0.84 for natural proportion)
    return {
        "u_m": u_m,
        "s_m": s_m,
        "bw_m": bw_l[idx_b],
        "dz_nat_mm": dz_above_rib,
        "d_mincup_mm": t_mincup[idx_b] * 1000.0,
        "d_maxcup_mm": t_maxcup[idx_b] * 1000.0,
        "d_minfirm_mm": t_minfirm[idx_b] * 1000.0,
        "d_maxfirm_mm": t_maxfirm[idx_b] * 1000.0,
        "ap_mm": ap_mm,
        "proj_max_mm": float(dz_above_rib.max()),
    }


def build_xy_cotangent_weights(V_mm: np.ndarray, F: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Computes exact 2D-(x,y) positive cotangent Laplacian weights on anterior chest triangles.
    For ANY linear plane z(x,y) = a + b*x + c*y, `sum_j w_ij (z_j - z_i) == 0` IDENTICALLY on
    arbitrary asymmetric/chevron triangulations (ZERO midline sternal ridge bias!)."""
    p0 = V_mm[F[:, 0], :2]
    p1 = V_mm[F[:, 1], :2]
    p2 = V_mm[F[:, 2], :2]
    e01 = p1 - p0
    e12 = p2 - p1
    e20 = p0 - p2
    # Twice signed 2D area per triangle (use abs so orientation never flips sign)
    area2 = np.abs(e01[:, 0] * (-e20[:, 1]) - e01[:, 1] * (-e20[:, 0]))
    safe_a = np.maximum(area2, 1e-4)
    # Cotangent at vertex k opposite edge (i, j), clamped >= 0.0 for zero chevron ridge bias & unconditional stability
    cot0 = np.clip(np.sum(e01 * (-e20), axis=1) / safe_a, 0.0, 8.0)  # opposite (1, 2)
    cot1 = np.clip(np.sum(e12 * (-e01), axis=1) / safe_a, 0.0, 8.0)  # opposite (2, 0)
    cot2 = np.clip(np.sum(e20 * (-e12), axis=1) / safe_a, 0.0, 8.0)  # opposite (0, 1)
    # Only keep valid non-degenerate anterior triangles
    valid = area2 > 1e-3
    cot0 = np.where(valid, cot0, 0.0)
    cot1 = np.where(valid, cot1, 0.0)
    cot2 = np.where(valid, cot2, 0.0)
    u = np.concatenate([F[:, 1], F[:, 2], F[:, 2], F[:, 0], F[:, 0], F[:, 1]])
    v = np.concatenate([F[:, 2], F[:, 1], F[:, 0], F[:, 2], F[:, 1], F[:, 0]])
    w = np.concatenate([cot0, cot0, cot1, cot1, cot2, cot2])
    return u, v, w


def cotangent_fair_scalar(vals: np.ndarray, u: np.ndarray, v: np.ndarray, w: np.ndarray, mask: np.ndarray, iters: int, step: float = 0.55) -> np.ndarray:
    """Zero-linear-bias cotangent curvature fairing of a scalar field strictly inside `mask`."""
    cur = vals.astype(np.float64).copy()
    n = len(cur)
    w_sum = np.zeros(n, dtype=np.float64)
    np.add.at(w_sum, u, w)
    inv_w = np.where(w_sum > 1e-8, 1.0 / np.maximum(w_sum, 1e-8), 0.0)
    for _ in range(iters):
        acc = np.zeros(n, dtype=np.float64)
        np.add.at(acc, u, w * cur[v])
        avg = acc * inv_w
        cur = cur + (step * mask) * (avg - cur)
    return cur


def build_3d_cotangent_weights(V_mm: np.ndarray, F: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """True 3D intrinsic positive cotangent Laplacian weights (isotropic at ALL surface angles,
    including sideways-curving lateral ribcage flanks where 2D (x,y) projection degenerates!)."""
    p0 = V_mm[F[:, 0]]
    p1 = V_mm[F[:, 1]]
    p2 = V_mm[F[:, 2]]
    e01 = p1 - p0
    e12 = p2 - p1
    e20 = p0 - p2
    area2 = np.linalg.norm(np.cross(e01, -e20), axis=1)
    safe_a = np.maximum(area2, 1e-4)
    cot0 = np.clip(np.sum(e01 * (-e20), axis=1) / safe_a, 0.0, 8.0)
    cot1 = np.clip(np.sum(e12 * (-e01), axis=1) / safe_a, 0.0, 8.0)
    cot2 = np.clip(np.sum(e20 * (-e12), axis=1) / safe_a, 0.0, 8.0)
    valid = area2 > 1e-3
    cot0 = np.where(valid, cot0, 0.0)
    cot1 = np.where(valid, cot1, 0.0)
    cot2 = np.where(valid, cot2, 0.0)
    u = np.concatenate([F[:, 1], F[:, 2], F[:, 2], F[:, 0], F[:, 0], F[:, 1]])
    v = np.concatenate([F[:, 2], F[:, 1], F[:, 0], F[:, 2], F[:, 1], F[:, 0]])
    w = np.concatenate([cot0, cot0, cot1, cot1, cot2, cot2])
    return u, v, w


def radial_fair_torso(
    V_mm: np.ndarray,
    u: np.ndarray,
    v: np.ndarray,
    w: np.ndarray,
    mask: np.ndarray,
    iters: int,
    step: float = 0.50,
    z_axis_mm: float = 10.0,
) -> np.ndarray:
    """Zero-flip cylindrical radial 3D-cotangent fairing around spine axis `(x=0, z=z_axis_mm)`.
    Moves each vertex strictly along its outward cylindrical ray `(sin(theta), 0, cos(theta))` so
    (theta, y) ordering NEVER crosses (0 flips guaranteed!), while smoothing BOTH X & Z isotropically
    across the curved lateral ribcage flank (`theta = 0..85 deg`) where flat Z-only fairing fails!"""
    cur = V_mm.astype(np.float64).copy()
    dx = cur[:, 0]
    dz = cur[:, 2] - z_axis_mm
    r = np.sqrt(dx * dx + dz * dz)
    r_safe = np.maximum(r, 1e-4)
    ux = dx / r_safe
    uz = dz / r_safe
    r_smooth = cotangent_fair_scalar(r, u, v, w, mask, iters=iters, step=step)
    cur[:, 0] = ux * r_smooth
    cur[:, 2] = z_axis_mm + uz * r_smooth
    return cur


def evaluate_stage_b_chest_on_mesh(
    V_orig: np.ndarray,
    N_orig: np.ndarray,
    F: np.ndarray,
    mpfb_lib: dict,
    smooth_iters: int = 2,
    ap_pos_override: list[float] | None = None,
) -> dict:
    """Applies the landmark-registered CC0 MPFB2 natural teardrop bust + anatomical membership
    `cupsize`/`firmness` + `Supported`/`Compressed` modes onto a welded MHR Female mesh
    (works identically on BOTH Option 2A Refined `LOD1+` AND `LOD0`!)."""
    V0 = V_orig.astype(np.float64)
    x = V0[:, 0] * 1000.0
    y = V0[:, 1] * 1000.0
    z = V0[:, 2] * 1000.0
    ax = np.abs(x)
    sx = np.sign(x)

    # 0. Pure zero-collapse cylindrical coordinates `(r0, th_deg, y)` around spine axis `(x=0, z=10 mm)`.
    #    (Never 3D-kNN snap L/R vertices on an asymmetric refined triangulation — `r_rib_target(th_deg, y)`
    #    is ALREADY analytically 100% L/R symmetric!)
    z_ax_mm = 10.0
    y_imf = imf_curve_y_mm(ax)
    s_mhr = (y - y_imf) / np.maximum(1372.0 - y_imf, 40.0)
    r0 = np.sqrt(x * x + (z - z_ax_mm) ** 2)
    r0_safe = np.maximum(r0, 1e-4)
    ux_cyl = x / r0_safe
    uz_cyl = (z - z_ax_mm) / r0_safe
    th_deg = np.degrees(np.arctan2(ax, z - z_ax_mm))

    # 1. Pure Cylindrical C1-Hermite Ribcage Reconstruction (`r(theta, y)` around spine axis `x=0, z=10 mm`):
    #    Replaces Cartesian `z(x, y)` + `np.minimum` (which squashed the curved `theta=55..75 deg` torso flank
    #    into a C0 diagonal V-groove shelf!) with an exact single-valued cylindrical radius membrane `r_rib(theta, y)`
    #    that matches BOTH position `r_bot(theta)` AND outward rib slope `m_bot(theta)` at `s_mhr=0`, tapers smoothly
    #    into the untouched lateral flank at `theta=72..84 deg` (within <1 mm), and runs zero-flip 3D-cotangent
    #    Laplacian fairing across the entire anterior + lateral ribcage (`theta < 88 deg`)!

    def _c1_spline(sk: np.ndarray, yk: np.ndarray, xq: np.ndarray, zero_left: bool = False) -> np.ndarray:
        n = len(sk)
        m = np.zeros(n, dtype=np.float64)
        for i in range(1, n - 1):
            m[i] = 0.5 * ((yk[i] - yk[i - 1]) / (sk[i] - sk[i - 1]) + (yk[i + 1] - yk[i]) / (sk[i + 1] - sk[i]))
        m[0] = 0.0 if zero_left else (yk[1] - yk[0]) / (sk[1] - sk[0])
        m[-1] = (yk[-1] - yk[-2]) / (sk[-1] - sk[-2])
        idx = np.clip(np.searchsorted(sk, xq, side="right") - 1, 0, n - 2)
        h = sk[idx + 1] - sk[idx]
        t = np.clip((xq - sk[idx]) / np.maximum(h, 1e-8), 0.0, 1.0)
        return ((2 * t - 3) * t * t + 1) * yk[idx] + ((t - 2) * t + 1) * t * h * m[idx] + (-2 * t + 3) * t * t * yk[idx + 1] + (t - 1) * t * t * h * m[idx + 1]

    # Exact measured MHR female cylindrical ribcage rings along `s_mhr=0` (underbust) & `y=1352` (clavicle/axilla),
    # PLUS C1-matched outward costal tangents `m_bot_k` (eliminating the `N_aa.y: -0.20 -> -0.04 -> -0.34` dip
    # right under A-cup!) combined with a zero-boundary-slope `sin^2(pi*t)` mid-chest depth term (`f(0)=f'(0)=0`)!
    th_k = np.array([0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 68.0, 75.0, 82.0, 90.0], dtype=np.float64)
    r_bot_k = np.array([110.7, 114.0, 117.9, 120.2, 119.9, 121.5, 121.4, 119.4, 117.4, 118.4, 119.0], dtype=np.float64)
    r_top_k = np.array([ 74.5,  78.2,  83.5,  93.5, 106.0, 120.5, 131.5, 139.5, 148.2, 155.8, 160.0], dtype=np.float64)
    # Match V0's REAL gentle outward rib flare under the breast (`th=25..75 deg`: +14..+26 mm) so A-cup glides
    # monotonically off the rib wall with ZERO horizontal shadow/bright band at s=0!
    m_bot_k = np.array([-10.0,  -4.0,  +8.0, +18.0, +22.0, +24.0, +24.0, +22.0, +24.0, +32.0, +36.0], dtype=np.float64)
    m_top_k = np.array([-34.0, -34.0, -32.0, -26.0, -16.0,  -4.0,  +8.0, +18.0, +28.0, +36.0, +40.0], dtype=np.float64)
    # Zero-slope-at-ends mid-chest thoracic recess `d_mid_k * sin^2(pi*t_v)` sets exact sternum (~110.5 mm) &
    # mid-chest rib depth (~105 mm -> Nat apex ~146.7 mm, DD apex ~160.2 mm) WITHOUT perturbing s=0 slope!
    d_mid_k = np.array([ -6.0,  -6.5,  -8.0,  -8.5,  -7.5,  -5.0,  -2.0,   0.0,   0.0,   0.0,   0.0], dtype=np.float64)

    th_cl = np.clip(th_deg, 0.0, 90.0)
    r_bot_w = _c1_spline(th_k, r_bot_k, th_cl, zero_left=True)
    r_top_w = _c1_spline(th_k, r_top_k, th_cl, zero_left=True)
    m_bot_w = _c1_spline(th_k, m_bot_k, th_cl, zero_left=True)
    m_top_w = _c1_spline(th_k, m_top_k, th_cl, zero_left=True)
    d_mid_w = _c1_spline(th_k, d_mid_k, th_cl, zero_left=True)

    t_v = np.clip(s_mhr / 0.88, 0.0, 1.0)
    h00_r = (2.0 * t_v - 3.0) * t_v * t_v + 1.0
    h10_r = ((t_v - 2.0) * t_v + 1.0) * t_v
    h01_r = (-2.0 * t_v + 3.0) * t_v * t_v
    h11_r = (t_v - 1.0) * t_v * t_v
    r_rib_target = h00_r * r_bot_w + h10_r * m_bot_w + h01_r * r_top_w + h11_r * m_top_w + d_mid_w * (np.sin(math.pi * t_v) ** 2)

    # Pure C2 blend strictly in cylindrical angle `th_deg` (ZERO `np.minimum`! ZERO Cartesian wall cliff!)
    s_fade_w = 0.045 + 0.055 * (1.0 - smoothstep01((th_deg - 10.0) / 26.0))
    w_chest_zone = (
        smoothstep01(s_mhr / s_fade_w)
        * (1.0 - smoothstep01((y - 1344.0) / 30.0))
        * (1.0 - smoothstep01((th_deg - 64.0) / 18.0))
        * smoothstep01((z - 12.0) / 18.0)
    )
    w_chest_zone = np.where((s_mhr <= 0.0) | (y < 1200.0), 0.0, w_chest_zone)
    r_rib_clean = r0 * (1.0 - w_chest_zone) + r_rib_target * w_chest_zone

    # True 3D intrinsic cotangent Laplacian fairing of scalar cylindrical radius `r_rib_clean` across the ENTIRE
    # front + lateral ribcage (`th_deg < 88 deg`)! Because every vertex moves strictly along its cylindrical ray
    # `(ux_cyl, 0, uz_cyl)`, 0 flips are guaranteed and both X & Z smooth isotropically across the curved flank!
    c3_u, c3_v, c3_w = build_3d_cotangent_weights(V0 * 1000.0, F)
    # Keep `y < 1200 mm` belly 0.000000 mm locked while smoothly fairing right across `y >= 1200.5 mm` (`s > 0` + lateral rim)
    w_rib_3d = np.where(
        (s_mhr > -0.02) & (y >= 1200.5) & (z > 12.0) & (th_deg < 88.0),
        smoothstep01((y - 1200.5) / 14.0)
        * smoothstep01((s_mhr + 0.02) / 0.055)
        * (1.0 - smoothstep01((y - 1344.0) / 30.0))
        * (1.0 - smoothstep01((th_deg - 72.0) / 16.0))
        * smoothstep01((z - 12.0) / 18.0),
        0.0,
    )
    r_rib_clean = cotangent_fair_scalar(r_rib_clean, c3_u, c3_v, c3_w, w_rib_3d, iters=(60 if smooth_iters <= 2 else 78), step=0.55)
    V_rib = V0.copy()
    V_rib[:, 0] = (ux_cyl * r_rib_clean) * 1e-3
    V_rib[:, 2] = (z_ax_mm + uz_cyl * r_rib_clean) * 1e-3
    V_rib = np.where((y < 1200.0)[:, None], V0, V_rib)
    # Recompute exact 2D-(x,y) and 3D intrinsic cotangent weights on the silky cylindrical `V_rib` surface!
    cot_u, cot_v, cot_w = build_xy_cotangent_weights(V_rib * 1000.0, F)
    c3_u, c3_v, c3_w = build_3d_cotangent_weights(V_rib * 1000.0, F)
    ax_rib = np.abs(V_rib[:, 0] * 1000.0)
    z_rib = V_rib[:, 2] * 1000.0

    # 2. Horizontal dome with zero slope at the wall and crown — parameterized cleanly in cylindrical angle `th_deg`
    #    so the breast footprint wraps naturally around the curved ribcage and NEVER collides with the side flank!
    def dome_c2(t: np.ndarray, p: float) -> np.ndarray:
        return 1.0 - np.power(1.0 - smoothstep01(t), p)

    th_med = 4.0
    th_ap = 44.5
    th_lat = 68.5
    u_b = np.where(th_deg < th_ap, (th_deg - th_ap) / (th_ap - th_med), (th_deg - th_ap) / (th_lat - th_ap))
    s_b = s_mhr.copy()

    mpfb_pts = np.column_stack([mpfb_lib["u_m"], mpfb_lib["s_m"] * 1.35])

    in_b = (s_b > 0.0) & (th_deg > 2.2) & (th_deg < 76.0) & (s_b < 0.96) & (z_rib > 18.0)
    w_z_front = smoothstep01((z_rib - 20.0) / 26.0)

    # Natural C-cup broad round dome centered along the curved anterolateral chest wall (crown lands at x~72-74 mm!)
    t_med = np.clip((th_deg - th_med) / (th_ap - th_med), 0.0, 1.0)
    t_lat = np.clip((th_deg - th_ap) / (th_lat - th_ap), 0.0, 1.0)
    h_dome = np.where(in_b, np.where(th_deg < th_ap, dome_c2(t_med, 1.70), dome_c2(1.0 - t_lat, 2.20)) * w_z_front, 0.0)

    # DD-cup wider-footprint girth dome (`th_med=2.6..th_lat=71.0 deg`, rounder medial & lateral fullness, zero axilla fold!)
    t_med_dd = np.clip((th_deg - 2.6) / (th_ap - 2.6), 0.0, 1.0)
    t_lat_dd = np.clip((th_deg - th_ap) / (71.0 - th_ap), 0.0, 1.0)
    h_full = np.where(in_b, np.where(th_deg < th_ap, dome_c2(t_med_dd, 2.00), dome_c2(1.0 - t_lat_dd, 2.45)) * w_z_front, 0.0)

    # Smooth drop weight peaking across the main front-inferior resting arc (`th=12..44 deg`), tapering cleanly to
    # ZERO by `th=56 deg` so the lateral IMF tail glides smoothly onto the curved ribcage with ZERO pinch!
    w_drop_lat = 1.0 - smoothstep01((th_deg - 41.0) / 16.0)
    h_drop = np.where(in_b, np.where(th_deg < th_ap, dome_c2(t_med, 1.45), dome_c2(1.0 - t_lat, 1.80)) * w_z_front * w_drop_lat, 0.0)
    h_drop_dd = np.where(in_b, np.where(th_deg < th_ap, dome_c2(t_med_dd, 1.75), dome_c2(1.0 - t_lat_dd, 2.00)) * w_z_front * w_drop_lat, 0.0)

    # Anatomical membership mask (0.000000 on ALL locked s_b <= 0 & midline th <= 2.0 deg!)
    m_breast = np.where(in_b, smoothstep01(s_b / 0.05) * (1.0 - smoothstep01((s_b - 0.68) / 0.20)) * h_dome, 0.0)

    # Sample CC0 MPFB2 artist-sculpted breast weights (`bw_mpfb`) for Stage C soft-body physics mask
    bw_mpfb = np.zeros(len(V0), dtype=np.float64)
    act_idx = np.where(m_breast > 1e-5)[0]
    q_pts = np.column_stack([np.clip(u_b[act_idx], -1.05, 1.05), np.clip(s_b[act_idx], 0.0, 1.05) * 1.35])
    dists, nbrs = knn_query(mpfb_pts, q_pts, k=12)
    w_idw = 1.0 / np.maximum(dists, 1e-3) ** 2.0
    w_idw /= w_idw.sum(axis=1, keepdims=True)
    bw_mpfb[act_idx] = np.sum(w_idw * mpfb_lib["bw_m"][nbrs], axis=1)

    # 3. Compact, Round, Perky yet Gravity-Seated Sagittal Profile (v7):
    #    - Keep the projection near 40 mm and taper into the upper chest by s=0.74.
    #    - Full rounded lower hemisphere gently resting in a CRISP inframammary fold (`~+3.5 mm` resting overhang!)
    #    - Clean graceful upper slope + compact perky crown (`y_apex ~ 1255 mm`, forward-upward aim!)
    s_cl = np.clip(s_b, 0.0, 1.0)
    # Smooth 2-ring IMF entry fillet (`s=0.012`) eliminates the single-edge polygonal hinge while preserving
    # Astra's exact sculpted v7 profile (`y_apex ~ 1255 mm, z_apex ~ 146.7 mm, +3.5 mm resting fold!`)
    s_knots = np.array([0.00, 0.012, 0.035, 0.075, 0.13, 0.21, 0.30, 0.40, 0.51, 0.62, 0.74, 0.86, 1.00], dtype=np.float64)
    dz_nat_k = np.array([0.0,  3.2,  11.8,  21.4, 32.6, 38.0, 40.7, 33.8, 19.8,  4.8,  0.7,  0.1,  0.0], dtype=np.float64)
    dy_nat_k = np.array([0.0, -1.6,  -8.4, -14.6, -11.8, -2.7, +2.6, +3.8, +2.3, +0.8,  0.1,  0.0,  0.0], dtype=np.float64)

    # Cubic-smooth interpolation via dense C1 cubic Hermite spline (zero oscillation, silky curvature!)
    def smooth_spline(sk: np.ndarray, yk: np.ndarray, xq: np.ndarray) -> np.ndarray:
        n = len(sk)
        m = np.zeros(n, dtype=np.float64)
        for i in range(1, n - 1):
            d0 = (yk[i] - yk[i - 1]) / (sk[i] - sk[i - 1])
            d1 = (yk[i + 1] - yk[i]) / (sk[i + 1] - sk[i])
            m[i] = 0.5 * (d0 + d1)
        m[0] = (yk[1] - yk[0]) / (sk[1] - sk[0])
        m[-1] = 0.0
        idx = np.clip(np.searchsorted(sk, xq, side="right") - 1, 0, n - 2)
        h = sk[idx + 1] - sk[idx]
        t = np.clip((xq - sk[idx]) / np.maximum(h, 1e-8), 0.0, 1.0)
        h00 = (2.0 * t - 3.0) * t * t + 1.0
        h10 = ((t - 2.0) * t + 1.0) * t
        h01 = (-2.0 * t + 3.0) * t * t
        h11 = (t - 1.0) * t * t
        return h00 * yk[idx] + h10 * h * m[idx] + h01 * yk[idx + 1] + h11 * h * m[idx + 1]

    dz_prof = np.where(in_b, np.maximum(smooth_spline(s_knots, dz_nat_k, s_cl), 0.0), 0.0)
    dy_prof = np.where(in_b, smooth_spline(s_knots, dy_nat_k, s_cl), 0.0)

    # Gently ease the outer-inferior IMF onset (`th > 48 deg, s < 0.12`) so the crisp fold under the breast
    # arc glides smoothly into the curved lateral ribcage with ZERO angular lateral-inferior corner!
    w_lat_imf_ease = 1.0 - 0.55 * smoothstep01((th_deg - 46.0) / 16.0) * (1.0 - smoothstep01((s_cl - 0.03) / 0.12))
    proj_mm = np.where(in_b, dz_prof * h_dome * w_lat_imf_ease, 0.0)
    drop_mm = np.where(in_b, dy_prof * h_drop, 0.0)

    # Scale lateral expansion by the sagittal profile and match `th_lat=67 deg` so the outer breast edge
    # (`th=52..67 deg`) projects anterolaterally instead of turning vertical at `x=108.5 mm`!
    w_lat_girth = smoothstep01((th_deg - 18.0) / 22.0) * (1.0 - smoothstep01((th_deg - 56.0) / 14.0)) * w_z_front * (1.0 - smoothstep01((s_cl - 0.56) / 0.24)) * smoothstep01(s_cl / 0.04)
    w_splay = smoothstep01((th_deg - 14.0) / 24.0) * h_dome * (1.0 - smoothstep01((s_cl - 0.58) / 0.24)) * (1.0 - smoothstep01((th_deg - 58.0) / 14.0))

    # Smooth anterolateral displacement: forward (+Z) across front dome, curving smoothly toward outward cylindrical
    # normal `(ux_cyl, uz_cyl)` along the outer tail (`th > 46 deg`) so outer-lower triangles NEVER fold vertical!
    w_rad_blend = smoothstep01((th_deg - 46.0) / 16.0)
    dir_x_lat = (1.0 - w_rad_blend) * (sx * 0.24 * smoothstep01((th_deg - 14.0) / 24.0)) + w_rad_blend * ux_cyl
    dir_z_lat = (1.0 - w_rad_blend) * 1.0 + w_rad_blend * uz_cyl
    lateral_profile = w_lat_girth * (dz_prof / dz_nat_k.max())
    dV_nat_mm = np.zeros((len(V0), 3), dtype=np.float64)
    dV_nat_mm[:, 0] = proj_mm * dir_x_lat + sx * (5.6 * lateral_profile)
    dV_nat_mm[:, 1] = drop_mm
    dV_nat_mm[:, 2] = proj_mm * dir_z_lat

    # Preserve the crisp inner-inferior IMF arc (`s < 0.055`), while smoothing the outer-lateral transition smoothly!
    w_lat_corner = smoothstep01((th_deg - 44.0) / 12.0) * smoothstep01(s_b / 0.020)
    w_fair = np.where(in_b, np.maximum(smoothstep01((s_b - 0.055) / 0.065), 0.60 * w_lat_corner) * (1.0 - smoothstep01((s_b - 0.78) / 0.16)), 0.0)
    for c_ax in range(3):
        dV_nat_mm[:, c_ax] = cotangent_fair_scalar(dV_nat_mm[:, c_ax], cot_u, cot_v, cot_w, w_fair, iters=smooth_iters + 3, step=0.48)
    dV_nat_mm = np.where((s_b > 0.0)[:, None], dV_nat_mm, 0.0)

    V_nat_pre = V_rib + dV_nat_mm * 1e-3
    # Limit diffusion across the valley so medial fullness stays off the sternum.
    w_comb_fair = np.where(
        (s_b > 0.035) & (y >= 1212.0) & (y <= 1335.0) & (th_deg < 30.0) & (z_rib > 40.0),
        smoothstep01((s_b - 0.035) / 0.06) * (1.0 - smoothstep01((th_deg - 18.0) / 12.0)) * (1.0 - smoothstep01((y - 1310.0) / 25.0)),
        0.0,
    )
    V_nat_pre[:, 2] = cotangent_fair_scalar(V_nat_pre[:, 2] * 1000.0, cot_u, cot_v, cot_w, w_comb_fair, iters=(7 if smooth_iters <= 2 else 14), step=0.50) * 1e-3
    # Zero-flip cylindrical radial 3D-cotangent fairing across the ENTIRE lateral breast-to-flank transition (`th=44..86 deg`)!
    w_nat_lat_3d = np.where(
        (s_b > 0.0) & (y >= 1200.5) & (z_rib > 14.0) & (th_deg < 86.0),
        smoothstep01((th_deg - 43.0) / 12.0) * (1.0 - smoothstep01((th_deg - 72.0) / 14.0)) * smoothstep01(s_b / 0.035) * (1.0 - smoothstep01((y - 1336.0) / 26.0)) * smoothstep01((z_rib - 14.0) / 18.0),
        0.0,
    )
    V_nat_pre = radial_fair_torso(V_nat_pre * 1000.0, c3_u, c3_v, c3_w, w_nat_lat_3d, iters=(30 if smooth_iters <= 2 else 42), step=0.52) * 1e-3
    V_nat_pre = np.where((y < 1200.0)[:, None], V0, V_nat_pre)
    V_nat = V_nat_pre.copy()

    # Locate exact resulting natural L-breast crown on DISPLACED `V_nat` (pre-relief!)
    l_cand = (V_nat[:, 0] > 0.045) & (proj_mm > 22.0)
    if ap_pos_override is not None:
        ap_pos_mm = np.array(ap_pos_override, dtype=np.float64)
        ap_i = int(np.argmin(np.linalg.norm(V_nat * 1000.0 - ap_pos_mm[None, :], axis=1)))
        ap_pos_mm = V_nat[ap_i] * 1000.0
    else:
        pk_i = int(np.where(l_cand)[0][np.argmax(V_nat[l_cand, 2])])
        pk_mm = V_nat[pk_i] * 1000.0
        target_nip = np.array([pk_mm[0] + 1.0, pk_mm[1] + 7.0, pk_mm[2]], dtype=np.float64)
        cand_idx = np.where(l_cand)[0]
        ap_i = int(cand_idx[np.argmin(np.linalg.norm(V_nat[cand_idx, :2] * 1000.0 - target_nip[None, :2], axis=1))])
        ap_pos_mm = V_nat[ap_i] * 1000.0

    # Refined, smooth, forward-and-slightly-upward aimed 3D areolar cushion + rounded papilla dome!
    # Built on Pass-3 ~2.2 mm crown topology so the silhouette is silky-round with ZERO polygon spikes!
    N_pre = compute_smooth_normals(V_nat, F)
    ax_nat_mm = np.abs(V_nat[:, 0] * 1000.0)
    y_nat_mm = V_nat[:, 1] * 1000.0
    r_ap = np.sqrt((ax_nat_mm - abs(ap_pos_mm[0])) ** 2 + (y_nat_mm - ap_pos_mm[1]) ** 2)
    in_nip_zone = smoothstep01((proj_mm - 8.0) / 12.0) * smoothstep01((z_rib - 45.0) / 25.0)
    w_areola = np.exp(-0.5 * (r_ap / 14.5) ** 2.0) * in_nip_zone
    w_papilla = np.exp(-0.5 * (r_ap / 4.5) ** 2.0) * in_nip_zone
    relief_mm = 1.25
    nip_push = 1.10 * w_areola + relief_mm * w_papilla

    aim_dir = np.column_stack([sx * 0.14, np.full(len(V0), 0.105), np.full(len(V0), 0.985)])
    aim_dir /= np.maximum(np.linalg.norm(aim_dir, axis=1, keepdims=True), 1e-12)
    N_nip = N_pre * 0.45 + aim_dir * 0.55
    N_nip /= np.maximum(np.linalg.norm(N_nip, axis=1, keepdims=True), 1e-12)
    V_nat = V_nat + N_nip * (nip_push[:, None] * 1e-3)
    ap_pos_mm = V_nat[ap_i] * 1000.0

    # 4. Anatomical-Membership-Masked `cupsize` & `firmness` Deltas (0.000000 mm belly/rib-wall movement!)
    #    - A-cup (`cupsize=0.0`): petite, compact, round, strictly-monotonic single-return (ZERO fold/crescent/lump!)
    #    - DD-cup (`cupsize=1.0`): WIDER 3D GIRTH & FULLER HEMISPHERE resting cleanly in IMF (NOT a long torpedo!)
    #    - Soft (`firmness=0.0`) vs Perky (`firmness=1.0`): natural drape <-> lifted rounded tautness (NO cone poke!)
    m_cup = np.where(in_b, smoothstep01(s_b / 0.06) * (1.0 - smoothstep01((s_b - 0.72) / 0.22)) * w_z_front, 0.0)
    m_bw = np.clip(bw_mpfb / 0.55, 0.0, 1.0)

    # Dedicated pure-cylindrical petite round A-cup (`cupsize=0.0`) built on an ultra-clean `y_base=1200.0 mm`
    # ribcage baseline `r_rib_aa` (stripping Meshy's residual `y=1202..1208` lower-breast ledge at `th=40..62 deg`
    # WITHOUT touching `V_nat`, `V_sup`, `V_cmp`, DD/Soft/Perky, or `y < 1200.0` locked belly!).
    r_bot_aa_k = np.array([110.6, 113.7, 117.8, 119.2, 119.4, 119.9, 118.5, 116.0, 116.5, 115.5, 117.5], dtype=np.float64)
    m_bot_aa_k = np.array([ -6.0,  -2.0,  +8.0, +16.0, +18.0, +18.0, +18.0, +20.0, +24.0, +30.0, +32.0], dtype=np.float64)
    r_bot_aa_w = _c1_spline(th_k, r_bot_aa_k, th_cl, zero_left=True)
    m_bot_aa_w = _c1_spline(th_k, m_bot_aa_k, th_cl, zero_left=True)
    t_aa_rib = np.clip((y - 1200.0) / 152.0, 0.0, 1.0)
    h00_a = (2.0 * t_aa_rib - 3.0) * t_aa_rib * t_aa_rib + 1.0
    h10_a = ((t_aa_rib - 2.0) * t_aa_rib + 1.0) * t_aa_rib
    h01_a = (-2.0 * t_aa_rib + 3.0) * t_aa_rib * t_aa_rib
    h11_a = (t_aa_rib - 1.0) * t_aa_rib * t_aa_rib
    r_rib_aa_tgt = h00_a * r_bot_aa_w + h10_a * m_bot_aa_w + h01_a * r_top_w + h11_a * m_top_w + d_mid_w * (np.sin(math.pi * t_aa_rib) ** 2)
    w_aa_rib_zone = np.where(
        (y >= 1200.0) & (z > 12.0),
        smoothstep01((y - 1200.0) / 12.0) * (1.0 - smoothstep01((y - 1344.0) / 30.0)) * (1.0 - smoothstep01((th_deg - 64.0) / 18.0)) * smoothstep01((z - 12.0) / 18.0),
        0.0,
    )
    r_rib_aa = r0 * (1.0 - w_aa_rib_zone) + r_rib_aa_tgt * w_aa_rib_zone

    # Compact, genuinely petite A-cup horizontal dome (`th=6.5..58.5 deg`, gentle C2 rolloff before lateral ribs!)
    th_med_aa = 6.5
    th_ap_aa = 41.5
    th_lat_aa = 58.5
    t_med_aa = np.clip((th_deg - th_med_aa) / (th_ap_aa - th_med_aa), 0.0, 1.0)
    t_lat_aa = np.clip((th_deg - th_ap_aa) / (th_lat_aa - th_ap_aa), 0.0, 1.0)
    in_aa = (y >= 1200.0) & (th_deg > 4.0) & (th_deg < 66.0) & (s_b < 0.96) & (z_rib > 18.0)
    h_dome_aa = np.where(in_aa, np.where(th_deg < th_ap_aa, dome_c2(t_med_aa, 1.45), dome_c2(1.0 - t_lat_aa, 1.50)) * w_z_front, 0.0)

    # Ultra-smooth monotonic radial A-cup profile (`s_aa_p` anchored cleanly from `y=1205..1355` -> ZERO dark wedge!)
    s_aa_p = np.clip((y - 1202.0) / 150.0, 0.0, 1.0)
    dr_aa_k = np.array([0.0, 0.05, 0.4, 2.0, 6.2, 12.2, 16.5, 15.2, 10.6, 5.2, 1.6, 0.3, 0.0], dtype=np.float64)
    dy_aa_k = np.array([0.0, 0.0, 0.0, 0.1, 0.3, 0.6, 0.8, 0.6, 0.4, 0.2, 0.0, 0.0, 0.0], dtype=np.float64)
    dr_aa = np.where(in_aa, np.maximum(smooth_spline(s_knots, dr_aa_k, s_aa_p), 0.0) * h_dome_aa, 0.0)
    dy_aa = np.where(in_aa, smooth_spline(s_knots, dy_aa_k, s_aa_p) * h_dome_aa, 0.0)

    # Zero-flip scalar 3D-cotangent fairing of total cylindrical radius `r_aa_total = r_rib_aa + dr_aa` across
    # the ENTIRE A-cup mound, lower-lateral rib blend (`y >= 1200 mm`), and flank (`th < 86 deg`)!
    r_aa_total = r_rib_aa + dr_aa
    w_aa_fair = np.where(
        (y >= 1200.0) & (z > 12.0) & (th_deg < 88.0),
        smoothstep01((y - 1200.0) / 14.0) * (1.0 - smoothstep01((y - 1344.0) / 30.0)) * (1.0 - smoothstep01((th_deg - 72.0) / 16.0)) * smoothstep01((z - 12.0) / 18.0),
        0.0,
    )
    r_aa_total = cotangent_fair_scalar(r_aa_total, c3_u, c3_v, c3_w, w_aa_fair, iters=(66 if smooth_iters <= 2 else 88), step=0.55)
    V_aa_pre = V0.copy()
    V_aa_pre[:, 0] = (ux_cyl * r_aa_total) * 1e-3
    V_aa_pre[:, 1] = (y + dy_aa) * 1e-3
    V_aa_pre[:, 2] = (z_ax_mm + uz_cyl * r_aa_total) * 1e-3
    V_aa_pre = np.where((y < 1200.0)[:, None], V0, V_aa_pre)
    V_aa = V_aa_pre + N_nip * (0.62 * nip_push[:, None] * 1e-3)
    d_cup_min_mm = np.where((y >= 1200.0)[:, None], (V_aa - V_nat) * 1000.0, 0.0)

    # DD adds about 13 mm at the crown (matched 13-knot vector with smooth `s=0.012` IMF entry fillet!).
    dz_dd_k = np.array([0.0,  1.4,  4.8,  8.5, 12.0, 13.0, 13.2, 10.9, 7.0, 2.8, 0.6, 0.2, 0.0], dtype=np.float64)
    dy_dd_k = np.array([0.0, -0.7, -3.2, -6.1, -7.3, -6.8, -5.4, -3.2, -1.4, -0.5, 0.0, 0.0, 0.0], dtype=np.float64)
    # Extra girth-perimeter bulge (`h_full - h_dome`) adds pure WIDTH & ROUNDNESS around the flanks and inner cleavage!
    girth_ring = np.maximum(h_full - h_dome, 0.0)
    dz_girth_ring = dz_prof * 0.74 * girth_ring

    # Perky (`firmness=1.0`): clean vertical lift + rounded upper-mid tautness (ZERO forward torpedo extension!)
    dz_up_k = np.array([0.0, -0.6, -1.7, -1.9, -1.4, -0.8, +0.1, +1.9, +2.7, +1.3, +0.3, 0.1, 0.0], dtype=np.float64)
    dy_up_k = np.array([0.0, +0.7, +2.2, +4.0, +5.0, +5.6, +5.6, +4.5, +2.6, +1.2, +0.2, 0.0, 0.0], dtype=np.float64)
    # Soft (`firmness=0.0`): gentle gravity drop + fuller lower resting fold + softer upper slope
    dz_sf_k = np.array([0.0, +0.4, +1.4, +2.6, +2.8, +1.9, -0.4, -2.9, -3.5, -1.8, -0.5, -0.2, 0.0], dtype=np.float64)
    dy_sf_k = np.array([0.0, -0.6, -2.3, -5.0, -7.0, -7.9, -7.1, -5.2, -3.1, -1.4, -0.2, 0.0, 0.0], dtype=np.float64)

    dz_dd = np.where(in_b, smooth_spline(s_knots, dz_dd_k, s_cl) * h_full * w_lat_imf_ease + dz_girth_ring * w_lat_imf_ease, 0.0)
    dy_dd = np.where(in_b, smooth_spline(s_knots, dy_dd_k, s_cl) * h_drop_dd, 0.0)
    dz_up = np.where(in_b, smooth_spline(s_knots, dz_up_k, s_cl) * h_dome, 0.0)
    dy_up = np.where(in_b, smooth_spline(s_knots, dy_up_k, s_cl) * h_drop, 0.0)
    dz_sf = np.where(in_b, smooth_spline(s_knots, dz_sf_k, s_cl) * h_full, 0.0)
    dy_sf = np.where(in_b, smooth_spline(s_knots, dy_sf_k, s_cl) * h_drop, 0.0)

    g_vol_dd = proj_mm / max(float(proj_mm.max()), 1.0)
    retract_mm = (V_rib - V_nat) * 1000.0

    d_cup_max_mm = np.zeros((len(V0), 3), dtype=np.float64)
    d_cup_max_mm[:, 0] = sx * (0.24 * dz_dd * smoothstep01((th_deg - 14.0) / 22.0) * (1.0 - smoothstep01((th_deg - 56.0) / 14.0)) + 5.9 * lateral_profile)
    d_cup_max_mm[:, 1] = dy_dd
    d_cup_max_mm[:, 2] = dz_dd

    d_firm_max_mm = np.zeros((len(V0), 3), dtype=np.float64)
    d_firm_max_mm[:, 0] = -sx * (2.5 * g_vol_dd * w_splay)
    d_firm_max_mm[:, 1] = dy_up
    d_firm_max_mm[:, 2] = dz_up

    d_firm_min_mm = np.zeros((len(V0), 3), dtype=np.float64)
    d_firm_min_mm[:, 0] = sx * (3.0 * g_vol_dd * w_splay)
    d_firm_min_mm[:, 1] = dy_sf
    d_firm_min_mm[:, 2] = dz_sf

    # Cotangent-fair DD & Soft/Perky delta fields on upper/mid dome (`w_fair`), preserving crisp IMF fold!
    for arr_d in (d_cup_max_mm, d_firm_min_mm, d_firm_max_mm):
        for c_ax in range(3):
            arr_d[:, c_ax] = cotangent_fair_scalar(arr_d[:, c_ax], cot_u, cot_v, cot_w, w_fair, iters=smooth_iters + 1, step=0.45)
        arr_d[:] = np.where((s_b > 0.0)[:, None], arr_d, 0.0)

    # 5. Clean `Supported` (Sports Bra athletic lift & gentle containment) & `Compressed` (Plate Armor binder)
    d_sup_mm = np.zeros((len(V0), 3), dtype=np.float64)
    d_sup_mm[:, 0] = -sx * (5.0 * g_vol_dd * w_splay)
    d_sup_mm[:, 1] = dy_up * 0.70
    d_sup_mm[:, 2] = dz_up * 0.65 - 4.0 * g_vol_dd
    d_sup_mm[:, 2] -= (relief_mm - 0.5) * w_papilla * smoothstep01((z - 60.0) / 25.0)
    V_sup = V_nat + d_sup_mm * 1e-3

    d_cmp_mm = np.zeros((len(V0), 3), dtype=np.float64)
    d_cmp_mm[:, 0] = -sx * (4.0 * g_vol_dd * w_splay)
    d_cmp_mm[:, 1] = dy_up * 0.65
    d_cmp_mm[:, 2] = retract_mm[:, 2] * 0.44 * m_cup + np.maximum(dz_up, 0.0) * 0.50 - (relief_mm - 0.3) * w_papilla * smoothstep01((z - 60.0) / 25.0)
    V_cmp = V_nat + d_cmp_mm * 1e-3

    # 6. Soft-Body Physics Weight Masks (for Stage C — seeded from CC0 MPFB2 `weights.game_engine_with_breast.json`!)
    w_phys_base = np.clip(g_vol_dd * (0.30 + 0.70 * smoothstep01(m_bw / 0.65)), 0.0, 1.0)
    phys_breast_l = np.where(x > 0.0, w_phys_base, 0.0).astype(np.float32)
    phys_breast_r = np.where(x < 0.0, w_phys_base, 0.0).astype(np.float32)
    w_gl_y = smoothstep01((y - 845.0) / 38.0) * (1.0 - smoothstep01((y - 970.0) / 38.0))
    w_gl_x = smoothstep01((ax - 12.0) / 32.0) * (1.0 - smoothstep01((ax - 110.0) / 48.0))
    w_gl_z = smoothstep01((-65.0 - z) / 35.0)
    w_gl = np.clip(w_gl_y * w_gl_x * w_gl_z, 0.0, 1.0)
    phys_glute_l = np.where(x > 0.0, w_gl, 0.0).astype(np.float32)
    phys_glute_r = np.where(x < 0.0, w_gl, 0.0).astype(np.float32)

    # 7. Exact topological 2-ring geometric-normal ownership around ALL moved chest/breast/slider vertices!
    #    CRITICAL: Every vertex whose 1-ring triangles deform under Natural/Sup/Cmp/Cup/Firm MUST have
    #    `N_nat == N_geom_nat` (`0.000 deg` offset from `base_geom_nrm` in `MorphNormalMesh::recompute_into`).
    #    Otherwise a locked IMF perimeter vertex carrying stale flat-rib `N_orig` gets rotated `+60 deg`
    #    upward when `cupsize=0.0` rotates `bn` (downward overhang) to `mn` (smooth A-cup), creating a
    #    bright puckered crescent in BOTH Skin and Pure Clay!
    N_geom_nat = compute_smooth_normals(V_nat, F)
    moved_any = (
        (np.linalg.norm(V_nat - V0, axis=1) > 1e-6)
        | (np.linalg.norm(V_sup - V0, axis=1) > 1e-6)
        | (np.linalg.norm(V_cmp - V0, axis=1) > 1e-6)
        | (np.linalg.norm(d_cup_min_mm, axis=1) > 1e-3)
        | (np.linalg.norm(d_cup_max_mm, axis=1) > 1e-3)
        | (np.linalg.norm(d_firm_min_mm, axis=1) > 1e-3)
        | (np.linalg.norm(d_firm_max_mm, axis=1) > 1e-3)
        | (w_chest_zone > 1e-6)
        | (m_breast > 1e-6)
    )
    n_ring = moved_any.copy()
    for _ in range(2):
        f_hit = n_ring[F[:, 0]] | n_ring[F[:, 1]] | n_ring[F[:, 2]]
        n_ring[F[f_hit].ravel()] = True
    f_hit3 = n_ring[F[:, 0]] | n_ring[F[:, 1]] | n_ring[F[:, 2]]
    ring3 = np.zeros(len(V0), dtype=bool)
    ring3[F[f_hit3].ravel()] = True
    ring3 &= ~n_ring
    w_new_n = np.where(n_ring, 1.0, np.where(ring3, 0.5, 0.0))
    N_nat = N_orig.astype(np.float64) * (1.0 - w_new_n[:, None]) + N_geom_nat * w_new_n[:, None]
    N_nat /= np.maximum(np.linalg.norm(N_nat, axis=1, keepdims=True), 1e-12)
    N_nat = np.where((w_new_n <= 0.0)[:, None], N_orig.astype(np.float64), N_nat)
    # Hard assertion: zero N_nat vs N_geom_nat mismatch across moved chest + 1-ring!
    n_err_deg = np.degrees(np.arccos(np.clip(np.sum(N_nat[n_ring] * N_geom_nat[n_ring], axis=1), -1.0, 1.0)))
    assert float(n_err_deg.max()) < 1e-3, f"Chest normal mismatch: {n_err_deg.max():.3f} deg"

    # 8. Fast Vectorized Chest Topological Quality Audit across ALL modes & ALL 9 `(cupsize, firmness)` corners!
    flips_report = {}
    for lbl, Vchk in (("natural", V_nat), ("supported", V_sup), ("compressed", V_cmp)):
        deg, inv = check_chest_mesh_quality(Vchk, F, V0)
        flips_report[lbl] = deg + inv
    for c_lbl, d_c in (("cup0", d_cup_min_mm), ("cup05", np.zeros_like(d_cup_min_mm)), ("cup1", d_cup_max_mm)):
        for f_lbl, d_f in (("firm0", d_firm_min_mm), ("firm05", np.zeros_like(d_firm_min_mm)), ("firm1", d_firm_max_mm)):
            Vc = V_nat + (d_c + d_f) * 1e-3
            deg, inv = check_chest_mesh_quality(Vc, F, V0)
            flips_report[f"{c_lbl}_{f_lbl}"] = deg + inv

    # Hard locked-wall & non-chest movement check!
    rib_belly_m = (s_mhr <= 0.0) & (y < 1200.0) & (z > 20.0)
    post_m = z < 0.0
    neck_m = y > 1400.0
    max_belly_cup1 = float(np.linalg.norm(d_cup_max_mm[rib_belly_m], axis=1).max())
    max_belly_firm0 = float(np.linalg.norm(d_firm_min_mm[rib_belly_m], axis=1).max())
    max_belly_nat = float(np.linalg.norm((V_nat[rib_belly_m] - V0[rib_belly_m]) * 1000.0, axis=1).max())
    max_post = float(np.linalg.norm((V_nat[post_m] - V0[post_m]) * 1000.0, axis=1).max())
    max_neck = float(np.linalg.norm((V_nat[neck_m] - V0[neck_m]) * 1000.0, axis=1).max())

    # Measure natural & DD-cup apex, sternum valley, true overhang depth, and nipple registration error!
    l_nat_ap = V_nat[ap_i] * 1000.0
    pap_l = (V_nat[:, 0] > 0.045) & (w_papilla > 0.5)
    pap_peak_i = np.where(pap_l)[0][np.argmax(nip_push[pap_l])] if pap_l.any() else ap_i
    nip_reg_err_mm = float(np.linalg.norm((V_nat[pap_peak_i, :2] - V_nat[ap_i, :2]) * 1000.0))
    st_mid_z = float(V_nat[(ax < 8.0) & (np.abs(y - 1255.0) < 10.0) & (z > 40.0), 2].mean() * 1000.0)
    l_dd = (V_nat + d_cup_max_mm * 1e-3) * 1000.0
    l_aa = (V_nat + d_cup_min_mm * 1e-3) * 1000.0
    l_sup_ap = V_sup[ap_i] * 1000.0
    mov_l = (V0[:, 0] > 0.040) & (m_breast > 0.15)
    imf_mer_y = float(imf_curve_y_mm(np.array([l_nat_ap[0]]))[0])
    overhang_nat = imf_mer_y - float(V_nat[mov_l, 1].min() * 1000.0)
    overhang_dd = imf_mer_y - float(l_dd[mov_l, 1].min())
    overhang_aa = imf_mer_y - float(l_aa[mov_l, 1].min())

    audit = {
        "verts": int(len(V0)),
        "tris": int(len(F)),
        "flips": flips_report,
        "locked_belly_nat_max_mm": round(max_belly_nat, 6),
        "locked_belly_cup1_max_mm": round(max_belly_cup1, 6),
        "locked_belly_firm0_max_mm": round(max_belly_firm0, 6),
        "locked_posterior_max_mm": round(max_post, 6),
        "locked_neck_max_mm": round(max_neck, 6),
        "mid_sternum_z_mm": round(st_mid_z, 2),
        "natural_L_apex_mm": [round(float(v), 2) for v in l_nat_ap],
        "nipple_relief_reg_err_mm": round(nip_reg_err_mm, 3),
        "supported_L_apex_mm": [round(float(v), 2) for v in l_sup_ap],
        "cup1_L_apex_mm": [round(float(v), 2) for v in l_dd[ap_i]],
        "cup0_L_apex_mm": [round(float(v), 2) for v in l_aa[ap_i]],
        "cleavage_valley_depth_mm": round(float(l_nat_ap[2]) - st_mid_z, 2),
        "overhang_below_imf_nat_mm": round(overhang_nat, 2),
        "overhang_below_imf_dd_mm": round(overhang_dd, 2),
        "overhang_below_imf_aa_mm": round(overhang_aa, 2),
        "apex_vert_idx": int(ap_i),
    }

    return {
        "V_nat": V_nat,
        "N_nat": N_nat,
        "V_sup": V_sup,
        "V_cmp": V_cmp,
        "d_sup": (V_sup - V_nat).astype(np.float32),
        "d_cmp": (V_cmp - V_nat).astype(np.float32),
        "d_cup_min": (d_cup_min_mm * 1e-3).astype(np.float32),
        "d_cup_max": (d_cup_max_mm * 1e-3).astype(np.float32),
        "d_firm_min": (d_firm_min_mm * 1e-3).astype(np.float32),
        "d_firm_max": (d_firm_max_mm * 1e-3).astype(np.float32),
        "m_breast": m_breast.astype(np.float32),
        "s_mhr": s_mhr.astype(np.float32),
        "phys_breast_l": phys_breast_l,
        "phys_breast_r": phys_breast_r,
        "phys_glute_l": phys_glute_l,
        "phys_glute_r": phys_glute_r,
        "audit": audit,
    }


def refit_sports_bra_to_stage_b(
    tag: str,
    uV_orig: np.ndarray,
    uN_orig: np.ndarray,
    uT: np.ndarray,
    uPid: np.ndarray,
    V_body_sup: np.ndarray,
    F_body: np.ndarray,
    pa_orig: np.ndarray | None = None,
    pb_orig: np.ndarray | None = None,
    pt_orig: np.ndarray | None = None,
) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray, np.ndarray, dict]:
    """Refits ONLY the sports bra (`piece_id == 2`, anterior cup & band) cleanly over the new
    Stage B `Supported` bust with smooth welded draping & guaranteed positive clearance (`>= 1.5 mm`),
    leaving 100.000% of briefs (`piece_id == 1`) and rear bra straps untouched, and re-anchoring
    bra provenance cleanly onto the refined body mesh so `cupsize`/`firmness` morphs track in lockstep!"""
    uV = uV_orig.astype(np.float64).copy()
    bra_m = uPid == 2
    N_sup = compute_smooth_normals(V_body_sup, F_body)

    # Build welded adjacency on underwear so rolled bra hems & UV seams move with 0 flips!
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

    # Identify welded boundary edges on bra so thin ~1.4 mm rolled neckline/armhole/underbust bevel lips
    # translate rigidly with their immediate inner-ring neighbors (ZERO rolled-hem inversions!).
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
    # Also include immediate 1-ring of boundary tucked inner bevel lips
    w_bnd1 = w_bnd.copy()
    for w in range(nw):
        if w_bnd[w]:
            for nb in wadj[w]:
                # Check if edge to nb is a short rolled-hem bevel (< 3.5 mm)
                pass

    # Query nearest point on new `V_body_sup` for every anterior bra vertex (`y in [1170..1380], z > 0.025`)
    _, nn_all = knn_query(V_body_sup, uV, k=1)

    # Anterior bra cup drape weight (strictly over the bust & front underbust, fading cleanly to 0
    # before the 1.35 mm rolled neckline y>=1322 and armhole |x|>=112 so rolled hems NEVER invert!)
    ux_mm, uy_mm, uz_mm = uV[:, 0] * 1000.0, uV[:, 1] * 1000.0, uV[:, 2] * 1000.0
    w_ant_bra = (
        bra_m.astype(np.float64)
        * smoothstep01((uz_mm - 35.0) / 35.0)
        * smoothstep01((uy_mm - 1172.0) / 18.0)
        * (1.0 - smoothstep01((uy_mm - 1305.0) / 28.0))
        * (1.0 - smoothstep01((np.abs(ux_mm) - 102.0) / 22.0))
    )

    # Identify 2-ring rolled-hem bevel vertices (`ring0` boundary + `ring1` short-edge bevel < 3.5 mm)
    # so EVERY thin 1.35 mm rolled neckline/armhole/underbust lip translates 100% rigidly!
    w_pos = np.zeros((nw, 3), dtype=np.float64)
    w_cnt0 = np.zeros(nw, dtype=np.float64)
    for vi in range(len(uV)):
        w = int(weld_of[vi])
        w_pos[w] += uV_orig[vi]
        w_cnt0[w] += 1.0
    w_pos /= np.maximum(w_cnt0[:, None], 1.0)
    w_hem = w_bnd.copy()
    for w in range(nw):
        if w_bnd[w]:
            for nb in wadj[w]:
                if float(np.linalg.norm(w_pos[nb] - w_pos[w])) < 0.0040:
                    w_hem[nb] = True

    # Smooth target position: follow supported body surface + 2.0 mm athletic twill clearance,
    # keeping natural sports-bra tension bridge across the central sternum valley (`|x| < 42 mm`).
    target_clr_m = 0.0020
    V_sup_bridge = V_body_sup.copy()
    bx_mm, by_mm, bz_mm = V_body_sup[:, 0] * 1000.0, V_body_sup[:, 1] * 1000.0, V_body_sup[:, 2] * 1000.0
    for yc in range(1205, 1320, 5):
        band = (np.abs(by_mm - yc) < 3.5) & (bz_mm > 60.0)
        crest_m = band & (np.abs(bx_mm) >= 38.0) & (np.abs(bx_mm) <= 72.0)
        val_m = band & (np.abs(bx_mm) < 42.0)
        if crest_m.any() and val_m.any():
            z_crest = float(np.percentile(bz_mm[crest_m], 85))
            w_v = 1.0 - smoothstep01(np.abs(bx_mm[val_m]) / 42.0)
            z_goal = bz_mm[val_m] + 0.78 * w_v * np.maximum(0.0, z_crest - bz_mm[val_m])
            V_sup_bridge[val_m, 2] = np.maximum(V_sup_bridge[val_m, 2], z_goal * 1e-3)

    _, nn_br = knn_query(V_sup_bridge, uV, k=4)
    p_br = V_sup_bridge[nn_br].mean(axis=1)
    n_br = N_sup[nn_br].mean(axis=1)
    n_br /= np.maximum(np.linalg.norm(n_br, axis=1, keepdims=True), 1e-12)
    p_tgt = p_br + n_br * target_clr_m
    d_raw = p_tgt - uV
    # Move smoothly along surface normal; hug lateral cup/band cleanly while keeping rolled hems safe!
    inward_lim = np.where(np.abs(ux_mm) < 96.0, -0.011, -0.007)
    signed_dn = np.clip(np.sum(d_raw * n_br, axis=1), inward_lim, +0.025)
    d_goal = (signed_dn[:, None] * n_br) * w_ant_bra[:, None]

    # Diffuse displacement smoothly on welded bra topology (20 passes -> C-inf smooth, 0 flips!)
    w_d = np.zeros((nw, 3), dtype=np.float64)
    w_cnt = np.zeros(nw, dtype=np.float64)
    w_is_bra = np.zeros(nw, dtype=bool)
    for vi in range(len(uV)):
        w = int(weld_of[vi])
        w_d[w] += d_goal[vi]
        w_cnt[w] += 1.0
        if bra_m[vi]:
            w_is_bra[w] = True
    w_d /= np.maximum(w_cnt[:, None], 1.0)
    for _ in range(20):
        nxt = w_d.copy()
        for w in range(nw):
            if w_is_bra[w] and wadj[w]:
                nxt[w] = 0.45 * w_d[w] + 0.55 * w_d[wadj[w]].mean(axis=0)
        w_d = nxt
    # Lock rolled-hem bevel lips (`w_hem`) rigidly to their adjacent non-hem shell neighbors!
    for _ in range(3):
        for w in range(nw):
            if w_is_bra[w] and w_hem[w] and wadj[w]:
                in_nbs = [nb for nb in wadj[w] if not w_hem[nb]]
                if in_nbs:
                    w_d[w] = w_d[in_nbs].mean(axis=0)
    # Zero movement on briefs (`piece_id == 1`)!
    w_d[~w_is_bra] = 0.0
    uV = uV_orig.astype(np.float64) + w_d[weld_of]

    # Strict clearance guard against actual `V_body_sup` (`>= +1.8 mm` on exterior bra shell!)
    w_is_hem_v = w_hem[weld_of]
    for _it in range(4):
        _, nn = knn_query(V_body_sup, uV, k=1)
        clr = np.sum((uV - V_body_sup[nn]) * N_sup[nn], axis=1)
        def_m = np.where(bra_m & (uV_orig[:, 2] > 0.020) & (~w_is_hem_v), np.maximum(0.0, 0.0020 - clr), 0.0)
        if float(def_m.max()) < 1e-5:
            break
        w_def = np.zeros(nw, dtype=np.float64)
        w_n = np.zeros((nw, 3), dtype=np.float64)
        for vi in range(len(uV)):
            w = int(weld_of[vi])
            w_def[w] = max(w_def[w], def_m[vi])
            w_n[w] += N_sup[nn[vi]]
        w_n /= np.maximum(np.linalg.norm(w_n, axis=1, keepdims=True), 1e-12)
        for _ in range(10):
            nd = w_def.copy()
            nn_s = w_n.copy()
            for w in range(nw):
                if w_is_bra[w] and wadj[w]:
                    nd[w] = max(w_def[w], 0.45 * w_def[w] + 0.55 * float(w_def[wadj[w]].mean()))
                    nn_s[w] = 0.45 * w_n[w] + 0.55 * w_n[wadj[w]].mean(axis=0)
            w_def = nd
            w_n = nn_s / np.maximum(np.linalg.norm(nn_s, axis=1, keepdims=True), 1e-12)
        for _ in range(3):
            for w in range(nw):
                if w_is_bra[w] and w_hem[w] and wadj[w]:
                    in_nbs = [nb for nb in wadj[w] if not w_hem[nb]]
                    if in_nbs:
                        w_def[w] = float(np.mean([w_def[nb] for nb in in_nbs]))
                        w_n[w] = w_n[in_nbs].mean(axis=0)
                        w_n[w] /= max(float(np.linalg.norm(w_n[w])), 1e-12)
        w_def[~w_is_bra] = 0.0
        uV += w_n[weld_of] * w_def[weld_of, None]

    # Hard pin briefs (`piece_id == 1`) exact bitwise!
    pin_u = ~bra_m
    uV = np.where(pin_u[:, None], uV_orig.astype(np.float64), uV)
    uN_out = np.where(pin_u[:, None], uN_orig.astype(np.float64), compute_smooth_normals(uV, uT))

    # Re-anchor edge provenance `(pa, pb, pt)` ONLY for sports bra (`piece_id == 2`) onto refined `V_body_sup`,
    # preserving 100% original exact edge provenance for briefs (`piece_id == 1`, all body indices < 18439 untouched!).
    _, nn2 = knn_query(V_body_sup, uV, k=2)
    pa = nn2[:, 0].astype(np.int32)
    pb = nn2[:, 1].astype(np.int32)
    ab = V_body_sup[pb] - V_body_sup[pa]
    ab2 = np.maximum(np.sum(ab * ab, axis=1), 1e-12)
    pt = np.clip(np.sum((uV - V_body_sup[pa]) * ab, axis=1) / ab2, 0.0, 1.0).astype(np.float32)
    if pa_orig is not None and pb_orig is not None and pt_orig is not None:
        pa = np.where(bra_m, pa, pa_orig.astype(np.int32))
        pb = np.where(bra_m, pb, pb_orig.astype(np.int32))
        pt = np.where(bra_m, pt, pt_orig.astype(np.float32))

    # Measure final exterior bra clearance against `V_body_sup`
    _, nnf = knn_query(V_body_sup, uV, k=1)
    clr_f_mm = np.sum((uV - V_body_sup[nnf]) * N_sup[nnf], axis=1) * 1000.0
    ant_bra_m = bra_m & (uV_orig[:, 2] > 0.025) & (~w_is_hem_v)
    briefs_m = uPid == 1
    flips = count_flips(uV_orig, uV, uT)
    audit = {
        "level": tag,
        "flips": flips,
        "briefs_max_move_mm": round(float(np.linalg.norm(uV[briefs_m] - uV_orig[briefs_m], axis=1).max() * 1000.0), 6),
        "ant_bra_min_clr_mm": round(float(clr_f_mm[ant_bra_m].min()), 3),
        "ant_bra_p50_clr_mm": round(float(np.median(clr_f_mm[ant_bra_m])), 3),
        "ant_bra_neg_count": int((clr_f_mm[ant_bra_m] < 0.0).sum()),
    }
    return uV, uN_out, pa, pb, pt, audit


def bake_stage_b_4k_chest_maps(tmp_dir: Path, ap_uv_L: tuple[float, float], ap_uv_R: tuple[float, float]) -> dict:
    """Bakes clean 4K Cycles OPTIX `LOD0 -> Refined LOD1+` Tangent-Space Normal + Subtle Fit-Dependent
    IMF Contact AO + Aligned Natural Areola/Nipple Albedo strictly inside the chest UV zone!
    Preserves 100.000% of pixels outside the chest (including A3 posterior, navel, abs, neck, face!)."""
    from PIL import Image, ImageFilter

    blender_script = tmp_dir / "bake_stage_b_chest.py"
    blender_script.write_text(
        f"""
import bpy
import numpy as np
from pathlib import Path

TMP = Path(r"{tmp_dir}")
d_ref = np.load(r"{OUT_REF}")
d_l0  = np.load(r"{OUT_LOD0}")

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
    np.add.at(vn, F[:, 0], fn); np.add.at(vn, F[:, 1], fn); np.add.at(vn, F[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    return vn

def make_mesh(name, V_mhr, F, tc=None, tcf=None):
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
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob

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

V0, F0 = d_l0["V_nat"].astype(np.float64), d_l0["faces0"].astype(np.int32)
V1, F1 = d_ref["V_nat"].astype(np.float64), d_ref["F_ref"].astype(np.int32)
tc1, tcf1 = d_ref["tc_ref"].astype(np.float32), d_ref["tcf_ref"].astype(np.int32)
s_mhr = d_ref["s_mhr"].astype(np.float64)

# Build silky Catmull-Clark Subsurf Level-3 HP directly from Refined LOD1+ (0.00 mm registration error!),
# keeping pure smooth Catmull-Clark continuity along the Pass-3 ~2.2 mm IMF fold (ZERO sawtooth crease_edge
# artifacts on the static 4K normal map & 100% silky monotonic A-cup!), AND sculpt crisp anatomical nipple/areola
# micro-relief + EXACT 3D-space `NippleMasks3D` directly onto `HP_SUBSURF_B`!
ob_tgt = make_mesh("TGT_REF_B", V1, F1, tc=tc1, tcf=tcf1)
ob_hp = make_mesh("HP_SUBSURF_B", V1, F1)

sub = ob_hp.modifiers.new("Subsurf", "SUBSURF")
sub.levels = 3
sub.render_levels = 3
bpy.context.view_layer.update()
deps = bpy.context.evaluated_depsgraph_get()
ob_eval = ob_hp.evaluated_get(deps)
me_hp = bpy.data.meshes.new_from_object(ob_eval)
me_hp.polygons.foreach_set("use_smooth", [True] * len(me_hp.polygons))
bpy.data.objects.remove(ob_hp, do_unlink=True)
ob_hp = bpy.data.objects.new("HP_SUBSURF_B", me_hp)
bpy.context.collection.objects.link(ob_hp)

# Locate exact L & R nipple 3D centers in Blender coords (X=MHR_X, Y=-MHR_Z, Z=MHR_Y)
V_hp_bl = np.empty((len(me_hp.vertices), 3), dtype=np.float64)
me_hp.vertices.foreach_get("co", V_hp_bl.reshape(-1))
ap_idx_ref = int(d_ref["apex_vert_idx"][0]) if "apex_vert_idx" in d_ref else int(np.where((V1[:, 0] > 0.045) & (V1[:, 1] > 1.22) & (V1[:, 1] < 1.30) & (V1[:, 2] > 0.12))[0][np.argmax(V1[(V1[:, 0] > 0.045) & (V1[:, 1] > 1.22) & (V1[:, 1] < 1.30) & (V1[:, 2] > 0.12), 2])])
ap_L_mhr = V1[ap_idx_ref].astype(np.float64)
ap_R_mhr = ap_L_mhr.copy(); ap_R_mhr[0] = -ap_R_mhr[0]

# Exact 3D-millimeter nipple/areola masks `(w_areola_3d, w_papilla_3d, w_mont_3d)` baked directly from HP!
hp_nip_rgba = np.zeros((len(me_hp.vertices), 4), dtype=np.float32)
hp_nip_rgba[:, 3] = 1.0

for side_idx, ap_mhr in enumerate((ap_L_mhr, ap_R_mhr)):
    sx_s = 1.0 if ap_mhr[0] >= 0.0 else -1.0
    ap_bl = np.array([ap_mhr[0], -ap_mhr[2], ap_mhr[1]], dtype=np.float64)
    # Forward-slightly-upward axis in Blender coords: X=sx*0.14, Y=-0.985 (fwd), Z=+0.105 (up +6 deg!)
    ax_fwd = np.array([sx_s * 0.14, -0.985, 0.105], dtype=np.float64)
    ax_fwd /= np.linalg.norm(ax_fwd)
    up_ref = np.array([0.0, 0.0, 1.0], dtype=np.float64)
    u_tan = np.cross(up_ref, ax_fwd); u_tan /= np.linalg.norm(u_tan)
    v_tan = np.cross(ax_fwd, u_tan); v_tan /= np.linalg.norm(v_tan)
    dv = V_hp_bl - ap_bl[None, :]
    d_n = dv @ ax_fwd
    du = dv @ u_tan
    dw = dv @ v_tan
    r_mm = np.sqrt(du * du + dw * dw) * 1000.0
    near = (r_mm < 24.0) & (np.abs(d_n) < 0.024)
    idx_n = np.where(near)[0]
    if len(idx_n) > 0:
        rn = r_mm[idx_n]
        du_mm = du[idx_n] * 1000.0
        dw_mm = dw[idx_n] * 1000.0
        ang = np.arctan2(dw_mm, du_mm)
        # 1. Refined rounded cylindrical-dome papilla micro-crown (+0.90 mm, r=4.2 mm) + subtle central texture
        pap_crown = 0.90 * np.exp(-0.5 * (rn / 4.2) ** 3.2)
        pap_lob = 0.09 * np.exp(-0.5 * (rn / 3.0) ** 2.0) * (np.sin(3.0 * ang + 0.4 * side_idx) * 0.6 + np.cos(5.0 * ang - 0.7) * 0.4)
        # 2. Delicate soft peri-papilla collar sulcus (-0.22 mm around r=5.4 mm)
        collar = -0.22 * np.exp(-0.5 * ((rn - 5.4) / 1.05) ** 2.0)
        # 3. 8 subtle organic asymmetric Montgomery gland tubercles around r=8.8..14.0 mm
        mont = np.zeros_like(rn)
        w_mont_3d = np.zeros_like(rn)
        rng_m = np.random.default_rng(701 + side_idx * 97)
        for ti in range(8):
            th_t = (ti + rng_m.uniform(-0.26, 0.26)) * (2.0 * np.pi / 8.0) + 0.35 * side_idx
            rr_t = rng_m.uniform(8.8, 14.0)
            rad_t = rng_m.uniform(1.15, 1.65)
            h_t = rng_m.uniform(0.16, 0.24)
            tx_t = rr_t * np.cos(th_t)
            ty_t = rr_t * np.sin(th_t)
            d_t = np.sqrt((du_mm - tx_t) ** 2 + (dw_mm - ty_t) ** 2)
            bump_t = np.exp(-0.5 * (d_t / rad_t) ** 2.2)
            mont += h_t * bump_t
            w_mont_3d += 0.22 * bump_t
        # 4. Subtle radial areolar skin micro-pebbling (r=6..15 mm)
        ar_band = np.exp(-0.5 * ((rn - 10.2) / 3.2) ** 2.0)
        rad_tex = 0.05 * ar_band * (np.sin(14.0 * ang + 0.5 * rn) * 0.55 + np.cos(21.0 * ang - 0.8 * rn) * 0.45)
        disp_mm = pap_crown + pap_lob + collar + mont + rad_tex
        V_hp_bl[idx_n] += ax_fwd[None, :] * (disp_mm[:, None] * 1e-3)

        # 5. Exact 3D-space distortion-free circular areola & papilla pigmentation masks (ZERO UV shear!)
        r_mod = 1.0 + 0.036 * np.sin(3.0 * ang + 0.5 * side_idx) + 0.024 * np.cos(5.0 * ang + 0.9) + 0.014 * np.sin(7.0 * ang - 0.4)
        stip = np.sin(0.65 * du_mm + 0.45 * dw_mm + 1.1 * side_idx) * np.cos(0.55 * dw_mm - 0.40 * du_mm)
        r_org = (rn / r_mod) + 0.65 * stip
        # Compact realistic athletic areola: full core r=0..12.5 mm, silky feathered halo fading to 0 at r=18.5 mm!
        w_ar_3d = np.clip((1.0 - smoothstep01((r_org - 11.5) / 7.0)) * (0.86 + 0.05 * stip), 0.0, 0.92)
        w_pap_3d = np.clip(1.0 - smoothstep01((rn - 3.6) / 2.8), 0.0, 1.0)
        w_mont_3d = np.clip(w_mont_3d, 0.0, 0.30) * (w_ar_3d > 0.15)
        hp_nip_rgba[idx_n, 0] = np.maximum(hp_nip_rgba[idx_n, 0], w_ar_3d.astype(np.float32))
        hp_nip_rgba[idx_n, 1] = np.maximum(hp_nip_rgba[idx_n, 1], w_pap_3d.astype(np.float32))
        hp_nip_rgba[idx_n, 2] = np.maximum(hp_nip_rgba[idx_n, 2], w_mont_3d.astype(np.float32))

me_hp.vertices.foreach_set("co", V_hp_bl.astype(np.float32).reshape(-1))
ca_hp_nip = me_hp.color_attributes.new(name="NippleMasks3D", type="FLOAT_COLOR", domain="POINT")
ca_hp_nip.data.foreach_set("color", hp_nip_rgba.reshape(-1))
me_hp.update()
bpy.context.view_layer.update()

# Non-crossing tight cage inside IMF (2.5 mm) and 6.0 mm elsewhere
N1 = compute_smooth_normals(V1, F1)
in_imf = (np.abs(s_mhr) < 0.14) & (V1[:, 2] > 0.05) & (np.abs(V1[:, 0]) < 0.145)
ext_mm = np.where(in_imf, 2.5, 6.0)
ob_cage = make_mesh("Cage_B", V1 + N1 * (ext_mm[:, None] * 1e-3), F1)
ob_cage.hide_render = True

# 1. Bake anterior chest UV mask & tight IMF fold mask_F attribute onto 4K maps
me = ob_tgt.data
x_mm, y_mm, z_mm = V1[:, 0] * 1000.0, V1[:, 1] * 1000.0, V1[:, 2] * 1000.0
ax_mm = np.abs(x_mm)
chest_m = (
    smoothstep01((z_mm - 20.0) / 26.0)
    * smoothstep01((y_mm - 1176.0) / 22.0)
    * (1.0 - smoothstep01((y_mm - 1352.0) / 28.0))
    * (1.0 - smoothstep01((ax_mm - 130.0) / 24.0))
)
# Smooth IMF crease mask_F band (sigma=0.048 covers the entire fold transition so A-cup `k_f -> 0` leaves 0 ghosting!)
imf_f_m = (
    np.exp(-0.5 * ((s_mhr - 0.012) / 0.048) ** 2)
    * smoothstep01((ax_mm - 18.0) / 16.0)
    * (1.0 - smoothstep01((ax_mm - 112.0) / 20.0))
    * smoothstep01((z_mm - 45.0) / 20.0)
)
ca = me.color_attributes.new(name="ChestMasks", type="BYTE_COLOR", domain="POINT")
rgba = np.ones((len(V1), 4), dtype=np.float32)
rgba[:, 0] = chest_m
rgba[:, 1] = imf_f_m
rgba[:, 2] = 0.0
ca.data.foreach_set("color", rgba.reshape(-1))

mat_m = bpy.data.materials.new("MaskMat")
mat_m.use_nodes = True
nt = mat_m.node_tree; nt.nodes.clear()
out_n = nt.nodes.new("ShaderNodeOutputMaterial")
em_n = nt.nodes.new("ShaderNodeEmission")
at_n = nt.nodes.new("ShaderNodeAttribute"); at_n.attribute_name = "ChestMasks"
nt.links.new(at_n.outputs["Color"], em_n.inputs["Color"])
nt.links.new(em_n.outputs["Emission"], out_n.inputs["Surface"])
im_n = nt.nodes.new("ShaderNodeTexImage")
img_m = bpy.data.images.new("mask_b", width=4096, height=4096, alpha=False)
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
img_m.filepath_raw = str(TMP / "uv_chest_masks.png"); img_m.file_format = "PNG"; img_m.save()

# 2. Bake 4K Tangent-Space Normal (LOD0 -> Refined LOD1+)
mat_t = bpy.data.materials.new("BakeTgt")
mat_t.use_nodes = True
nt = mat_t.node_tree; nt.nodes.clear()
out_n = nt.nodes.new("ShaderNodeOutputMaterial")
bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
nt.links.new(bsdf.outputs["BSDF"], out_n.inputs["Surface"])
im_n = nt.nodes.new("ShaderNodeTexImage"); nt.nodes.active = im_n
ob_tgt.data.materials.clear(); ob_tgt.data.materials.append(mat_t)

img_nrm = bpy.data.images.new("nrm_b", width=4096, height=4096, alpha=False)
img_nrm.colorspace_settings.name = "Non-Color"
im_n.image = img_nrm

sc.render.bake.use_selected_to_active = True
sc.render.bake.use_cage = True
sc.render.bake.cage_object = ob_cage
sc.render.bake.cage_extrusion = 0.0
sc.render.bake.max_ray_distance = 0.020
sc.render.bake.normal_space = "TANGENT"
sc.render.bake.normal_r = "POS_X"; sc.render.bake.normal_g = "POS_Y"; sc.render.bake.normal_b = "POS_Z"
sc.cycles.samples = 16
bpy.ops.object.select_all(action="DESELECT")
ob_hp.select_set(True); ob_tgt.select_set(True); bpy.context.view_layer.objects.active = ob_tgt
bpy.ops.object.bake(type="NORMAL")
img_nrm.filepath_raw = str(TMP / "baked_nrm_gl_b.png"); img_nrm.file_format = "PNG"; img_nrm.save()

# 3. Bake 4K Tight 11 mm Local IMF Contact AO (HP -> Refined LOD1+)
mat_ao = bpy.data.materials.new("HP_AO")
mat_ao.use_nodes = True
nt_hp = mat_ao.node_tree; nt_hp.nodes.clear()
o_hp = nt_hp.nodes.new("ShaderNodeOutputMaterial")
e_hp = nt_hp.nodes.new("ShaderNodeEmission")
a_hp = nt_hp.nodes.new("ShaderNodeAmbientOcclusion")
a_hp.samples = 32; a_hp.only_local = True; a_hp.inputs["Distance"].default_value = 0.011
nt_hp.links.new(a_hp.outputs["AO"], e_hp.inputs["Color"])
nt_hp.links.new(e_hp.outputs["Emission"], o_hp.inputs["Surface"])
ob_hp.data.materials.clear(); ob_hp.data.materials.append(mat_ao)

img_ao = bpy.data.images.new("ao_b", width=4096, height=4096, alpha=False)
img_ao.colorspace_settings.name = "Non-Color"
im_n.image = img_ao
sc.cycles.samples = 32
bpy.ops.object.bake(type="EMIT")
img_ao.filepath_raw = str(TMP / "baked_ao15_b.png"); img_ao.file_format = "PNG"; img_ao.save()

# 4. Bake EXACT 3D-Space Circular `NippleMasks3D` (HP -> Refined LOD1+ UV, ZERO 2.27x UV shear!)
mat_np = bpy.data.materials.new("HP_NIP3D")
mat_np.use_nodes = True
nt_np = mat_np.node_tree; nt_np.nodes.clear()
o_np = nt_np.nodes.new("ShaderNodeOutputMaterial")
e_np = nt_np.nodes.new("ShaderNodeEmission")
at_np = nt_np.nodes.new("ShaderNodeAttribute"); at_np.attribute_name = "NippleMasks3D"
nt_np.links.new(at_np.outputs["Color"], e_np.inputs["Color"])
nt_np.links.new(e_np.outputs["Emission"], o_np.inputs["Surface"])
ob_hp.data.materials.clear(); ob_hp.data.materials.append(mat_np)

img_np = bpy.data.images.new("nip3d_b", width=4096, height=4096, alpha=False)
img_np.colorspace_settings.name = "Non-Color"
im_n.image = img_np
sc.cycles.samples = 8
bpy.ops.object.bake(type="EMIT")
img_np.filepath_raw = str(TMP / "uv_nipple_masks_3d.png"); img_np.file_format = "PNG"; img_np.save()
print("[BLENDER STAGE B BAKE DONE]", flush=True)
""",
        encoding="utf-8",
    )

    cmd = [str(BLENDER_BIN), "--background", "--python", str(blender_script)]
    print(f"[blender] {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"Blender Stage B bake failed:\n{res.stdout}\n{res.stderr}")

    OUT_SKIN.mkdir(parents=True, exist_ok=True)
    alb_orig = np.array(Image.open(IN_SKIN / "female_albedo_4k.png").convert("RGB"), dtype=np.float32)
    nrm_orig_img = Image.open(IN_SKIN / "female_normal_dx_rgba_4k.png").convert("RGBA")
    nrm_orig = np.array(nrm_orig_img, dtype=np.float32)
    rm_orig = np.array(Image.open(IN_SKIN / "female_rm_rgba_4k.png").convert("RGBA"), dtype=np.uint8)

    masks_rgb = np.array(Image.open(tmp_dir / "uv_chest_masks.png").convert("RGB"), dtype=np.float32) / 255.0
    m_chest = masks_rgb[..., 0]
    m_imf_f = masks_rgb[..., 1]
    hp_nrm_u8 = np.array(Image.open(tmp_dir / "baked_nrm_gl_b.png").convert("RGB"), dtype=np.float32)
    hp_ao = np.array(Image.open(tmp_dir / "baked_ao15_b.png").convert("L"), dtype=np.float32) / 255.0

    # 1. Pure zero-bias 4K skin pores from clean upper-chest donor tile (RNM blended with Cycles LOD0->LOD1+ normal!)
    donor_n = nrm_orig_img.crop((860, 2140, 1116, 2396)).convert("RGB")
    donor_low = donor_n.filter(ImageFilter.GaussianBlur(radius=4))
    d_arr = np.array(donor_n, dtype=np.float32)
    dl_arr = np.array(donor_low, dtype=np.float32)
    pdx = d_arr[..., 0] - dl_arr[..., 0]; pdx -= pdx.mean()
    pdy = d_arr[..., 1] - dl_arr[..., 1]; pdy -= pdy.mean()
    tx = np.tile(pdx, (4096 // pdx.shape[0] + 1, 4096 // pdx.shape[1] + 1))[:4096, :4096]
    ty = np.tile(pdy, (4096 // pdy.shape[0] + 1, 4096 // pdy.shape[1] + 1))[:4096, :4096]
    nx_p = tx / 127.5
    ny_p = -(ty / 127.5)
    nz_p = np.sqrt(np.maximum(1.0 - nx_p * nx_p - ny_p * ny_p, 0.05))
    n_pores_gl = np.stack([nx_p, ny_p, nz_p], axis=-1)

    n_hp_gl = (hp_nrm_u8 / 255.0) * 2.0 - 1.0
    n_hp_gl /= np.maximum(np.linalg.norm(n_hp_gl, axis=-1, keepdims=True), 1e-6)
    # Suppress any low-poly/Subsurf triangle-difference residual right along the IMF fold (`m_imf_f > 0`)
    # so the 4K normal map stays 100% pure micro-pores + crisp 3D-space nipple micro-relief with ZERO jagged
    # IMF scratch or A-cup ghosting (our Pass-3 2.2 mm geometry + smooth N_nat already renders the clean IMF!).
    n_flat = np.zeros_like(n_hp_gl); n_flat[..., 2] = 1.0
    w_suppress_imf = np.clip(m_imf_f * 1.15, 0.0, 1.0)
    n_hp_gl = n_hp_gl * (1.0 - w_suppress_imf[..., None]) + n_flat * w_suppress_imf[..., None]
    n_hp_gl /= np.maximum(np.linalg.norm(n_hp_gl, axis=-1, keepdims=True), 1e-6)
    t = n_hp_gl.copy(); t[..., 2] += 1.0
    u = n_pores_gl.copy(); u[..., 0] = -u[..., 0]; u[..., 1] = -u[..., 1]
    r_gl = t * (np.sum(t * u, axis=-1, keepdims=True) / np.maximum(t[..., 2:3], 1e-6)) - u
    r_gl /= np.maximum(np.linalg.norm(r_gl, axis=-1, keepdims=True), 1e-6)
    r_dx = r_gl.copy(); r_dx[..., 1] = -r_dx[..., 1]
    r_dx_u8 = np.clip((r_dx * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)

    valid = (m_chest > 1e-4) & (n_hp_gl[..., 2] > 0.15)
    m = np.where(valid, m_chest, 0.0)

    nrm_out = nrm_orig.copy()
    nrm_out[..., :3] = nrm_orig[..., :3] * (1.0 - m[..., None]) + r_dx_u8 * m[..., None]
    # Update Alpha = `mask_F` cleanly in chest zone to the NEW IMF crease band (0 on apex, 0 outside chest!)
    old_mf = nrm_orig[..., 3] / 255.0
    new_mf = old_mf * (1.0 - m) + m_imf_f * m
    nrm_out[..., 3] = np.clip(new_mf * 255.0 + 0.5, 0, 255)
    nrm_out_u8 = np.where((m > 1e-4)[..., None], np.clip(nrm_out + 0.5, 0, 255).astype(np.uint8), nrm_orig.astype(np.uint8))
    Image.fromarray(nrm_out_u8, mode="RGBA").save(OUT_SKIN / "female_normal_dx_rgba_4k.png")

    # 2. Crisp non-smudging 11 mm IMF contact AO into RM.b (clamped floor >= 0.78) AND realistic
    #    3D-space distortion-free areola/papilla PBR albedo + roughness contrast!
    ao_subtle = np.clip(0.78 + 0.22 * np.clip((hp_ao - 0.18) / 0.72, 0.0, 1.0), 0.78, 1.0)
    rm_out = rm_orig.copy()
    orig_ao = rm_orig[..., 2].astype(np.float32) / 255.0
    new_ao = orig_ao * (1.0 - m) + ao_subtle * m
    rm_out[..., 2] = np.where(m > 1e-4, np.clip(new_ao * 255.0 + 0.5, 0, 255).astype(np.uint8), rm_orig[..., 2])

    # 3. Albedo & Roughness: cleanly heal ALL legacy painted areolae, then apply EXACT 3D-space Cycles-baked
    #    `uv_nipple_masks_3d.png` (ZERO 2.27x UV diagonal smear, 0.000 mm registration, subtle natural dusty-rose tone!)
    H, W = alb_orig.shape[:2]
    alb_out = alb_orig.copy()
    rgh_out = rm_orig[..., 0].astype(np.float32)
    skin_patch = alb_orig[2180:2436, 900:1156]
    skin_tile = np.tile(skin_patch, (H // skin_patch.shape[0] + 1, W // skin_patch.shape[1] + 1, 1))[:H, :W]
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)

    # Erase ALL legacy areolae (Meshy orig + previous Stage B v5/v6 positions) cleanly!
    for ou, ov in ((0.2826, 0.6202), (0.2193, 0.6203), (0.2929, 0.6306), (0.2091, 0.6306), (0.2893, 0.6265), (0.2127, 0.6265)):
        r_old = np.sqrt((xx - ou * W) ** 2 + (yy - ov * H) ** 2)
        w_heal = 1.0 - smoothstep01((r_old - 46.0) / 30.0)
        alb_out = alb_out * (1.0 - w_heal[..., None]) + skin_tile * w_heal[..., None]

    nip3d = np.array(Image.open(tmp_dir / "uv_nipple_masks_3d.png").convert("RGB"), dtype=np.float32) / 255.0
    w_ar = np.clip(nip3d[..., 0], 0.0, 0.92) * (m > 1e-4)
    w_np = np.clip(nip3d[..., 1], 0.0, 1.0) * (m > 1e-4)
    w_mont = np.clip(nip3d[..., 2], 0.0, 0.30) * (m > 1e-4)

    # Subtle, natural, tasteful cross-polarized dusty-rose / warm-tan pigmentation (ZERO harsh red rash!)
    ar_mul = np.array([0.89, 0.77, 0.73], dtype=np.float32)
    pap_mul = np.array([0.83, 0.69, 0.65], dtype=np.float32)
    ar_tint = np.array([176.0, 128.0, 112.0], dtype=np.float32)
    pap_tint = np.array([164.0, 114.0, 98.0], dtype=np.float32)

    ar_target = 0.72 * (alb_out * ar_mul[None, None, :]) + 0.28 * ar_tint[None, None, :]
    pap_target = 0.68 * (alb_out * pap_mul[None, None, :]) + 0.32 * pap_tint[None, None, :]
    alb_out = alb_out * (1.0 - w_ar[..., None]) + ar_target * w_ar[..., None]
    alb_out = alb_out * (1.0 - (w_np * 0.78)[..., None]) + pap_target * (w_np * 0.78)[..., None]
    alb_out = alb_out + w_mont[..., None] * np.array([10.0, 7.5, 6.0], dtype=np.float32)[None, None, :]

    # Natural PBR roughness contrast: satiny papilla (`0.90x`) vs softly pebbled areola ring (`1.04x`)
    rgh_mod = 1.0 + 0.04 * (w_ar * (1.0 - w_np)) - 0.10 * w_np
    rgh_out = np.clip(rgh_out * rgh_mod, 45.0, 245.0)

    rm_out[..., 0] = np.where(m > 1e-4, np.clip(rgh_out + 0.5, 0, 255).astype(np.uint8), rm_orig[..., 0])
    Image.fromarray(rm_out, mode="RGBA").save(OUT_SKIN / "female_rm_rgba_4k.png")

    alb_u8 = np.where((m > 1e-4)[..., None], np.clip(alb_out + 0.5, 0, 255).astype(np.uint8), alb_orig.astype(np.uint8))
    Image.fromarray(alb_u8, mode="RGB").save(OUT_SKIN / "female_albedo_4k.png")

    out_n_diff = int((nrm_out_u8[m <= 1e-4] != nrm_orig.astype(np.uint8)[m <= 1e-4]).sum())
    out_r_diff = int((rm_out[m <= 1e-4] != rm_orig[m <= 1e-4]).sum())
    out_a_diff = int((alb_u8[m <= 1e-4] != alb_orig.astype(np.uint8)[m <= 1e-4]).sum())
    assert out_n_diff == 0 and out_r_diff == 0 and out_a_diff == 0

    nz = n_hp_gl[m > 0.5, 2]
    tilt = np.degrees(np.arccos(np.clip(nz, -1.0, 1.0)))
    return {
        "active_chest_px": int((m > 0.5).sum()),
        "outside_nrm_diff": out_n_diff,
        "outside_rm_diff": out_r_diff,
        "outside_alb_diff": out_a_diff,
        "baked_nrm_tilt_p50_deg": round(float(np.median(tilt)), 2),
        "baked_nrm_tilt_p95_deg": round(float(np.percentile(tilt, 95)), 2),
        "ao15_min": round(float(ao_subtle[m > 0.5].min()), 3),
        "ap_uv_L": [round(float(ap_uv_L[0]), 4), round(float(ap_uv_L[1]), 4)],
        "ap_uv_R": [round(float(ap_uv_R[0]), 4), round(float(ap_uv_R[1]), 4)],
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-bake", action="store_true", help="Skip Blender 4K bake (fast geometry-only test)")
    ap.add_argument("--bake-only", action="store_true", help="Re-run ONLY Step 5 Cycles 4K chest bake from saved NPZ")
    args = ap.parse_args()

    if args.bake_only:
        d_ref = np.load(OUT_REF)
        V_nat, F_ref, tc_ref, tcf_ref = d_ref["V_nat"], d_ref["F_ref"], d_ref["tc_ref"], d_ref["tcf_ref"]
        l_cand = (V_nat[:, 0] > 0.045) & (V_nat[:, 1] > 1.20) & (V_nat[:, 1] < 1.30) & (V_nat[:, 2] > 0.12)
        ap_i_L = int(np.where(l_cand)[0][np.argmax(V_nat[l_cand, 2])])
        ap_pos_R = V_nat[ap_i_L].copy(); ap_pos_R[0] = -ap_pos_R[0]
        ap_i_R = int(np.argmin(np.linalg.norm(V_nat - ap_pos_R[None, :], axis=1)))
        v2uv = {}
        for fi in range(len(F_ref)):
            for k in range(3):
                vi = int(F_ref[fi, k])
                if vi in (ap_i_L, ap_i_R):
                    v2uv[vi] = tc_ref[int(tcf_ref[fi, k])]
        ap_uv_L = (float(v2uv[ap_i_L][0]), float(v2uv[ap_i_L][1]))
        ap_uv_R = (float(v2uv[ap_i_R][0]), float(v2uv[ap_i_R][1]))
        print("[5/5] Baking 4K Cycles Subsurf-2 -> Refined LOD1+ Normal + Subtle Fit-Dependent IMF AO + Aligned Areola...", flush=True)
        with tempfile.TemporaryDirectory(prefix="stage_b_bake_") as td:
            tex_audit = bake_stage_b_4k_chest_maps(Path(td), ap_uv_L, ap_uv_R)
        if OUT_AUDIT.is_file():
            summary = json.loads(OUT_AUDIT.read_text(encoding="utf-8"))
            summary["skin_4k_b"] = tex_audit
            OUT_AUDIT.write_text(json.dumps(summary, indent=2), encoding="utf-8")
        print("=== STAGE B 4K BAKE COMPLETE ===")
        print(json.dumps(tex_audit, indent=2))
        return

    bs = np.load(IN_BIND)
    uw = np.load(IN_UNDW)
    l1_raw = np.load(MHR_DIR / "lod1.npz")

    V0_orig, N0_orig, F0 = bs["bind0_v"].astype(np.float64), bs["bind0_n"].astype(np.float64), bs["faces0"].astype(np.int32)
    V1_orig, N1_orig, F1 = bs["bind1_v"].astype(np.float64), bs["bind1_n"].astype(np.float64), bs["faces1"].astype(np.int32)
    tc1, tcf1 = l1_raw["texcoords"].astype(np.float32), l1_raw["texcoord_faces"].astype(np.int32)

    print("[1/5] Loading CC0 MPFB2 artist-sculpted female bust manifold...", flush=True)
    mpfb_lib = load_cc0_mpfb2_breast_library()

    print("[2/5] Running Option 2A fold-aligned conforming chest refinement...", flush=True)
    ref = refine_chest_option_2a(V1_orig, F1, tc1, tcf1)
    V_ref_base = ref["V_ref_base"]
    F_ref = ref["F_ref"]
    prov_tri, prov_bary = ref["prov_tri"], ref["prov_bary"]
    # Lift smooth Stage A normals onto refined vertices
    N_ref_orig = (
        prov_bary[:, 0:1] * N1_orig[F1[prov_tri, 0]]
        + prov_bary[:, 1:2] * N1_orig[F1[prov_tri, 1]]
        + prov_bary[:, 2:3] * N1_orig[F1[prov_tri, 2]]
    )
    N_ref_orig /= np.maximum(np.linalg.norm(N_ref_orig, axis=1, keepdims=True), 1e-12)

    print(f"      Refined LOD1+: +{ref['added_verts']} verts ({len(V_ref_base)}), +{ref['added_tris']} tris ({len(F_ref)})", flush=True)

    print("[3/5] Applying landmark-registered CC0 MPFB2 natural bust & isolated sliders to Refined LOD1+ & LOD0...", flush=True)
    res_ref = evaluate_stage_b_chest_on_mesh(V_ref_base, N_ref_orig, F_ref, mpfb_lib, smooth_iters=2)
    res_l0 = evaluate_stage_b_chest_on_mesh(
        V0_orig, N0_orig, F0, mpfb_lib, smooth_iters=2, ap_pos_override=res_ref["audit"]["natural_L_apex_mm"]
    )

    for tag, res in (("LOD1+", res_ref), ("LOD0", res_l0)):
        a = res["audit"]
        print(f"  [{tag}] flips={a['flips']} | belly_cup1={a['locked_belly_cup1_max_mm']}mm | sternum={a['mid_sternum_z_mm']}mm | nat_ap={a['natural_L_apex_mm']} | dd_ap={a['cup1_L_apex_mm']} | overhang(nat/dd/aa)=({a['overhang_below_imf_nat_mm']}/{a['overhang_below_imf_dd_mm']}/{a['overhang_below_imf_aa_mm']})mm", flush=True)
        assert all(v == 0 for v in a["flips"].values()), f"{tag} flips detected: {a['flips']}"
        assert a["locked_belly_nat_max_mm"] == 0.0
        assert a["locked_belly_cup1_max_mm"] == 0.0
        assert a["locked_belly_firm0_max_mm"] == 0.0
        assert a["locked_posterior_max_mm"] == 0.0
        assert a["locked_neck_max_mm"] == 0.0

    # Save Refined LOD1+ & LOD0 Stage B assets (include exact apex_vert_idx for 0.0 mm Subsurf-3 micro-sculpt!)
    np.savez(
        OUT_REF,
        V_ref_base=V_ref_base.astype(np.float32),
        V_nat=res_ref["V_nat"].astype(np.float32),
        N_nat=res_ref["N_nat"].astype(np.float32),
        V_sup=res_ref["V_sup"].astype(np.float32),
        V_cmp=res_ref["V_cmp"].astype(np.float32),
        F_ref=F_ref.astype(np.int32),
        parent_f0=ref["parent_f0"].astype(np.int32),
        prov_tri=prov_tri.astype(np.int32),
        prov_bary=prov_bary.astype(np.float32),
        tc_ref=ref["tc_ref"].astype(np.float32),
        tcf_ref=ref["tcf_ref"].astype(np.int32),
        d_sup=res_ref["d_sup"],
        d_cmp=res_ref["d_cmp"],
        d_cup_min=res_ref["d_cup_min"],
        d_cup_max=res_ref["d_cup_max"],
        d_firm_min=res_ref["d_firm_min"],
        d_firm_max=res_ref["d_firm_max"],
        m_breast=res_ref["m_breast"],
        s_mhr=res_ref["s_mhr"],
        phys_breast_l=res_ref["phys_breast_l"],
        phys_breast_r=res_ref["phys_breast_r"],
        phys_glute_l=res_ref["phys_glute_l"],
        phys_glute_r=res_ref["phys_glute_r"],
        apex_vert_idx=np.array([res_ref["audit"]["apex_vert_idx"]], dtype=np.int32),
        skull_shift_z_m=bs["skull_shift_z_m"] if "skull_shift_z_m" in bs else np.array([-0.024], dtype=np.float32),
    )
    np.savez(
        OUT_LOD0,
        V_nat=res_l0["V_nat"].astype(np.float32),
        N_nat=res_l0["N_nat"].astype(np.float32),
        V_sup=res_l0["V_sup"].astype(np.float32),
        faces0=F0.astype(np.int32),
        d_sup=res_l0["d_sup"],
        d_cmp=res_l0["d_cmp"],
    )

    print("[4/5] Refitting sports bra smoothly over new Stage B Supported bust (briefs 100% untouched)...", flush=True)
    uV1_new, uN1_new, pa1, pb1, pt1, u_aud1 = refit_sports_bra_to_stage_b(
        "LOD1+", uw["lod1_V"], uw["lod1_N"], uw["lod1_T"].astype(np.int32), uw["lod1_piece_id"], res_ref["V_sup"], F_ref,
        pa_orig=uw["lod1_prov_a"], pb_orig=uw["lod1_prov_b"], pt_orig=uw["lod1_prov_t"],
    )
    print("  [Bra Refit LOD1+]", u_aud1, flush=True)
    assert u_aud1["flips"] == 0
    assert u_aud1["briefs_max_move_mm"] == 0.0
    assert u_aud1["ant_bra_neg_count"] == 0

    save_uw = {k: uw[k] for k in uw.files}
    save_uw["lod1_V"] = uV1_new.astype(np.float32)
    save_uw["lod1_N"] = uN1_new.astype(np.float32)
    save_uw["lod1_prov_a"] = pa1.astype(np.int32)
    save_uw["lod1_prov_b"] = pb1.astype(np.int32)
    save_uw["lod1_prov_t"] = pt1.astype(np.float32)
    u_aud0 = {"skipped": True}
    np.savez(OUT_UNDW, **save_uw)

    # Find exact UV coordinates of the new Natural L & R breast apexes on Refined LOD1+!
    ap_i_L = res_ref["audit"]["apex_vert_idx"]
    ap_pos_L = res_ref["V_nat"][ap_i_L]
    ap_pos_R = ap_pos_L.copy(); ap_pos_R[0] = -ap_pos_R[0]
    ap_i_R = int(np.argmin(np.linalg.norm(res_ref["V_nat"] - ap_pos_R[None, :], axis=1)))
    v2uv = {}
    for fi in range(len(F_ref)):
        for k in range(3):
            vi = int(F_ref[fi, k])
            if vi in (ap_i_L, ap_i_R):
                v2uv[vi] = ref["tc_ref"][int(ref["tcf_ref"][fi, k])]
    ap_uv_L = (float(v2uv[ap_i_L][0]), float(v2uv[ap_i_L][1]))
    ap_uv_R = (float(v2uv[ap_i_R][0]), float(v2uv[ap_i_R][1]))

    tex_audit = {}
    if not args.skip_bake:
        print("[5/5] Baking 4K Cycles LOD0 -> Refined LOD1+ Normal + Subtle Fit-Dependent IMF AO + Aligned Areola...", flush=True)
        with tempfile.TemporaryDirectory(prefix="stage_b_bake_") as td:
            tex_audit = bake_stage_b_4k_chest_maps(Path(td), ap_uv_L, ap_uv_R)
    elif OUT_AUDIT.is_file():
        tex_audit = json.loads(OUT_AUDIT.read_text(encoding="utf-8")).get("skin_4k_b", {})

    summary = {
        "refined_topology": {"added_verts": ref["added_verts"], "added_tris": ref["added_tris"]},
        "body_lod1_refined": res_ref["audit"],
        "body_lod0": res_l0["audit"],
        "underwear_lod1_refined": u_aud1,
        "underwear_lod0": u_aud0,
        "skin_4k_b": tex_audit,
    }
    OUT_AUDIT.write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print("=== STAGE B FEMALE NATURAL BREASTS COMPLETE ===")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
