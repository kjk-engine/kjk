#!/usr/bin/env python3
"""Render a multi-scene camera-pan lighting QA video reel (K1 + TSL).

Runs headless `kjk play --stage <module> --walk --headless` for each curated
camera pan in `reel_scenes.json`, encodes per-scene MP4 clips via `ffmpeg`,
builds a 3-column (`Start | Mid | End`) keyframe sheet (`keyframes.png`),
concatenates them into `reel.mp4`, and optionally builds a side-by-side
comparison (`compare.mp4`) against an earlier reel directory.

Only uses Python stdlib + `ffmpeg` (no Pillow or `libfreetype` required).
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
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SCENES_FILE = Path(__file__).resolve().with_name("reel_scenes.json")
RUN_FOLDER_RE = re.compile(r"^run folder:\s*(.+)$", re.MULTILINE)

VALID_MODES = ("classic", "enhanced", "baked")
VALID_TONEMAPS = ("agx", "rolloff", "off")
VALID_SHADOWS = ("off", "low", "medium", "high", "ultra")

# Compact 5x7 bitmap font (ASCII 32..126 subset needed for scene labels).
# Each glyph is 7 rows of 5-bit integers (MSB = leftmost pixel).
FONT_5X7: dict[str, tuple[int, ...]] = {
    " ": (0, 0, 0, 0, 0, 0, 0),
    "!": (4, 4, 4, 4, 4, 0, 4),
    "'": (4, 4, 0, 0, 0, 0, 0),
    "(": (2, 4, 8, 8, 8, 4, 2),
    ")": (8, 4, 2, 2, 2, 4, 8),
    "&": (12, 18, 20, 8, 21, 18, 13),
    "+": (0, 4, 4, 31, 4, 4, 0),
    ",": (0, 0, 0, 0, 4, 4, 8),
    "-": (0, 0, 0, 14, 0, 0, 0),
    ".": (0, 0, 0, 0, 0, 0, 4),
    "/": (1, 1, 2, 4, 8, 16, 16),
    ":": (0, 4, 0, 0, 0, 4, 0),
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
    "a": (0, 0, 14, 1, 15, 17, 15),
    "b": (16, 16, 22, 25, 17, 17, 30),
    "c": (0, 0, 14, 17, 16, 17, 14),
    "d": (1, 1, 13, 19, 17, 17, 15),
    "e": (0, 0, 14, 17, 31, 16, 14),
    "f": (6, 9, 8, 28, 8, 8, 8),
    "g": (0, 0, 15, 17, 15, 1, 14),
    "h": (16, 16, 22, 25, 17, 17, 17),
    "i": (4, 0, 12, 4, 4, 4, 14),
    "j": (2, 0, 6, 2, 2, 18, 12),
    "k": (16, 16, 18, 20, 24, 20, 18),
    "l": (12, 4, 4, 4, 4, 4, 14),
    "m": (0, 0, 26, 21, 21, 17, 17),
    "n": (0, 0, 22, 25, 17, 17, 17),
    "o": (0, 0, 14, 17, 17, 17, 14),
    "p": (0, 0, 30, 17, 30, 16, 16),
    "q": (0, 0, 15, 17, 15, 1, 1),
    "r": (0, 0, 22, 25, 16, 16, 16),
    "s": (0, 0, 15, 16, 14, 1, 30),
    "t": (8, 8, 28, 8, 8, 9, 6),
    "u": (0, 0, 17, 17, 17, 19, 13),
    "v": (0, 0, 17, 17, 17, 10, 4),
    "w": (0, 0, 17, 17, 21, 21, 10),
    "x": (0, 0, 17, 10, 4, 10, 17),
    "y": (0, 0, 17, 17, 15, 1, 14),
    "z": (0, 0, 31, 2, 4, 8, 31),
}


def write_rgba_png(path: Path, width: int, height: int, rgba: bytes) -> None:
    stride = width * 4
    raw = bytearray((stride + 1) * height)
    for y in range(height):
        raw[y * (stride + 1)] = 0
        raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)] = rgba[
            y * stride : (y + 1) * stride
        ]

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    compressed = zlib.compress(bytes(raw), level=6)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", compressed)
        + chunk(b"IEND", b"")
    )


def render_banner_png(path: Path, text: str, scale: int = 2) -> tuple[int, int]:
    """Render a compact dark translucent pill banner with crisp bitmap text."""
    pad_x = 10 * scale
    pad_y = 6 * scale
    glyph_w = 5 * scale
    advance = 6 * scale
    glyph_h = 7 * scale
    w = max(32, pad_x * 2 + max(0, len(text) * advance - scale))
    h = pad_y * 2 + glyph_h
    buf = bytearray(w * h * 4)

    for y in range(h):
        for x in range(w):
            o = (y * w + x) * 4
            border = x == 0 or y == 0 or x == w - 1 or y == h - 1
            if border:
                buf[o : o + 4] = b"\x50\x58\x6c\xd0"
            else:
                buf[o : o + 4] = b"\x0c\x0e\x14\xb8"

    cursor_x = pad_x
    for ch in text:
        rows = FONT_5X7.get(ch, FONT_5X7[" "])
        for ry, row in enumerate(rows):
            for rx in range(5):
                if (row >> (4 - rx)) & 1:
                    for sy in range(scale):
                        for sx in range(scale):
                            px = cursor_x + rx * scale + sx
                            py = pad_y + ry * scale + sy
                            if 0 <= px < w and 0 <= py < h:
                                o = (py * w + px) * 4
                                buf[o : o + 4] = b"\xf2\xf5\xfa\xff"
        cursor_x += advance

    write_rgba_png(path, w, h, bytes(buf))
    return w, h


def find_exe(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit).expanduser().resolve()
    release = REPO_ROOT / "target" / "release" / "kjk"
    if release.exists():
        return release
    debug = REPO_ROOT / "target" / "debug" / "kjk"
    if debug.exists():
        return debug
    return release


def find_ffmpeg() -> str:
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("ffmpeg not found on PATH; install ffmpeg to encode reel MP4s")
    return ffmpeg


def parse_size(raw: str) -> tuple[int, int]:
    parts = raw.lower().split("x")
    if len(parts) != 2:
        raise SystemExit(f"invalid --size {raw!r}; expected WxH like 1280x720")
    w, h = int(parts[0]), int(parts[1])
    if w <= 0 or h <= 0:
        raise SystemExit(f"invalid --size {raw!r}")
    return w, h


def load_scenes(
    scenes_file: Path, scenes_filter: str | None, game_filter: str | None
) -> list[dict]:
    data = json.loads(scenes_file.read_text(encoding="utf-8"))
    scenes = data["scenes"]
    if game_filter:
        scenes = [s for s in scenes if s["game"] == game_filter]
    if scenes_filter:
        wanted = [name.strip() for name in scenes_filter.split(",") if name.strip()]
        by_id = {s["id"]: s for s in scenes}
        unknown = [name for name in wanted if name not in by_id]
        if unknown:
            raise SystemExit(f"unknown scenes: {', '.join(unknown)}")
        scenes = [by_id[name] for name in wanted]
    return scenes


def write_settings(
    path: Path,
    mode: str,
    tonemap: str,
    msaa: str | None,
    shadows: str,
    size: str,
) -> None:
    lighting = {"classic": "classic", "enhanced": "enhanced", "baked": "baked"}[mode]
    effective_msaa = msaa if msaa else ("4" if mode == "classic" else "taa")
    payload = {
        "display.mode": "window",
        "display.size": size,
        "display.vsync": "false",
        "display.frame_limit": "0",
        "display.gamma": "0.50",
        "display.lighting": lighting,
        "display.tonemap": tonemap,
        "display.exposure_bias": "0.0",
        "display.msaa": effective_msaa,
        "display.shadows": shadows,
        "display.pbr": "true",
        "display.pbr_specular": "1.00",
        "display.ambient_occlusion": "high",
        "display.ao_strength": "1.00",
        "display.contact_shadows": "true",
        "display.water": "enhanced",
        "display.ssr": "full",
        "display.ssr_strength": "1.00",
        "display.volumetrics": "high",
        "display.volumetrics_strength": "1.00",
        "display.soft_particles": "true",
        "display.bloom": "1.00",
        "display.grass": "true",
        "display.anisotropy": "16",
        "game.autosave": "false",
        "feedback.tutorials": "false",
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def smoothstep(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def shortest_yaw_delta(start_deg: float, end_deg: float) -> float:
    return ((end_deg - start_deg + 180.0) % 360.0) - 180.0


def lerp_pose(start: list[float], end: list[float], t: float, easing: str) -> list[float]:
    u = smoothstep(t) if easing == "smoothstep" else max(0.0, min(1.0, t))
    s_fov = start[5] if len(start) >= 6 else 75.0
    e_fov = end[5] if len(end) >= 6 else s_fov
    dyaw = shortest_yaw_delta(start[3], end[3])
    return [
        start[0] + (end[0] - start[0]) * u,
        start[1] + (end[1] - start[1]) * u,
        start[2] + (end[2] - start[2]) * u,
        start[3] + dyaw * u,
        start[4] + (end[4] - start[4]) * u,
        s_fov + (e_fov - s_fov) * u,
    ]


def build_commands(
    scene: dict,
    duration: float,
    fps: int,
    preview: bool,
    settle_frames: int,
) -> tuple[str, list[tuple[int, str, float]]]:
    """Return headless `--cmds` script and list of `(frame_idx, name, t)` captures."""
    start = scene["start"]
    end = scene["end"]
    easing = scene.get("easing", "smoothstep")
    n_frames = max(2, round(duration * fps))

    p0 = lerp_pose(start, end, 0.0, easing)
    cmds = [
        "wait world",
        "ui hotkey hide_interface",
        f"camera {p0[0]:.4f} {p0[1]:.4f} {p0[2]:.4f} {p0[3]:.3f} {p0[4]:.3f} {p0[5]:.2f}",
        "wait 2.5s",
        "anim 0.000",
        f"wait {settle_frames}f",
    ]

    captures: list[tuple[int, str, float]] = []
    if preview:
        indices = [0, n_frames // 2, n_frames - 1]
    else:
        indices = list(range(n_frames))

    for i in indices:
        t = i / max(1, n_frames - 1)
        pose = lerp_pose(start, end, t, easing)
        sec = duration * t
        shot_name = f"f_{i:04d}"
        cmds.append(
            f"camera {pose[0]:.4f} {pose[1]:.4f} {pose[2]:.4f} {pose[3]:.3f} {pose[4]:.3f} {pose[5]:.2f}"
        )
        cmds.append(f"anim {sec:.4f}")
        # Wait 2 rendered frames after moving the camera so temporal buffers/auto-exposure follow cleanly.
        cmds.append("wait 2f" if i == 0 else "wait 1f")
        cmds.append(f"screenshot {shot_name}")
        captures.append((i, shot_name, sec))

    cmds.append("quit")
    return "; ".join(cmds), captures


def encode_clip(
    ffmpeg: str,
    frames_dir: Path,
    overlay_png: Path | None,
    out_mp4: Path,
    fps: int,
    duration: float,
) -> None:
    cmd = [
        ffmpeg,
        "-y",
        "-loglevel",
        "error",
        "-framerate",
        str(fps),
        "-i",
        str(frames_dir / "f_%04d.png"),
    ]
    fade_len = min(0.25, duration * 0.15)
    fade_out_start = max(0.0, duration - fade_len)
    if overlay_png is not None:
        cmd.extend(["-i", str(overlay_png)])
        filter_str = (
            f"[0:v]fade=t=in:st=0:d={fade_len:.3f},"
            f"fade=t=out:st={fade_out_start:.3f}:d={fade_len:.3f}[base];"
            f"[base][1:v]overlay=20:H-h-20:format=auto,pad=ceil(iw/2)*2:ceil(ih/2)*2"
        )
        cmd.extend(["-filter_complex", filter_str])
    else:
        cmd.extend(
            [
                "-vf",
                f"fade=t=in:st=0:d={fade_len:.3f},"
                f"fade=t=out:st={fade_out_start:.3f}:d={fade_len:.3f},"
                "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            ]
        )
    cmd.extend(
        [
            "-c:v",
            "libx264",
            "-crf",
            "18",
            "-preset",
            "medium",
            "-pix_fmt",
            "yuv420p",
            str(out_mp4),
        ]
    )
    subprocess.run(cmd, check=True)


def enforce_max_size(
    ffmpeg: str,
    mp4_path: Path,
    duration_s: float,
    max_mb: float,
    scratch_dir: Path,
) -> None:
    """Ensure `mp4_path` fits under `max_mb` MB using 2-pass libx264 VBR if needed."""
    if max_mb <= 0:
        return
    max_bytes = int(max_mb * 1_000_000)
    if mp4_path.stat().st_size <= max_bytes:
        return

    scratch_dir.mkdir(parents=True, exist_ok=True)
    src_mp4 = scratch_dir / f"{mp4_path.stem}_raw.mp4"
    tmp_mp4 = scratch_dir / f"{mp4_path.stem}_capped.mp4"
    passlog_prefix = scratch_dir / f"pass2_{mp4_path.stem}"
    shutil.copy2(mp4_path, src_mp4)

    target_bps = max(150_000, int((max_bytes * 0.96 * 8) / max(duration_s, 0.5)))
    try:
        for attempt in range(4):
            for pass_file in scratch_dir.glob(f"{passlog_prefix.name}*"):
                pass_file.unlink(missing_ok=True)
            tmp_mp4.unlink(missing_ok=True)

            base_cmd = [
                ffmpeg,
                "-y",
                "-loglevel",
                "error",
                "-i",
                str(src_mp4),
                "-c:v",
                "libx264",
                "-b:v",
                str(target_bps),
                "-preset",
                "slow",
                "-pix_fmt",
                "yuv420p",
                "-an",
                "-passlogfile",
                str(passlog_prefix),
            ]
            subprocess.run([*base_cmd, "-pass", "1", "-f", "null", os.devnull], check=True)
            subprocess.run(
                [*base_cmd, "-pass", "2", "-movflags", "+faststart", str(tmp_mp4)],
                check=True,
            )

            actual_bytes = tmp_mp4.stat().st_size
            if actual_bytes <= max_bytes:
                shutil.move(str(tmp_mp4), str(mp4_path))
                return

            if attempt < 3:
                target_bps = max(150_000, int(target_bps * (max_bytes / actual_bytes) * 0.94))

        raise RuntimeError(
            f"failed to fit {mp4_path.name} under {max_mb:.2f} MB after 4 attempts "
            f"(last size: {tmp_mp4.stat().st_size} bytes)"
        )
    finally:
        src_mp4.unlink(missing_ok=True)
        tmp_mp4.unlink(missing_ok=True)
        for pass_file in scratch_dir.glob(f"{passlog_prefix.name}*"):
            pass_file.unlink(missing_ok=True)


def concat_clips(
    ffmpeg: str,
    clips: list[Path],
    out_mp4: Path,
    total_duration_s: float = 0.0,
    max_mb: float = 0.0,
    scratch_dir: Path | None = None,
) -> None:
    list_file = out_mp4.parent / "concat.txt"
    lines = [f"file '{clip.resolve()}'" for clip in clips]
    list_file.write_text("\n".join(lines) + "\n", encoding="utf-8")
    subprocess.run(
        [
            ffmpeg,
            "-y",
            "-loglevel",
            "error",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            str(list_file),
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            str(out_mp4),
        ],
        check=True,
    )
    if max_mb > 0 and total_duration_s > 0:
        enforce_max_size(ffmpeg, out_mp4, total_duration_s, max_mb, scratch_dir or out_mp4.parent)


def build_keyframes_sheet(
    ffmpeg: str,
    scenes: list[dict],
    keyframes_dir: Path,
    overlays_dir: Path,
    out_png: Path,
) -> None:
    rows: list[Path] = []
    for idx, scene in enumerate(scenes, start=1):
        sid = scene["id"]
        parts = [
            keyframes_dir / f"{sid}_start.png",
            keyframes_dir / f"{sid}_mid.png",
            keyframes_dir / f"{sid}_end.png",
        ]
        if not all(p.is_file() for p in parts):
            continue
        row_png = keyframes_dir / f"_row_{sid}.png"
        label_png = overlays_dir / f"sheet_{sid}.png"
        render_banner_png(
            label_png,
            f"{idx:02d} {scene['title']} ({scene['game'].upper()} {scene['module']})",
            scale=2,
        )
        subprocess.run(
            [
                ffmpeg,
                "-y",
                "-loglevel",
                "error",
                "-i",
                str(parts[0]),
                "-i",
                str(parts[1]),
                "-i",
                str(parts[2]),
                "-i",
                str(label_png),
                "-filter_complex",
                "[0:v]scale=426:240[a];[1:v]scale=426:240[b];[2:v]scale=426:240[c];"
                "[a][b][c]hstack=inputs=3[row];[row][3:v]overlay=10:10:format=auto",
                "-frames:v",
                "1",
                str(row_png),
            ],
            check=True,
        )
        rows.append(row_png)

    if not rows:
        return
    if len(rows) == 1:
        shutil.copy2(rows[0], out_png)
    else:
        cmd = [ffmpeg, "-y", "-loglevel", "error"]
        for r in rows:
            cmd.extend(["-i", str(r)])
        inputs = "".join(f"[{i}:v]" for i in range(len(rows)))
        cmd.extend(
            [
                "-filter_complex",
                f"{inputs}vstack=inputs={len(rows)}",
                "-frames:v",
                "1",
                str(out_png),
            ]
        )
        subprocess.run(cmd, check=True)
    for r in rows:
        r.unlink(missing_ok=True)


def build_compare_video(
    ffmpeg: str,
    left_mp4: Path,
    right_mp4: Path,
    out_mp4: Path,
    total_duration_s: float = 0.0,
    max_mb: float = 0.0,
    scratch_dir: Path | None = None,
) -> None:
    subprocess.run(
        [
            ffmpeg,
            "-y",
            "-loglevel",
            "error",
            "-i",
            str(left_mp4),
            "-i",
            str(right_mp4),
            "-filter_complex",
            "[0:v][1:v]hstack=inputs=2",
            "-c:v",
            "libx264",
            "-crf",
            "18",
            "-preset",
            "medium",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            str(out_mp4),
        ],
        check=True,
    )
    if max_mb > 0 and total_duration_s > 0:
        enforce_max_size(ffmpeg, out_mp4, total_duration_s, max_mb, scratch_dir or out_mp4.parent)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--scenes-file",
        default=str(DEFAULT_SCENES_FILE),
        help="Path to reel_scenes.json",
    )
    parser.add_argument("--label", default="baseline", help="Output folder under target/visual-baseline/reels/")
    parser.add_argument("--mode", choices=VALID_MODES, default="baked")
    parser.add_argument("--tonemap", choices=VALID_TONEMAPS, default="agx")
    parser.add_argument("--shadows", choices=VALID_SHADOWS, default="high")
    parser.add_argument("--msaa", default=None, help="AA mode override (default: taa for enhanced/baked, 4 for classic)")
    parser.add_argument("--size", default="1280x720", help="Frame size WxH")
    parser.add_argument("--fps", type=int, default=24, help="Output video frame rate")
    parser.add_argument("--seconds", type=float, default=None, help="Override duration seconds for every scene")
    parser.add_argument("--settle-frames", type=int, default=10, help="Extra frames to wait after initial 2.5s fade settle")
    parser.add_argument("--scenes", default=None, help="Comma-separated scene ids to run")
    parser.add_argument("--game", choices=("k1", "tsl"), default=None, help="Run only K1 or TSL scenes")
    parser.add_argument("--preview", action="store_true", help="Render only start, mid, and end keyframes + contact sheet")
    parser.add_argument("--compare", default=None, help="Earlier reel dir (containing reel.mp4) for side-by-side compare.mp4")
    parser.add_argument("--exe", default=None, help="Path to kjk binary")
    parser.add_argument("--no-overlay", action="store_true", help="Do not draw bottom-left scene captions on clips")
    parser.add_argument(
        "--max-mb",
        type=float,
        default=19.0,
        help="Max output size in MB (10^6 bytes) for reel.mp4 / compare.mp4; 0 disables (default: 19.0)",
    )
    parser.add_argument("--keep-frames", action="store_true", help="Keep per-frame PNGs after encoding MP4 clips")
    parser.add_argument("--timeout", type=int, default=240, help="Seconds per scene capture before timing out")
    parser.add_argument("--dry-run", action="store_true", help="Print commands without running kjk")
    args = parser.parse_args()

    parse_size(args.size)
    scenes = load_scenes(Path(args.scenes_file), args.scenes, args.game)
    if not scenes:
        raise SystemExit("no scenes selected")

    exe = find_exe(args.exe)
    ffmpeg = None if args.dry_run else find_ffmpeg()
    out_dir = REPO_ROOT / "target" / "visual-baseline" / "reels" / args.label
    clips_dir = out_dir / "clips"
    keyframes_dir = out_dir / "keyframes"
    scratch_dir = out_dir / "_scratch"
    overlays_dir = scratch_dir / "overlays"
    saves_dir = scratch_dir / "saves"
    settings_path = scratch_dir / f"settings-{args.mode}.json"

    if not args.dry_run:
        if not exe.exists():
            raise SystemExit(
                f"kjk binary not found at {exe}; build it (`cargo build --release -p launcher`) or pass --exe"
            )
        for d in (out_dir, clips_dir, keyframes_dir, overlays_dir, saves_dir):
            d.mkdir(parents=True, exist_ok=True)
        write_settings(settings_path, args.mode, args.tonemap, args.msaa, args.shadows, args.size)

    results: list[dict] = []
    clip_paths: list[Path] = []
    clip_durations: list[float] = []
    failed = 0

    for idx, scene in enumerate(scenes, start=1):
        sid = scene["id"]
        duration = float(args.seconds if args.seconds is not None else scene.get("seconds", 5.0))
        cmds, captures = build_commands(scene, duration, args.fps, args.preview, args.settle_frames)

        cmd = [
            str(exe),
            "play",
            "--stage",
            scene["module"],
            "--walk",
            "--headless",
            "--size",
            args.size,
            "--cmds",
            cmds,
        ]
        if args.dry_run:
            print(f"[{idx:02d}/{len(scenes):02d}] {sid} ({scene['game']}:{scene['module']}) {duration:.1f}s -> {len(captures)} shots")
            continue

        env = os.environ.copy()
        env["KJK_SETTINGS"] = str(settings_path)
        env["KJK_SAVES"] = str(saves_dir)
        env["KJK_MUTE"] = "1"
        env["KJK_MOVIES"] = "0"
        env["KJK_UNCAPPED"] = "1"
        if args.mode in ("classic", "enhanced"):
            env["KJK_FITTED_LIGHTS"] = "off"
        elif "KJK_FITTED_LIGHTS" not in env:
            env["KJK_FITTED_LIGHTS"] = "baked"

        print(
            f"[{idx:02d}/{len(scenes):02d}] capturing {sid} ({scene['game']}:{scene['module']}, {len(captures)} frames)...",
            flush=True,
        )
        proc = subprocess.run(
            cmd,
            cwd=scratch_dir,
            env=env,
            capture_output=True,
            text=True,
            timeout=args.timeout,
            check=False,
        )
        combined = proc.stdout + "\n" + proc.stderr
        (clips_dir / f"{sid}.log").write_text(combined, encoding="utf-8")
        match = RUN_FOLDER_RE.search(combined)
        raw_run = Path(match.group(1).strip()) if match else None
        run_dir = (raw_run if raw_run.is_absolute() else (scratch_dir / raw_run)) if raw_run else None

        entry: dict = {
            "id": sid,
            "game": scene["game"],
            "module": scene["module"],
            "title": scene["title"],
            "duration_s": duration,
            "frames": len(captures),
            "exit_code": proc.returncode,
            "run_folder": str(run_dir) if run_dir else None,
        }

        if proc.returncode != 0 or not run_dir:
            failed += 1
            entry["error"] = f"capture failed (exit {proc.returncode})"
            results.append(entry)
            print(f"  FAILED: {entry['error']} (see {clips_dir / f'{sid}.log'})", flush=True)
            continue

        missing = [name for _, name, _ in captures if not (run_dir / f"{name}.png").is_file()]
        if missing:
            failed += 1
            entry["error"] = f"missing {len(missing)} frames (first: {missing[0]}.png)"
            results.append(entry)
            print(f"  FAILED: {entry['error']}", flush=True)
            continue

        # Save start / mid / end keyframes for quick visual verification.
        key_tuples = [
            ("start", captures[0][1]),
            ("mid", captures[len(captures) // 2][1]),
            ("end", captures[-1][1]),
        ]
        for tag, fname in key_tuples:
            shutil.copy2(run_dir / f"{fname}.png", keyframes_dir / f"{sid}_{tag}.png")

        if not args.preview:
            overlay_png = None
            if not args.no_overlay:
                overlay_png = overlays_dir / f"{sid}.png"
                label_text = (
                    f"{idx:02d}/{len(scenes):02d}  {scene['title']}  "
                    f"({scene['game'].upper()} {scene['module']})  {args.mode}/{args.tonemap}"
                )
                render_banner_png(overlay_png, label_text, scale=2)
            out_mp4 = clips_dir / f"{sid}.mp4"
            encode_clip(ffmpeg, run_dir, overlay_png, out_mp4, args.fps, duration)
            clip_paths.append(out_mp4)
            clip_durations.append(duration)
            entry["clip"] = str(out_mp4.relative_to(out_dir))
            if not args.keep_frames:
                for _, fname, _ in captures:
                    (run_dir / f"{fname}.png").unlink(missing_ok=True)
        elif args.keep_frames:
            dst_frames = scratch_dir / "frames" / sid
            dst_frames.mkdir(parents=True, exist_ok=True)
            for _, fname, _ in captures:
                shutil.copy2(run_dir / f"{fname}.png", dst_frames / f"{fname}.png")

        results.append(entry)

    if args.dry_run:
        return 0

    build_keyframes_sheet(ffmpeg, scenes, keyframes_dir, overlays_dir, out_dir / "keyframes.png")

    reel_mp4 = out_dir / "reel.mp4"
    total_duration_s = sum(clip_durations)
    if not args.preview and clip_paths:
        concat_clips(
            ffmpeg,
            clip_paths,
            reel_mp4,
            total_duration_s=total_duration_s,
            max_mb=args.max_mb,
            scratch_dir=scratch_dir,
        )
        print(f"wrote master reel: {reel_mp4} ({reel_mp4.stat().st_size / 1_000_000:.2f} MB)")

        if args.compare:
            base_dir = Path(args.compare).expanduser().resolve()
            base_reel = base_dir / "reel.mp4" if base_dir.is_dir() else base_dir
            if not base_reel.is_file():
                raise SystemExit(f"--compare target not found: {base_reel}")
            compare_mp4 = out_dir / "compare.mp4"
            build_compare_video(
                ffmpeg,
                base_reel,
                reel_mp4,
                compare_mp4,
                total_duration_s=total_duration_s,
                max_mb=args.max_mb,
                scratch_dir=scratch_dir,
            )
            print(
                f"wrote side-by-side comparison: {compare_mp4} "
                f"({compare_mp4.stat().st_size / 1_000_000:.2f} MB)"
            )

    summary = {
        "label": args.label,
        "mode": args.mode,
        "tonemap": args.tonemap,
        "shadows": args.shadows,
        "size": args.size,
        "fps": args.fps,
        "max_mb": args.max_mb,
        "preview": args.preview,
        "results": results,
    }
    if reel_mp4.is_file():
        summary["reel_size_bytes"] = reel_mp4.stat().st_size
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(f"wrote keyframes: {out_dir / 'keyframes.png'}")
    print(f"wrote summary: {out_dir / 'summary.json'}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
