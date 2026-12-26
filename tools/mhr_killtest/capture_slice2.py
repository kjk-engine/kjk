#!/usr/bin/env python3
"""Headless `kjk-studio` visual proof capture suite for Slice 2 MHR Bastila kill-test."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import time

from PIL import Image, ImageDraw


STUDIO_BIN = "/content/kjk/target/release/kjk-studio"
GAME_DIR = "/content/games/steamapps/common/swkotor"
SLICE2_MOD = "/content/slice2_proof/mod_bastila_mhr"
OUT_DIR = "/content/slice2_proof/shots"


def run_studio_session(
    link_name: str,
    commands: list[str],
    mod_dir: str | None = None,
    stage: str = "neutral",
    appearance: int = 4,
    size: str = "1024x1024",
):
    kjk_home = f"/tmp/kjk_home_{link_name}"
    shutil.rmtree(kjk_home, ignore_errors=True)
    link_dir = os.path.join(kjk_home, "studio", f"editor-link-{link_name}")
    os.makedirs(link_dir, exist_ok=True)

    env = os.environ.copy()
    env["KJK_HOME"] = kjk_home
    env["KJK_K1_DIR"] = GAME_DIR
    env["KJK_EDITOR_LINK"] = link_name
    env["RUST_LOG"] = "warn"

    cmd = [
        STUDIO_BIN,
        "character",
        "k1",
        "--headless",
        "--size",
        size,
        "--appearance",
        str(appearance),
        "--stage",
        stage,
    ]
    if mod_dir:
        cmd += ["--mod", mod_dir]

    print(f"[studio:{link_name}] launching: {' '.join(cmd)}", flush=True)
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    inbox = os.path.join(link_dir, "inbox.txt")
    live_json = os.path.join(link_dir, "live.json")

    def read_live() -> dict | None:
        if not os.path.exists(live_json):
            return None
        try:
            with open(live_json, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            return None

    t0 = time.time()
    live = None
    while time.time() < t0 + 90.0:
        live = read_live()
        if live is not None:
            break
        if proc.poll() is not None:
            out = proc.stdout.read() if proc.stdout else ""
            raise RuntimeError(f"studio {link_name} exited during startup:\n{out}")
        time.sleep(0.25)
    if live is None:
        proc.kill()
        raise TimeoutError(f"studio {link_name} never wrote live.json")

    def send_and_wait(line: str, wait_s: float = 60.0) -> tuple[str, dict]:
        cur = read_live() or {}
        prev_ans = int(cur.get("answered", 0))
        with open(inbox, "a", encoding="utf-8") as f:
            f.write(line + "\n")
        deadline = time.time() + wait_s
        while time.time() < deadline:
            st = read_live()
            if st is not None and int(st.get("answered", 0)) > prev_ans:
                ans_list = st.get("answers") or []
                ans = ans_list[-1].get("answer", "") if ans_list else ""
                return ans, st
            if proc.poll() is not None:
                out = proc.stdout.read() if proc.stdout else ""
                raise RuntimeError(f"studio {link_name} exited on {line!r}:\n{out}")
            time.sleep(0.15)
        raise TimeoutError(f"timeout waiting for answer to {line!r}")

    def wait_shot(fname: str, wait_s: float = 60.0):
        fpath = os.path.join(link_dir, fname)
        deadline = time.time() + wait_s
        while time.time() < deadline:
            if os.path.exists(fpath) and os.path.getsize(fpath) > 512:
                time.sleep(0.25)
                return
            if proc.poll() is not None:
                raise RuntimeError(f"studio {link_name} exited waiting for {fname}")
            time.sleep(0.2)
        raise TimeoutError(f"timeout waiting for shot {fname}")

    try:
        # Let initial stage settle
        time.sleep(1.5)
        for c in commands:
            ans, st = send_and_wait(c)
            print(f"  [{link_name}] {c} -> {ans}", flush=True)
            if c.startswith("stage ") or c.startswith("lod ") or c.startswith("character ") or c.startswith("lighting "):
                time.sleep(1.8)
            elif c.startswith("camera ") or c.startswith("clip "):
                time.sleep(0.6)
            if c.startswith("shot "):
                parts = c.split()
                fname = next((p for p in parts if p.endswith(".png")), "view.png")
                wait_shot(fname)
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()

    return link_dir


def stitch_strip(panels: list[tuple[str, str]], out_path: str, target_h: int = 512):
    imgs = []
    for label, path in panels:
        im = Image.open(path).convert("RGB")
        w = int(im.width * (target_h / im.height))
        im = im.resize((w, target_h), Image.Resampling.LANCZOS)
        draw = ImageDraw.Draw(im)
        draw.rectangle([8, 8, 8 + len(label) * 7 + 16, 30], fill=(12, 12, 16))
        draw.text((16, 12), label, fill=(245, 245, 250))
        imgs.append(im)
    total_w = sum(im.width for im in imgs)
    canvas = Image.new("RGB", (total_w, target_h))
    x = 0
    for im in imgs:
        canvas.paste(im, (x, 0))
        x += im.width
    canvas.save(out_path)
    print(f"[stitch] saved {out_path} ({total_w}x{target_h})", flush=True)


def main():
    os.makedirs(OUT_DIR, exist_ok=True)

    mhr_cmds = [
        # 1. Neutral studio triptych + eyes closeup
        "camera preset face",
        "shot triptych s2_01_neutral_triptych.png 1536x512",
        "camera preset eyes",
        "shot view s2_02_neutral_closeup.png 1024x1024",
        # Same-camera face shot for comparison
        "camera preset face",
        "shot view mhr_neutral_face.png 768x768",
        # 2. Standing animated expression (`clip tlknorm 14.40`) + Nape neck seam + Alternate armor body
        "clip tlknorm 14.40",
        "camera preset eyes",
        "shot view mhr_blink.png 768x768",
        "clip pause1 0.0",
        "camera preset nape",
        "shot view mhr_nape.png 768x768",
        "character armor g_a_jedirobe01",
        "camera preset face",
        "shot view mhr_armor_robe.png 768x768",
        "character body p_bastilaba",
        # 3. Speech visemes (`talk` clip across open vowels + closed lip)
        "clip talk 0.0",
        "camera preset mouth",
        "shot view vis_rest.png 512x512",
        "clip talk 0.23",
        "shot view vis_open1.png 512x512",
        "clip talk 0.37",
        "shot view vis_open2.png 512x512",
        "clip talk 0.47",
        "shot view vis_wide.png 512x512",
        "clip pause1 0.0",
        # 4. LOD0 vs LOD2 & Classic lighting on neutral
        "camera preset face",
        "lod high",
        "shot view mhr_lod0.png 768x768",
        "lod low",
        "shot view mhr_lod2.png 768x768",
        "lod high",
        "lighting classic",
        "shot view mhr_classic.png 768x768",
        "lighting enhanced",
        # 5. Sunlit Dantooine courtyard (`danm14aa`)
        "stage danm14aa",
        "camera preset face",
        "shot triptych s2_03_danm14aa_triptych.png 1536x512",
        "camera preset eyes",
        "shot view s2_04_danm14aa_closeup.png 1024x1024",
        "camera preset face",
        "shot view mhr_danm14aa_face.png 768x768",
    ]
    d_mhr = run_studio_session("s2_mhr", mhr_cmds, mod_dir=SLICE2_MOD, stage="neutral")

    # 6. Ebon Hawk warm interior (`ebo_m12aa`) in its own clean studio session
    ebo_cmds = [
        "camera preset face",
        "shot triptych s2_05_ebo_m12aa_triptych.png 1536x512",
    ]
    d_ebo = run_studio_session("s2_ebo", ebo_cmds, mod_dir=SLICE2_MOD, stage="ebo_m12aa")

    van_cmds = [
        "camera preset face",
        "shot view van_neutral_face.png 768x768",
        "stage danm14aa",
        "camera preset face",
        "shot view van_danm14aa_face.png 768x768",
    ]
    d_van = run_studio_session("s2_van", van_cmds, mod_dir=None, stage="neutral")

    for src_dir, name in [
        (d_mhr, "s2_01_neutral_triptych.png"),
        (d_mhr, "s2_02_neutral_closeup.png"),
        (d_mhr, "s2_03_danm14aa_triptych.png"),
        (d_mhr, "s2_04_danm14aa_closeup.png"),
        (d_ebo, "s2_05_ebo_m12aa_triptych.png"),
    ]:
        src = os.path.join(src_dir, name)
        if os.path.exists(src):
            shutil.copy2(src, os.path.join(OUT_DIR, name))

    stitch_strip(
        [
            ("Stock 2003 (Neutral)", os.path.join(d_van, "van_neutral_face.png")),
            ("Slice 2 MHR (Neutral)", os.path.join(d_mhr, "mhr_neutral_face.png")),
            ("Stock 2003 (danm14aa)", os.path.join(d_van, "van_danm14aa_face.png")),
            ("Slice 2 MHR (danm14aa)", os.path.join(d_mhr, "mhr_danm14aa_face.png")),
        ],
        os.path.join(OUT_DIR, "s2_06_compare_strip.png"),
        target_h=512,
    )

    stitch_strip(
        [
            ("Rest (t=0.00s)", os.path.join(d_mhr, "vis_rest.png")),
            ("Talk (t=0.23s)", os.path.join(d_mhr, "vis_open1.png")),
            ("Talk (t=0.37s)", os.path.join(d_mhr, "vis_open2.png")),
            ("Talk (t=0.47s)", os.path.join(d_mhr, "vis_wide.png")),
        ],
        os.path.join(OUT_DIR, "s2_07_speech_visemes.png"),
        target_h=512,
    )

    stitch_strip(
        [
            ("Animated Gaze/Lids (tlknorm)", os.path.join(d_mhr, "mhr_blink.png")),
            ("Nape / Neck Seam", os.path.join(d_mhr, "mhr_nape.png")),
            ("Jedi Robe Body", os.path.join(d_mhr, "mhr_armor_robe.png")),
        ],
        os.path.join(OUT_DIR, "s2_08_blink_and_nape.png"),
        target_h=512,
    )

    stitch_strip(
        [
            ("LOD0 (High)", os.path.join(d_mhr, "mhr_lod0.png")),
            ("LOD2 (Low)", os.path.join(d_mhr, "mhr_lod2.png")),
            ("Classic Lighting", os.path.join(d_mhr, "mhr_classic.png")),
        ],
        os.path.join(OUT_DIR, "s2_09_lod0_vs_lod2_and_classic.png"),
        target_h=512,
    )
    print("[capture] ALL 9 Slice 2 visual proof PNGs ready in", OUT_DIR, flush=True)


if __name__ == "__main__":
    main()
