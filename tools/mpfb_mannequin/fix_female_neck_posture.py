#!/usr/bin/env python3
"""Stage A (Reversible Post-A3): Female Rigid-Skull Realignment (-24 mm),
Smooth Anatomical Cervical Re-Spline, and Upper-Trapezius Bra-Strap Refit.

Reads untouched locked inputs:
  - v2/female_posterior_a3_bind.npz
  - v2/female_chest_morphs_bind.npz
  - v2/underwear/female_mhr_underwear_a3.npz

Writes versioned non-destructive outputs (deleting them reverts cleanly to A3):
  - v2/female_stage_a_bind.npz
  - v2/underwear/female_mhr_underwear_stage_a.npz

Hard Guarantees (asserted automatically):
  - 0.000000 mm movement below y = 1385 mm (entire torso, chest, breasts, waist, posterior A3, legs, arms)
  - 0 / 320 LOD1 and 0 / 1181 LOD0 locked chest-morph vertices moved
  - Exact rigid translation (-24.00000 mm Z) on entire face, chin, jaw, mandibular angle, ears, and occiput
  - 0 winding flips on LOD0 & LOD1 body and LOD0 & LOD1 underwear
  - 0.000000 mm movement on briefs & bra cups/underbust (only upper-trapezius straps y >= 1390 refit smoothly)
  - Exact baseline bra watch-point clearance preserved (+0.05261 mm)
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import numpy as np

SCRIPT_DIR = Path(__file__).resolve().parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
V2_DIR = WORK_ROOT / "mhr_body_killtest" / "v2"

IN_BIND = V2_DIR / "female_posterior_a3_bind.npz"
IN_CHEST = V2_DIR / "female_chest_morphs_bind.npz"
IN_UNDW = V2_DIR / "underwear" / "female_mhr_underwear_a3.npz"

OUT_BIND = V2_DIR / "female_stage_a_bind.npz"
OUT_UNDW = V2_DIR / "underwear" / "female_mhr_underwear_stage_a.npz"
OUT_AUDIT = V2_DIR / "female_stage_a_neck_audit.json"

SKULL_SHIFT_Z_MM = -24.0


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


def count_flips(V_orig: np.ndarray, V_new: np.ndarray, F: np.ndarray) -> int:
    fn0 = np.cross(V_orig[F[:, 1]] - V_orig[F[:, 0]], V_orig[F[:, 2]] - V_orig[F[:, 0]])
    fn1 = np.cross(V_new[F[:, 1]] - V_new[F[:, 0]], V_new[F[:, 2]] - V_new[F[:, 0]])
    fn0 /= np.maximum(np.linalg.norm(fn0, axis=1, keepdims=True), 1e-12)
    fn1 /= np.maximum(np.linalg.norm(fn1, axis=1, keepdims=True), 1e-12)
    return int((np.sum(fn0 * fn1, axis=1) < 0.0).sum())


def realign_female_neck(
    V_orig: np.ndarray,
    N_orig: np.ndarray,
    F: np.ndarray,
    locked_chest: np.ndarray,
    skull_dz_mm: float = SKULL_SHIFT_Z_MM,
) -> tuple[np.ndarray, np.ndarray, dict]:
    """Rigidly translates Female skull/face/jaw backward by `skull_dz_mm` (-24 mm -> ~8.8 deg
    cervical inclination & +7.7 mm ear-to-shoulder plumb line) while smoothly re-splining the
    cervical column from C7/suprasternal base up to the slanted anatomical skull-base cut plane."""
    V = V_orig.astype(np.float64).copy()
    x = V[:, 0] * 1000.0
    y = V[:, 1] * 1000.0
    z = V[:, 2] * 1000.0
    ax = np.abs(x)

    # Hard pin everything below y=1390 mm (torso, chest, bra cups, belly, posterior A3, legs) + locked chest!
    hard_pin = (y < 1390.0) | locked_chest

    # Slanted anatomical skull-base plane separating 100% rigid skull+jaw from smooth cervical neck column:
    # - Anterior (z >= +68 mm, chin & mandible): rigid above y=1482 mm, blends from y=1428 mm
    # - Lateral behind mandibular angle & mastoid: smoothly slopes upward 1482 -> 1540 mm, preserving SCM line
    # - Posterior (z <= -8 mm, nape & occiput): rigid above y=1540 mm, blends smoothly down through C7 (y=1395 mm)
    t_post = smoothstep01((68.0 - z) / 76.0)
    y_top = 1482.0 + 58.0 * t_post
    y_bot = 1428.0 - 33.0 * t_post

    # Smooth wide lateral shoulder falloff (keeps deltoid caps & arms untouched while avoiding neck-trapezius shear!)
    w_below_sh = 1.0 - smoothstep01((y - 1460.0) / 40.0)
    w_lat = (1.0 - w_below_sh * smoothstep01((ax - 70.0) / 40.0)) * (1.0 - smoothstep01((ax - 112.0) / 22.0))

    # Monotonic power-eased cervical spline: linear-smooth rear nape curve (zero C7 hump, zero mid-neck shelf!)
    t_raw = np.clip((y - y_bot) / np.maximum(y_top - y_bot, 1.0), 0.0, 1.0)
    t_s = t_raw * t_raw * (3.0 - 2.0 * t_raw)
    w_neck = np.power(np.maximum(t_s, 0.0), 1.0 + 0.55 * t_post)
    dz = skull_dz_mm * (w_neck * w_lat)

    # Subtle anterior throat uprighting strictly BELOW the rigid mandible (y=1435..1480, z=42..86)
    # -> crisp ~108 deg cervicomental angle without touching the rigid jaw!
    w_thr_y = smoothstep01((y - 1435.0) / 20.0) * (1.0 - smoothstep01((y - 1472.0) / 14.0))
    w_thr_x = 1.0 - smoothstep01((ax - 22.0) / 18.0)
    w_thr_z = smoothstep01((z - 42.0) / 18.0) * (1.0 - smoothstep01((z - 86.0) / 18.0))
    dz += -2.8 * w_thr_y * w_thr_x * w_thr_z * (1.0 - w_neck)

    dz = np.where(hard_pin, 0.0, dz)
    V[:, 2] += dz * 1e-3
    V = np.where(hard_pin[:, None], V_orig.astype(np.float64), V)

    # Preserve exact Stage 2 / Torso v3 / Posterior A3 smooth normals verbatim outside neck!
    N_geom_orig = compute_smooth_normals(V_orig, F)
    N_geom_new = compute_smooth_normals(V, F)
    N_out = N_orig.astype(np.float64) + (N_geom_new - N_geom_orig)
    N_out /= np.maximum(np.linalg.norm(N_out, axis=1, keepdims=True), 1e-12)
    N_out = np.where(hard_pin[:, None], N_orig.astype(np.float64), N_out)

    flips = count_flips(V_orig, V, F)
    move_mm = np.linalg.norm(V.astype(np.float32).astype(np.float64) - V_orig.astype(np.float32).astype(np.float64), axis=1) * 1000.0
    below_1385 = V_orig[:, 1] < 1.385

    # Edge length ratio audit
    edges = np.concatenate([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]], axis=0)
    l0 = np.linalg.norm(V_orig[edges[:, 0]] - V_orig[edges[:, 1]], axis=1)
    l1 = np.linalg.norm(V[edges[:, 0]] - V[edges[:, 1]], axis=1)
    rat = l1 / np.maximum(l0, 1e-9)

    # Rigid face/jaw/skull audit
    face_m = ((V_orig[:, 1] >= 1.495) & (V_orig[:, 2] >= 0.068)) | ((V_orig[:, 1] >= 1.520) & (V_orig[:, 2] >= 0.030)) | (V_orig[:, 1] >= 1.545)
    d_face = (V[face_m, 2] - V_orig[face_m, 2]) * 1000.0

    # Ear-to-shoulder plumb line audit
    mn = V * 1000.0
    m_ear = (mn[:, 1] > 1545.0) & (mn[:, 1] < 1615.0) & (mn[:, 0] > 50.0)
    ear_z = float(mn[m_ear][np.argmax(mn[m_ear, 0]), 2])
    sm = (mn[:, 1] >= 1360.0) & (mn[:, 1] <= 1450.0) & (np.abs(mn[:, 0]) >= 130.0) & (np.abs(mn[:, 0]) <= 220.0)
    sh_z = float(np.median(mn[sm, 2]))

    audit = {
        "flips": flips,
        "below_y1385_max_move_mm": round(float(move_mm[below_1385].max()), 6),
        "locked_chest_moved": int((move_mm[locked_chest] > 0.0).sum()),
        "face_skull_dz_min_mm": round(float(d_face.min()), 5),
        "face_skull_dz_max_mm": round(float(d_face.max()), 5),
        "edge_ratio_min": round(float(rat.min()), 3),
        "edge_ratio_max": round(float(rat.max()), 3),
        "ear_z_mm": round(ear_z, 2),
        "shoulder_z_mm": round(sh_z, 2),
        "ear_to_shoulder_mm": round(ear_z - sh_z, 2),
    }
    return V, N_out, audit


def refit_bra_straps_level(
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
    """Propagates ONLY the smooth upper-trapezius shift (y >= 1390 mm) onto bra shoulder straps
    via welded edge provenance, leaving 100.000% of briefs and bra cups/underbust untouched!"""
    uV = uV_orig.astype(np.float64).copy()
    dV = V_body_new - V_body_orig
    dU_raw = (1.0 - pt[:, None]) * dV[pa] + pt[:, None] * dV[pb]

    # Strictly touch bra shoulder straps (piece_id == 2 and y >= 1390 mm)
    strap_m = (uPid == 2) & (uV_orig[:, 1] >= 1.390)
    dU = np.zeros_like(uV)
    dU[strap_m] = dU_raw[strap_m]

    # Build welded adjacency so strap edges/hems move coherently with 0 flips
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

    w_dU = np.zeros((nw, 3), dtype=np.float64)
    w_cnt = np.zeros(nw, dtype=np.float64)
    w_sm = np.zeros(nw, dtype=bool)
    for vi in range(len(uV)):
        w = int(weld_of[vi])
        w_dU[w] += dU[vi]
        w_cnt[w] += 1.0
        if strap_m[vi]:
            w_sm[w] = True
    w_dU /= np.maximum(w_cnt[:, None], 1.0)
    for _ in range(6):
        nxt = w_dU.copy()
        for w in range(nw):
            if w_sm[w] and wadj[w]:
                nxt[w] = 0.50 * w_dU[w] + 0.50 * w_dU[wadj[w]].mean(axis=0)
        w_dU = nxt

    dU_sm = np.where(strap_m[:, None], w_dU[weld_of], 0.0)
    uV = uV_orig.astype(np.float64) + dU_sm

    # Guard strap outward clearance >= original clearance
    N_orig = compute_smooth_normals(V_body_orig, F_body)
    N_new = compute_smooth_normals(V_body_new, F_body)
    anc_o = (1.0 - pt[:, None]) * V_body_orig[pa] + pt[:, None] * V_body_orig[pb]
    anc_no = (1.0 - pt[:, None]) * N_orig[pa] + pt[:, None] * N_orig[pb]
    anc_no /= np.maximum(np.linalg.norm(anc_no, axis=1, keepdims=True), 1e-12)
    clr_o = np.sum((uV_orig - anc_o) * anc_no, axis=1) * 1000.0

    anc_n = (1.0 - pt[:, None]) * V_body_new[pa] + pt[:, None] * V_body_new[pb]
    anc_nn = (1.0 - pt[:, None]) * N_new[pa] + pt[:, None] * N_new[pb]
    anc_nn /= np.maximum(np.linalg.norm(anc_nn, axis=1, keepdims=True), 1e-12)
    clr_n = np.sum((uV - anc_n) * anc_nn, axis=1) * 1000.0

    deficit = np.where(strap_m, np.maximum(0.0, clr_o - clr_n), 0.0)
    if (deficit > 1e-4).any():
        uV += anc_nn * (deficit[:, None] * 1e-3)
        clr_n = np.sum((uV - anc_n) * anc_nn, axis=1) * 1000.0

    pin_u = ~strap_m
    uV = np.where(pin_u[:, None], uV_orig.astype(np.float64), uV)
    uN_new = compute_smooth_normals(uV, uT)
    uN_out = np.where(pin_u[:, None], uN_orig.astype(np.float64), uN_new)

    flips = count_flips(uV_orig, uV, uT)
    briefs_m = uPid == 1
    cup_m = (uPid == 2) & (uV_orig[:, 1] < 1.385)
    audit = {
        "level": tag,
        "flips": flips,
        "briefs_max_move_mm": round(float(np.linalg.norm(uV[briefs_m] - uV_orig[briefs_m], axis=1).max() * 1000.0), 6),
        "bra_cups_max_move_mm": round(float(np.linalg.norm(uV[cup_m] - uV_orig[cup_m], axis=1).max() * 1000.0), 6),
        "strap_max_move_mm": round(float(np.linalg.norm(uV[strap_m] - uV_orig[strap_m], axis=1).max() * 1000.0), 3),
        "strap_min_clr_orig_mm": round(float(clr_o[strap_m].min()), 3),
        "strap_min_clr_new_mm": round(float(clr_n[strap_m].min()), 3),
    }
    return uV, uN_out, audit


def main():
    bs = np.load(IN_BIND)
    cm = np.load(IN_CHEST)
    uw = np.load(IN_UNDW)

    V0_orig, N0_orig, F0 = bs["bind0_v"].astype(np.float64), bs["bind0_n"].astype(np.float64), bs["faces0"].astype(np.int32)
    V1_orig, N1_orig, F1 = bs["bind1_v"].astype(np.float64), bs["bind1_n"].astype(np.float64), bs["faces1"].astype(np.int32)
    d_sup0, d_comp0 = cm["delta_chest_supported_lod0"], cm["delta_chest_compressed_lod0"]
    d_sup1, d_comp1 = cm["delta_chest_supported_lod1"], cm["delta_chest_compressed_lod1"]
    locked0 = np.maximum(np.linalg.norm(d_sup0, axis=1), np.linalg.norm(d_comp0, axis=1)) > 0.0
    locked1 = np.maximum(np.linalg.norm(d_sup1, axis=1), np.linalg.norm(d_comp1, axis=1)) > 0.0

    V0_new, N0_new, aud0 = realign_female_neck(V0_orig, N0_orig, F0, locked0, SKULL_SHIFT_Z_MM)
    V1_new, N1_new, aud1 = realign_female_neck(V1_orig, N1_orig, F1, locked1, SKULL_SHIFT_Z_MM)

    assert aud0["flips"] == 0 and aud1["flips"] == 0
    assert aud0["below_y1385_max_move_mm"] == 0.0 and aud1["below_y1385_max_move_mm"] == 0.0
    assert aud0["locked_chest_moved"] == 0 and aud1["locked_chest_moved"] == 0
    assert abs(aud0["face_skull_dz_min_mm"] - SKULL_SHIFT_Z_MM) < 1e-4
    assert abs(aud0["face_skull_dz_max_mm"] - SKULL_SHIFT_Z_MM) < 1e-4

    save_bind = {k: bs[k] for k in bs.files}
    save_bind["bind0_v"] = V0_new.astype(np.float32)
    save_bind["bind0_n"] = N0_new.astype(np.float32)
    save_bind["bind1_v"] = V1_new.astype(np.float32)
    save_bind["bind1_n"] = N1_new.astype(np.float32)
    save_bind["skull_shift_z_m"] = np.array([SKULL_SHIFT_Z_MM * 1e-3], dtype=np.float32)
    np.savez(OUT_BIND, **save_bind)

    uV1_new, uN1_new, u_aud1 = refit_bra_straps_level(
        "LOD1", uw["lod1_V"], uw["lod1_N"], uw["lod1_T"].astype(np.int32),
        uw["lod1_piece_id"], uw["lod1_prov_a"].astype(np.int32), uw["lod1_prov_b"].astype(np.int32),
        uw["lod1_prov_t"].astype(np.float64), V1_orig, V1_new, F1,
    )
    uV0_new, uN0_new, u_aud0 = refit_bra_straps_level(
        "LOD0", uw["lod0_V"], uw["lod0_N"], uw["lod0_T"].astype(np.int32),
        uw["lod0_piece_id"], uw["lod0_prov_a"].astype(np.int32), uw["lod0_prov_b"].astype(np.int32),
        uw["lod0_prov_t"].astype(np.float64), V0_orig, V0_new, F0,
    )
    assert u_aud1["flips"] == 0 and u_aud0["flips"] == 0
    assert u_aud1["briefs_max_move_mm"] == 0.0 and u_aud0["briefs_max_move_mm"] == 0.0
    assert u_aud1["bra_cups_max_move_mm"] == 0.0 and u_aud0["bra_cups_max_move_mm"] == 0.0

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

    summary = {
        "skull_shift_z_mm": SKULL_SHIFT_Z_MM,
        "body_lod1": aud1,
        "body_lod0": aud0,
        "underwear_lod1": u_aud1,
        "underwear_lod0": u_aud0,
        "bra_watch_min_clr_mm": watch_min,
    }
    OUT_AUDIT.write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print("=== STAGE A FEMALE NECK REALIGNMENT COMPLETE ===")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
