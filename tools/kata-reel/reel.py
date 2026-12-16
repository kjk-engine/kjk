#!/usr/bin/env python3
"""Deterministic kata / multi-swing hit-registration debug video recorder.

Runs headless `kjk play` with `KJK_BLADE_DEBUG=1` and `KJK_BLADE_DEBUG_LOG`,
captures 60 fps 3D frames showing the exact sim blade(s), sweep ribbons, target
AABB hitbox (flashing red on every hit), and 3D hit bursts, then burns a
frame-accurate live HIT COUNTER + damage ticker bar synced to `hits.jsonl`
and encodes H.264 MP4 clips + a combined showcase reel.

Only requires Python 3 stdlib + `ffmpeg` on PATH.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SCENARIOS = Path(__file__).resolve().with_name("scenarios.json")
RUN_FOLDER_RE = re.compile(r"^run folder:\s*(.+)$", re.MULTILINE)

FONT_5X7: dict[str, tuple[int, ...]] = {
    " ": (0, 0, 0, 0, 0, 0, 0),
    "!": (4, 4, 4, 4, 4, 0, 4),
    "#": (10, 31, 10, 10, 31, 10, 0),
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


def default_kjk_binary() -> Path:
    exe = "kjk.exe" if os.name == "nt" else "kjk"
    return REPO_ROOT / "target" / "release" / exe


def run_ffmpeg(args: list[str]) -> None:
    cmd = ["ffmpeg", "-y", "-loglevel", "error", *args]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"ffmpeg failed ({res.returncode}): {' '.join(cmd)}\n{res.stderr.strip()}")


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
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 5)) + chunk(b"IEND", b"")
    path.write_bytes(png)


def draw_text(buf: bytearray, width: int, height: int, x0: int, y0: int, text: str, fg: tuple[int, int, int, int], scale: int = 2) -> None:
    glyph_w = 5 * scale
    step = 6 * scale
    fr, fg_c, fb, fa = fg
    x = x0
    for ch in text.upper():
        rows = FONT_5X7.get(ch, FONT_5X7[" "])
        if x + glyph_w >= width - 4:
            break
        for ry, bits in enumerate(rows):
            for rx in range(5):
                if bits & (1 << (4 - rx)):
                    for sy in range(scale):
                        py = y0 + ry * scale + sy
                        if py < 0 or py >= height:
                            continue
                        for sx in range(scale):
                            px = x + rx * scale + sx
                            if 0 <= px < width:
                                off = (py * width + px) * 4
                                buf[off : off + 4] = bytes((fr, fg_c, fb, fa))
        x += step


def fill_rect(buf: bytearray, width: int, height: int, x0: int, y0: int, rw: int, rh: int, col: tuple[int, int, int, int]) -> None:
    r, g, b, a = col
    pixel = bytes((r, g, b, a))
    for y in range(max(0, y0), min(height, y0 + rh)):
        row_start = (y * width + max(0, x0)) * 4
        row_end = (y * width + min(width, x0 + rw)) * 4
        n = (row_end - row_start) // 4
        if n > 0:
            buf[row_start:row_end] = pixel * n


def make_hud_overlay(
    path: Path,
    width: int,
    height: int,
    title: str,
    t_s: float,
    hit_count: int,
    total_dmg: float,
    last_hit: dict[str, Any] | None,
    flash: float,
    hit_history: list[dict[str, Any]],
) -> None:
    buf = bytearray(width * height * 4)
    # Top bar: dark translucent header.
    top_h = 62
    fill_rect(buf, width, height, 0, 0, width, top_h, (10, 14, 20, 215))
    # Hit-flash accent stripe on right side when a hit just registered!
    badge_w = 270
    if flash > 0.0:
        bg_badge = (int(40 + 190 * flash), int(160 + 80 * flash), int(45 + 35 * flash), 245)
        fg_badge = (10, 14, 18, 255)
    else:
        bg_badge = (26, 34, 48, 235)
        fg_badge = (130, 235, 255, 255)
    fill_rect(buf, width, height, width - badge_w - 8, 6, badge_w, top_h - 12, bg_badge)

    draw_text(buf, width, height, 12, 8, f"{title}  T={t_s:.2f}S", (245, 248, 255, 255), scale=2)
    if last_hit:
        mv = last_hit.get("move", "")
        dmg = float(last_hit.get("damage_hp", 0.0))
        hp = float(last_hit.get("hp", 0.0))
        deliv = int(last_hit.get("delivered", 0))
        budg = int(last_hit.get("budget", 1000))
        sub = f"MOVE:{mv}  LAST:+{dmg:.1f}HP  TOTAL:{total_dmg:.1f}HP  BUDGET:{deliv}/{budg}  FOE HP:{hp:.0f}"
        draw_text(buf, width, height, 12, 34, sub, (255, 224, 125, 255), scale=2)
    else:
        draw_text(buf, width, height, 12, 34, "WAITING FOR BLADE CONTACT...", (165, 180, 200, 255), scale=2)

    badge_text = f"HITS: {hit_count:02d}"
    if flash > 0.0:
        badge_text += "  HIT!"
    draw_text(buf, width, height, width - badge_w + 8, 20, badge_text, fg_badge, scale=3)

    # Bottom bar: recent hit pills + 3D debug legend.
    bot_h = 54
    fill_rect(buf, width, height, 0, height - bot_h, width, bot_h, (10, 14, 20, 205))
    recent = hit_history[-8:]
    if recent:
        pills = "  ".join(f"#{h['hit']}:+{h['damage_hp']:.1f}" for h in recent)
        draw_text(buf, width, height, 12, height - bot_h + 8, pills, (120, 255, 155, 255), scale=2)
    legend = "CYAN/MAGENTA=SIM BLADE  YELLOW/RED BOX=TARGET HITBOX  RINGS=REGISTERED HITS"
    draw_text(buf, width, height, 12, height - 22, legend, (175, 195, 215, 255), scale=2)

    write_rgba_png(path, width, height, bytes(buf))


def build_settings() -> dict[str, str]:
    return {
        "display.preset": "classic",
        "display.lighting": "classic",
        "display.tonemap": "agx",
        "display.bloom": "0.65",
        "display.pbr": "true",
        "display.shadows": "high",
        "display.ambient_occlusion": "off",
        "display.ssr": "off",
        "display.volumetrics": "off",
        "display.rt_direct": "off",
        "display.rt_gi": "false",
        "display.rt_reflections": "false",
        "display.msaa": "4",
        "game.saber_rules": "advanced",
        "game.dismemberment": "off",
        "game.dismember_hitstop": "false",
        "game.camera_shake": "false",
    }


def build_cmds(scenario: dict[str, Any], defaults: dict[str, Any], fps: int) -> str:
    enemy = scenario.get("enemy", defaults["enemy"])
    spawn_at = float(scenario.get("spawn_at_s", 0.4))
    strength = int(scenario.get("strength", defaults.get("strength", 10)))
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


def run_scenario(
    kjk_bin: Path,
    scenario: dict[str, Any],
    defaults: dict[str, Any],
    out_dir: Path,
    settings_path: Path,
    size: str,
    fps_override: int | None,
) -> dict[str, Any]:
    sid = scenario["id"]
    s_dir = out_dir / sid
    if s_dir.exists():
        shutil.rmtree(s_dir)
    s_dir.mkdir(parents=True, exist_ok=True)
    frames_dir = s_dir / "frames"
    frames_dir.mkdir(parents=True, exist_ok=True)

    stage = scenario.get("stage", defaults["stage"])
    body = scenario.get("body", defaults["body"])
    head = scenario.get("head", defaults["head"])
    sheet_class = scenario.get("class", defaults.get("class", "duelist"))
    saber_rules = scenario.get("saber_rules", defaults.get("saber_rules", "advanced"))
    fps = fps_override or int(scenario.get("fps", defaults["fps"]))
    moves = scenario["moves"]
    cmds = build_cmds(scenario, defaults, fps)
    hit_log = s_dir / "hits.jsonl"

    argv = [
        str(kjk_bin),
        "play",
        "--stage", str(stage),
        "--body", str(body),
        "--head", str(head),
        "--class", str(sheet_class),
        "--saber-rules", str(saber_rules),
        "--moves", str(moves),
        "--headless",
        "--size", str(size),
        "--cmds", cmds,
    ]
    env = os.environ.copy()
    env["KJK_SETTINGS"] = str(settings_path)
    env["KJK_ANIM_HOLD"] = "0"
    env["KJK_MUTE"] = "1"
    env["KJK_NO_SPLASH"] = "1"
    env["KJK_BLADE_DEBUG"] = "1"
    env["KJK_BLADE_DEBUG_LOG"] = str(hit_log)

    print(f"[{sid}] running kjk play ({sheet_class}, {saber_rules}, {fps} fps)...")
    res = subprocess.run(argv, cwd=str(REPO_ROOT), env=env, capture_output=True, text=True)
    log_text = (res.stdout or "") + ("\n--- STDERR ---\n" + res.stderr if res.stderr else "")
    (s_dir / "kjk.log").write_text(log_text, encoding="utf-8")
    if res.returncode != 0:
        raise RuntimeError(f"[{sid}] kjk exited {res.returncode}; see {s_dir / 'kjk.log'}\n{res.stderr[-1200:]}")

    m = RUN_FOLDER_RE.search(log_text)
    if not m:
        raise RuntimeError(f"[{sid}] could not find 'run folder:' in kjk output")
    run_folder = Path(m.group(1).strip())
    if not run_folder.is_absolute():
        run_folder = REPO_ROOT / run_folder

    raw_frames = sorted(run_folder.glob("clip-*.png"))
    if not raw_frames:
        raise RuntimeError(f"[{sid}] no clip-*.png frames captured in {run_folder}")

    # Load hit log.
    hits: list[dict[str, Any]] = []
    if hit_log.exists():
        for line in hit_log.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if line:
                hits.append(json.loads(line))
    # Keep only hits dealt by the player (entity 0) to enemies.
    enemy_hits = [h for h in hits if h.get("attacker") == 0 and h.get("victim") != 0]
    if not enemy_hits:
        enemy_hits = hits
    for idx, h in enumerate(enemy_hits, start=1):
        h["hit"] = idx

    # Copy raw frames and composite per-frame debug HUD bar synced to hits.jsonl.
    w_str, h_str = size.lower().split("x")
    width, height = int(w_str), int(h_str)
    from_ms = float(scenario["from_s"]) * 1000.0
    title = scenario.get("title", sid)

    with tempfile.TemporaryDirectory(prefix="kjk_hud_") as tmp_str:
        tmp = Path(tmp_str)
        hud_dir = tmp / "hud"
        hud_dir.mkdir()
        for i, src in enumerate(raw_frames):
            shutil.copy2(src, frames_dir / f"{i:04d}.png")
            frame_ms = from_ms + (i * 1000.0 / fps)
            so_far = [h for h in enemy_hits if float(h["ms"]) <= frame_ms]
            total_dmg = sum(float(h["damage_hp"]) for h in so_far)
            last_hit = so_far[-1] if so_far else None
            flash = 0.0
            if last_hit is not None:
                age_ms = frame_ms - float(last_hit["ms"])
                if 0.0 <= age_ms <= 180.0:
                    flash = 1.0 - (age_ms / 180.0)
            make_hud_overlay(
                hud_dir / f"{i:04d}.png",
                width,
                height,
                title,
                i / fps,
                len(so_far),
                total_dmg,
                last_hit,
                flash,
                so_far,
            )

        clip_mp4 = s_dir / "clip.mp4"
        run_ffmpeg([
            "-framerate", str(fps),
            "-i", str(frames_dir / "%04d.png"),
            "-framerate", str(fps),
            "-i", str(hud_dir / "%04d.png"),
            "-filter_complex", "[0:v][1:v]overlay=0:0,format=yuv420p",
            "-c:v", "libx264",
            "-crf", "16",
            "-preset", "medium",
            "-movflags", "+faststart",
            str(clip_mp4),
        ])

    # Build a 3x2 contact sheet around the actual registered hits!
    sheet_png = s_dir / "keyframes.png"
    pick_frames: list[tuple[int, str]] = []
    if enemy_hits:
        idxs = [int(round(i * (len(enemy_hits) - 1) / min(5, max(1, len(enemy_hits) - 1)))) for i in range(min(6, len(enemy_hits)))]
        seen_idx: set[int] = set()
        for hi in idxs:
            if hi in seen_idx:
                continue
            seen_idx.add(hi)
            h = enemy_hits[hi]
            fi = max(0, min(len(raw_frames) - 1, int(round((float(h["ms"]) - from_ms) * fps / 1000.0)) + 1))
            pick_frames.append((fi, f"HIT #{h['hit']} +{h['damage_hp']:.1f}HP"))
    while len(pick_frames) < 6:
        fi = int(round(len(pick_frames) * (len(raw_frames) - 1) / 5.0))
        pick_frames.append((fi, f"FRAME {fi}"))

    with tempfile.TemporaryDirectory(prefix="kjk_ks_") as tmp_str:
        tmp = Path(tmp_str)
        tile_w, tile_h = 640, 360
        tiles: list[Path] = []
        for idx, (fi, label) in enumerate(pick_frames[:6]):
            bar = tmp / f"bar_{idx}.png"
            buf = bytearray(tile_w * 28 * 4)
            fill_rect(buf, tile_w, 28, 0, 0, tile_w, 28, (12, 16, 24, 230))
            draw_text(buf, tile_w, 28, 8, 7, f"{idx + 1}. {label}  T={fi / fps:.2f}S", (245, 248, 255, 255), scale=2)
            write_rgba_png(bar, tile_w, 28, bytes(buf))
            tile = tmp / f"tile_{idx}.png"
            run_ffmpeg([
                "-i", str(frames_dir / f"{fi:04d}.png"),
                "-i", str(bar),
                "-filter_complex", f"[0:v]scale={tile_w}:{tile_h}:flags=lanczos[v];[v][1:v]overlay=0:0",
                "-frames:v", "1",
                str(tile),
            ])
            tiles.append(tile)
        inputs = []
        for t in tiles:
            inputs.extend(["-i", str(t)])
        refs = "".join(f"[{i}:v]" for i in range(len(tiles)))
        run_ffmpeg([
            *inputs,
            "-filter_complex", f"{refs}concat=n={len(tiles)}:v=1:a=0,tile=3x2:padding=4:margin=4:color=0x101318",
            "-frames:v", "1",
            str(sheet_png),
        ])

    end_json = run_folder / "end.json"
    if end_json.exists():
        shutil.copy2(end_json, s_dir / "end.json")
    shutil.rmtree(run_folder, ignore_errors=True)

    total_dmg = round(sum(float(h["damage_hp"]) for h in enemy_hits), 2)
    print(f"  [{sid}] -> {len(enemy_hits)} hits, {total_dmg:.2f} HP total -> {clip_mp4}")
    return {
        "id": sid,
        "title": title,
        "hits": len(enemy_hits),
        "total_damage_hp": total_dmg,
        "hit_events": enemy_hits,
        "clip_mp4": str(clip_mp4),
        "keyframes_png": str(sheet_png),
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Record 60fps kata hit-registration debug videos.")
    ap.add_argument("--scenarios", type=Path, default=DEFAULT_SCENARIOS)
    ap.add_argument("--only", help="Comma-separated scenario IDs to run")
    ap.add_argument("--label", default="kata-debug")
    ap.add_argument("--fps", type=int)
    ap.add_argument("--size", help="Override frame size WxH")
    ap.add_argument("--kjk", type=Path, default=default_kjk_binary())
    args = ap.parse_args()

    cfg = json.loads(args.scenarios.read_text(encoding="utf-8"))
    defaults = cfg["defaults"]
    scenarios = cfg["scenarios"]
    if args.only:
        wanted = {s.strip() for s in args.only.split(",") if s.strip()}
        scenarios = [s for s in scenarios if s["id"] in wanted]
        if not scenarios:
            print(f"No scenarios matched --only {args.only}", file=sys.stderr)
            return 2

    out_dir = REPO_ROOT / "kjk-artifacts" / "kata-reel" / args.label
    out_dir.mkdir(parents=True, exist_ok=True)
    settings_path = out_dir / "settings.json"
    settings_path.write_text(json.dumps(build_settings(), indent=2), encoding="utf-8")

    size = args.size or defaults["size"]
    results = []
    for s in scenarios:
        results.append(run_scenario(args.kjk, s, defaults, out_dir, settings_path, size, args.fps))

    if len(results) > 1:
        concat_txt = out_dir / "concat.txt"
        concat_txt.write_text(
            "\n".join(f"file '{Path(r['clip_mp4']).as_posix()}'" for r in results) + "\n",
            encoding="utf-8",
        )
        reel_mp4 = out_dir / "reel.mp4"
        run_ffmpeg(["-f", "concat", "-safe", "0", "-i", str(concat_txt), "-c", "copy", str(reel_mp4)])
        print(f"Combined showcase reel -> {reel_mp4}")

    (out_dir / "manifest.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
