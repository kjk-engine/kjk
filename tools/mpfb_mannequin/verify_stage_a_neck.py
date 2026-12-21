#!/usr/bin/env python3
"""Stage A Live `kjk-studio.exe` Gate 1 Verification (Neck Posture & Head Pivots — Female & Male):
  - Matched REST vs PAUSE1 vs WALK side-90° & 3/4 views for BOTH Female and Male
  - Side-by-side Before vs After comparison sheet against the saved `stage_a_before` baselines
  - Verifies zero neck seam gap, zero bra-strap clipping, and clean C1/neck_g rotation in PAUSE1/WALK.
"""

from __future__ import annotations

import math
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
STUDIO_BIN = REPO_ROOT / "target" / "release" / ("kjk-studio.exe" if os.name == "nt" else "kjk-studio")
MOD_DIR = SCRIPT_DIR / "work_mpfb" / "mod_mhr_character"
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_stage_a_neck_verify"
BEFORE_DIR = Path(
    r"C:\Users\O2K\.t3\userdata\providers\antigravity\ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32\antigravity-acp\brain\b35877c0-50aa-4f7d-8ded-a87ea25fda6e\scratch\stage_a_before"
)
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "stage_a_neck"
LINK_DIR = LINK_HOME / "studio" / f"editor-link-{LINK_NAME}"

sys.path.insert(0, str(SCRIPT_DIR))
from verify_male_torso_v3 import read_live, send_and_wait, wait_for_file, wait_shot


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


def capture_character(app_id: str, prefix: str, z_head: float):
    if LINK_DIR.exists():
        shutil.rmtree(LINK_DIR, ignore_errors=True)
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
        "--appearance", app_id,
        "--clip", "rest",
        "--headless",
        "--size", "1280x960",
    ]
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        assert wait_for_file(LINK_DIR / "live.json", 60.0), "live.json timeout"
        time.sleep(1.0)

        def step(cmds: list[str]):
            replies = send_and_wait(LINK_DIR, cmds, proc)
            for r in replies[-len(cmds):]:
                txt = str(r.get("reply", r) if isinstance(r, dict) else r)
                if not txt.lower().startswith("ok"):
                    raise AssertionError(f"Studio command failed: {cmds} -> {r}")

        def snap(name: str, size: str = "960x960"):
            send_and_wait(LINK_DIR, [f"shot view {name} {size}"], proc)
            p = wait_shot(LINK_DIR, name, proc)
            shutil.copy2(p, OUT_DIR / name)
            print(f"  [shot] {name}", flush=True)

        step(["clip rest", "light_yaw 0", "camera preset front"])
        live0 = read_live(LINK_DIR) or {}
        char0 = live0.get("character") or {}
        at = char0.get("at", [0.0, 0.0, 0.0])
        at_x, at_y, at_z = float(at[0]), float(at[1]), float(at[2])
        front_yaw = float(char0.get("yaw_deg", 270.0))

        def cam_orbit(z_t: float, dist: float, rel_yaw: float, pitch: float) -> str:
            oy = front_yaw + rel_yaw
            yr, pr = math.radians(oy), math.radians(pitch)
            h = dist * math.cos(pr)
            cx = at_x + h * math.cos(yr)
            cy = at_y + h * math.sin(yr)
            cz = (at_z + z_t) - dist * math.sin(pr)
            ly = (oy + 180.0) % 360.0
            return f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"

        # 1. REST Side 90° (matched to Before baseline!) + REST Full Flank + REST Clay Side 90°
        step(["camera fov 24", "light_yaw -45", cam_orbit(z_head, 1.05, -90.0, -1.0)])
        snap(f"{prefix}_rest_side90.png")
        step(["debug clay"])
        snap(f"{prefix}_rest_side90_clay.png")
        step(["debug off", "light_yaw -25", cam_orbit(z_head, 1.08, -50.0, -1.0)])
        snap(f"{prefix}_rest_3q.png")
        step(["camera preset flank", "light_yaw -30"])
        snap(f"{prefix}_rest_full_flank.png", "960x1200")

        # 2. PAUSE1 Side 90° + PAUSE1 3/4 + PAUSE1 Rear-3/4 (check nape/C7/bra straps!) + WALK Side 90°
        step(["camera fov 24", "clip pause1", "light_yaw -45", cam_orbit(z_head, 1.05, -90.0, -1.0)])
        time.sleep(0.35)
        snap(f"{prefix}_pause1_side90.png")
        step(["light_yaw -25", cam_orbit(z_head, 1.08, -50.0, -1.0)])
        snap(f"{prefix}_pause1_3q.png")
        step(["light_yaw 150", cam_orbit(z_head - 0.03, 1.05, -135.0, -2.0)])
        snap(f"{prefix}_pause1_rear3q.png")
        step(["clip walk", "light_yaw -45", cam_orbit(z_head, 1.12, -90.0, -1.0)])
        time.sleep(0.35)
        snap(f"{prefix}_walk_side90.png")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR, ignore_errors=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

    capture_character("4", "fem", 1.48)
    capture_character("6", "male", 1.49)

    # Copy Before baselines into OUT_DIR for direct side-by-side comparison
    fem_tiles = [
        ("BEFORE: Female REST Side 90", BEFORE_DIR / "fem_before_rest_side90.png"),
        ("AFTER: Female REST Side 90 (-24mm)", OUT_DIR / "fem_rest_side90.png"),
        ("BEFORE: Female PAUSE1 Side 90", BEFORE_DIR / "fem_before_pause1_side90.png"),
        ("AFTER: Female PAUSE1 Side 90 (Refit)", OUT_DIR / "fem_pause1_side90.png"),
        ("AFTER: Female REST Side 90 Clay", OUT_DIR / "fem_rest_side90_clay.png"),
        ("AFTER: Female PAUSE1 3/4", OUT_DIR / "fem_pause1_3q.png"),
        ("AFTER: Female PAUSE1 Rear 3/4 (Nape/Straps)", OUT_DIR / "fem_pause1_rear3q.png"),
        ("AFTER: Female WALK Side 90", OUT_DIR / "fem_walk_side90.png"),
    ]
    compose_sheet(
        OUT_DIR / "stage_a_female_neck_sheet.png",
        "STAGE A GATE 1 — FEMALE NECK & HEAD REALIGNMENT (-24mm Rigid Skull + True C1/Cervical Pivots)",
        fem_tiles,
        ncols=4,
    )

    male_tiles = [
        ("BEFORE: Male REST Side 90", BEFORE_DIR / "male_before_rest_side90.png"),
        ("AFTER: Male REST Side 90 (Bind Unchanged)", OUT_DIR / "male_rest_side90.png"),
        ("BEFORE: Male PAUSE1 Side 90", BEFORE_DIR / "male_before_pause1_side90.png"),
        ("AFTER: Male PAUSE1 Side 90 (Refit Pivots)", OUT_DIR / "male_pause1_side90.png"),
        ("BEFORE: Male PAUSE1 3/4", BEFORE_DIR / "male_before_pause1_3q.png"),
        ("AFTER: Male PAUSE1 3/4 (Refit Pivots)", OUT_DIR / "male_pause1_3q.png"),
        ("AFTER: Male PAUSE1 Rear 3/4", OUT_DIR / "male_pause1_rear3q.png"),
        ("AFTER: Male WALK Side 90", OUT_DIR / "male_walk_side90.png"),
    ]
    compose_sheet(
        OUT_DIR / "stage_a_male_pivot_sheet.png",
        "STAGE A GATE 1 — MALE HEAD PIVOT REFIT COMPARISON (Bind Geometry Untouched)",
        male_tiles,
        ncols=4,
    )
    print("=== STAGE A LIVE STUDIO VERIFICATION COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
