"""Take pictures of one model in kjk's model viewer, without a window, and compare sets.

`kjk view` shows one model alone, with no area and no other characters. In
its rest pose its pictures repeat exactly from run to run, so two sets can be
compared pixel for pixel. Use --profile to read a complete mod, including its model settings.
For loose test files use the override folder of a game copy, which
KJK_KOTOR1 names for the run. The script puts the files there for the run and
takes them out again afterwards. It never writes into the real install.

The cameras stand on a ring around the model, 45 degrees apart. KOTOR models
face +Y, so the first camera looks at the model's front. The ring turns
toward -X, so the second camera stands at the model's front left.

Usage:
    python view_pictures.py shoot --game-copy <swkotor copy> --model p_bastilabb --rig body --out <folder>
        [--files a.mdl a.mdx ...] [--clip walk --hold 0.3] [--name rest]
    python view_pictures.py compare <folder A> <folder B> [--sheet-dir <folder>]
    python view_pictures.py sheet <folder> <out.png> [--pattern 'rest-*.png']
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent

RIGS = {
    # ring radius, camera height, aim height, vertical field of view (metres, degrees)
    "body": (2.7, 0.95, 0.8, 35.0),
    "head": (0.72, 0.16, 0.13, 35.0),
}


ALL_ANGLES = tuple(step * 45.0 for step in range(8))

# A pose's frame: the margin added around the box its bones fill, because the
# skin, the hair and the hands reach past the bones (metres), and the picture's
# shape and field of view.
FRAME_MARGIN = 0.15
ASPECT = 16 / 9
FRAME_FOV = 35.0
FRAME_LOOK_DOWN = 6.0


def rig_for_frame(frame: dict) -> dict:
    """A camera distance that fits a pose's box from any side.

    The box's half-height must fit the field of view, and so must its widest
    half-size across the picture. Half the box's depth is added, because the
    side nearest the camera looks larger than the middle.
    """
    hx, hy, hz = (h + FRAME_MARGIN for h in frame["half_size"])
    across = max(hx, hy)
    t = math.tan(math.radians(FRAME_FOV / 2))
    distance = max(hz / t, across / (t * ASPECT)) + 0.5 * across
    return {"centre": frame["centre"], "distance": round(distance, 4), "fov": FRAME_FOV}


def ring(rig: str, prefix: str, angles: tuple[float, ...] = ALL_ANGLES, frame: dict | None = None) -> list[dict]:
    if frame is None:
        radius, height, aim, fov = RIGS[rig]
        cx, cy = 0.0, 0.0
        # The `camera` command's pitch is negative downward.
        pitch = -math.degrees(math.atan2(height - aim, radius))
    else:
        fitted = rig_for_frame(frame)
        cx, cy, cz = fitted["centre"]
        radius, fov = fitted["distance"], fitted["fov"]
        pitch = -FRAME_LOOK_DOWN
        height = cz + radius * math.tan(math.radians(FRAME_LOOK_DOWN))
    shots = []
    for around in angles:
        bearing = 90.0 + around
        b = math.radians(bearing)
        shots.append(
            {
                "name": f"{prefix}-{int(around):03d}",
                "around_deg": around,
                "x": round(cx + radius * math.cos(b), 4),
                "y": round(cy + radius * math.sin(b), 4),
                "z": round(height, 4),
                "yaw": round((bearing + 180.0) % 360.0, 3),
                "pitch": round(pitch, 3),
                "fov": fov,
            }
        )
    return shots


def run_dir_from(log: str) -> Path | None:
    """The run folder that kjk's log names, in its first line or in a line of a file it wrote."""
    match = re.search(r"run folder: (kjk-artifacts[\\/]runs[\\/][^\\/\s]+)", log) or re.search(
        r"wrote (kjk-artifacts[\\/]runs[\\/][^\\/\s]+)[\\/]", log
    )
    return REPO / match.group(1).replace("\\", "/") if match else None


def view(
    *,
    model: str,
    rig: str,
    out: Path,
    name: str,
    clip: str | None = None,
    hold: float = 0.0,
    angles: tuple[float, ...] = ALL_ANGLES,
    frame: dict | None = None,
    files: list[str] | None = None,
    game_copy: Path | None = None,
    profile: Path | None = None,
    size: str = "1920x1080",
    lighting: str = "enhanced",
    kjk: str = str(REPO / "target" / "release" / "kjk.exe"),
) -> dict:
    """Pictures of one model in `kjk view`, from a ring of cameras.

    Files to test go into the game copy's override for the run only. Returns
    the manifest entry of the run, which `present` marks picture by picture.
    """
    staged = []
    env = dict(os.environ)
    if files:
        if profile:
            raise SystemExit("use either --profile or --files")
        if game_copy is None:
            raise SystemExit("loose files need a game copy")
        override = Path(game_copy) / "override"
        if not override.is_dir():
            raise SystemExit(f"{override}: no override folder")
        for path in files:
            target = override / Path(path).name.lower()
            if target.exists():
                raise SystemExit(f"{target} is already there. The game copy's override must hold no test files")
        for path in files:
            target = override / Path(path).name.lower()
            shutil.copy2(path, target)
            staged.append(target)
    if game_copy is not None:
        env["KJK_KOTOR1"] = str(game_copy)
    shots = ring(rig, name, angles, frame)
    # Hair and cloth sway with the frame time until the clock is held, and
    # the frame time varies from run to run. The clock is therefore held from
    # the first frame and then stepped by a fixed amount each frame, so the
    # swaying meshes reach the same place on every run.
    parts = ["anim 0", "wait 30f"]
    if clip:
        steps = max(1, math.ceil(hold / 0.025))
        for step in range(1, steps + 1):
            parts += [f"anim {round(hold * step / steps, 5)}", "wait 1f"]
        parts.append("wait 10f")
    for shot in shots:
        parts += [
            f"camera {shot['x']} {shot['y']} {shot['z']} {shot['yaw']} {shot['pitch']} {shot['fov']}",
            "wait 10f",
            f"screenshot {shot['name']}",
        ]
    parts.append("quit")
    command = [kjk]
    if profile:
        command += ["--profile", str(profile.resolve())]
    command += ["view", "k1", model]
    if clip:
        command += ["--clip", clip]
    command += ["--headless", "--mute", "--no-splash", "--size", size, "--lighting", lighting, "--cmds", "; ".join(parts)]
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    try:
        process = subprocess.run(command, cwd=REPO, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    finally:
        for target in staged:
            target.unlink(missing_ok=True)
    log = re.sub(r"\x1b\[[0-9;]*m", "", process.stdout + process.stderr)
    (out / f"{name}.log").write_text(log, encoding="utf-8")
    run_dir = run_dir_from(log)
    copied = []
    for shot in shots:
        source = run_dir / f"{shot['name']}.png" if run_dir else None
        if source and source.exists():
            shutil.copy2(source, out / source.name)
            copied.append(source.name)
    return {
        "tool": "kjk view",
        "model": model,
        "files": [str(Path(f).resolve()) for f in files or []],
        "clip": clip,
        "clip_time_s": hold if clip else None,
        "rig": rig if frame is None else "fitted to the pose",
        "pose_box": frame,
        "lighting": lighting,
        "size": size,
        "command": command,
        "game_copy": str(game_copy) if game_copy else None,
        "run": str(run_dir) if run_dir else None,
        "exit_code": process.returncode,
        "seconds": round(time.time() - started, 1),
        "pictures": [dict(s, file=f"{s['name']}.png", present=f"{s['name']}.png" in copied) for s in shots],
    }


def shoot(args) -> int:
    out = Path(args.out)
    entry = view(
        model=args.model,
        rig=args.rig,
        out=out,
        name=args.name,
        clip=args.clip,
        hold=args.hold,
        files=args.files,
        profile=args.profile,
        game_copy=Path(args.game_copy) if args.game_copy else None,
        size=args.size,
        lighting=args.lighting,
        kjk=args.kjk,
    )
    manifest_path = out / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8")) if manifest_path.exists() else {"sets": {}}
    manifest["sets"][args.name] = entry
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    present = sum(p["present"] for p in entry["pictures"])
    print(f"{args.name}: {present} of {len(entry['pictures'])} pictures in {out} (exit {entry['exit_code']})")
    return 0 if present == len(entry["pictures"]) and entry["exit_code"] == 0 else 1


def compare(args) -> int:
    a_dir, b_dir = Path(args.a), Path(args.b)
    rows = []
    for a_path in sorted(a_dir.glob("*.png")):
        b_path = b_dir / a_path.name
        if not b_path.exists():
            rows.append({"picture": a_path.name, "missing": True})
            continue
        a = np.asarray(Image.open(a_path).convert("RGB")).astype(np.int16)
        b = np.asarray(Image.open(b_path).convert("RGB")).astype(np.int16)
        diff = np.abs(a - b).max(axis=2)
        rows.append(
            {
                "picture": a_path.name,
                "differing": int((diff > 0).sum()),
                "over_8": int((diff > 8).sum()),
                "max": int(diff.max()),
                "mean": round(float(diff.mean()), 5),
            }
        )
        if args.sheet_dir and diff.max() > 0:
            sheet = Path(args.sheet_dir)
            sheet.mkdir(parents=True, exist_ok=True)
            dim = (a // 3).astype(np.uint8)
            mark = dim.copy()
            mark[diff > 0] = [255, 0, 0]
            both = np.concatenate([a.astype(np.uint8), b.astype(np.uint8), mark], axis=1)
            Image.fromarray(both).save(sheet / a_path.name)
    for row in rows:
        print(json.dumps(row))
    if args.json:
        Path(args.json).write_text(json.dumps(rows, indent=2), encoding="utf-8")
    return 0


def sheet(args) -> int:
    pictures = [Image.open(p).convert("RGB") for p in sorted(Path(args.folder).glob(args.pattern))]
    if not pictures:
        print("no pictures", file=sys.stderr)
        return 1
    width = args.width
    scaled = [p.resize((width, round(p.height * width / p.width))) for p in pictures]
    columns = min(args.columns, len(scaled))
    rows = math.ceil(len(scaled) / columns)
    height = scaled[0].height
    out = Image.new("RGB", (columns * width, rows * height))
    for place, picture in enumerate(scaled):
        out.paste(picture, ((place % columns) * width, (place // columns) * height))
    out.save(args.out)
    print(f"{args.out}: {len(scaled)} pictures")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="action", required=True)
    s = sub.add_parser("shoot")
    s.add_argument("--game-copy", help="a linked copy of the game; required with --files")
    s.add_argument("--profile", type=Path, help="kjk mod profile for the model")
    s.add_argument("--model", required=True)
    s.add_argument("--rig", choices=sorted(RIGS), required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--files", nargs="*", help="files to put in the game copy's override for this run")
    s.add_argument("--clip")
    s.add_argument("--hold", type=float, default=0.3)
    s.add_argument("--name", default="rest")
    s.add_argument("--size", default="1920x1080")
    s.add_argument("--lighting", default="enhanced")
    s.add_argument("--kjk", default=str(REPO / "target" / "release" / "kjk.exe"))
    c = sub.add_parser("compare")
    c.add_argument("a")
    c.add_argument("b")
    c.add_argument("--json")
    c.add_argument("--sheet-dir", help="write each differing pair beside a map of where they differ")
    t = sub.add_parser("sheet")
    t.add_argument("folder")
    t.add_argument("out")
    t.add_argument("--pattern", default="*.png")
    t.add_argument("--columns", type=int, default=4)
    t.add_argument("--width", type=int, default=480)
    args = parser.parse_args()
    return {"shoot": shoot, "compare": compare, "sheet": sheet}[args.action](args)


if __name__ == "__main__":
    sys.exit(main())
