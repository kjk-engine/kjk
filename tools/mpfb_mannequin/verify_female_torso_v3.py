#!/usr/bin/env python3
"""Stage 4 (Female): Live `kjk-studio.exe` GPU Verification, Slider-Build Matrix,
Numeric Gates (G5a/b shear & landmark stretch, waistband & bra-underbust smoothness,
crushed-pixel check), and Before/After 2x Crops for Astra Visual Sign-Off on Female Torso v3.
"""

from __future__ import annotations

import json
import math
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
STUDIO_BIN = REPO_ROOT / "target" / "release" / ("kjk-studio.exe" if os.name == "nt" else "kjk-studio")
MOD_DIR = SCRIPT_DIR / "work_mpfb" / "mod_mhr_character"
OLD_VERIFY_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_studio_verify"
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_female_torso_v3_verify"
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "fem_torso_v3"
LINK_DIR = LINK_HOME / "studio" / f"editor-link-{LINK_NAME}"
V2_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_body_killtest" / "v2"
MHR_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_v122"
SPEC_PATH = SCRIPT_DIR / "anatomy_spec_female.json"

sys.path.insert(0, str(SCRIPT_DIR))
from verify_male_torso_v3 import read_live, send_and_wait, wait_for_file, wait_shot


def compute_gate_g5_metrics() -> dict:
    import export_mhr_to_kjk_studio as exp

    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))
    bs = np.load(V2_DIR / "female_torso_v3_bind.npz")
    bso = np.load(V2_DIR / "male_torso_v3_bind.npz")
    lod1 = np.load(MHR_DIR / "lod1.npz")
    rz = np.load(V2_DIR / "phase4_rig_zones.npz")
    cm = np.load(V2_DIR / "female_chest_morphs_bind.npz")
    V = bs["bind1_v"].astype(np.float64)
    F = bs["faces1"].astype(np.int32)
    N = bs["bind1_n"].astype(np.float64)
    ch = exp.synthesize_mhr_morph_channels(
        "female", V, bso["bind1_v"].astype(np.float64), N, F, np.zeros(len(V), bool),
        rz["neck_ring_dist1"], bs, lod1, cm
    )

    presets = {
        "soft_heavy": [("macro:weight:max", 0.75), ("macro:muscle:min", 0.55), ("bipolar:stomach_tone:neg", 0.65)],
        "cupsize_pos": [("macro:cupsize:max", 0.80)],
        "heroic_08": [
            ("macro:muscle:max", (0.90 - 0.48) / 0.52),
            ("macro:weight:max", (0.65 - 0.43) / 0.57),
            ("macro:cupsize:max", (0.75 - 0.50) / 0.50),
            ("bipolar:shoulder_width:pos", 0.70),
            ("bipolar:waist_size:neg", 0.60),
            ("bipolar:hip_width:pos", 0.75),
        ],
        "ripped_max": [
            ("macro:muscle:max", (0.94 - 0.48) / 0.52),
            ("macro:weight:min", (0.43 - 0.22) / 0.43),
            ("bipolar:stomach_tone:pos", 0.85),
            ("bipolar:waist_size:neg", 0.45),
        ],
    }

    lm_tris = {k: spec["landmarks"][k]["tri_id"] for k in ("nipple_L", "nipple_R", "navel")}
    fold_pts = np.array([c["pos_mhr"] for c in spec["curves"]["inframammary_L"]["control_points"]], dtype=np.float64)

    out = {}
    for pname, weights in presets.items():
        dV = np.zeros_like(V)
        for k, w in weights:
            if k in ch:
                dV += w * ch[k]
        Vm = V + dV

        stretch = {}
        for lnm, fi in lm_tris.items():
            p0, p1, p2 = V[F[fi]]
            q0, q1, q2 = Vm[F[fi]]
            e1, e2 = p1 - p0, p2 - p0
            f1, f2 = q1 - q0, q2 - q0
            u_b = e1 / max(np.linalg.norm(e1), 1e-9)
            n_b = np.cross(e1, e2); n_b /= max(np.linalg.norm(n_b), 1e-9)
            v_b = np.cross(n_b, u_b)
            B0 = np.array([[np.dot(e1, u_b), np.dot(e2, u_b)], [np.dot(e1, v_b), np.dot(e2, v_b)]])
            u_m = f1 / max(np.linalg.norm(f1), 1e-9)
            n_m = np.cross(f1, f2); n_m /= max(np.linalg.norm(n_m), 1e-9)
            v_m = np.cross(n_m, u_m)
            B1 = np.array([[np.dot(f1, u_m), np.dot(f2, u_m)], [np.dot(f1, v_m), np.dot(f2, v_m)]])
            J = B1 @ np.linalg.inv(B0)
            sv = np.linalg.svd(J, compute_uv=False)
            stretch[lnm] = {"aniso_ratio": round(float(sv[0] / max(sv[1], 1e-6)), 3), "area_ratio": round(float(sv[0] * sv[1]), 3)}

        from build_anatomy_spec_male import closest_point_on_mesh
        shears = []
        for k in range(1, len(fold_pts) - 1):
            p = fold_pts[k]
            t = fold_pts[k + 1] - fold_pts[k - 1]
            t /= max(np.linalg.norm(t), 1e-9)
            b_dir = np.cross(np.array([0.0, 0.0, 1.0]), t)
            b_dir /= max(np.linalg.norm(b_dir), 1e-9)
            ti, ba, _ = closest_point_on_mesh(np.array([p + 0.012 * b_dir, p - 0.012 * b_dir]), V, F)
            dv_u = (ba[0, :, None] * dV[F[ti[0]]]).sum(axis=0)
            dv_d = (ba[1, :, None] * dV[F[ti[1]]]).sum(axis=0)
            sh_mm = abs(float(np.dot(dv_u - dv_d, t))) * 1000.0
            shears.append(sh_mm)
        out[pname] = {"max_fold_tangential_shear_mm": round(max(shears), 2), "landmark_stretch": stretch}
    return out


def measure_rim_p2p(im: np.ndarray, y_lo: int, y_hi: int, from_skin_to_garm: bool = True) -> float:
    """Measures peak-to-peak deviation (px) of a horizontal skin/garment rim from a smooth quadratic."""
    xs_f, ys_f = [], []
    for x in range(440, 760, 2):
        col = im[y_lo:y_hi, x]
        is_skin = (col[:, 0] > 75) & ((col[:, 0] - col[:, 2]) > 18)
        is_garm = (col.max(axis=-1) < 75) & ((col[:, 0] - col[:, 2]) < 15)
        if from_skin_to_garm:
            si = np.nonzero(is_skin)[0]
            if len(si) < 12:
                continue
            y0 = int(si[0])
            for y in range(y0 + 8, len(col) - 10):
                if is_garm[y : y + 10].all() and is_skin[max(0, y - 8) : y].mean() > 0.5:
                    xs_f.append(float(x))
                    ys_f.append(float(y_lo + y))
                    break
        else:
            gi = np.nonzero(is_garm)[0]
            if len(gi) < 12:
                continue
            y0 = int(gi[0])
            for y in range(y0 + 8, len(col) - 10):
                if is_skin[y : y + 10].all() and is_garm[max(0, y - 8) : y].mean() > 0.5:
                    xs_f.append(float(x))
                    ys_f.append(float(y_lo + y))
                    break
    if len(xs_f) < 20:
        return -1.0
    xa, ya = np.array(xs_f), np.array(ys_f)
    lo, hi = int(0.08 * len(xa)), int(0.92 * len(xa))
    xa, ya = xa[lo:hi], ya[lo:hi]
    fit = np.polyval(np.polyfit(xa, ya, 2), xa)
    return round(float(np.ptp(ya - fit)), 2)


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR, ignore_errors=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

    g5 = compute_gate_g5_metrics()
    print("=== GATE G5 (FEMALE) SLIDER SHEAR & STRETCH ===", flush=True)
    print(json.dumps(g5, indent=2), flush=True)

    env = os.environ.copy()
    env["KJK_HOME"] = str(LINK_HOME)
    env["KJK_EDITOR_LINK"] = LINK_NAME
    env["KJK_MUTE"] = "1"
    env["KJK_NO_SPLASH"] = "1"
    env["KJK_NO_JA"] = "1"
    env["PATH"] = str(STUDIO_BIN.parent) + os.pathsep + env.get("PATH", "")

    cmd = [
        str(STUDIO_BIN), "character", "k1",
        "--mod", str(MOD_DIR),
        "--appearance", "4",
        "--clip", "rest",
        "--headless",
        "--size", "1280x960",
    ]
    f_out = open(OUT_DIR / "studio_stdout.log", "w", encoding="utf-8")
    f_err = open(OUT_DIR / "studio_stderr.log", "w", encoding="utf-8")
    proc = subprocess.Popen(cmd, env=env, stdout=f_out, stderr=f_err)

    try:
        t0 = time.perf_counter()
        assert wait_for_file(LINK_DIR / "live.json", 60.0), "live.json timeout"
        print(f"[boot] Studio ready in {time.perf_counter()-t0:.2f}s", flush=True)
        time.sleep(1.2)

        def step(cmds: list[str]):
            replies = send_and_wait(LINK_DIR, cmds, proc)
            for r in replies[-len(cmds):]:
                txt = str(r.get("reply", r) if isinstance(r, dict) else r)
                if not (txt.lower().startswith("ok") or txt.lower() == "ok"):
                    raise AssertionError(f"Command failed: {r}")

        def snap(name: str, size: str = "1200x1200"):
            send_and_wait(LINK_DIR, [f"shot view {name} {size}"], proc)
            p = wait_shot(LINK_DIR, name, proc)
            dst = OUT_DIR / name
            shutil.copy2(p, dst)
            print(f"  [shot] {name} ({dst.stat().st_size // 1024} KB)", flush=True)

        # 1. Baseline full-body comparison framing (matches old 01_fem_rest_front & 03_fem_rest_flank!)
        step(["clip rest", "light_yaw 0", "camera preset front"])
        snap("01_fem_neutral_front.png", "960x1200")
        live0 = read_live(LINK_DIR) or {}
        char0 = live0.get("character") or {}
        at = char0.get("at", [0.0, 0.0, 0.0])
        at_x, at_y, at_z = float(at[0]), float(at[1]), float(at[2])
        front_orbit_yaw = float(char0.get("yaw_deg", 270.0))

        def cam_orbit_cmd(z_target: float, dist: float, rel_yaw: float, pitch: float) -> str:
            oy = front_orbit_yaw + rel_yaw
            yr, pr = math.radians(oy), math.radians(pitch)
            horiz = dist * math.cos(pr)
            cx = at_x + horiz * math.cos(yr)
            cy = at_y + horiz * math.sin(yr)
            cz = (at_z + z_target) - dist * math.sin(pr)
            ly = (oy + 180.0) % 360.0
            return f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"

        step(["camera preset flank"])
        snap("02_fem_neutral_flank.png", "960x1200")
        step(["camera preset back"])
        snap("02b_fem_neutral_back.png", "960x1200")

        # 2. Tight female torso diagnostic views (clavicles + bra + midsection + navel + briefs!)
        step(["camera fov 26"])
        step([cam_orbit_cmd(1.16, 1.44, 0.0, -3.0)])
        snap("03_fem_torso_tight_front.png", "1200x1200")

        step([cam_orbit_cmd(1.16, 1.44, -35.0, -3.0)])
        snap("04_fem_torso_tight_oblique35.png", "1200x1200")

        step([cam_orbit_cmd(1.16, 1.44, -70.0, -2.0)])
        snap("05_fem_torso_tight_flank70.png", "1200x1200")

        # Midsection macro close-up (bra underbust -> costal arch -> linea alba -> navel -> briefs waistband)
        step([cam_orbit_cmd(1.08, 0.96, -12.0, -2.0)])
        snap("05b_fem_midsection_closeup.png", "1200x1200")

        # Raking light stress tests
        step(["light_yaw 62"])
        step([cam_orbit_cmd(1.16, 1.44, 0.0, -3.0)])
        snap("06_fem_raking_light_front.png", "1200x1200")
        step(["light_yaw -58"])
        step([cam_orbit_cmd(1.16, 1.44, -35.0, -3.0)])
        snap("06b_fem_raking_light_oblique.png", "1200x1200")

        # Shader isolation passes (Clay / Albedo-Only / Final Normal / Cavity)
        step(["light_yaw 20"])
        step([cam_orbit_cmd(1.16, 1.44, 0.0, -3.0), "debug clay"])
        snap("07_fem_clay_front.png", "1200x1200")
        step([cam_orbit_cmd(1.16, 1.44, -35.0, -3.0)])
        snap("08_fem_clay_oblique.png", "1200x1200")
        # Pure sculptural clay check of bare inframammary crease + chest symmetry!
        step(["mpfb underwear none", cam_orbit_cmd(1.18, 1.42, -32.0, -3.0)])
        snap("08b_fem_bare_clay_oblique.png", "1200x1200")
        step(["mpfb underwear athletic charcoal", cam_orbit_cmd(1.16, 1.44, 0.0, -3.0), "debug diffuse"])
        snap("09_fem_albedo_only.png", "1200x1200")
        step(["debug final_normal"])
        snap("10_fem_normal_only.png", "1200x1200")
        step(["debug cavity"])
        snap("10b_fem_cavity_only.png", "1200x1200")
        step(["debug off", "light_yaw 0"])

        # 3. FULL FEMALE BUILD SPECTRUM
        # Soft Average (k_D ~ 0 -> smooth natural midsection, zero ab lines!)
        step([
            "mpfb reset",
            "mpfb set muscle 0.22",
            "mpfb set weight 0.58",
            "mpfb target stomach_tone -0.25",
            cam_orbit_cmd(1.16, 1.44, 0.0, -3.0),
        ])
        snap("11_build_soft_average.png", "1200x1200")

        # Heavy Full (k_D = 0 -> smooth full abdomen, clean bra & briefs rims!)
        step([
            "mpfb reset",
            "mpfb set muscle 0.25",
            "mpfb set weight 0.86",
            "mpfb target stomach_tone -0.65",
            cam_orbit_cmd(1.16, 1.48, -22.0, -3.0),
        ])
        snap("12_build_heavy_full.png", "1200x1200")

        # Lean Athletic (k_D ~ 1.12 -> sleek toned athletic female midsection!)
        step([
            "mpfb reset",
            "mpfb set muscle 0.76",
            "mpfb set weight 0.30",
            "mpfb target stomach_tone 0.45",
            cam_orbit_cmd(1.16, 1.44, 0.0, -3.0),
        ])
        snap("13_build_lean_athletic.png", "1200x1200")

        # Heroic #08 Extreme Stacked Morph (tight + full body)
        step([
            "mpfb reset",
            "mpfb underwear athletic navy",
            "mpfb set muscle 0.90",
            "mpfb set weight 0.65",
            "mpfb set cupsize 0.75",
            "mpfb target shoulder_width 0.70",
            "mpfb target waist_size -0.60",
            "mpfb target hip_width 0.75",
            "mpfb target thigh_muscle 0.75",
            cam_orbit_cmd(1.16, 1.46, 0.0, -3.0),
        ])
        snap("14_build_heroic_08_tight.png", "1200x1200")
        step(["camera preset front"])
        snap("14b_build_heroic_08_full.png", "960x1200")

        # Ripped Max Athletic Female
        step([
            "mpfb reset",
            "mpfb underwear athletic charcoal",
            "mpfb set muscle 0.94",
            "mpfb set weight 0.22",
            "mpfb target stomach_tone 0.85",
            "mpfb target waist_size -0.45",
            cam_orbit_cmd(1.16, 1.44, -20.0, -3.0),
        ])
        snap("15_build_ripped_max.png", "1200x1200")

        # Gender cross-morph check (verifies smooth briefs waistband + smooth bra underbust!)
        step([
            "mpfb reset",
            "mpfb set gender 0.65",
            cam_orbit_cmd(1.16, 1.44, 0.0, -3.0),
        ])
        snap("16_build_gender_cross.png", "1200x1200")

        # Animated pose regression checks
        step(["mpfb reset", "clip pause1", "camera preset front"])
        snap("17_pose_pause1_front.png", "960x1200")
        step(["clip walk 0.35", "camera preset flank"])
        snap("18_pose_walk_flank.png", "960x1200")

        send_and_wait(LINK_DIR, ["quit"], proc, timeout_s=10.0)
    finally:
        try:
            proc.wait(timeout=6.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        f_out.close()
        f_err.close()

    # Side-by-side BEFORE (old v2) vs AFTER (new v3) 2x torso comparison sheet!
    if (OLD_VERIFY_DIR / "01_fem_rest_front.png").is_file() and (OLD_VERIFY_DIR / "03_fem_rest_flank.png").is_file():
        old_f = Image.open(OLD_VERIFY_DIR / "01_fem_rest_front.png").convert("RGB")
        new_f = Image.open(OUT_DIR / "01_fem_neutral_front.png").convert("RGB")
        old_fl = Image.open(OLD_VERIFY_DIR / "03_fem_rest_flank.png").convert("RGB")
        new_fl = Image.open(OUT_DIR / "02_fem_neutral_flank.png").convert("RGB")
        box = (310, 260, 650, 660)
        ab = Image.new("RGB", (680 * 4, 800), (16, 16, 20))
        for i, im_s in enumerate((old_f, new_f, old_fl, new_fl)):
            ab.paste(im_s.crop(box).resize((680, 800), Image.Resampling.NEAREST), (i * 680, 0))
        dr = ImageDraw.Draw(ab)
        for i, lbl in enumerate(["OLD v2 Front (2x)", "NEW v3 Front (2x)", "OLD v2 Flank (2x)", "NEW v3 Flank (2x)"]):
            dr.rectangle((i * 680 + 10, 10, i * 680 + 260, 42), fill=(12, 12, 16))
            dr.text((i * 680 + 18, 18), lbl, fill=(245, 245, 245))
        ab.save(OUT_DIR / "19_before_after_2x_torso.png")

    # 2x3 Build-Spectrum Contact Sheet
    builds = [
        ("Soft Average (k_D ~ 0.08)", "11_build_soft_average.png"),
        ("Heavy Full (k_D = 0.00)", "12_build_heavy_full.png"),
        ("Neutral Athletic", "03_fem_torso_tight_front.png"),
        ("Lean Athletic", "13_build_lean_athletic.png"),
        ("Heroic #08 Morph", "14_build_heroic_08_tight.png"),
        ("Ripped Max (k_D = 1.25)", "15_build_ripped_max.png"),
    ]
    tw, th = 600, 600
    bsheet = Image.new("RGB", (tw * 3, th * 2), (16, 16, 20))
    drb = ImageDraw.Draw(bsheet)
    for idx, (lbl, fn) in enumerate(builds):
        im = Image.open(OUT_DIR / fn).convert("RGB").resize((tw, th), Image.Resampling.LANCZOS)
        r, c = divmod(idx, 3)
        bsheet.paste(im, (c * tw, r * th))
        drb.rectangle((c * tw + 8, r * th + 8, c * tw + 275, r * th + 36), fill=(12, 12, 16))
        drb.text((c * tw + 16, r * th + 15), lbl, fill=(245, 245, 245))
    bsheet.save(OUT_DIR / "20_build_spectrum_matrix.png")

    # Automated gates: G5 shear/stretch + midsection dark crush + waistband & bra underbust smoothness!
    g5_max_shear = max(v["max_fold_tangential_shear_mm"] for v in g5.values())
    g5_max_aniso = max(lm["aniso_ratio"] for v in g5.values() for lm in v["landmark_stretch"].values())

    dark_le16 = {}
    for tag, fn in [
        ("neutral", "03_fem_torso_tight_front.png"),
        ("lean", "13_build_lean_athletic.png"),
        ("heroic_08", "14_build_heroic_08_tight.png"),
        ("ripped_max", "15_build_ripped_max.png"),
    ]:
        im = np.array(Image.open(OUT_DIR / fn).convert("RGB"))
        # Exposed midsection skin ROI (x=470..730, y=580..860)
        crop = im[580:860, 470:730]
        dark_le16[tag] = round(float((crop.max(axis=-1) <= 16).mean()), 4)

    rim_smooth = {}
    for tag, fn in [
        ("neutral", "03_fem_torso_tight_front.png"),
        ("heroic_08", "14_build_heroic_08_tight.png"),
        ("gender_cross", "16_build_gender_cross.png"),
    ]:
        im = np.array(Image.open(OUT_DIR / fn).convert("RGB"), dtype=np.float32)
        rim_smooth[tag] = {
            "briefs_waistband_p2p_px": measure_rim_p2p(im, 850, 1140, from_skin_to_garm=True),
            "bra_underbust_p2p_px": measure_rim_p2p(im, 420, 720, from_skin_to_garm=False),
        }

    g5_ok = g5_max_shear <= 3.0 and g5_max_aniso <= 1.25
    dark_ok = max(dark_le16.values()) <= 0.02
    gc_brf = rim_smooth["gender_cross"]["briefs_waistband_p2p_px"]
    gc_bra = rim_smooth["gender_cross"]["bra_underbust_p2p_px"]
    rim_ok = (0.0 <= gc_brf <= 3.5) and (0.0 <= gc_bra <= 3.5)
    passed = bool(g5_ok and dark_ok and rim_ok)
    summary = {
        "passed": passed,
        "g5_max_shear_mm": round(g5_max_shear, 2),
        "g5_max_aniso": round(g5_max_aniso, 3),
        "midsection_dark_le16_frac": dark_le16,
        "rim_poly2_p2p_px": rim_smooth,
        "gate_g5": g5,
        "shots": sorted(p.name for p in OUT_DIR.glob("*.png")),
    }
    (OUT_DIR / "female_torso_v3_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps({
        "passed": passed,
        "g5_max_shear_mm": round(g5_max_shear, 2),
        "g5_max_aniso": round(g5_max_aniso, 3),
        "midsection_dark_le16_frac": dark_le16,
        "rim_poly2_p2p_px": rim_smooth,
    }, indent=2), flush=True)
    print("\n=== STAGE 4 FEMALE TORSO V3 LIVE VERIFICATION COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
