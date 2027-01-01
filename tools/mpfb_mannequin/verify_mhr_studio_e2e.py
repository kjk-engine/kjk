#!/usr/bin/env python3
"""End-to-end live verification, timing benchmark, and Astra screenshot capture
for MHR v1.2.2 inside real `kjk-studio.exe` (Bevy + wgpu headless GPU render).

Tests EVERY button/command path, asserts zero errors/panics/dead states/Blender spawns,
records real live GPU+CPU timings from Studio logs, and writes clean PNG renders to:
    tools/mpfb_mannequin/work_mpfb/mhr_studio_verify/
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
STUDIO_BIN = REPO_ROOT / "target" / "release" / ("kjk-studio.exe" if os.name == "nt" else "kjk-studio")
MOD_DIR = SCRIPT_DIR / "work_mpfb" / "mod_mhr_character"
OUT_DIR = SCRIPT_DIR / "work_mpfb" / "mhr_studio_verify"
LINK_HOME = OUT_DIR / "_kjk_home"
LINK_NAME = "mhr_e2e"
LINK_DIR = LINK_HOME / "studio" / f"editor-link-{LINK_NAME}"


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


def send_and_wait(link_dir: Path, commands: list[str], proc: subprocess.Popen, timeout_s: float = 45.0) -> list[dict]:
    """Appends commands atomically to `inbox.txt` and waits until `live.json` advances `answered`."""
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
            raise RuntimeError(f"kjk-studio exited prematurely with code {proc.returncode}")
        live = read_live(link_dir)
        if live and int(live.get("answered", 0)) >= target_ans:
            # Also wait until character is no longer busy (reload / triptych)
            char_info = live.get("character") or {}
            if not char_info.get("busy", False):
                return live.get("replies", [])
        time.sleep(0.08)
    raise TimeoutError(f"Timed out waiting for commands (answered {before_ans}->{target_ans}): {commands[:4]}")


def wait_shot(link_dir: Path, filename: str, proc: subprocess.Popen, timeout_s: float = 35.0) -> Path:
    shot_p = link_dir / filename
    deadline = time.perf_counter() + timeout_s
    while time.perf_counter() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"kjk-studio exited during shot {filename} (code {proc.returncode})")
        if shot_p.is_file() and shot_p.stat().st_size > 1000:
            return shot_p
        time.sleep(0.1)
    raise TimeoutError(f"Shot timed out: {filename}")


def main():
    assert STUDIO_BIN.is_file(), f"Missing {STUDIO_BIN}"
    assert (MOD_DIR / "mhr_manifest.json").is_file(), f"Missing {MOD_DIR}/mhr_manifest.json"

    if OUT_DIR.exists():
        shutil.rmtree(OUT_DIR)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    LINK_HOME.mkdir(parents=True, exist_ok=True)

    stderr_log = OUT_DIR / "studio_stderr.log"
    stdout_log = OUT_DIR / "studio_stdout.log"

    env = os.environ.copy()
    env["KJK_HOME"] = str(LINK_HOME)
    env["KJK_EDITOR_LINK"] = LINK_NAME
    env["KJK_MUTE"] = "1"
    env["KJK_NO_SPLASH"] = "1"
    env["KJK_NO_JA"] = "1"
    # Ensure release DLL search path on Windows
    env["PATH"] = str(STUDIO_BIN.parent) + os.pathsep + env.get("PATH", "")

    cmd = [
        str(STUDIO_BIN),
        "character",
        "k1",
        "--mod",
        str(MOD_DIR),
        "--appearance",
        "4",
        "--clip",
        "pause1",
        "--headless",
        "--size",
        "1280x960",
    ]
    print("[launch]", " ".join(cmd), flush=True)
    f_out = open(stdout_log, "w", encoding="utf-8")
    f_err = open(stderr_log, "w", encoding="utf-8")
    proc = subprocess.Popen(cmd, env=env, stdout=f_out, stderr=f_err)

    try:
        t_start = time.perf_counter()
        if not wait_for_file(LINK_DIR / "live.json", timeout_s=60.0):
            raise TimeoutError(f"kjk-studio did not create {LINK_DIR / 'live.json'}")
        boot_s = time.perf_counter() - t_start
        print(f"[boot] live.json ready in {boot_s:.2f}s", flush=True)
        # Allow 1s for initial frame + morph binding settle
        time.sleep(1.0)

        def run_step(label: str, cmds: list[str], expect_all_ok: bool = True):
            t0 = time.perf_counter()
            replies = send_and_wait(LINK_DIR, cmds, proc)
            dt_ms = (time.perf_counter() - t0) * 1000.0
            tail = replies[-len(cmds):] if len(replies) >= len(cmds) else replies
            print(f"[step:{label}] {len(cmds)} cmds in {dt_ms:.1f} ms", flush=True)
            if expect_all_ok:
                for r in tail:
                    txt = str(r.get("reply", r) if isinstance(r, dict) else r)
                    if not txt.lower().startswith("ok:"):
                        raise AssertionError(f"Step '{label}' command did not return ok: {r}")

        def snap(name: str, view_only: bool = True, size: str = "960x1200"):
            c = f"shot view {name} {size}" if view_only else f"shot {name} {size}"
            send_and_wait(LINK_DIR, [c], proc)
            p = wait_shot(LINK_DIR, name, proc)
            dst = OUT_DIR / name
            shutil.copy2(p, dst)
            print(f"  [shot] saved {dst.name} ({dst.stat().st_size // 1024} KB)", flush=True)

        # --- 1. FEMALE NEUTRAL + UI PANEL + POSES + ANGLES ---
        run_step("fem_neutral_front", ["clip rest", "camera preset front"])
        snap("01_fem_rest_front.png", view_only=True, size="960x1200")
        snap("00_studio_ui_panel.png", view_only=False, size="1600x960")

        run_step("fem_rest_back", ["camera preset back"])
        snap("02_fem_rest_back.png", view_only=True, size="960x1200")

        run_step("fem_rest_flank", ["camera preset flank"])
        snap("03_fem_rest_flank.png", view_only=True, size="960x1200")

        run_step("fem_face_closeup", ["camera preset face"])
        snap("04_fem_face_closeup.png", view_only=True, size="960x960")

        run_step("fem_pause1_walk", ["clip pause1", "camera preset front"])
        snap("05_fem_pause1_front.png", view_only=True, size="960x1200")

        run_step("fem_walk", ["clip walk 0.35", "camera preset flank"])
        snap("06_fem_walk_flank.png", view_only=True, size="960x1200")

        # --- 2. INSTANT SWATCHES (ALL 5, TWICE TO TEST RAM CACHE HIT) ---
        run_step(
            "fem_swatches_cold_and_warm",
            [
                "clip rest",
                "camera preset front",
                "mpfb underwear athletic navy",
                "mpfb underwear athletic olive",
                "mpfb underwear athletic sand",
                "mpfb underwear athletic burgundy",
                "mpfb underwear athletic charcoal",
                "mpfb underwear athletic burgundy",
            ],
        )
        snap("07_fem_swatch_burgundy.png", view_only=True, size="960x1200")

        # --- 3. INSTANT LIVE SLIDERS (MACRO + FACE + BODY + SKIN SHADER) ---
        run_step(
            "fem_live_sliders",
            [
                "mpfb set muscle 0.90",
                "mpfb set weight 0.65",
                "mpfb set height 0.78",
                "mpfb set cupsize 0.75",
                "mpfb target shoulder_width 0.70",
                "mpfb target waist_size -0.60",
                "mpfb target hip_width 0.75",
                "mpfb target cheekbones 0.70",
                "mpfb target jaw_drop 0.35",
                "mpfb skin warmth 0.30",
                "mpfb skin sss 0.75",
                "mpfb skin oil 0.55",
                "mpfb skin micro 0.40",
            ],
        )
        snap("08_fem_morphed_front.png", view_only=True, size="960x1200")
        run_step("fem_morphed_hips_closeup", ["camera preset hips"])
        snap("08b_fem_morphed_hips_closeup.png", view_only=True, size="960x960")
        run_step("fem_morphed_back_to_front", ["camera preset front"])

        # --- 4. FEMALE CHEST FIT + INSTANT UNDERWEAR NONE TOGGLE + SAVE/RESET/LOAD ---
        recipe_file = str(OUT_DIR / "fem_saved_recipe.json")
        run_step(
            "fem_chest_fit_and_underwear_toggle",
            [
                f"mpfb save {recipe_file}",
                "mpfb chest_fit compressed",
                "mpfb chest_fit natural",
                "mpfb chest_fit supported",
                "mpfb underwear none",
                "mpfb underwear athletic charcoal",
                "mpfb reset",
                f"mpfb load {recipe_file}",
                "mpfb reset",
            ],
        )

        # --- 5. SWITCH TO MALE (AND TEST MANNEQUIN PRESET SWITCH!) ---
        run_step("switch_to_male", ["character appearance 6", "clip rest", "camera preset front"])
        time.sleep(0.4)
        snap("09_male_rest_front.png", view_only=True, size="960x1200")

        run_step("male_rest_back", ["camera preset back"])
        snap("10_male_rest_back.png", view_only=True, size="960x1200")

        run_step("male_rest_flank", ["camera preset flank"])
        snap("11_male_rest_flank.png", view_only=True, size="960x1200")

        run_step("male_face_closeup", ["camera preset face"])
        snap("12_male_face_closeup.png", view_only=True, size="960x960")

        run_step("male_pause1", ["clip pause1", "camera preset front"])
        snap("13_male_pause1_front.png", view_only=True, size="960x1200")

        # Male live sliders + navy swatch
        run_step(
            "male_live_sliders_and_swatch",
            [
                "clip rest",
                "camera preset front",
                "mpfb underwear athletic navy",
                "mpfb set muscle 0.95",
                "mpfb set weight 0.65",
                "mpfb set height 0.85",
                "mpfb target shoulder_width 0.80",
                "mpfb target pectorals 0.80",
                "mpfb target torso_vshape 0.75",
                "mpfb target thigh_muscle 0.75",
                "mpfb target chin_projection 0.55",
                "mpfb target cheekbones 0.50",
            ],
        )
        snap("14_male_morphed_navy_front.png", view_only=True, size="960x1200")
        run_step("male_morphed_hips_closeup", ["camera preset hips"])
        snap("14b_male_morphed_hips_closeup.png", view_only=True, size="960x960")
        run_step("male_morphed_back_to_front", ["camera preset front"])

        # --- 6. EXHAUSTIVE STUDIO BUTTONS / MODES / LODS / CAMERA / DEBUG / TRIPTYCH ---
        run_step(
            "exhaustive_studio_controls",
            [
                "mpfb reset",
                "mpfb underwear none",
                "mpfb underwear athletic charcoal",
                "character mannequin female",
                "character mannequin male",
                "lod med",
                "lod low",
                "lod high",
                "lod auto",
                "camera preset eyes",
                "camera preset macro",
                "camera preset mouth",
                "camera preset nape",
                "camera preset hips",
                "camera preset front",
                "camera fov 32",
                "camera fov 26",
                "lighting classic",
                "lighting enhanced",
                "light_yaw 45",
                "light_yaw 0",
                "clip pause1",
                "clip walk",
                "clip run",
                "clip pause",
                "clip play",
                "clip speed 1.5",
                "clip speed 1.0",
                "clip rest",
                "physics impulse spin",
                "physics wind 1.5",
                "physics reset",
                "debug wireframe",
                "debug bones",
                "debug clay",
                "debug diffuse",
                "debug specular",
                "debug skin_mask",
                "debug roughness",
                "debug cavity",
                "debug final_normal",
                "debug shadows",
                "debug self_shadow off",
                "debug self_shadow on",
                "debug studio_ibl off",
                "debug studio_ibl on",
                "debug off",
                "character compare on",
                "character compare off",
                "mpfb status",
            ],
        )

        # Test Triptych capture button end-to-end!
        run_step("triptych_capture", ["camera preset front", "shot triptych 15_male_triptych.png 1800x900"])
        trip_p = wait_shot(LINK_DIR, "15_male_triptych.png", proc, timeout_s=45.0)
        shutil.copy2(trip_p, OUT_DIR / "15_male_triptych.png")
        print(f"  [shot] saved 15_male_triptych.png ({trip_p.stat().st_size // 1024} KB)", flush=True)

        # Final live.json error check
        final_live = read_live(LINK_DIR) or {}
        if final_live.get("reload_error"):
            raise AssertionError(f"Non-null reload_error in live.json: {final_live['reload_error']}")

        # Quit cleanly
        send_and_wait(LINK_DIR, ["quit"], proc, timeout_s=10.0)
    finally:
        try:
            proc.wait(timeout=8.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        f_out.close()
        f_err.close()

    # Parse live timings from stderr log
    err_txt = stderr_log.read_text(encoding="utf-8", errors="replace")
    assert "Starting Blender MPFB2 worker" not in err_txt, "ERROR: Blender worker was spawned during MHR live session!"
    morph_ms = [float(x) for x in re.findall(r"\[mpfb\] live morph .*? in ([0-9.]+) ms", err_txt)]
    swatch_ms = [float(x) for x in re.findall(r"\[mpfb\] swatch .*? in ([0-9.]+) ms", err_txt)]
    undw_ms = [float(x) for x in re.findall(r"\[mpfb\] instant underwear .*? in ([0-9.]+) ms", err_txt)]
    bank_lines = re.findall(r"\[mpfb\] (?:loaded|cached) morph bank .*", err_txt)

    summary = {
        "passed": True,
        "blender_worker_spawns": 0,
        "live_morph_samples_ms": morph_ms,
        "live_morph_min_ms": min(morph_ms) if morph_ms else None,
        "live_morph_max_ms": max(morph_ms) if morph_ms else None,
        "swatch_samples_ms": swatch_ms,
        "underwear_toggle_samples_ms": undw_ms,
        "bank_loads": bank_lines,
        "shots_captured": sorted(p.name for p in OUT_DIR.glob("*.png")),
    }
    (OUT_DIR / "e2e_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print("\n=== LIVE KJK-STUDIO E2E SUMMARY ===", flush=True)
    print(json.dumps(summary, indent=2), flush=True)


if __name__ == "__main__":
    main()
