"""Take the fixed set of pictures of a character with kjk, without a window.

Every set uses the same area, the same place, the same cameras and the same
moment of the idle animation, so pictures taken before and after a change can
be compared. kjk runs with --headless every time.

Sets:
- `turntable`: the full body from 8 directions, 45 degrees apart, with the
  camera at chest height.
- `closeups`: the head and shoulders from 8 directions.
- `classic`: the turntable under Classic lighting.
- `torso`: the torso and arms from 8 directions, from 1.6 metres, for detail
  such as the bumps of a normal map.
- `motion`: 12 poses where the shoulders, elbows, hips and knees bend the
  most, each from the front left and the back right. `motion_scan.py` picks
  11 of them from KOTOR's clips. kjk has no command that plays a named clip
  on a character in an area, so these 11 are taken in kjk's model viewer.
  The viewer shows the body alone, without the head. The 12th pose is a
  lightsaber swing from Jedi Academy's moves. Only a game area plays those, so
  it is taken in the area: the player swings once by scripted input, and the
  world is held at a fixed tick of the simulation.
- `single`: one camera given with --camera X,Y,Z,PITCH,YAW,FOV.

The cameras are placed around the character's soles (--at) and turn with the
character's facing. Photo mode shows each shot. Photo mode hides the
interface and stops the world. `anim` holds the clock first, so each shot
shows the same moment.

Usage:
    python pictures.py --set turntable --out pictures/before/turntable
    python pictures.py --set closeups --profile work/profiles/roundtrip.toml --out ...
    python pictures.py --set motion --poses work/motion_scan.json --out pictures/before/motion
        [--game-copy gamecopy/swkotor --files new.mdl new.mdx ...]

The output folder gets the PNG files, kjk's log and manifest.json. The
manifest records the commit, the command, and the camera, clip and time of
each picture.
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

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
sys.path.insert(0, str(HERE))

import view_pictures  # noqa: E402

# The motion set's views: the front left and the back right.
MOTION_ANGLES = (45.0, 225.0)

# The lightsaber swing from Jedi Academy's moves. The player holds still for
# 6 seconds, presses attack for a quarter of a second, and holds still again.
# The simulation steps 125 times a second, so the press lands on tick 750.
# Tick 820 is the strike, where she lunges lowest with the blade down.
SWING_MOVES = "6s yaw 0; 250ms attack yaw 0; 6s yaw 0"
SWING_TICK = 820

# The area this plan uses (step 0.4): the hall of Ahto West on Manaan, which
# is lit evenly from above. These are Bastila's soles and facing there. The
# spot has at least 4 m of open floor on every side. Walk mode is not used,
# because it runs no scripts and so never makes the jump that --at queues.
DEFAULT_STAGE = "manm26ab"
DEFAULT_AT = (-87.82, 28.05, 56.38, 0.0)

# Display options every run sets, so that the pictures do not depend on the
# settings of the machine that takes them. Normal maps and the PBR specular
# light are drawn only when the PBR option is on, and the options screen can
# turn it off (step 0.5 found it off on the owner's machine).
FIXED_ENV = {"KJK_PBR": "1"}

# Heights above the soles, in metres, measured from p_bastilabb's rest pose.
CHEST = 1.30
BODY_AIM = 0.88
EYES = 1.58
HEAD_AIM = 1.50

RIGS = {
    # distance, camera height, aim height, vertical field of view
    "turntable": (3.4, CHEST, BODY_AIM, 40.0),
    "classic": (3.4, CHEST, BODY_AIM, 40.0),
    "closeups": (0.85, EYES, HEAD_AIM, 35.0),
    # The torso and arms from 1.6 m, for detail such as a normal map's bumps.
    "torso": (1.6, 1.25, 1.05, 40.0),
    # The swing: closer than the turntable and aimed lower, because she
    # lunges with her knees bent.
    "swing": (2.8, 1.1, 0.7, 40.0),
}


def cameras(rig: str, at: tuple[float, float, float, float], angles=view_pictures.ALL_ANGLES, prefix: str | None = None) -> list[dict]:
    """The cameras of a rig around soles at (x, y, z, facing in degrees)."""
    distance, height, aim, fov = RIGS[rig]
    x, y, z, facing = at
    # Photo mode's pitch is positive downward.
    pitch = math.degrees(math.atan2(height - aim, distance))
    shots = []
    for around in angles:  # 0 is in front of the character, 90 at her left
        bearing = math.radians(facing + around)
        cx = x + distance * math.cos(bearing)
        cy = y + distance * math.sin(bearing)
        yaw = (facing + around + 180.0) % 360.0
        shots.append(
            {
                "name": f"{prefix or rig}-{int(around):03d}",
                "around_deg": around,
                "x": round(cx, 4),
                "y": round(cy, 4),
                "z": round(z + height, 4),
                "pitch": round(pitch, 3),
                "yaw": round(yaw, 3),
                "fov": fov,
            }
        )
    return shots


def photo_shots(shots: list[dict], settle: str) -> list[str]:
    """Each shot in photo mode. A second `ui photo on` is ignored while photo
    mode is on, so each shot turns it off first. The hint in the corner fades
    after about 3.5 seconds, so `settle` must be longer than that."""
    parts = []
    for shot in shots:
        parts += [
            "ui photo off",
            "wait 2f",
            f"ui photo on {shot['x']} {shot['y']} {shot['z']} {shot['pitch']} {shot['yaw']} {shot['fov']}",
            f"wait {settle}",
            f"screenshot {shot['name']}",
        ]
    return parts + ["ui photo off", "quit"]


def idle_script(shots: list[dict], hold: float, settle: str) -> str:
    """Wait for the area and its fade-in from black, hold the clock, then each shot."""
    return "; ".join(["wait world", "wait 3s", f"anim {hold}"] + photo_shots(shots, settle))


def swing_script(shots: list[dict], tick: int, settle: str) -> str:
    """Wait for the area, hold the world at the swing's tick, then each shot."""
    return "; ".join(["wait world", "wait 3s", f"tick {tick}", "wait 10f"] + photo_shots(shots, settle))


def git_commit() -> str:
    try:
        sha = subprocess.run(["git", "-C", str(REPO), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
        dirty = subprocess.run(["git", "-C", str(REPO), "status", "--porcelain", "--", "crates"], capture_output=True, text=True).stdout.strip()
        return sha + ("-dirty" if dirty else "")
    except OSError:
        return "unknown"


def play(args, at, lighting: str, commands: str, out: Path, shots: list[dict], extra: list[str] = ()) -> dict:
    """One `kjk play` run in the area. Returns the run's manifest entry."""
    command = [args.kjk]
    if args.profile:
        command += ["--profile", str(Path(args.profile).resolve())]
    command += [
        "play",
        "--stage", args.stage,
        # One word, so that a negative X is not read as a flag.
        "--at=" + ",".join(str(v) for v in at),
        "--body", args.body,
        "--head", args.head,
        *extra,
        "--headless",
        "--mute",
        "--no-splash",
        "--size", args.size,
        "--lighting", lighting,
        "--cmds", commands,
    ]
    env = dict(os.environ)
    overrides = dict(FIXED_ENV)
    for pair in args.env:
        name, value = pair.split("=", 1)
        overrides[name] = value
    env.update(overrides)
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    process = subprocess.run(command, cwd=REPO, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env)
    log = re.sub(r"\x1b\[[0-9;]*m", "", process.stdout + process.stderr)
    log_name = f"{shots[0]['name'].rsplit('-', 1)[0]}.log" if shots else "kjk.log"
    (out / log_name).write_text(log, encoding="utf-8")
    run_dir = view_pictures.run_dir_from(log)
    copied = []
    if run_dir and run_dir.is_dir():
        for shot in shots:
            source = run_dir / f"{shot['name']}.png"
            if source.exists():
                shutil.copy2(source, out / source.name)
                copied.append(source.name)
    return {
        "tool": "kjk play",
        "command": command,
        "profile": args.profile,
        "stage": args.stage,
        "at": at,
        "body": args.body,
        "head": args.head,
        "lighting": lighting,
        "environment": overrides,
        "size": args.size,
        "run": str(run_dir) if run_dir else None,
        "exit_code": process.returncode,
        "seconds": round(time.time() - started, 1),
        "pictures": [dict(shot, file=f"{shot['name']}.png", present=f"{shot['name']}.png" in copied) for shot in shots],
    }


def motion(args, at, out: Path) -> list[dict]:
    """The motion set: 11 clip poses in the model viewer and the JA swing in the area."""
    poses = json.loads(Path(args.poses).read_text(encoding="utf-8"))["poses"]
    entries = []
    for number, pose in enumerate(poses, start=1):
        name = f"motion-{number:02d}-{pose['clip']}"
        entry = view_pictures.view(
            model=args.body,
            rig="body",
            out=out,
            name=name,
            clip=pose["clip"],
            hold=pose["time_s"],
            angles=MOTION_ANGLES,
            frame=pose["frame"],
            files=args.files,
            game_copy=Path(args.game_copy) if args.game_copy else None,
            size=args.size,
            lighting="enhanced",
            kjk=args.kjk,
        )
        entry.update(pose=name, reason=pose["reason"], bends=pose["bends"], clip_from=pose["from"])
        entries.append(entry)
        print(f"{name}: {sum(p['present'] for p in entry['pictures'])} of {len(entry['pictures'])} pictures")
    number = len(poses) + 1
    name = f"motion-{number:02d}-ja-swing"
    shots = cameras("swing", at, MOTION_ANGLES, prefix=name)
    entry = play(
        args, at, "enhanced", swing_script(shots, SWING_TICK, args.settle), out, shots,
        extra=["--class", "jedi", "--moves", SWING_MOVES],
    )
    entry.update(
        pose=name,
        reason="a lightsaber swing from Jedi Academy's moves",
        clip="the swing that the attack button starts, retargeted from Jedi Academy",
        moves=SWING_MOVES,
        tick=SWING_TICK,
        clip_time_s=round((SWING_TICK - 750) / 125, 3),
    )
    entries.append(entry)
    print(f"{name}: {sum(p['present'] for p in entry['pictures'])} of {len(entry['pictures'])} pictures")
    return entries


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--set", required=True, choices=["turntable", "closeups", "classic", "torso", "motion", "single"])
    parser.add_argument("--out", required=True)
    parser.add_argument("--kjk", default=str(REPO / "target" / "release" / "kjk.exe"))
    parser.add_argument("--profile", help="the profile that holds the mod under test, for the runs in the area")
    parser.add_argument("--game-copy", help="motion: a linked copy of the game, whose override takes --files for the viewer's runs")
    parser.add_argument("--files", nargs="*", help="motion: model files to test in the viewer's runs")
    parser.add_argument("--poses", default=str(REPO / "context" / "bastila-next-gen" / "work" / "motion_scan.json"))
    parser.add_argument("--stage", default=DEFAULT_STAGE)
    parser.add_argument("--at", default=",".join(str(v) for v in DEFAULT_AT), help="soles X,Y,Z,FACING")
    parser.add_argument("--body", default="p_bastilabb")
    parser.add_argument("--head", default="p_bastilah")
    parser.add_argument("--size", default="1920x1080")
    parser.add_argument("--hold", type=float, default=5.0, help="the second of the idle clip every shot shows")
    parser.add_argument("--settle", default="4s", help="how long each shot waits before its picture")
    parser.add_argument("--camera", help="single: X,Y,Z,PITCH,YAW,FOV")
    parser.add_argument("--env", action="append", default=[], help="NAME=VALUE for kjk's environment")
    args = parser.parse_args()

    at = tuple(float(v) for v in args.at.split(","))
    if len(at) == 3:
        at = (*at, 0.0)
    out = Path(args.out)
    if args.set == "motion":
        entries = motion(args, at, out)
    else:
        if args.set == "single":
            x, y, z, pitch, yaw, fov = (float(v) for v in args.camera.split(","))
            shots = [{"name": "single", "x": x, "y": y, "z": z, "pitch": pitch, "yaw": yaw, "fov": fov}]
        else:
            shots = cameras(args.set, at)
        lighting = "classic" if args.set == "classic" else "enhanced"
        entry = play(args, at, lighting, idle_script(shots, args.hold, args.settle), out, shots)
        entry.update(clip="the idle the character stands in", clip_time_s=args.hold)
        entries = [entry]
    manifest = {"set": args.set, "commit": git_commit(), "runs": entries}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    pictures = [p for e in entries for p in e["pictures"]]
    missing = [p["name"] for p in pictures if not p["present"]]
    failed = [e["exit_code"] for e in entries if e["exit_code"] != 0]
    print(f"{args.set}: {len(pictures) - len(missing)} of {len(pictures)} pictures in {out}")
    if missing:
        print("missing: " + ", ".join(missing), file=sys.stderr)
    return 1 if missing or failed else 0


if __name__ == "__main__":
    sys.exit(main())
