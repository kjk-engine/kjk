#!/usr/bin/env python3
"""Live `kjk-studio.exe` GPU Verification for Female Posterior A3 Natural Sweep:
  - Clothed & Bare posterior views (52° user-screenshot angle, Side 90°, Rear-3/4 132°, Rear 180°)
  - Shader isolation passes (Pure Clay, Final Normal, Cavity AO)
  - Slider & Animation stress tests (Glute+Hip max, Heroic #08, Heavy Full, Gender 0.65, Walk, Pause1)
  - Front Torso v3 regression check (midsection crushed-pixel & rim smoothness gates!)
  - Composes a clean labeled live-Studio contact sheet for Astra visual sign-off.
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
from PIL import Image, ImageDraw, ImageFont

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
STUDIO_BIN = REPO_ROOT / "target" / "release" / ("kjk-studio.exe" if os.name == "nt" else "kjk-studio")
MOD_DIR = SCRIPT_DIR / "work_mpfb" / "mod_mhr_character"
PREV_V3_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_female_torso_v3_verify"
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_female_posterior_a3_verify"
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "fem_post_a3"
LINK_DIR = LINK_HOME / "studio" / f"editor-link-{LINK_NAME}"

sys.path.insert(0, str(SCRIPT_DIR))
from verify_male_torso_v3 import read_live, send_and_wait, wait_for_file, wait_shot
from verify_female_torso_v3 import measure_rim_p2p


def load_font(size: int):
    for p in (r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf", r"C:\Windows\Fonts\calibri.ttf"):
        if Path(p).exists():
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def compose_sheet(out_path: Path, title: str, tiles: list[tuple[str, Path]], ncols: int = 4, tw: int = 560, th: int = 560):
    nrows = (len(tiles) + ncols - 1) // ncols
    top_h, cap_h, pad = 64, 34, 8
    W = ncols * tw + (ncols + 1) * pad
    H = top_h + nrows * (th + cap_h + pad) + pad
    canvas = Image.new("RGB", (W, H), (20, 22, 27))
    dr = ImageDraw.Draw(canvas)
    f_t = load_font(22)
    f_c = load_font(15)
    dr.text((16, 18), title, fill=(240, 243, 248), font=f_t)
    dr.line([(12, top_h - 6), (W - 12, top_h - 6)], fill=(54, 60, 70), width=2)
    for idx, (label, path) in enumerate(tiles):
        r, c = divmod(idx, ncols)
        x0 = pad + c * (tw + pad)
        y0 = top_h + pad + r * (th + cap_h + pad)
        dr.rectangle([x0, y0, x0 + tw, y0 + cap_h], fill=(32, 36, 44))
        dr.text((x0 + 10, y0 + 7), label, fill=(232, 236, 242), font=f_c)
        im = Image.open(path).convert("RGB").resize((tw, th), Image.Resampling.LANCZOS)
        canvas.paste(im, (x0, y0 + cap_h))
        dr.rectangle([x0, y0, x0 + tw - 1, y0 + cap_h + th - 1], outline=(56, 61, 72), width=1)
    canvas.save(out_path, optimize=True)
    print(f"[SHEET] {out_path} ({W}x{H})", flush=True)


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR, ignore_errors=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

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
        print(f"[boot] Studio ready in {time.perf_counter() - t0:.2f}s", flush=True)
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

        step(["clip rest", "light_yaw 0", "camera preset front"])
        live0 = read_live(LINK_DIR) or {}
        char0 = live0.get("character") or {}
        at = char0.get("at", [0.0, 0.0, 0.0])
        at_x, at_y, at_z = float(at[0]), float(at[1]), float(at[2])
        front_orbit_yaw = float(char0.get("yaw_deg", 270.0))

        def cam_orbit(z_target: float, dist: float, rel_yaw: float, pitch: float) -> str:
            oy = front_orbit_yaw + rel_yaw
            yr, pr = math.radians(oy), math.radians(pitch)
            horiz = dist * math.cos(pr)
            cx = at_x + horiz * math.cos(yr)
            cy = at_y + horiz * math.sin(yr)
            cz = (at_z + z_target) - dist * math.sin(pr)
            ly = (oy + 180.0) % 360.0
            return f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"

        # Standard full-body preset shots (for direct Before/After comparison against v3!)
        step(["camera preset flank"])
        snap("00_full_flank.png", "960x1200")
        step(["camera preset back"])
        snap("00b_full_back.png", "960x1200")

        # Tight posterior & butt-slope diagnostics (Clothed Athletic Charcoal)
        step(["camera fov 26", "mpfb underwear athletic charcoal", "light_yaw 0"])
        # Note: rel_yaw = -52 puts camera on character's right-front -> character faces screen-RIGHT, back on screen-LEFT!
        step([cam_orbit(0.98, 1.38, -52.0, -2.0)])
        snap("01_clothed_52deg_user_angle.png", "1200x1200")
        step([cam_orbit(0.98, 1.05, -52.0, -2.0)])
        snap("01b_clothed_52deg_closeup.png", "1200x1200")
        step([cam_orbit(0.97, 1.44, -90.0, -1.0)])
        snap("02_clothed_side90.png", "1200x1200")
        step(["light_yaw 180", cam_orbit(0.96, 1.40, -132.0, -2.0)])
        snap("03_clothed_rear132.png", "1200x1200")
        step([cam_orbit(0.95, 1.32, 180.0, -2.0)])
        snap("04_clothed_rear180.png", "1200x1200")

        # Bare posterior & pressed-together cleft diagnostics (key user request!)
        step(["mpfb underwear none", "light_yaw 180"])
        step([cam_orbit(0.95, 1.18, 180.0, -2.0)])
        snap("05_bare_rear180.png", "1200x1200")
        step([cam_orbit(0.95, 1.36, -132.0, -2.0)])
        snap("06_bare_rear132.png", "1200x1200")
        step(["light_yaw 0", cam_orbit(0.98, 1.32, -52.0, -2.0)])
        snap("07_bare_52deg.png", "1200x1200")

        # Shader isolation passes on bare rear 180° (Pure Clay / Final Normal / Cavity AO)
        step(["light_yaw 180", cam_orbit(0.95, 1.18, 180.0, -2.0), "debug clay"])
        snap("08_bare_rear180_clay.png", "1200x1200")
        step(["debug final_normal"])
        snap("09_bare_rear180_normal.png", "1200x1200")
        step(["debug cavity"])
        snap("10_bare_rear180_cavity.png", "1200x1200")
        step(["debug off"])

        # Slider & animation stress tests (Clothed)
        step([
            "mpfb reset",
            "mpfb underwear athletic charcoal",
            "mpfb target glute_volume 0.80",
            "mpfb target hip_width 0.75",
            "light_yaw 180",
            cam_orbit(0.95, 1.40, -132.0, -2.0),
        ])
        snap("11_glute_hip_max_rear132.png", "1200x1200")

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
            "light_yaw 180",
            cam_orbit(0.96, 1.44, -132.0, -2.0),
        ])
        snap("12_heroic_08_rear132.png", "1200x1200")

        step([
            "mpfb reset",
            "mpfb underwear athletic charcoal",
            "mpfb set muscle 0.25",
            "mpfb set weight 0.86",
            "mpfb target stomach_tone -0.65",
            "light_yaw 0",
            cam_orbit(0.97, 1.48, -90.0, -1.0),
        ])
        snap("13_heavy_full_side90.png", "1200x1200")

        # Gender cross-morph regression (rear + front rims!)
        step([
            "mpfb reset",
            "mpfb set gender 0.65",
            "light_yaw 180",
            cam_orbit(0.96, 1.42, -132.0, -2.0),
        ])
        snap("14_gender_cross_rear132.png", "1200x1200")
        step(["light_yaw 0", cam_orbit(1.16, 1.44, 0.0, -3.0)])
        snap("14b_gender_cross_front.png", "1200x1200")

        # Animated poses (walk + pause1)
        step(["mpfb reset", "clip walk 0.35", "light_yaw 0", cam_orbit(0.98, 1.46, -52.0, -2.0)])
        snap("15_walk_52deg.png", "1200x1200")
        step(["clip pause1", "light_yaw 180", cam_orbit(0.96, 1.44, -132.0, -2.0)])
        snap("16_pause1_rear132.png", "1200x1200")

        # Front Torso v3 regression check (exact neutral tight front!)
        step(["clip rest", "mpfb reset", "light_yaw 0", cam_orbit(1.16, 1.44, 0.0, -3.0)])
        snap("17_front_torso_regression.png", "1200x1200")

        send_and_wait(LINK_DIR, ["quit"], proc, timeout_s=10.0)
    finally:
        try:
            proc.wait(timeout=6.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        f_out.close()
        f_err.close()

    # Compose two clean labeled sheets for Astra & User:
    # Sheet 1: Primary Live-Studio Posterior & Butt-Slope Gallery (4x2)
    compose_sheet(
        OUT_DIR / "18_live_studio_a3_primary_sheet.png",
        "Live kjk-studio (Female A3 Natural Sweep) - Clothed & Bare Posterior Views",
        [
            ("1. Clothed 52 deg (User Angle)", OUT_DIR / "01_clothed_52deg_user_angle.png"),
            ("2. Clothed 52 deg Close-Up", OUT_DIR / "01b_clothed_52deg_closeup.png"),
            ("3. Clothed Side 90 deg", OUT_DIR / "02_clothed_side90.png"),
            ("4. Clothed Rear 180 deg", OUT_DIR / "04_clothed_rear180.png"),
            ("5. Bare Rear 180 deg (4K Skin)", OUT_DIR / "05_bare_rear180.png"),
            ("6. Bare Rear-3/4 132 deg", OUT_DIR / "06_bare_rear132.png"),
            ("7. Bare 52 deg (Butt Slope)", OUT_DIR / "07_bare_52deg.png"),
            ("8. Bare Rear 180 deg Pure Clay", OUT_DIR / "08_bare_rear180_clay.png"),
        ],
        ncols=4,
        tw=560,
        th=560,
    )

    # Sheet 2: Sliders, Poses & Front-Torso Regression Check (4x2)
    compose_sheet(
        OUT_DIR / "19_live_studio_a3_stress_sheet.png",
        "Live kjk-studio (Female A3) - Sliders, Poses, Shader Isolation & Front-Torso Regression",
        [
            ("1. Glute+Hip Max (Rear-3/4)", OUT_DIR / "11_glute_hip_max_rear132.png"),
            ("2. Heroic #08 Morph (Rear-3/4)", OUT_DIR / "12_heroic_08_rear132.png"),
            ("3. Heavy Full (Side 90 deg)", OUT_DIR / "13_heavy_full_side90.png"),
            ("4. Gender 0.65 (Rear-3/4)", OUT_DIR / "14_gender_cross_rear132.png"),
            ("5. Walk 0.35 (52 deg Flank)", OUT_DIR / "15_walk_52deg.png"),
            ("6. Pause1 (Rear-3/4)", OUT_DIR / "16_pause1_rear132.png"),
            ("7. Front Torso v3 Regression", OUT_DIR / "17_front_torso_regression.png"),
            ("8. Bare Rear Cavity AO", OUT_DIR / "10_bare_rear180_cavity.png"),
        ],
        ncols=4,
        tw=560,
        th=560,
    )

    # Front torso regression gates (must stay 100% locked!)
    im_nt = np.array(Image.open(OUT_DIR / "17_front_torso_regression.png").convert("RGB"), dtype=np.float32)
    im_gc = np.array(Image.open(OUT_DIR / "14b_gender_cross_front.png").convert("RGB"), dtype=np.float32)
    dark_le16 = round(float((im_nt[580:860, 470:730].max(axis=-1) <= 16).mean()), 4)
    rim_gc_brf = measure_rim_p2p(im_gc, 850, 1140, from_skin_to_garm=True)
    rim_gc_bra = measure_rim_p2p(im_gc, 420, 720, from_skin_to_garm=False)

    # Bare rear 180° single contact shadow profile check across horizontal center
    im_br = np.array(Image.open(OUT_DIR / "05_bare_rear180.png").convert("RGB"))
    cleft_luma = {
        str(py): [int(im_br[py, px].mean()) for px in range(588, 614, 4)]
        for py in (560, 620, 680, 740)
    }

    summary = {
        "front_midsection_dark_le16": dark_le16,
        "gender_cross_briefs_p2p_px": rim_gc_brf,
        "gender_cross_bra_p2p_px": rim_gc_bra,
        "bare_rear180_center_luma": cleft_luma,
        "shots": sorted(p.name for p in OUT_DIR.glob("*.png")),
    }
    (OUT_DIR / "female_posterior_a3_live_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2), flush=True)
    print("\n=== FEMALE POSTERIOR A3 LIVE STUDIO VERIFICATION COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
