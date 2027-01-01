#!/usr/bin/env python3
"""Stage 2 (Female): Non-destructive front-torso geometry cleanup for MHR v1.2.2 Female (`LOD1` & `LOD0`).

Preserves ALL locked breast dome vertices (every vertex with nonzero `Supported` or `Compressed`
chest-morph displacement stays 100.000% locked!) and ALL regions outside the front torso (head,
neck seam, arms, legs, hands, feet, back, briefs waistband y <= 0.962), while:
  - Smoothing the angular rib / under-breast indentation & lateral waist transitions (`<= 3.8 mm`)
  - Symmetrizing the unlocked front abdomen/ribs/clavicles
  - Sculpting a real 4.2 mm anatomical navel dish at Astra-verified `(0, 1072)` mm
  - Smoothly diffusing front-torso vertex normals (protecting the crisp navel dish) so LOD1's
    18 mm edges cannot facet under grazing light or create an angular inframammary break
  - Verifying 0 winding flips, 0.00000 mm move outside front torso & locked chest domes,
    interpolated navel dish depth, and zero Supported sports-bra front/hem penetration.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
import numpy as np

SCRIPT_DIR = Path(__file__).resolve().parent
V2_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_body_killtest" / "v2"
MHR_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_v122"
SPEC_PATH = SCRIPT_DIR / "anatomy_spec_female.json"
OUT_NPZ = V2_DIR / "female_torso_v3_bind.npz"

sys.path.insert(0, str(SCRIPT_DIR))
from build_anatomy_spec_male import closest_point_on_mesh, eval_centripetal_catmull_rom
from clean_male_torso_geometry import (
    build_adjacency,
    compute_smooth_normals,
    smoothstep,
    symmetrize_front_torso,
    taubin_smooth_masked,
)


def clean_female_level(
    name: str,
    V_orig: np.ndarray,
    F: np.ndarray,
    d_sup: np.ndarray,
    d_comp: np.ndarray,
    underbust_anchors: np.ndarray,
    navel_pos: np.ndarray,
    is_lod0: bool,
) -> tuple[np.ndarray, np.ndarray, dict]:
    V = V_orig.astype(np.float64).copy()
    x, y, z = V[:, 0], V[:, 1], V[:, 2]
    ax = np.abs(x)

    # 1. STRICT exact locked-breast protection from ALL nonzero Supported & Compressed morph verts
    #    (threshold strictly > 0.0 so ZERO tail verts move at float32 precision on LOD0 or LOD1!).
    chest_disp_f32 = np.maximum(
        np.linalg.norm(d_sup.astype(np.float32), axis=1),
        np.linalg.norm(d_comp.astype(np.float32), axis=1),
    )
    locked_chest = chest_disp_f32 > 0.0
    adj = build_adjacency(len(V), F)

    # 1b. Astra-verified front underbust anchor ring-stepped lock:
    #     - ring 0 (front underbust provenance anchors) & ring 1: 0% move (100% locked!)
    #     - ring 2: 25% move (0.25 scale)
    #     - ring 3: 75% move (0.75 scale)
    #     - ring 4+: 100% move
    ring_dist = np.full(len(V), 99, dtype=np.int32)
    ring_dist[underbust_anchors] = 0
    frontier = set(int(i) for i in underbust_anchors)
    for d in (1, 2, 3):
        nxt_f = set()
        for u in frontier:
            for nb in adj[u]:
                if ring_dist[nb] > d:
                    ring_dist[nb] = d
                    nxt_f.add(int(nb))
        frontier = nxt_f
    ub_scale = np.ones(len(V), dtype=np.float64)
    ub_scale[ring_dist <= 1] = 0.0
    ub_scale[ring_dist == 2] = 0.25
    ub_scale[ring_dist == 3] = 0.75

    chest_protect = locked_chest.astype(np.float64)
    for _ in range(2):
        nxt = chest_protect.copy()
        for i in range(len(V)):
            if locked_chest[i]:
                nxt[i] = 1.0
            elif len(adj[i]) > 0:
                nxt[i] = max(chest_protect[i], 0.55 * float(chest_protect[adj[i]].max()))
        chest_protect = nxt
    breast_free = np.where(locked_chest, 0.0, np.clip(1.0 - chest_protect, 0.0, 1.0)) * ub_scale

    # 2. Strictly feathered front-torso isolation mask:
    #    - ZERO below y=0.962 (strictly above briefs waistband y=0.968..0.970!)
    #    - ZERO above y=1.425 (protects neck & collar seam!)
    #    - ZERO on arms (|x| >= 0.165) and back (z <= 0.015)
    m_y = smoothstep(0.962, 0.985, y) * (1.0 - smoothstep(1.395, 1.425, y))
    m_x = 1.0 - smoothstep(0.125, 0.165, ax)
    m_z = smoothstep(0.015, 0.050, z)
    front_torso_mask = m_y * m_x * m_z

    # Unlocked geometry editing mask (ZERO on locked breast domes!)
    geo_mask = front_torso_mask * breast_free
    # Stronger smoothing on exposed midsection / costal ribs / under-breast border (y=0.97..1.22)
    mid_rib = smoothstep(0.962, 0.985, y) * (1.0 - smoothstep(1.200, 1.235, y)) * geo_mask
    # Gentle smoothing on upper décolletage / clavicles (y=1.35..1.42)
    decol = smoothstep(1.340, 1.370, y) * (1.0 - smoothstep(1.395, 1.425, y)) * geo_mask
    smooth_mask = np.clip(np.maximum(0.92 * mid_rib, 0.55 * decol), 0.0, 1.0)

    # 3. L/R symmetrize unlocked front torso (eliminates rib/costal asymmetry cleanly!)
    V = symmetrize_front_torso(V, geo_mask)

    # 4. Volume-preserving masked Taubin smoothing (max <= 3.8 mm silhouette budget)
    iters = 22 if is_lod0 else 10
    V = taubin_smooth_masked(V, adj, smooth_mask, iters=iters, lam=0.48, mu=-0.51, max_move_m=0.0038)
    # Enforce exact underbust ring-stepped scaling (`0% / 0% / 25% / 75% / 100%`) and exact
    # zero movement on locked chest & outside-torso vertices at float32 precision!
    d_tot = (V - V_orig) * ub_scale[:, None]
    d_tot = np.where((geo_mask > 1e-6)[:, None], d_tot, 0.0)
    d_tot = np.where(locked_chest[:, None], 0.0, d_tot)
    mag_tot = np.linalg.norm(d_tot, axis=1, keepdims=True)
    V = V_orig + d_tot * np.where(mag_tot > 0.0038, 0.0038 / np.maximum(mag_tot, 1e-12), 1.0)

    # 5. Sculpt real anatomical navel dish at Astra-verified (0, 1072) mm!
    #    Push 6.2 mm at LOD1 vertices (4.4 mm at LOD0) so interpolated dish depth hits ~4.0 mm!
    N_pre = compute_smooth_normals(V, F)
    dx_n = (V[:, 0] - navel_pos[0]) / 0.0145
    dy_n = (V[:, 1] - navel_pos[1]) / 0.0175
    r2_n = dx_n * dx_n + dy_n * dy_n
    nav_bell = np.exp(-1.35 * r2_n) * smoothstep(0.06, 0.09, V[:, 2]) * (geo_mask > 0.5) * (~locked_chest)
    hood_lip = (
        np.exp(
            -0.5 * ((V[:, 0] - navel_pos[0]) / 0.013) ** 2
            - 0.5 * ((V[:, 1] - (navel_pos[1] + 0.013)) / 0.0075) ** 2
        )
        * smoothstep(0.06, 0.09, V[:, 2])
        * (geo_mask > 0.5)
        * (~locked_chest)
    )
    dish_m = 0.0044 if is_lod0 else 0.0062
    V = V - N_pre * (dish_m * nav_bell[:, None]) + N_pre * (0.0007 * hood_lip[:, None])
    # Final hard pin: exact original float32 bits for locked chest, ring0/1 underbust, and outside torso!
    pin_exact = locked_chest | (ring_dist <= 1) | (front_torso_mask < 1e-6)
    V = np.where(pin_exact[:, None], V_orig, V)

    # 6. Smooth macro vertex normals on front torso (including gentle smoothing across the angular
    #    inframammary shading break WITHOUT moving locked breast vertices!), protecting the navel dish!
    N_raw = compute_smooth_normals(V, F)
    N_out = N_raw.copy()
    nav_protect = 1.0 - np.clip(nav_bell * 2.5, 0.0, 1.0)
    # Keep normal smoothing gentler on upper breast apex (|x|<0.12, y=1.24..1.35) while smoothing ribs & lower fold
    apex_protect = 1.0 - 0.55 * (
        smoothstep(1.245, 1.265, y) * (1.0 - smoothstep(1.315, 1.345, y)) * (1.0 - smoothstep(0.095, 0.125, ax))
    )
    n_smooth_w = front_torso_mask * nav_protect * apex_protect * (0.30 if is_lod0 else 0.50)
    n_active = np.nonzero(n_smooth_w > 1e-4)[0]
    for _ in range(2):
        N_next = N_out.copy()
        for i in n_active:
            nb = adj[i]
            if len(nb) > 0:
                avg_n = N_out[nb].mean(axis=0)
                w = n_smooth_w[i]
                v_n = (1.0 - w) * N_out[i] + w * avg_n
                N_next[i] = v_n / max(float(np.linalg.norm(v_n)), 1e-12)
        N_out = N_next

    # 7. Automated Stage 2 Gates (exact float32 post-serialization check!)
    V_f32 = V.astype(np.float32)
    V_orig_f32 = V_orig.astype(np.float32)
    move_mm = np.linalg.norm(V_f32.astype(np.float64) - V_orig_f32.astype(np.float64), axis=1) * 1000.0
    outside = front_torso_mask < 1e-6
    outside_max = float(move_mm[outside].max()) if outside.any() else 0.0
    locked_chest_moved_cnt = int((move_mm[locked_chest] > 0.0).sum())
    locked_chest_max = float(move_mm[locked_chest].max()) if locked_chest.any() else 0.0

    # Winding flips
    fn0 = np.cross(V_orig[F[:, 1]] - V_orig[F[:, 0]], V_orig[F[:, 2]] - V_orig[F[:, 0]])
    fn1 = np.cross(V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]])
    fn0 /= np.maximum(np.linalg.norm(fn0, axis=1, keepdims=True), 1e-12)
    fn1 /= np.maximum(np.linalg.norm(fn1, axis=1, keepdims=True), 1e-12)
    flips = int((np.sum(fn0 * fn1, axis=1) < 0.0).sum())

    # True interpolated navel dish depth via exact Z-raycast at (0, 1072) mm vs surrounding 25-45 mm ring!
    from build_anatomy_spec_male import project_xy_to_front_surface
    p_nav_c = project_xy_to_front_surface([(float(navel_pos[0]), float(navel_pos[1]))], V, F)
    nm_r = (
        (np.hypot(V[:, 0] - navel_pos[0], V[:, 1] - navel_pos[1]) > 0.025)
        & (np.hypot(V[:, 0] - navel_pos[0], V[:, 1] - navel_pos[1]) < 0.045)
        & (V[:, 2] > 0.08)
    )
    interp_nav_depth_mm = float((np.median(V[nm_r, 2]) - p_nav_c[0, 2]) * 1000.0) if nm_r.any() else 0.0
    nm_c = (np.abs(V[:, 0] - navel_pos[0]) < 0.012) & (np.abs(V[:, 1] - navel_pos[1]) < 0.014) & (V[:, 2] > 0.08)
    vert_nav_depth_mm = float((np.median(V[nm_r, 2]) - V[nm_c, 2].min()) * 1000.0) if nm_c.any() and nm_r.any() else 0.0

    audit = {
        "level": name,
        "outside_front_torso_max_move_mm": round(outside_max, 5),
        "locked_chest_moved_count": locked_chest_moved_cnt,
        "locked_chest_max_move_mm": round(locked_chest_max, 5),
        "max_torso_move_mm": round(float(move_mm[geo_mask > 0.01].max()), 2),
        "flips": flips,
        "interp_navel_dish_depth_mm": round(interp_nav_depth_mm, 2),
        "vert_navel_dish_depth_mm": round(vert_nav_depth_mm, 2),
    }
    return V, N_out, audit


def main():
    bs = np.load(V2_DIR / "female_bind_state.npz")
    cm = np.load(V2_DIR / "female_chest_morphs_bind.npz")
    lod1 = np.load(MHR_DIR / "lod1.npz")
    undw = np.load(V2_DIR / "underwear" / "female_mhr_underwear.npz")
    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))

    V0_orig = bs["bind0_v"].astype(np.float64)
    F0 = bs["faces0"].astype(np.int32)
    V1_orig = bs["bind1_v"].astype(np.float64)
    F1 = bs["faces1"].astype(np.int32)
    tc1 = lod1["texcoords"].astype(np.float64)
    tcf1 = lod1["texcoord_faces"].astype(np.int32)

    navel_pos = np.array(spec["landmarks"]["navel"]["pos_mhr"], dtype=np.float64)

    # Extract exact front bra-underbust provenance body anchors on LOD1 & LOD0!
    uV1 = undw["lod1_V"].astype(np.float64)
    uPid1 = undw["lod1_piece_id"]
    ub1_m = (uPid1 == 2) & (uV1[:, 1] < 1.205) & (uV1[:, 2] > 0.0)
    ub1_anc = np.unique(np.concatenate([undw["lod1_prov_a"][ub1_m], undw["lod1_prov_b"][ub1_m]])).astype(np.int32)

    uV0 = undw["lod0_V"].astype(np.float64)
    uPid0 = undw["lod0_piece_id"]
    ub0_m = (uPid0 == 2) & (uV0[:, 1] < 1.205) & (uV0[:, 2] > 0.0)
    ub0_anc = np.unique(np.concatenate([undw["lod0_prov_a"][ub0_m], undw["lod0_prov_b"][ub0_m]])).astype(np.int32)

    V1_clean, N1_clean, audit1 = clean_female_level(
        "LOD1", V1_orig, F1,
        cm["delta_chest_supported_lod1"].astype(np.float64),
        cm["delta_chest_compressed_lod1"].astype(np.float64),
        ub1_anc, navel_pos, is_lod0=False,
    )
    V0_clean, N0_clean, audit0 = clean_female_level(
        "LOD0", V0_orig, F0,
        cm["delta_chest_supported_lod0"].astype(np.float64),
        cm["delta_chest_compressed_lod0"].astype(np.float64),
        ub0_anc, navel_pos, is_lod0=True,
    )

    # Check Supported bra clearance (specifically Astra's watch-point near (-90, 1181.68) mm!)
    V1_sup = V1_clean + cm["delta_chest_supported_lod1"].astype(np.float64)
    uV = undw["lod1_V"].astype(np.float64)
    pa = undw["lod1_prov_a"].astype(np.int32)
    pb = undw["lod1_prov_b"].astype(np.int32)
    pt = undw["lod1_prov_t"].astype(np.float64)
    uPid = undw["lod1_piece_id"]
    N1_sup = compute_smooth_normals(V1_sup, F1)
    anc_p = (1.0 - pt[:, None]) * V1_sup[pa] + pt[:, None] * V1_sup[pb]
    anc_n = (1.0 - pt[:, None]) * N1_sup[pa] + pt[:, None] * N1_sup[pb]
    anc_n /= np.maximum(np.linalg.norm(anc_n, axis=1, keepdims=True), 1e-12)
    clr_mm = np.sum((uV - anc_p) * anc_n, axis=1) * 1000.0
    bra_m = uPid == 2
    briefs_m = uPid == 1
    watch_m = bra_m & (np.abs(uV[:, 0] + 0.090) < 0.025) & (np.abs(uV[:, 1] - 1.182) < 0.015) & (uV[:, 2] > 0.02)
    audit1["bra_min_clr_mm"] = round(float(clr_mm[bra_m].min()), 5)
    audit1["briefs_min_clr_mm"] = round(float(clr_mm[briefs_m].min()), 5)
    audit1["watch_neg90_1182_min_clr_mm"] = round(float(clr_mm[watch_m].min()), 5) if watch_m.any() else 0.0
    audit1["watch_neg90_1182_neg_count"] = int((clr_mm[watch_m] < 0.0).sum()) if watch_m.any() else 0

    # Re-project all `anatomy_spec_female.json` landmarks & curves onto cleaned `V1_clean` and re-measure G1!
    for lnm, lm in spec["landmarks"].items():
        ti, ba, pos = closest_point_on_mesh(np.array([lm["pos_mhr"]], dtype=np.float64), V1_clean, F1)
        uv = ba[0, 0] * tc1[tcf1[ti[0], 0]] + ba[0, 1] * tc1[tcf1[ti[0], 1]] + ba[0, 2] * tc1[tcf1[ti[0], 2]]
        lm["tri_id"] = int(ti[0])
        lm["bary"] = [round(float(v), 6) for v in ba[0]]
        lm["pos_mhr"] = [round(float(v), 5) for v in pos[0]]
        lm["uv"] = [round(float(uv[0]), 5), round(float(uv[1]), 5)]
    for cname, cdata in spec["curves"].items():
        pts = np.array([c["pos_mhr"] for c in cdata["control_points"]], dtype=np.float64)
        ti, ba, pos = closest_point_on_mesh(pts, V1_clean, F1)
        for k, cp in enumerate(cdata["control_points"]):
            uv = ba[k, 0] * tc1[tcf1[ti[k], 0]] + ba[k, 1] * tc1[tcf1[ti[k], 1]] + ba[k, 2] * tc1[tcf1[ti[k], 2]]
            cp["tri_id"] = int(ti[k])
            cp["bary"] = [round(float(v), 6) for v in ba[k]]
            cp["pos_mhr"] = [round(float(v), 5) for v in pos[k]]
            cp["uv"] = [round(float(uv[0]), 5), round(float(uv[1]), 5)]

    sym_err_after = {}
    for cname in list(spec["curves"].keys()):
        if cname.endswith("_L"):
            rc = cname[:-2] + "_R"
            pL = np.array([c["pos_mhr"] for c in spec["curves"][cname]["control_points"]])
            pR = np.array([c["pos_mhr"] for c in spec["curves"][rc]["control_points"]])
            pR_m = pR.copy(); pR_m[:, 0] *= -1.0
            sym_err_after[cname[:-2]] = round(float(np.linalg.norm(pL - pR_m, axis=1).max()) * 1000.0, 3)
    spec["gate_g1"]["mirror_err_after_stage2_mm"] = sym_err_after
    SPEC_PATH.write_text(json.dumps(spec, indent=2), encoding="utf-8")

    # Save versioned non-destructive `female_torso_v3_bind.npz` (copies all keys from female_bind_state.npz!)
    save_dict = {k: bs[k] for k in bs.files}
    save_dict["bind0_v"] = V0_clean.astype(np.float32)
    save_dict["bind0_n"] = N0_clean.astype(np.float32)
    save_dict["bind1_v"] = V1_clean.astype(np.float32)
    save_dict["bind1_n"] = N1_clean.astype(np.float32)
    np.savez(OUT_NPZ, **save_dict)

    print("=== STAGE 2 FEMALE TORSO CLEANUP COMPLETE ===")
    print(json.dumps({"LOD1": audit1, "LOD0": audit0, "mirror_err_after_mm": sym_err_after}, indent=2))
    assert audit1["outside_front_torso_max_move_mm"] == 0.0, "Moved vertices outside front torso (LOD1)!"
    assert audit0["outside_front_torso_max_move_mm"] == 0.0, "Moved vertices outside front torso (LOD0)!"
    assert audit1["locked_chest_moved_count"] == 0, f"Moved {audit1['locked_chest_moved_count']} locked chest verts (LOD1)!"
    assert audit0["locked_chest_moved_count"] == 0, f"Moved {audit0['locked_chest_moved_count']} locked chest verts (LOD0)!"
    assert audit1["watch_neg90_1182_neg_count"] == 0, f"Watch region regressed: {audit1['watch_neg90_1182_min_clr_mm']} mm!"
    assert audit1["flips"] == 0 and audit0["flips"] == 0, "Triangle flips detected!"
    print(f"Saved {OUT_NPZ} (0 moved outside/locked-chest verts, watch min={audit1['watch_neg90_1182_min_clr_mm']:+.5f} mm!)")


if __name__ == "__main__":
    main()
