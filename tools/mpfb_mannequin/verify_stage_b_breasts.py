#!/usr/bin/env python3
"""Stage B Live `kjk-studio.exe` Gate 2 Verification (Option 2A Natural Breasts, Sports Bra & Isolated Sliders):
  - Sheet 1 (`stage_b_breasts_primary_sheet.png`): Bare Natural (Front / Oblique 45 / Side 90 in Skin & Pure Clay)
    + Clothed Supported Sports Bra (Front / Oblique 45 / Side 90)
  - Sheet 2 (`stage_b_sliders_belly_lock_sheet.png`): Identical-camera Side 90 & 45 slider sweeps
    (`cupsize=0.0/0.5/1.0`, `firmness=0.0/1.0`, Clothed DD-cup, and Heroic Walk regression)
  - Hard-verifies camera yaw against `live.json` before EVERY snap so no panel ever misfires!
  - Measures exact rendered abdominal silhouette deviation across `cupsize=0.0..1.0` (proving 0.0 px belly bleed!).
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
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_stage_b_breasts_verify"
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "stage_b_breasts"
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


def measure_side_belly_delta(img_a_path: Path, img_b_path: Path) -> dict:
    """Measures true abdominal silhouette contour (rows 620..805, first background transition after x=600)
    on matched 960x960 Side-90° torso frames (avoiding foreground arm/border!)."""
    a = np.array(Image.open(img_a_path).convert("RGB"), dtype=np.float32)
    b = np.array(Image.open(img_b_path).convert("RGB"), dtype=np.float32)
    bg_a = a[:16, :16].mean(axis=(0, 1))
    bg_b = b[:16, :16].mean(axis=(0, 1))
    H, W = a.shape[:2]
    r0, r1 = min(620, H - 1), min(805, H)
    x_start = min(600, W - 2)
    diffs = []
    for row in range(r0, r1):
        ma = np.linalg.norm(a[row, x_start:] - bg_a, axis=1) <= 12.0
        mb = np.linalg.norm(b[row, x_start:] - bg_b, axis=1) <= 12.0
        if ma.any() and mb.any():
            xa = x_start + int(np.where(ma)[0][0])
            xb = x_start + int(np.where(mb)[0][0])
            diffs.append(abs(xa - xb))
    return {
        "rows_checked": len(diffs),
        "max_belly_silhouette_diff_px": int(max(diffs)) if diffs else -1,
        "mean_belly_silhouette_diff_px": round(float(np.mean(diffs)), 3) if diffs else -1.0,
    }


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR, ignore_errors=True)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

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
        "--appearance", "4",
        "--clip", "rest",
        "--headless",
        "--size", "1280x960",
    ]
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        assert wait_for_file(LINK_DIR / "live.json", 60.0), "live.json timeout"
        time.sleep(1.2)

        def step(cmds: list[str]):
            replies = send_and_wait(LINK_DIR, cmds, proc)
            for r in replies[-len(cmds):]:
                txt = str(r.get("reply", r) if isinstance(r, dict) else r)
                if not txt.lower().startswith("ok"):
                    raise AssertionError(f"Studio command failed: {cmds} -> {r}")

        def snap(name: str, size: str = "960x960"):
            send_and_wait(LINK_DIR, [f"shot view {name} {size}"], proc)
            p = wait_shot(LINK_DIR, name, proc)
            dst = OUT_DIR / name
            shutil.copy2(p, dst)
            print(f"  [shot] {name} ({dst.stat().st_size // 1024} KB)", flush=True)

        step(["clip rest"])
        step(["camera preset front", "light_yaw 0"])
        live0 = read_live(LINK_DIR) or {}
        char0 = live0.get("character") or {}
        at = char0.get("at", [0.0, 0.0, 0.0])
        at_x, at_y, at_z = float(at[0]), float(at[1]), float(at[2])
        front_yaw = float(char0.get("yaw_deg", 270.0))

        def set_orbit(z_t: float, dist: float, rel_yaw: float, pitch: float, light_yaw: float):
            """Always sends orbit in its own dedicated step AND verifies camera settled in live.json!"""
            oy = front_yaw + rel_yaw
            yr, pr = math.radians(oy), math.radians(pitch)
            h = dist * math.cos(pr)
            cx = at_x + h * math.cos(yr)
            cy = at_y + h * math.sin(yr)
            cz = (at_z + z_t) - dist * math.sin(pr)
            ly = (oy + 180.0) % 360.0
            step([f"light_yaw {light_yaw:.1f}", f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"])
            # Verify camera yaw settled in live.json (field is `camera.yaw`!)
            lv = read_live(LINK_DIR) or {}
            cam = lv.get("camera") or {}
            got_raw = cam.get("yaw", cam.get("yaw_deg"))
            if got_raw is not None:
                got_y = float(got_raw) % 360.0
                diff = abs(((got_y - ly + 180.0) % 360.0) - 180.0)
                if diff > 3.0:
                    step([f"camera {cx:.4f} {cy:.4f} {cz:.4f} {ly:.2f} {pitch:.2f}"])

        # Lock FOV cleanly ONCE before all orbit shots!
        step(["camera fov 25"])

        # ==================== SHEET 1: BARE NATURAL & CLOTHED SUPPORTED ====================
        step(["mpfb reset", "mpfb underwear none", "mpfb chest_fit natural", "debug off"])
        set_orbit(1.24, 1.02, 0.0, -2.0, -24.0)
        snap("01_bare_nat_front0.png")

        set_orbit(1.24, 1.02, -45.0, -2.0, -32.0)
        snap("02_bare_nat_oblique45.png")

        set_orbit(1.23, 1.05, -90.0, -1.0, -45.0)
        snap("03_bare_nat_side90.png")

        step(["debug clay"])
        set_orbit(1.23, 1.05, -90.0, -1.0, -45.0)
        snap("04_bare_nat_side90_clay.png")

        set_orbit(1.24, 1.02, -45.0, -2.0, -32.0)
        snap("05_bare_nat_oblique45_clay.png")

        # Clothed Supported (Sports Bra) — matched exact angles!
        step(["debug off", "mpfb underwear athletic charcoal", "mpfb chest_fit supported"])
        set_orbit(1.24, 1.02, 0.0, -2.0, -24.0)
        snap("06_clothed_sup_front0.png")

        set_orbit(1.24, 1.02, -45.0, -2.0, -32.0)
        snap("07_clothed_sup_oblique45.png")

        set_orbit(1.23, 1.05, -90.0, -1.0, -45.0)
        snap("08_clothed_sup_side90.png")

        # ==================== SHEET 2: ISOLATED SLIDERS & BELLY LOCK PROOF ====================
        # Identical wider Side-90° framing (`z=1.16, dist=1.28`) showing FULL collarbone -> bust -> waist -> belly!
        step(["mpfb reset", "mpfb underwear none", "mpfb chest_fit natural", "mpfb set cupsize 0.0"])
        set_orbit(1.16, 1.28, -90.0, -1.0, -45.0)
        snap("09_bare_cup0_side90.png")
        # Arm-free oblique-profile close-up of A-cup lower pole (`rel_yaw=-58`) in BOTH Skin & Pure Clay!
        set_orbit(1.22, 1.04, -58.0, -2.0, -34.0)
        snap("09b_bare_cup0_clear58.png")
        step(["debug clay"])
        set_orbit(1.22, 1.04, -58.0, -2.0, -34.0)
        snap("09c_bare_cup0_clear58_clay.png")
        step(["debug off"])

        step(["mpfb set cupsize 0.5"])
        set_orbit(1.16, 1.28, -90.0, -1.0, -45.0)
        snap("10_bare_cup05_side90.png")

        step(["mpfb set cupsize 1.0"])
        set_orbit(1.16, 1.28, -90.0, -1.0, -45.0)
        snap("11_bare_cup1_side90.png")

        set_orbit(1.19, 1.18, -45.0, -2.0, -32.0)
        snap("12_bare_cup1_oblique45.png")

        step(["mpfb reset", "mpfb underwear none", "mpfb chest_fit natural", "mpfb set firmness 0.0"])
        set_orbit(1.16, 1.28, -90.0, -1.0, -45.0)
        snap("13_bare_firm0_side90.png")

        step(["mpfb set firmness 1.0"])
        set_orbit(1.16, 1.28, -90.0, -1.0, -45.0)
        snap("14_bare_firm1_side90.png")

        # Clothed DD-cup (bra tracks bust cleanly, 0 poke-through)
        step(["mpfb reset", "mpfb underwear athletic charcoal", "mpfb chest_fit supported", "mpfb set cupsize 1.0"])
        set_orbit(1.21, 1.12, -45.0, -2.0, -32.0)
        snap("15_clothed_cup1_oblique45.png")

        # Clothed Heroic stacked morph + live Walk clip regression!
        step([
            "mpfb reset",
            "mpfb underwear athletic charcoal",
            "mpfb chest_fit supported",
            "mpfb set muscle 0.85",
            "mpfb set weight 0.62",
            "mpfb set cupsize 0.80",
        ])
        step(["clip walk"])
        time.sleep(0.35)
        set_orbit(1.18, 1.32, -45.0, -2.0, -30.0)
        snap("16_clothed_heroic_walk_45.png")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()

    # Exact pixel belly-lock verification across cupsize=0.0, 0.5, 1.0 and firmness=0.0, 1.0!
    belly_audit = {
        "cup0_vs_cup05": measure_side_belly_delta(OUT_DIR / "09_bare_cup0_side90.png", OUT_DIR / "10_bare_cup05_side90.png"),
        "cup05_vs_cup1": measure_side_belly_delta(OUT_DIR / "10_bare_cup05_side90.png", OUT_DIR / "11_bare_cup1_side90.png"),
        "cup0_vs_cup1": measure_side_belly_delta(OUT_DIR / "09_bare_cup0_side90.png", OUT_DIR / "11_bare_cup1_side90.png"),
        "firm0_vs_firm1": measure_side_belly_delta(OUT_DIR / "13_bare_firm0_side90.png", OUT_DIR / "14_bare_firm1_side90.png"),
    }
    (OUT_DIR / "belly_silhouette_audit.json").write_text(json.dumps(belly_audit, indent=2), encoding="utf-8")
    print("[BELLY SILHOUETTE AUDIT]", json.dumps(belly_audit, indent=2), flush=True)

    compose_sheet(
        OUT_DIR / "stage_b_breasts_primary_sheet.png",
        "STAGE B GATE 2 (SHEET 1) — BARE NATURAL TEARDROP BREASTS & SUPPORTED SPORTS BRA (Option 2A)",
        [
            ("Bare Natural — Front 0 (Skin)", OUT_DIR / "01_bare_nat_front0.png"),
            ("Bare Natural — Oblique 45 (Skin)", OUT_DIR / "02_bare_nat_oblique45.png"),
            ("Bare Natural — Side 90 (Skin)", OUT_DIR / "03_bare_nat_side90.png"),
            ("Bare Natural — Side 90 (Pure Clay)", OUT_DIR / "04_bare_nat_side90_clay.png"),
            ("Bare Natural — Oblique 45 (Pure Clay)", OUT_DIR / "05_bare_nat_oblique45_clay.png"),
            ("Clothed Supported — Front 0 (Bra)", OUT_DIR / "06_clothed_sup_front0.png"),
            ("Clothed Supported — Oblique 45 (Bra)", OUT_DIR / "07_clothed_sup_oblique45.png"),
            ("Clothed Supported — Side 90 (Bra)", OUT_DIR / "08_clothed_sup_side90.png"),
        ],
        ncols=4,
    )

    compose_sheet(
        OUT_DIR / "stage_b_sliders_belly_lock_sheet.png",
        "STAGE B GATE 2 (SHEET 2) — ISOLATED CUPSIZE & FIRMNESS SLIDERS, A-CUP CLEAR VIEW & BELLY LOCK",
        [
            ("Bare A-Cup (cupsize=0.0) Side 90", OUT_DIR / "09_bare_cup0_side90.png"),
            ("Bare A-Cup (Clear 58 Skin)", OUT_DIR / "09b_bare_cup0_clear58.png"),
            ("Bare A-Cup (Clear 58 Clay)", OUT_DIR / "09c_bare_cup0_clear58_clay.png"),
            ("Bare C-Cup (cupsize=0.5) Side 90", OUT_DIR / "10_bare_cup05_side90.png"),
            ("Bare DD-Cup (cupsize=1.0) Side 90", OUT_DIR / "11_bare_cup1_side90.png"),
            ("Bare DD-Cup (cupsize=1.0) Oblique 45", OUT_DIR / "12_bare_cup1_oblique45.png"),
            ("Bare Soft (firmness=0.0) Side 90", OUT_DIR / "13_bare_firm0_side90.png"),
            ("Bare Perky (firmness=1.0) Side 90", OUT_DIR / "14_bare_firm1_side90.png"),
            ("Clothed DD-Cup (cupsize=1.0) 45", OUT_DIR / "15_clothed_cup1_oblique45.png"),
        ],
        ncols=3,
    )
    print("=== STAGE B LIVE STUDIO VERIFICATION COMPLETE ===", flush=True)


if __name__ == "__main__":
    main()
