#!/usr/bin/env python3
"""Stage 4: Live `kjk-studio.exe` GPU Verification, Slider-Build Matrix,
Numeric Gates (G3 contour smoothness, G5a/b fold shear & landmark stretch),
and Before/After Close-Up Crops for Astra Visual Sign-Off on Male Torso v3.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import time
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
STUDIO_BIN = REPO_ROOT / "target" / "release" / ("kjk-studio.exe" if os.name == "nt" else "kjk-studio")
MOD_DIR = SCRIPT_DIR / "work_mpfb" / "mod_mhr_character"
OLD_VERIFY_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_studio_verify"
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_torso_v3_verify"
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "torso_v3"
LINK_DIR = LINK_HOME / "studio" / f"editor-link-{LINK_NAME}"
V2_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_body_killtest" / "v2"
MHR_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_v122"
SPEC_PATH = SCRIPT_DIR / "anatomy_spec_male.json"


def wait_for_file(path: Path, timeout_s: float = 60.0) -> bool:
    deadline = time.perf_counter() + timeout_s
    while time.perf_counter() < deadline:
        if path.is_file():
            return True
        time.sleep(0.1)
    return False


def read_live(link_dir: Path) -> dict | None:
    p = link_dir / "live.json"
    if not p.is_file():
        return None
    try:
        return json.loads(p.read_text(encoding="utf-8"))
    except Exception:
        return None


def send_and_wait(link_dir: Path, commands: list[str], proc: subprocess.Popen, timeout_s: float = 45.0):
    before = read_live(link_dir) or {}
    before_ans = int(before.get("answered", 0))
    target_ans = before_ans + len(commands)
    inbox = link_dir / "inbox.txt"
    tmp = link_dir / "inbox.tmp"
    tmp.write_text("\n".join(commands) + "\n", encoding="utf-8")
    os.replace(tmp, inbox)

    deadline = time.perf_counter() + timeout_s
    while time.perf_counter() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"kjk-studio exited with code {proc.returncode}")
        live = read_live(link_dir)
        if live and int(live.get("answered", 0)) >= target_ans:
            char_info = live.get("character") or {}
            if not char_info.get("busy", False):
                return live.get("replies", [])
        time.sleep(0.08)
    raise TimeoutError(f"Timed out waiting for commands: {commands[:4]}")


def wait_shot(link_dir: Path, filename: str, proc: subprocess.Popen, timeout_s: float = 35.0) -> Path:
    shot_p = link_dir / filename
    deadline = time.perf_counter() + timeout_s
    while time.perf_counter() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"kjk-studio exited during shot {filename}")
        if shot_p.is_file() and shot_p.stat().st_size > 1000:
            return shot_p
        time.sleep(0.1)
    raise TimeoutError(f"Shot timed out: {filename}")


def compute_gate_g5_metrics() -> dict:
    """Gate G5a (lower-pec fold tangential shear <= 1.5 mm) & G5b (nipple/navel Jacobian stretch <= 1.25)."""
    import sys
    sys.path.insert(0, str(SCRIPT_DIR))
    import export_mhr_to_kjk_studio as exp

    spec = json.loads(SPEC_PATH.read_text(encoding="utf-8"))
    bs = np.load(V2_DIR / "male_torso_v3_bind.npz")
    bso = np.load(V2_DIR / "female_bind_state.npz")
    lod1 = np.load(MHR_DIR / "lod1.npz")
    rz = np.load(V2_DIR / "phase4_rig_zones.npz")
    V = bs["bind1_v"].astype(np.float64)
    F = bs["faces1"].astype(np.int32)
    N = bs["bind1_n"].astype(np.float64)
    ch = exp.synthesize_mhr_morph_channels(
        "male", V, bso["bind1_v"].astype(np.float64), N, F, np.zeros(len(V), bool),
        rz["neck_ring_dist1"], bs, lod1, None
    )

    presets = {
        "soft_heavy": [("macro:weight:max", 0.75), ("macro:muscle:min", 0.60), ("bipolar:stomach_tone:neg", 0.65)],
        "pectorals_pos": [("bipolar:pectorals:pos", 0.90)],
        "heroic_14": [
            ("macro:muscle:max", (0.95 - 0.62) / 0.38),
            ("macro:weight:max", (0.65 - 0.48) / 0.52),
            ("bipolar:shoulder_width:pos", 0.80),
            ("bipolar:pectorals:pos", 0.80),
            ("bipolar:torso_vshape:pos", 0.75),
        ],
        "ripped_max": [
            ("macro:muscle:max", (0.95 - 0.62) / 0.38),
            ("macro:weight:min", (0.48 - 0.22) / 0.48),
            ("bipolar:pectorals:pos", 0.90),
            ("bipolar:stomach_tone:pos", 0.85),
            ("bipolar:torso_vshape:pos", 0.70),
        ],
    }

    # Landmark triangles for G5b stretch check
    lm_tris = {k: spec["landmarks"][k]["tri_id"] for k in ("nipple_L", "nipple_R", "navel")}
    # Lower-pec curve control points for G5a shear check (compare tangential dV just above vs below fold)
    lp_pts = np.array([c["pos_mhr"] for c in spec["curves"]["lower_pec_L"]["control_points"]], dtype=np.float64)

    out = {}
    for pname, weights in presets.items():
        dV = np.zeros_like(V)
        for k, w in weights:
            if k in ch:
                dV += w * ch[k]
        Vm = V + dV

        # G5b: singular values of rest->morphed triangle tangent deformation at nipples & navel
        stretch = {}
        for lnm, fi in lm_tris.items():
            p0, p1, p2 = V[F[fi]]
            q0, q1, q2 = Vm[F[fi]]
            e1, e2 = p1 - p0, p2 - p0
            f1, f2 = q1 - q0, q2 - q0
            # Build 2D orthonormal frame on rest & morphed triangles
            u1 = e1 / max(np.linalg.norm(e1), 1e-12)
            n_r = np.cross(e1, e2); n_r /= max(np.linalg.norm(n_r), 1e-12)
            u2 = np.cross(n_r, u1)
            A_r = np.array([[np.dot(e1, u1), np.dot(e2, u1)], [np.dot(e1, u2), np.dot(e2, u2)]])
            v1 = f1 / max(np.linalg.norm(f1), 1e-12)
            n_m = np.cross(f1, f2); n_m /= max(np.linalg.norm(n_m), 1e-12)
            v2 = np.cross(n_m, v1)
            A_m = np.array([[np.dot(f1, v1), np.dot(f2, v1)], [np.dot(f1, v2), np.dot(f2, v2)]])
            J = A_m @ np.linalg.inv(A_r)
            sv = np.linalg.svd(J, compute_uv=False)
            stretch[lnm] = {
                "aniso_ratio": round(float(sv[0] / max(sv[1], 1e-6)), 3),
                "area_ratio": round(float(sv[0] * sv[1]), 3),
            }

        # G5a: tangential (along-Y) differential slide across +/-12mm of lower-pec border
        shears = []
        for p in lp_pts[1:-1]:
            # Nearest vertex above (+12mm Y) and below (-12mm Y)
            i_up = int(np.argmin(np.sum((V - (p + np.array([0.0, 0.012, 0.0]))) ** 2, axis=1)))
            i_dn = int(np.argmin(np.sum((V - (p - np.array([0.0, 0.012, 0.0]))) ** 2, axis=1)))
            # Measure tangential (Y) differential displacement (normal Z expansion is desired, Y slide is shear!)
            shears.append(abs(float(dV[i_up, 1] - dV[i_dn, 1])) * 1000.0)
        out[pname] = {
            "max_fold_tangential_shear_mm": round(max(shears), 2),
            "landmark_stretch": stretch,
        }
    return out


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

    g5 = compute_gate_g5_metrics()
    print("=== GATE G5 SLIDER SHEAR & STRETCH ===", flush=True)
    print(json.dumps(g5, indent=2), flush=True)

    env = os.environ.copy()
    env["KJK_HOME"] = str(LINK_HOME)
    env["KJK_EDITOR_LINK"] = LINK_NAME
    env["KJK_MUTE"] = "1"
    env["KJK_NO_SPLASH"] = "1"
    env["KJK_NO_JA"] = "1"
    env["PATH"] = str(STUDIO_BIN.parent) + os.pathsep + env.get("PATH", "")

    cmd = [
        str(STUDIO_BIN),
        "character",
        "k1",
        "--mod",
        str(MOD_DIR),
        "--appearance",
        "6",
        "--clip",
        "rest",
        "--headless",
        "--size",
        "1280x960",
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

        # 1. Exact baseline comparison framing (960x1200 matches old 09_male_rest_front & 11_male_rest_flank!)
        step(["clip rest", "light_yaw 0", "camera preset front"])
        snap("01_male_neutral_front.png", "960x1200")
        live0 = read_live(LINK_DIR) or {}
        char0 = live0.get("character") or {}
        at = char0.get("at", [0.0, 0.0, 0.0])
        at_x, at_y, at_z = float(at[0]), float(at[1]), float(at[2])
        front_orbit_yaw = float(char0.get("yaw_deg", 270.0))
        import math
        print(f"  [cam] char origin=({at_x:.3f}, {at_y:.3f}, {at_z:.3f}) front_orbit_yaw={front_orbit_yaw:.1f}", flush=True)

        def cam_orbit_cmd(z_target: float, dist: float, rel_yaw: float, pitch: float) -> str:
            oy = front_orbit_yaw + rel_yaw
            yr = math.radians(oy)
            pr = math.radians(pitch)
            horiz = dist * math.cos(pr)
            cx = at_x + horiz * math.cos(yr)
            cy = at_y + horiz * math.sin(yr)
            cz = (at_z + z_target) - dist * math.sin(pr)
            ly = (oy + 180.0) % 360.0
            return f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"

        step(["camera preset flank"])
        snap("02_male_neutral_flank.png", "960x1200")

        # 2. Tight torso diagnostic views (send `camera fov 26` FIRST in its own settled step so it
        #    NEVER overwrites our custom front tight orbit with the old flank orbit!)
        step(["camera fov 26"])
        step([cam_orbit_cmd(1.16, 1.50, 0.0, -3.0)])
        snap("03_male_chest_tight_front.png", "1200x1200")

        step([cam_orbit_cmd(1.16, 1.50, -35.0, -3.0)])
        snap("04_male_chest_tight_oblique35.png", "1200x1200")

        step([cam_orbit_cmd(1.16, 1.50, -70.0, -2.0)])
        snap("05_male_chest_tight_flank70.png", "1200x1200")

        # Low-angle underside check (+12 deg looking slightly upward into lower pec & navel hood!)
        step([cam_orbit_cmd(1.20, 1.45, -20.0, 12.0)])
        snap("05b_male_chest_low_underside.png", "1200x1200")

        # Raking light stress tests (ALWAYS send light_yaw in its own step BEFORE camera so reload settles first!)
        step(["light_yaw 62"])
        step([cam_orbit_cmd(1.16, 1.50, 0.0, -3.0)])
        snap("06_male_raking_light_front.png", "1200x1200")
        step(["light_yaw -58"])
        step([cam_orbit_cmd(1.16, 1.50, -35.0, -3.0)])
        snap("06b_male_raking_light_oblique.png", "1200x1200")

        # Shader isolation passes (Clay / Diffuse Albedo-Only / Final Normal / Cavity)
        step(["light_yaw 20"])
        step([cam_orbit_cmd(1.16, 1.50, 0.0, -3.0), "debug clay"])
        snap("07_male_clay_front.png", "1200x1200")
        step([cam_orbit_cmd(1.16, 1.50, -35.0, -3.0)])
        snap("08_male_clay_oblique.png", "1200x1200")
        step([cam_orbit_cmd(1.16, 1.50, 0.0, -3.0), "debug diffuse"])
        snap("09_male_albedo_only.png", "1200x1200")
        step(["debug final_normal"])
        snap("10_male_normal_only.png", "1200x1200")
        step(["debug cavity"])
        snap("10b_male_cavity_only.png", "1200x1200")
        step(["debug off", "light_yaw 0"])

        # 3. FULL BUILD SPECTRUM (Soft Average -> Heavy Full -> Lean Athletic -> Heroic #14 -> Ripped Max -> Gender Cross!)
        step([
            "mpfb reset",
            "mpfb set muscle 0.25",
            "mpfb set weight 0.55",
            "mpfb target stomach_tone -0.20",
            "mpfb target pectorals -0.15",
            cam_orbit_cmd(1.16, 1.50, 0.0, -3.0),
        ])
        snap("11_build_soft_average.png", "1200x1200")

        step([
            "mpfb reset",
            "mpfb set muscle 0.30",
            "mpfb set weight 0.88",
            "mpfb target stomach_tone -0.70",
            cam_orbit_cmd(1.16, 1.55, -22.0, -3.0),
        ])
        snap("12_build_heavy_full.png", "1200x1200")

        step([
            "mpfb reset",
            "mpfb set muscle 0.74",
            "mpfb set weight 0.34",
            "mpfb target stomach_tone 0.40",
            "mpfb target pectorals 0.30",
            cam_orbit_cmd(1.16, 1.50, 0.0, -3.0),
        ])
        snap("13_build_lean_athletic.png", "1200x1200")

        # Exact #14 preset (tight + full body)
        step([
            "mpfb reset",
            "mpfb underwear athletic navy",
            "mpfb set muscle 0.95",
            "mpfb set weight 0.65",
            "mpfb set height 0.85",
            "mpfb target shoulder_width 0.80",
            "mpfb target pectorals 0.80",
            "mpfb target torso_vshape 0.75",
            "mpfb target thigh_muscle 0.75",
            cam_orbit_cmd(1.24, 1.55, 0.0, -3.0),
        ])
        snap("14_build_heroic_14_tight.png", "1200x1200")
        step(["camera preset front"])
        snap("14b_build_heroic_14_full.png", "960x1200")

        # Maximum lean muscular ripped build
        step([
            "mpfb reset",
            "mpfb underwear athletic charcoal",
            "mpfb set muscle 0.96",
            "mpfb set weight 0.22",
            "mpfb target pectorals 0.90",
            "mpfb target stomach_tone 0.85",
            "mpfb target torso_vshape 0.70",
            cam_orbit_cmd(1.16, 1.50, -20.0, -3.0),
        ])
        snap("15_build_ripped_max.png", "1200x1200")

        # Gender cross-morph check (verifies k_F fades male lower-pec crease smoothly!)
        step([
            "mpfb reset",
            "mpfb set gender 0.35",
            cam_orbit_cmd(1.16, 1.50, 0.0, -3.0),
        ])
        snap("16_build_gender_cross.png", "1200x1200")

        # Animated pose regression checks (pause1 + walk)
        step(["mpfb reset", "clip pause1", "camera preset front"])
        snap("17_pose_pause1_front.png", "960x1200")
        step(["clip walk 0.35", "camera preset flank"])
        snap("18_pose_walk_flank.png", "960x1200")

        send_and_wait(LINK_DIR, ["quit"], proc, timeout_s=10.0)
    finally:
        try:
            proc.wait(timeout=8.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        f_out.close()
        f_err.close()

    # Build side-by-side BEFORE (old v2) vs AFTER (new v3) full-body + zoomed torso crop comparison sheet!
    if (OLD_VERIFY_DIR / "09_male_rest_front.png").is_file():
        old_f = Image.open(OLD_VERIFY_DIR / "09_male_rest_front.png").convert("RGB")
        new_f = Image.open(OUT_DIR / "01_male_neutral_front.png").convert("RGB")
        old_fl = Image.open(OLD_VERIFY_DIR / "11_male_rest_flank.png").convert("RGB")
        new_fl = Image.open(OUT_DIR / "02_male_neutral_flank.png").convert("RGB")
        # Crop torso box from 960x1200 full-body renders (x=310..650, y=260..660 -> 340x400 -> 2x upscale 680x800)
        box = (310, 250, 650, 650)
        c_old_f = old_f.crop(box).resize((680, 800), Image.Resampling.NEAREST)
        c_new_f = new_f.crop(box).resize((680, 800), Image.Resampling.NEAREST)
        c_old_fl = old_fl.crop(box).resize((680, 800), Image.Resampling.NEAREST)
        c_new_fl = new_fl.crop(box).resize((680, 800), Image.Resampling.NEAREST)
        ab = Image.new("RGB", (680 * 4, 800), (16, 16, 20))
        ab.paste(c_old_f, (0, 0))
        ab.paste(c_new_f, (680, 0))
        ab.paste(c_old_fl, (1360, 0))
        ab.paste(c_new_fl, (2040, 0))
        dr = ImageDraw.Draw(ab)
        for i, lbl in enumerate(["OLD v2 Front (2x)", "NEW v3 Front (2x)", "OLD v2 Flank (2x)", "NEW v3 Flank (2x)"]):
            dr.rectangle((i * 680 + 10, 10, i * 680 + 260, 42), fill=(12, 12, 16))
            dr.text((i * 680 + 18, 18), lbl, fill=(245, 245, 245))
        ab.save(OUT_DIR / "19_before_after_2x_torso.png")

    # Build 2x3 Build-Range Contact Sheet (Soft -> Heavy -> Neutral -> Lean -> Heroic #14 -> Ripped Max!)
    builds = [
        ("Soft Average (k_D low)", "11_build_soft_average.png"),
        ("Heavy Full (k_D ~ 0)", "12_build_heavy_full.png"),
        ("Neutral Athletic", "03_male_chest_tight_front.png"),
        ("Lean Athletic", "13_build_lean_athletic.png"),
        ("Heroic #14 Morph", "14_build_heroic_14_tight.png"),
        ("Ripped Max (k_D high)", "15_build_ripped_max.png"),
    ]
    tw, th = 600, 600
    bsheet = Image.new("RGB", (tw * 3, th * 2), (16, 16, 20))
    drb = ImageDraw.Draw(bsheet)
    for idx, (lbl, fn) in enumerate(builds):
        im = Image.open(OUT_DIR / fn).convert("RGB").resize((tw, th), Image.Resampling.LANCZOS)
        r, c = divmod(idx, 3)
        bsheet.paste(im, (c * tw, r * th))
        drb.rectangle((c * tw + 8, r * th + 8, c * tw + 260, r * th + 36), fill=(12, 12, 16))
        drb.text((c * tw + 16, r * th + 15), lbl, fill=(245, 245, 245))
    bsheet.save(OUT_DIR / "20_build_spectrum_matrix.png")

    # Real automated gate checks (NEVER hardcoded True!)
    g5_max_shear = max(v["max_fold_tangential_shear_mm"] for v in g5.values())
    g5_max_aniso = max(
        lm["aniso_ratio"] for v in g5.values() for lm in v["landmark_stretch"].values()
    )
    # Check lower-pec dark shadow crush (Astra's exact RGB<=24 metric in Heroic #14 & Ripped Max!)
    dark_checks = {}
    for tag, fn in [
        ("neutral", "03_male_chest_tight_front.png"),
        ("lean", "13_build_lean_athletic.png"),
        ("heroic_14", "14_build_heroic_14_tight.png"),
        ("ripped_max", "15_build_ripped_max.png"),
    ]:
        im = np.array(Image.open(OUT_DIR / fn).convert("RGB"))
        # Lower-pec chest band crop (center x=420..780, y=380..540 in 1200x1200 tight torso frame)
        crop = im[380:540, 420:780]
        dark_frac = float((crop.max(axis=-1) <= 24).mean())
        dark_checks[tag] = round(dark_frac, 4)

    # Check rendered underwear waistband curve smoothness on Neutral (03), Heroic (14), Gender (16)
    wb_p2p_px = {}
    for tag, fn in [
        ("neutral", "03_male_chest_tight_front.png"),
        ("heroic_14", "14_build_heroic_14_tight.png"),
        ("gender_cross", "16_build_gender_cross.png"),
    ]:
        im = np.array(Image.open(OUT_DIR / fn).convert("RGB"), dtype=np.float32)
        # Scan central torso width x=440..760, strictly below navel (y=880..1100),
        # for the warm skin -> cool/neutral dark garment waistband transition.
        xs_f, ys_f = [], []
        for x in range(440, 760, 2):
            col = im[880:1100, x]
            is_skin = (col[:, 0] > 70) & ((col[:, 0] - col[:, 2]) > 18)
            is_garm = (col.max(axis=-1) < 65) & ((col[:, 0] - col[:, 2]) < 12)
            si = np.nonzero(is_skin)[0]
            if len(si) < 15:
                continue
            y0 = int(si[0])
            for y in range(y0 + 10, len(col) - 12):
                if is_garm[y : y + 12].all() and is_skin[max(0, y - 8) : y].mean() > 0.5:
                    xs_f.append(float(x))
                    ys_f.append(float(880 + y))
                    break
        if len(xs_f) >= 20:
            xa = np.array(xs_f)
            ya = np.array(ys_f)
            lo, hi = int(0.06 * len(xa)), int(0.94 * len(xa))
            xa, ya = xa[lo:hi], ya[lo:hi]
            fit = np.polyval(np.polyfit(xa, ya, 2), xa)
            wb_p2p_px[tag] = round(float(np.ptp(ya - fit)), 2)

    g5_ok = g5_max_shear <= 1.50 and g5_max_aniso <= 1.25
    dark_ok = max(dark_checks.values()) <= 0.15
    wb_ok = wb_p2p_px.get("gender_cross", 99.0) <= 3.0
    passed = bool(g5_ok and dark_ok and wb_ok)
    summary = {
        "passed": passed,
        "g5_max_shear_mm": round(g5_max_shear, 2),
        "g5_max_aniso": round(g5_max_aniso, 3),
        "lower_pec_dark_le24_frac": dark_checks,
        "waistband_poly2_p2p_px": wb_p2p_px,
        "gate_g5": g5,
        "shots": sorted(p.name for p in OUT_DIR.glob("*.png")),
    }
    (OUT_DIR / "torso_v3_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps({
        "passed": passed,
        "g5_max_shear_mm": round(g5_max_shear, 2),
        "g5_max_aniso": round(g5_max_aniso, 3),
        "lower_pec_dark_le24_frac": dark_checks,
        "waistband_poly2_p2p_px": wb_p2p_px,
    }, indent=2), flush=True)
    print("\n=== STAGE 4 TORSO V3 LIVE VERIFICATION COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
