#!/usr/bin/env python3
"""Stage 1 (Female): Build deterministic `anatomy_spec_female.json` anchored in MHR LOD1
(tri_id, barycentric) coordinates, aligned with `female_final_state.npz` (`meshy_v`) and
`female_bind_state.npz`, verify Gate G1 (smooth curvature, <=1 mm symmetry, >=4 cm from UV
seams), and render the UV-space curve overlay.
"""

from __future__ import annotations

import json
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw

SCRIPT_DIR = Path(__file__).resolve().parent
V2_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_body_killtest" / "v2"
MHR_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_v122"
SPEC_OUT = SCRIPT_DIR / "anatomy_spec_female.json"
OVERLAY_DIR = Path(
    r"C:\Users\O2K\.t3\userdata\providers\antigravity\ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32\antigravity-acp\brain\b35877c0-50aa-4f7d-8ded-a87ea25fda6e\scratch\female_torso_stage1"
)

import sys
sys.path.insert(0, str(SCRIPT_DIR))
from build_anatomy_spec_male import (
    closest_point_on_mesh,
    eval_centripetal_catmull_rom,
    mirror_xy,
    project_xy_to_front_surface,
)


def main():
    OVERLAY_DIR.mkdir(parents=True, exist_ok=True)
    bs = np.load(V2_DIR / "female_bind_state.npz")
    lod1 = np.load(MHR_DIR / "lod1.npz")
    V1 = bs["bind1_v"].astype(np.float64)
    F1 = bs["faces1"].astype(np.int32)
    tc1 = lod1["texcoords"].astype(np.float64)
    tcf1 = lod1["texcoord_faces"].astype(np.int32)

    # Front-torso UV seam positions for Gate G1 (>= 4 cm check)
    edge_uv: dict[tuple[int, int], list[tuple[int, int]]] = {}
    for fi in range(len(F1)):
        f, tf = F1[fi], tcf1[fi]
        for a, b in ((0, 1), (1, 2), (2, 0)):
            v0, v1 = int(f[a]), int(f[b])
            u0, u1 = int(tf[a]), int(tf[b])
            key = (min(v0, v1), max(v0, v1))
            edge_uv.setdefault(key, []).append((u0, u1) if v0 < v1 else (u1, u0))
    seam_v = sorted(
        {v for (v0, v1), uvs in edge_uv.items() if len(uvs) == 2 and uvs[0] != uvs[1] for v in (v0, v1)}
    )
    V_seam = V1[seam_v]

    # Symmetrized female anatomical curves on locked female MHR LOD1 (y_briefs=0.969, y_bra_underbust=1.182,
    # y_bra_neckline=1.329..1.414, bust_apex=(+-0.060, 1.269), navel=(0.000, 1.072)).
    # Ultra-restrained cavity values so athletic abs read as sculpted light relief, NEVER painted-on lines!
    inframammary_L_xy = [
        (0.018, 1.242),
        (0.042, 1.235),
        (0.065, 1.235),
        (0.088, 1.240),
        (0.106, 1.252),
        (0.118, 1.270),
    ]
    clavicle_L_xy = [
        (0.018, 1.388),
        (0.055, 1.396),
        (0.095, 1.404),
        (0.126, 1.410),
    ]
    sternal_hollow_xy = [
        (0.000, 1.388),
        (0.000, 1.355),
        (0.000, 1.315),
        (0.000, 1.270),
    ]
    costal_arch_L_xy = [
        (0.012, 1.208),
        (0.042, 1.195),
        (0.072, 1.176),
        (0.096, 1.152),
        (0.103, 1.124),    # Astra Stage 1 tweak: -5 mm X so both L/R hit front surface cleanly
    ]
    linea_alba_xy = [
        (0.000, 1.210),
        (0.000, 1.170),
        (0.000, 1.128),
        (0.000, 1.094),
    ]
    linea_semi_L_xy = [
        (0.046, 1.200),
        (0.052, 1.158),
        (0.055, 1.114),
        (0.049, 1.068),
        (0.038, 1.022),
        (0.028, 0.978),
    ]
    # Subtle athletic upper rectus tone (Astra Stage 1 tweak: lowered 6 mm -> 12 mm below bra hem!)
    rectus_ins1_L_xy = [(0.008, 1.170), (0.028, 1.170), (0.049, 1.165)]
    rectus_ins2_L_xy = [(0.008, 1.120), (0.029, 1.120), (0.052, 1.115)]
    iliac_line_L_xy = [
        (0.112, 1.055),
        (0.100, 1.024),
        (0.082, 0.996),
        (0.060, 0.976),
    ]

    curve_defs = {
        "inframammary_L": {
            "xy": inframammary_L_xy,
            "layer": "F_pec",
            "profile": "soft_hinge",
            "height_mm": 2.2,
            "radius_mm": 4.5,
            "band_pos_mm": 20.0,
            "band_neg_mm": 15.0,
            "taper_start": 0.16,
            "taper_end": 0.22,
            "cavity_depth": 0.045,
            "notes": "Clean curved inframammary fold (bare mode; fades via k_F on gender cross-morph or compressed fit)",
        },
        "inframammary_R": {
            "xy": mirror_xy(inframammary_L_xy),
            "layer": "F_pec",
            "profile": "soft_hinge",
            "height_mm": 2.2,
            "radius_mm": 4.5,
            "band_pos_mm": 20.0,
            "band_neg_mm": 15.0,
            "taper_start": 0.16,
            "taper_end": 0.22,
            "cavity_depth": 0.045,
        },
        "clavicle_L": {
            "xy": clavicle_L_xy,
            "layer": "D",
            "profile": "soft_ridge",
            "height_mm": 1.35,
            "width_mm": 11.5,
            "taper_start": 0.18,
            "taper_end": 0.22,
            "cavity_depth": 0.015,
        },
        "clavicle_R": {
            "xy": mirror_xy(clavicle_L_xy),
            "layer": "D",
            "profile": "soft_ridge",
            "height_mm": 1.35,
            "width_mm": 11.5,
            "taper_start": 0.18,
            "taper_end": 0.22,
            "cavity_depth": 0.015,
        },
        "sternal_hollow": {
            "xy": sternal_hollow_xy,
            "layer": "D",
            "profile": "soft_groove",
            "depth_mm": 1.4,
            "width_mm": 12.0,
            "taper_start": 0.22,
            "taper_end": 0.25,
            "cavity_depth": 0.022,
        },
        "costal_arch_L": {
            "xy": costal_arch_L_xy,
            "layer": "D",
            "profile": "soft_step",
            "height_mm": 1.05,
            "width_mm": 14.0,
            "taper_start": 0.25,
            "taper_end": 0.25,
            "cavity_depth": 0.016,
        },
        "costal_arch_R": {
            "xy": mirror_xy(costal_arch_L_xy),
            "layer": "D",
            "profile": "soft_step",
            "height_mm": 1.05,
            "width_mm": 14.0,
            "taper_start": 0.25,
            "taper_end": 0.25,
            "cavity_depth": 0.016,
        },
        "linea_alba": {
            "xy": linea_alba_xy,
            "layer": "D",
            "profile": "soft_groove",
            "depth_mm": 1.45,
            "width_mm": 10.5,
            "taper_start": 0.22,
            "taper_end": 0.25,
            "cavity_depth": 0.020,
        },
        "linea_semilunaris_L": {
            "xy": linea_semi_L_xy,
            "layer": "D",
            "profile": "soft_groove",
            "depth_mm": 1.55,
            "width_mm": 13.5,
            "taper_start": 0.22,
            "taper_end": 0.25,
            "cavity_depth": 0.022,
        },
        "linea_semilunaris_R": {
            "xy": mirror_xy(linea_semi_L_xy),
            "layer": "D",
            "profile": "soft_groove",
            "depth_mm": 1.55,
            "width_mm": 13.5,
            "taper_start": 0.22,
            "taper_end": 0.25,
            "cavity_depth": 0.022,
        },
        "rectus_ins1_L": {"xy": rectus_ins1_L_xy, "layer": "D", "profile": "soft_groove", "depth_mm": 0.75, "width_mm": 11.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.012},
        "rectus_ins1_R": {"xy": mirror_xy(rectus_ins1_L_xy), "layer": "D", "profile": "soft_groove", "depth_mm": 0.75, "width_mm": 11.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.012},
        "rectus_ins2_L": {"xy": rectus_ins2_L_xy, "layer": "D", "profile": "soft_groove", "depth_mm": 0.75, "width_mm": 11.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.012},
        "rectus_ins2_R": {"xy": mirror_xy(rectus_ins2_L_xy), "layer": "D", "profile": "soft_groove", "depth_mm": 0.75, "width_mm": 11.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.012},
        "iliac_line_L": {"xy": iliac_line_L_xy, "layer": "D", "profile": "soft_groove", "depth_mm": 1.15, "width_mm": 14.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.016},
        "iliac_line_R": {"xy": mirror_xy(iliac_line_L_xy), "layer": "D", "profile": "soft_groove", "depth_mm": 1.15, "width_mm": 14.0, "taper_start": 0.25, "taper_end": 0.25, "cavity_depth": 0.016},
    }

    landmark_xy = {
        "sternal_notch": (0.000, 1.388),
        "xiphoid": (0.000, 1.215),
        "nipple_L": (0.060, 1.269),
        "nipple_R": (-0.060, 1.269),
        "navel": (0.000, 1.072),
        "asis_L": (0.118, 0.995),
        "asis_R": (-0.118, 0.995),
    }

    spec_landmarks = {}
    for name, (xq, yq) in landmark_xy.items():
        p3 = project_xy_to_front_surface([(xq, yq)], V1, F1)
        ti, ba, pos = closest_point_on_mesh(p3, V1, F1)
        uv = ba[0, 0] * tc1[tcf1[ti[0], 0]] + ba[0, 1] * tc1[tcf1[ti[0], 1]] + ba[0, 2] * tc1[tcf1[ti[0], 2]]
        spec_landmarks[name] = {
            "tri_id": int(ti[0]),
            "bary": [round(float(x), 6) for x in ba[0]],
            "pos_mhr": [round(float(x), 5) for x in pos[0]],
            "uv": [round(float(uv[0]), 5), round(float(uv[1]), 5)],
        }

    spec_curves = {}
    g1_report = {}
    for cname, cdef in curve_defs.items():
        p3 = project_xy_to_front_surface(cdef["xy"], V1, F1)
        ti, ba, pos = closest_point_on_mesh(p3, V1, F1)
        cps = []
        for k in range(len(ti)):
            uv = ba[k, 0] * tc1[tcf1[ti[k], 0]] + ba[k, 1] * tc1[tcf1[ti[k], 1]] + ba[k, 2] * tc1[tcf1[ti[k], 2]]
            cps.append({
                "tri_id": int(ti[k]),
                "bary": [round(float(x), 6) for x in ba[k]],
                "pos_mhr": [round(float(x), 5) for x in pos[k]],
                "uv": [round(float(uv[0]), 5), round(float(uv[1]), 5)],
            })
        dense = eval_centripetal_catmull_rom(pos, step_mm=1.0)
        d_seam_mm = float(np.linalg.norm(dense[:, None, :] - V_seam[None, :, :], axis=2).min()) * 1000.0
        if len(dense) >= 5:
            t1 = np.diff(dense, axis=0)
            ds = np.maximum(np.linalg.norm(t1, axis=1, keepdims=True), 1e-6)
            u_tan = t1 / ds
            dk = np.linalg.norm(np.diff(u_tan, axis=0), axis=1) / np.maximum(ds[:-1, 0], 1e-6)
            max_kappa_inv_m = float(dk.max())
        else:
            max_kappa_inv_m = 0.0
        g1_report[cname] = {"min_seam_dist_mm": round(d_seam_mm, 1), "max_kappa_inv_m": round(max_kappa_inv_m, 2)}
        entry = {k: v for k, v in cdef.items() if k != "xy"}
        entry["control_points"] = cps
        spec_curves[cname] = entry

    sym_err_mm = {}
    for cname in list(spec_curves.keys()):
        if cname.endswith("_L"):
            rc = cname[:-2] + "_R"
            pL = np.array([c["pos_mhr"] for c in spec_curves[cname]["control_points"]])
            pR = np.array([c["pos_mhr"] for c in spec_curves[rc]["control_points"]])
            pR_m = pR.copy()
            pR_m[:, 0] *= -1.0
            err = float(np.linalg.norm(pL - pR_m, axis=1).max()) * 1000.0
            sym_err_mm[cname[:-2]] = round(err, 3)

    spec = {
        "schema": "kjk_torso_anatomy_spec_v1",
        "gender": "female",
        "topology": "mhr_v122_lod1_18439",
        "landmarks": spec_landmarks,
        "features": {
            "areola_nipple": {
                "layer": "F_landmark",
                "areola_diam_x_mm": 34.0,
                "areola_diam_y_mm": 32.5,
                "areola_tilt_deg": 4.0,
                "areola_dome_mm": 0.70,
                "areola_edge_mm": 1.8,
                "areola_noise_frac": 0.025,
                "papilla_diam_mm": 7.5,
                "papilla_height_mm": 2.3,
                "montgomery_count": 8,
                "montgomery_diam_mm": 0.95,
                "montgomery_height_mm": 0.26,
                "lab_dL": -11.5,
                "lab_da": 6.4,
                "lab_db": 1.0,
                "papilla_extra_dL": -3.5,
                "roughness_delta": -0.04,
                "cavity_base": 0.88,
            },
            "navel": {
                "layer": "F_landmark",
                "width_mm": 11.5,
                "height_mm": 16.0,
                "geo_dish_depth_mm": 4.2,
                "normal_depth_mm": 7.2,
                "rim_width_mm": 2.8,
                "upper_hood_mm": 1.5,
                "cavity_pit": 0.38,
                "cavity_rim_shadow": 0.74,
                "lab_pit_dL": -7.5,
                "lab_pit_da": 2.2,
                "roughness_pit_delta": 0.06,
            },
            "torso_smooth_band": {
                "max_vertex_move_mm": 3.8,
                "preserve_locked_breast_domes": True,
                "front_torso_normal_smooth_iters": 2,
            },
        },
        "curves": spec_curves,
        "gate_g1": {"curves": g1_report, "mirror_err_mm": sym_err_mm},
    }
    SPEC_OUT.write_text(json.dumps(spec, indent=2), encoding="utf-8")
    print(f"Wrote {SPEC_OUT}")
    print("G1 mirror errors (mm):", sym_err_mm)
    min_seam_all = min(v["min_seam_dist_mm"] for v in g1_report.values())
    print(f"G1 min curve-to-UV-seam distance: {min_seam_all:.1f} mm")

    # UV overlay on female_v2 albedo (direct image-space v matching MHR atlas & baker!)
    alb = Image.open(V2_DIR / "skin_4k" / "female_v2" / "female_albedo_4k.png").convert("RGB")
    W_u, H_u = alb.size
    x0, x1 = int(0.12 * W_u), int(0.38 * W_u)
    y0, y1 = int(0.48 * H_u), int(0.86 * H_u)
    uv_crop = alb.crop((x0, y0, x1, y1)).resize((900, 1315), Image.Resampling.BILINEAR)
    dr = ImageDraw.Draw(uv_crop)

    def uv_to_px(u, v):
        px = (u * W_u - x0) / (x1 - x0) * 900.0
        py = (v * H_u - y0) / (y1 - y0) * 1315.0
        return (px, py)

    for fi in range(len(F1)):
        c = V1[F1[fi]].mean(0)
        if c[2] > 0.0 and 0.92 < c[1] < 1.44 and abs(c[0]) < 0.18:
            uvs = [uv_to_px(tc1[tcf1[fi, k], 0], tc1[tcf1[fi, k], 1]) for k in range(3)]
            dr.polygon(uvs, outline=(190, 190, 190))

    colors = {"F_pec": (255, 40, 40), "D": (40, 210, 255)}
    for cname, cdata in spec_curves.items():
        col = colors.get(cdata["layer"], (255, 255, 0))
        pts_3d = np.array([c["pos_mhr"] for c in cdata["control_points"]])
        dense = eval_centripetal_catmull_rom(pts_3d, step_mm=1.5)
        ti_d, ba_d, _ = closest_point_on_mesh(dense, V1, F1)
        poly = []
        for k in range(len(ti_d)):
            uv = (
                ba_d[k, 0] * tc1[tcf1[ti_d[k], 0]]
                + ba_d[k, 1] * tc1[tcf1[ti_d[k], 1]]
                + ba_d[k, 2] * tc1[tcf1[ti_d[k], 2]]
            )
            poly.append(uv_to_px(uv[0], uv[1]))
        if len(poly) >= 2:
            dr.line(poly, fill=col, width=4)
        for cp in cdata["control_points"]:
            px, py = uv_to_px(cp["uv"][0], cp["uv"][1])
            dr.ellipse((px - 4, py - 4, px + 4, py + 4), fill=(255, 255, 255), outline=col)

    for nm, rad_mm, col in [("nipple_L", 17.0, (255, 230, 0)), ("nipple_R", 17.0, (255, 230, 0)), ("navel", 7.0, (80, 255, 80))]:
        lm = spec_landmarks[nm]
        px, py = uv_to_px(lm["uv"][0], lm["uv"][1])
        r_px = (rad_mm * 0.1 * 22.1) / (x1 - x0) * 900.0
        dr.ellipse((px - r_px, py - r_px, px + r_px, py + r_px), outline=col, width=4)
        dr.ellipse((px - 4, py - 4, px + 4, py + 4), fill=col)

    uv_out = OVERLAY_DIR / "stage1_female_uv_spec_overlay.png"
    uv_crop.save(uv_out)
    print(f"Saved {uv_out}")


if __name__ == "__main__":
    main()
