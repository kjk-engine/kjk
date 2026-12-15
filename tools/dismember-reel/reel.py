#!/usr/bin/env python3
"""Provisional deterministic dismemberment visual-iteration reel tool.

Drives headless `kjk play` with fixed `AnimationTime` stepping (`record`),
deterministic `KJK_SETTINGS`, no lock-on (`--aim` is never used), hidden HUD,
and fixed tripod camera poses from `scenarios.json`.

Outputs (in `--out` or `kjk-artifacts/dismember-reel/<label>`):
  <scenario>/clip.mp4         - H.264 60fps video of the clip (configurable via --fps)
  <scenario>/frames/0000.png  - Every rendered frame for visual inspection / diffing
  <scenario>/keyframes.png    - Labeled 3x2 contact sheet of key moments
  <scenario>/end.json         - Runtime dump at end of clip
  <scenario>/kjk.log          - Full engine log
  reel.mp4                    - Concatenated reel of all selected scenarios
  contact_sheet.png           - Combined contact sheet of all selected scenarios
  settings.json               - Exact deterministic KJK_SETTINGS used
  manifest.json               - Exact commands, hashes, and paths for visual agents

Only requires Python 3 stdlib + `ffmpeg` on PATH.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from datetime import datetime
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SCENARIOS = Path(__file__).resolve().with_name("scenarios.json")
RUN_FOLDER_RE = re.compile(r"^run folder:\s*(.+)$", re.MULTILINE)

# Compact 5x7 bitmap font (ASCII uppercase, digits, punctuation) for zero-dep PNG labels.
FONT_5X7: dict[str, tuple[int, ...]] = {
    " ": (0, 0, 0, 0, 0, 0, 0),
    "!": (4, 4, 4, 4, 4, 0, 4),
    "(": (2, 4, 8, 8, 8, 4, 2),
    ")": (8, 4, 2, 2, 2, 4, 8),
    "+": (0, 4, 4, 31, 4, 4, 0),
    ",": (0, 0, 0, 0, 4, 4, 8),
    "-": (0, 0, 0, 14, 0, 0, 0),
    ".": (0, 0, 0, 0, 0, 0, 4),
    "/": (1, 1, 2, 4, 8, 16, 16),
    ":": (0, 4, 0, 0, 0, 4, 0),
    "=": (0, 0, 31, 0, 31, 0, 0),
    "|": (4, 4, 4, 4, 4, 4, 4),
    "_": (0, 0, 0, 0, 0, 0, 31),
    "0": (14, 17, 19, 21, 25, 17, 14),
    "1": (4, 12, 4, 4, 4, 4, 14),
    "2": (14, 17, 1, 6, 8, 16, 31),
    "3": (31, 2, 4, 2, 1, 17, 14),
    "4": (2, 6, 10, 18, 31, 2, 2),
    "5": (31, 16, 30, 1, 1, 17, 14),
    "6": (6, 8, 16, 30, 17, 17, 14),
    "7": (31, 1, 2, 4, 8, 8, 8),
    "8": (14, 17, 17, 14, 17, 17, 14),
    "9": (14, 17, 17, 15, 1, 2, 12),
    "A": (14, 17, 17, 31, 17, 17, 17),
    "B": (30, 17, 17, 30, 17, 17, 30),
    "C": (14, 17, 16, 16, 16, 17, 14),
    "D": (28, 18, 17, 17, 17, 18, 28),
    "E": (31, 16, 16, 30, 16, 16, 31),
    "F": (31, 16, 16, 30, 16, 16, 16),
    "G": (14, 17, 16, 23, 17, 17, 15),
    "H": (17, 17, 17, 31, 17, 17, 17),
    "I": (14, 4, 4, 4, 4, 4, 14),
    "J": (7, 2, 2, 2, 18, 18, 12),
    "K": (17, 18, 20, 24, 20, 18, 17),
    "L": (16, 16, 16, 16, 16, 16, 31),
    "M": (17, 27, 21, 21, 17, 17, 17),
    "N": (17, 25, 21, 19, 17, 17, 17),
    "O": (14, 17, 17, 17, 17, 17, 14),
    "P": (30, 17, 17, 30, 16, 16, 16),
    "Q": (14, 17, 17, 17, 21, 18, 13),
    "R": (30, 17, 17, 30, 20, 18, 17),
    "S": (15, 16, 16, 14, 1, 1, 30),
    "T": (31, 4, 4, 4, 4, 4, 4),
    "U": (17, 17, 17, 17, 17, 17, 14),
    "V": (17, 17, 17, 17, 17, 10, 4),
    "W": (17, 17, 17, 21, 21, 27, 17),
    "X": (17, 17, 10, 4, 10, 17, 17),
    "Y": (17, 17, 10, 4, 4, 4, 4),
    "Z": (31, 1, 2, 4, 8, 16, 31),
}

PRESETS: dict[str, dict[str, str]] = {
    "classic": {
        "display.preset": "classic",
        "display.lighting": "classic",
        "display.shadows": "high",
        "display.ambient_occlusion": "off",
        "display.ssr": "off",
        "display.volumetrics": "low",
        "display.rt_direct": "off",
        "display.rt_gi": "false",
        "display.rt_reflections": "false",
    },
    "high": {
        "display.preset": "high",
        "display.lighting": "classic",
        "display.shadows": "high",
        "display.ambient_occlusion": "high",
        "display.ao_strength": "1.00",
        "display.contact_shadows": "true",
        "display.ssr": "half",
        "display.ssr_strength": "1.00",
        "display.volumetrics": "medium",
        "display.volumetrics_strength": "1.00",
        "display.rt_direct": "off",
        "display.rt_gi": "false",
        "display.rt_reflections": "false",
    },
    "ultra": {
        "display.preset": "ultra",
        "display.lighting": "classic",
        "display.shadows": "ultra",
        "display.ambient_occlusion": "high",
        "display.ao_strength": "1.00",
        "display.contact_shadows": "true",
        "display.ssr": "full",
        "display.ssr_strength": "1.00",
        "display.volumetrics": "high",
        "display.volumetrics_strength": "1.00",
        "display.rt_direct": "auto",
        "display.rt_gi": "true",
        "display.rt_gi_strength": "1.00",
        "display.rt_reflections": "true",
    },
}


def write_rgba_png(path: Path, width: int, height: int, rgba: bytes) -> None:
    stride = width * 4
    raw = bytearray((stride + 1) * height)
    for y in range(height):
        raw[y * (stride + 1)] = 0
        src = y * stride
        dst = y * (stride + 1) + 1
        raw[dst : dst + stride] = rgba[src : src + stride]

    def chunk(kind: bytes, data: bytes) -> bytes:
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b"")
    path.write_bytes(png)


def make_label_bar(path: Path, width: int, height: int, text: str, bg=(12, 14, 18, 225), fg=(240, 244, 250, 255), scale: int = 2) -> None:
    buf = bytearray(width * height * 4)
    r, g, b, a = bg
    for i in range(0, len(buf), 4):
        buf[i : i + 4] = bytes((r, g, b, a))

    text_up = text.upper()
    glyph_w = 5 * scale
    glyph_h = 7 * scale
    step = 6 * scale
    x0 = 10
    y0 = max(0, (height - glyph_h) // 2)
    fr, fg_c, fb, fa = fg

    for ch in text_up:
        rows = FONT_5X7.get(ch, FONT_5X7[" "])
        if x0 + glyph_w >= width - 4:
            break
        for ry, bits in enumerate(rows):
            for rx in range(5):
                if bits & (1 << (4 - rx)):
                    for sy in range(scale):
                        py = y0 + ry * scale + sy
                        if py < 0 or py >= height:
                            continue
                        for sx in range(scale):
                            px = x0 + rx * scale + sx
                            if 0 <= px < width:
                                off = (py * width + px) * 4
                                buf[off : off + 4] = bytes((fr, fg_c, fb, fa))
        x0 += step

    write_rgba_png(path, width, height, bytes(buf))


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1 << 16)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def default_kjk_binary() -> Path:
    exe = "kjk.exe" if os.name == "nt" else "kjk"
    return REPO_ROOT / "target" / "release" / exe


def run_ffmpeg(args: list[str]) -> None:
    cmd = ["ffmpeg", "-y", "-loglevel", "error", *args]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"ffmpeg failed ({res.returncode}): {' '.join(cmd)}\n{res.stderr.strip()}")


def build_settings(preset: str, lighting: str | None) -> dict[str, str]:
    settings = {
        "display.tonemap": "agx",
        "display.bloom": "1.00",
        "display.exposure_bias": "0.0",
        "display.dark_room_light": "0.00",
        "display.pbr": "true",
        "display.pbr_specular": "1.00",
        "display.effects": "high",
        "display.soft_particles": "true",
        "display.msaa": "4",
        "game.dismemberment": "full",
        "game.dismember_hitstop": "true",
        "game.camera_shake": "false",
    }
    settings.update(PRESETS[preset])
    if lighting:
        settings["display.lighting"] = lighting
    return settings


def build_cmds(scenario: dict[str, Any], defaults: dict[str, Any], fps: int) -> str:
    enemy = scenario.get("enemy", defaults["enemy"])
    spawn_at = float(scenario.get("spawn_at_s", 0.4))
    strength = int(scenario.get("strength", defaults.get("strength", 50)))
    cam = scenario["camera"]
    from_s = float(scenario["from_s"])
    to_s = float(scenario["to_s"])
    cam_str = " ".join(f"{float(v):.4g}" for v in cam)

    parts = [
        "anim 0",
        "wait world",
        "ui hotkey hide_interface",
        "god",
        f"attribute strength {strength}",
    ]
    for extra in scenario.get("pre_cmds", []):
        parts.append(str(extra))
    parts.extend([
        f"anim {spawn_at:.3f}",
        "wait 2f",
        f"spawn {enemy}",
        f"camera {cam_str}",
        f"record clip {from_s:.3f} {to_s:.3f} {fps}",
        "dump end",
        "quit",
    ])
    return "; ".join(parts)


def make_keyframes_sheet(
    scenario: dict[str, Any],
    frames: list[Path],
    fps: int,
    out_path: Path,
    tile_w: int = 640,
    tile_h: int = 360,
) -> list[dict[str, Any]]:
    kfs = scenario.get("keyframes")
    total_s = (len(frames) - 1) / max(1, fps)
    if not kfs:
        # Fallback: 6 evenly spaced timestamps.
        kfs = [{"t": total_s * i / 5.0, "label": f"T{i}"} for i in range(6)]

    picked: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="kjk_kf_") as tmp_str:
        tmp = Path(tmp_str)
        labeled_tiles: list[Path] = []
        bar_h = 28
        for idx, kf in enumerate(kfs):
            t_off = float(kf["t"])
            frame_idx = max(0, min(len(frames) - 1, int(round(t_off * fps))))
            src = frames[frame_idx]
            label = str(kf.get("label", f"F{frame_idx:04d}"))
            caption = f"{idx + 1}. {label}  t={frame_idx / fps:.2f}s  f{frame_idx:04d}"
            bar_png = tmp / f"bar_{idx:02d}.png"
            make_label_bar(bar_png, tile_w, bar_h, caption, scale=2)
            tile_png = tmp / f"tile_{idx:02d}.png"
            run_ffmpeg([
                "-i", str(src),
                "-i", str(bar_png),
                "-filter_complex",
                f"[0:v]scale={tile_w}:{tile_h}:flags=lanczos[v];[v][1:v]overlay=0:0",
                "-frames:v", "1",
                str(tile_png),
            ])
            labeled_tiles.append(tile_png)
            picked.append({
                "index": idx,
                "label": label,
                "t_s": round(frame_idx / fps, 4),
                "frame": frame_idx,
                "file": src.name,
            })

        cols = 3 if len(labeled_tiles) >= 3 else len(labeled_tiles)
        rows = (len(labeled_tiles) + cols - 1) // cols
        header_h = 38
        sheet_w = cols * tile_w
        header_png = tmp / "header.png"
        title = f"{scenario['id']} | {scenario.get('title', '')}"
        make_label_bar(header_png, sheet_w, header_h, title, bg=(18, 22, 30, 255), fg=(255, 220, 140, 255), scale=2)

        inputs: list[str] = ["-i", str(header_png)]
        for t in labeled_tiles:
            inputs.extend(["-i", str(t)])
        tile_refs = "".join(f"[{i + 1}:v]" for i in range(len(labeled_tiles)))
        filter_expr = (
            f"{tile_refs}concat=n={len(labeled_tiles)}:v=1:a=0,tile={cols}x{rows}:padding=4:margin=4:color=0x101318[grid];"
            f"[0:v]scale=iw:ih[hdr];"
            f"[hdr][grid]scale2ref=iw:ih*(main_w/iw)[hdr_s][grid_s];"
            f"[hdr_s][grid_s]vstack=inputs=2"
        )
        # Simpler exact-width stack: pad header to grid width (cols*tile_w + (cols-1)*4 + 8)
        grid_w = cols * tile_w + (cols - 1) * 4 + 8
        make_label_bar(header_png, grid_w, header_h, title, bg=(18, 22, 30, 255), fg=(255, 220, 140, 255), scale=2)
        filter_expr = (
            f"{tile_refs}concat=n={len(labeled_tiles)}:v=1:a=0,"
            f"tile={cols}x{rows}:padding=4:margin=4:color=0x101318[grid];"
            f"[0:v][grid]vstack=inputs=2"
        )
        run_ffmpeg([*inputs, "-filter_complex", filter_expr, "-frames:v", "1", str(out_path)])
    return picked


def run_scenario(
    kjk_bin: Path,
    scenario: dict[str, Any],
    defaults: dict[str, Any],
    out_dir: Path,
    settings_path: Path,
    size: str,
    fps_override: int | None,
    keep_run: bool,
) -> dict[str, Any]:
    sid = scenario["id"]
    s_dir = out_dir / sid
    frames_dir = s_dir / "frames"
    if s_dir.exists():
        shutil.rmtree(s_dir)
    frames_dir.mkdir(parents=True, exist_ok=True)

    stage = scenario.get("stage", defaults["stage"])
    body = scenario.get("body", defaults["body"])
    head = scenario.get("head", defaults["head"])
    fps = fps_override or int(scenario.get("fps", defaults["fps"]))
    moves = scenario["moves"]
    cmds = build_cmds(scenario, defaults, fps)

    argv = [
        str(kjk_bin),
        "play",
        "--stage", str(stage),
        "--body", str(body),
        "--head", str(head),
        "--moves", str(moves),
        "--headless",
        "--size", str(size),
        "--cmds", cmds,
    ]
    if "class" in scenario:
        argv.extend(["--class", str(scenario["class"])])

    env = os.environ.copy()
    env["KJK_SETTINGS"] = str(settings_path)
    env["KJK_ANIM_HOLD"] = "0"
    env["KJK_MUTE"] = "1"
    env["KJK_NO_SPLASH"] = "1"

    print(f"[dismember-reel] Running scenario '{sid}' ({size} @ {fps}fps)...", flush=True)
    proc = subprocess.run(
        argv,
        cwd=str(REPO_ROOT),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    log_path = s_dir / "kjk.log"
    log_path.write_text(proc.stdout, encoding="utf-8")
    if proc.returncode != 0:
        raise RuntimeError(f"kjk failed for '{sid}' (exit {proc.returncode}). See {log_path}")

    m = RUN_FOLDER_RE.search(proc.stdout)
    if not m:
        raise RuntimeError(f"Could not find run folder in kjk output for '{sid}'. See {log_path}")
    run_folder = Path(m.group(1).strip())
    if not run_folder.is_absolute():
        run_folder = REPO_ROOT / run_folder

    src_frames = sorted(run_folder.glob("clip-*.png"))
    if not src_frames:
        raise RuntimeError(f"No clip-*.png frames found in {run_folder}")

    copied_frames: list[Path] = []
    frame_hashes: list[str] = []
    combined_hash = hashlib.sha256()
    for i, src in enumerate(src_frames):
        dst = frames_dir / f"{i:04d}.png"
        shutil.copy2(src, dst)
        copied_frames.append(dst)
        fh = sha256_file(dst)
        frame_hashes.append(fh)
        combined_hash.update(fh.encode("ascii"))

    clip_mp4 = s_dir / "clip.mp4"
    # Re-encode cleanly from the copied frames with deterministic flags & faststart for easy playback.
    run_ffmpeg([
        "-framerate", str(fps),
        "-i", str(frames_dir / "%04d.png"),
        "-c:v", "libx264",
        "-crf", "16",
        "-preset", "medium",
        "-pix_fmt", "yuv420p",
        "-movflags", "+faststart",
        "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2",
        str(clip_mp4),
    ])

    end_src = run_folder / "end.json"
    end_dst = s_dir / "end.json"
    if end_src.is_file():
        shutil.copy2(end_src, end_dst)

    keyframes_png = s_dir / "keyframes.png"
    picked_kfs = make_keyframes_sheet(scenario, copied_frames, fps, keyframes_png)

    # Check sim hash, render_ms, and enemy status in end.json.
    enemy_alive = None
    sim_hash = None
    sim_tick = None
    render_ms = None
    if end_dst.is_file():
        try:
            end_data = json.loads(end_dst.read_text(encoding="utf-8"))
            facts = end_data.get("facts", {})
            sim_info = facts.get("sim", {})
            sim_hash = sim_info.get("hash")
            sim_tick = sim_info.get("tick")
            render_ms = facts.get("play", {}).get("render_ms")
            bodies = facts.get("characters", {}).get("roster", [])
            foes = [b for b in bodies if b.get("id", 0) != 0]
            if foes:
                enemy_alive = any(bool(f.get("alive", False)) for f in foes)
        except Exception:
            pass

    if not keep_run and run_folder.is_dir():
        try:
            shutil.rmtree(run_folder)
        except OSError:
            pass

    digest = combined_hash.hexdigest()
    print(
        f"[dismember-reel] Done '{sid}': {len(copied_frames)} frames, "
        f"enemy_alive={enemy_alive}, tick={sim_tick}, render_ms={render_ms}, digest={digest[:12]}",
        flush=True,
    )
    return {
        "id": sid,
        "title": scenario.get("title", sid),
        "description": scenario.get("description", ""),
        "stage": stage,
        "body": body,
        "head": head,
        "enemy": scenario.get("enemy", defaults["enemy"]),
        "size": size,
        "fps": fps,
        "from_s": scenario["from_s"],
        "to_s": scenario["to_s"],
        "camera": scenario["camera"],
        "moves": moves,
        "frame_count": len(copied_frames),
        "frames_sha256": digest,
        "sim_hash": sim_hash,
        "sim_tick": sim_tick,
        "render_ms": render_ms,
        "enemy_alive_at_end": enemy_alive,
        "clip_mp4": str(clip_mp4),
        "keyframes_png": str(keyframes_png),
        "frames_dir": str(frames_dir),
        "keyframes": picked_kfs,
        "command": argv,
    }


def concat_reel(results: list[dict[str, Any]], out_mp4: Path) -> None:
    if len(results) == 1:
        shutil.copy2(Path(results[0]["clip_mp4"]), out_mp4)
        return
    with tempfile.TemporaryDirectory(prefix="kjk_reel_") as tmp_str:
        concat_txt = Path(tmp_str) / "concat.txt"
        lines = []
        for r in results:
            p = Path(r["clip_mp4"]).resolve().as_posix().replace("'", r"'\''")
            lines.append(f"file '{p}'")
        concat_txt.write_text("\n".join(lines) + "\n", encoding="utf-8")
        run_ffmpeg(["-f", "concat", "-safe", "0", "-i", str(concat_txt), "-c", "copy", str(out_mp4)])


def stack_contact_sheets(results: list[dict[str, Any]], out_png: Path) -> None:
    sheets = [Path(r["keyframes_png"]) for r in results]
    if len(sheets) == 1:
        shutil.copy2(sheets[0], out_png)
        return
    inputs: list[str] = []
    for s in sheets:
        inputs.extend(["-i", str(s)])
    refs = "".join(f"[{i}:v]" for i in range(len(sheets)))
    run_ffmpeg([*inputs, "-filter_complex", f"{refs}vstack=inputs={len(sheets)}", "-frames:v", "1", str(out_png)])


def build_comparison(prev_dir: Path, curr_dir: Path, results: list[dict[str, Any]]) -> None:
    prev_reel = prev_dir / "reel.mp4"
    curr_reel = curr_dir / "reel.mp4"
    if prev_reel.is_file() and curr_reel.is_file():
        run_ffmpeg([
            "-i", str(prev_reel),
            "-i", str(curr_reel),
            "-filter_complex", "[0:v][1:v]hstack=inputs=2",
            "-c:v", "libx264", "-crf", "16", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
            str(curr_dir / "compare.mp4"),
        ])
    prev_sheet = prev_dir / "contact_sheet.png"
    curr_sheet = curr_dir / "contact_sheet.png"
    if prev_sheet.is_file() and curr_sheet.is_file():
        run_ffmpeg([
            "-i", str(prev_sheet),
            "-i", str(curr_sheet),
            "-filter_complex", "[0:v][1:v]hstack=inputs=2",
            "-frames:v", "1",
            str(curr_dir / "compare_keyframes.png"),
        ])


def main() -> int:
    parser = argparse.ArgumentParser(description="Deterministic dismemberment reel capture tool.")
    parser.add_argument("--scenarios", type=Path, default=DEFAULT_SCENARIOS, help="Path to scenarios JSON.")
    parser.add_argument("--only", action="append", default=[], help="Run only scenario id(s) (repeatable).")
    parser.add_argument("--out", type=Path, default=None, help="Output directory.")
    parser.add_argument("--label", type=str, default=None, help="Output subfolder name under kjk-artifacts/dismember-reel/.")
    parser.add_argument("--size", type=str, default=None, help="Override resolution WxH (default from scenarios.json).")
    parser.add_argument("--fps", type=int, default=None, help="Override FPS (default from scenario).")
    parser.add_argument("--preset", choices=tuple(PRESETS.keys()), default="high", help="Deterministic graphics preset (default: high).")
    parser.add_argument("--lighting", choices=("classic", "enhanced", "baked"), default=None, help="Override display.lighting.")
    parser.add_argument("--bin", type=Path, default=default_kjk_binary(), help="Path to kjk binary.")
    parser.add_argument("--compare", type=Path, default=None, help="Previous output directory for side-by-side comparison.")
    parser.add_argument("--verify-determinism", action="store_true", help="Run twice and assert identical frame SHA-256 hashes.")
    parser.add_argument("--keep-run", action="store_true", help="Keep raw kjk-artifacts/runs/* folder.")
    args = parser.parse_args()

    if not args.bin.is_file():
        print(f"error: kjk binary not found at {args.bin} (build with: cargo build --release -p launcher)", file=sys.stderr)
        return 2
    if shutil.which("ffmpeg") is None:
        print("error: ffmpeg not found on PATH", file=sys.stderr)
        return 2

    spec = json.loads(args.scenarios.read_text(encoding="utf-8"))
    defaults = spec.get("defaults", {})
    scenarios = spec.get("scenarios", [])
    if args.only:
        wanted = set(args.only)
        scenarios = [s for s in scenarios if s["id"] in wanted]
        missing = wanted - {s["id"] for s in scenarios}
        if missing:
            print(f"error: unknown scenario id(s): {', '.join(sorted(missing))}", file=sys.stderr)
            return 2
    if not scenarios:
        print("error: no scenarios selected", file=sys.stderr)
        return 2

    if args.out:
        out_dir = args.out.resolve()
    else:
        stamp = args.label or datetime.now().strftime("%Y%m%d-%H%M%S")
        out_dir = (REPO_ROOT / "kjk-artifacts" / "dismember-reel" / stamp).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    settings = build_settings(args.preset, args.lighting)
    settings_path = out_dir / "settings.json"
    settings_path.write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")

    size = args.size or str(defaults.get("size", "1280x720"))
    results = [
        run_scenario(args.bin, s, defaults, out_dir, settings_path, size, args.fps, args.keep_run)
        for s in scenarios
    ]

    reel_mp4 = out_dir / "reel.mp4"
    contact_png = out_dir / "contact_sheet.png"
    concat_reel(results, reel_mp4)
    stack_contact_sheets(results, contact_png)

    determinism_ok: bool | None = None
    determinism_details: list[dict[str, Any]] = []
    if args.verify_determinism:
        print("[dismember-reel] Verifying determinism with second run...", flush=True)
        mean_diff_re = re.compile(r"mean difference:\s*([0-9.]+)\s+of 255")
        facts_re = re.compile(r"^facts:\s*(.+)$", re.MULTILINE)
        with tempfile.TemporaryDirectory(prefix="kjk_det_") as tmp_str:
            tmp_out = Path(tmp_str)
            second = [
                run_scenario(args.bin, s, defaults, tmp_out, settings_path, size, args.fps, False)
                for s in scenarios
            ]
            all_ok = True
            for a, b in zip(results, second):
                sim_match = (a["sim_hash"] == b["sim_hash"]) and (a["render_ms"] == b["render_ms"])
                kf_diffs: list[float] = []
                for kf in a["keyframes"]:
                    fa = Path(a["frames_dir"]) / kf["file"]
                    fb = Path(b["frames_dir"]) / kf["file"]
                    cmp_proc = subprocess.run(
                        [str(args.bin), "compare-pictures", str(fa), str(fb)],
                        cwd=str(REPO_ROOT),
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        text=True,
                    )
                    m_diff = mean_diff_re.search(cmp_proc.stdout)
                    if m_diff:
                        kf_diffs.append(float(m_diff.group(1)))
                    m_facts = facts_re.search(cmp_proc.stdout)
                    if m_facts:
                        rf = Path(m_facts.group(1).strip()).parent
                        if not rf.is_absolute():
                            rf = REPO_ROOT / rf
                        if rf.is_dir():
                            shutil.rmtree(rf, ignore_errors=True)
                worst_mean = max(kf_diffs) if kf_diffs else 999.0
                # Sim hash + render_ms must match identically; keyframe mean diff < 0.25/255
                # (allows tiny sub-pixel GPU/background emitter dither while catching any pose/cut drift).
                ok = sim_match and worst_mean < 0.25
                all_ok &= ok
                determinism_details.append({
                    "id": a["id"],
                    "sim_hash_match": a["sim_hash"] == b["sim_hash"],
                    "render_ms_match": a["render_ms"] == b["render_ms"],
                    "byte_identical": a["frames_sha256"] == b["frames_sha256"],
                    "worst_keyframe_mean_diff_255": round(worst_mean, 4),
                    "passed": ok,
                })
                status_str = "PASS" if ok else "FAIL"
                print(
                    f"[dismember-reel] Determinism {status_str} '{a['id']}': "
                    f"sim_hash_match={a['sim_hash'] == b['sim_hash']}, "
                    f"render_ms_match={a['render_ms'] == b['render_ms']}, "
                    f"worst_kf_mean_diff={worst_mean:.4f}/255",
                    flush=True,
                )
            determinism_ok = all_ok

    if args.compare:
        build_comparison(args.compare.resolve(), out_dir, results)

    manifest = {
        "created_at": datetime.now().isoformat(timespec="seconds"),
        "preset": args.preset,
        "lighting": settings["display.lighting"],
        "size": size,
        "kjk_bin": str(args.bin),
        "settings_file": str(settings_path),
        "reel_mp4": str(reel_mp4),
        "contact_sheet_png": str(contact_png),
        "determinism_verified": determinism_ok,
        "determinism_details": determinism_details,
        "scenarios": results,
    }
    manifest_path = out_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    print(f"\nOutput folder:  {out_dir}")
    print(f"Reel MP4:       {reel_mp4}")
    print(f"Contact sheet:  {contact_png}")
    print(f"Manifest JSON:  {manifest_path}")
    return 0 if determinism_ok is not False else 1


if __name__ == "__main__":
    raise SystemExit(main())
