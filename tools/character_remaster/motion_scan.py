"""Find the frames of a character's clips where the shoulders, elbows, hips and knees bend the most.

A KOTOR character model gets its clips from a chain of supermodels. A clip's
name resolves to the nearest model in the chain that has it, as the game does.
The scan samples every clip 30 times a second. For each sample it measures how
far each joint has turned from the body's rest pose, which is the pose the skin
was bound in. A joint that has no key in a clip stays at rest.

The pose list for step 0.4 holds 12 poses.
- Six named kinds come first: a walk, a run, a kneeling or sitting pose, a
  Force power, a death and a line of dialogue. For each kind the scan takes the
  frame where the joints bend the most among that kind's clips.
- One slot is for a lightsaber swing from Jedi Academy's moves. JA's moves are
  not KOTOR clips, so `pictures.py` takes that pose in a game area instead.
- The last five slots go to the frames with the largest single bend of a
  shoulder, an elbow, a hip and a knee, and then to the frames with the largest
  total bend. No clip is used twice.

Usage:
    python motion_scan.py --body original/p_bastilabb.mdl --chain original/s_female03.mdl supermodels/s_female02.mdl ...
        [--json poses.json] [--top 20]
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import mdl  # noqa: E402

JOINTS = {
    "shoulder": ["rbicep_g", "lbicep_g"],
    "elbow": ["rforearm_g", "lforearm_g"],
    "hip": ["rthigh_g", "lthigh_g"],
    "knee": ["rshin_g", "lshin_g"],
}

KINDS = {
    "walk": ["walk"],
    "run": ["run"],
    "kneel or sit": ["kneel", "sitdown", "meditate", "standup"],
    "Force power": ["castout1", "castoutlp1", "castout2", "castoutlp2", "castout3", "castoutlp3", "choke", "whirlwind", "throwsab", "throwsablp"],
    "death": ["die", "die1", "dead", "dead1"],
    "dialogue": ["tlknorm", "tlkforce", "tlkplead", "tlksad", "tlklaugh", "persuade", "talk"],
}

# Clips that hold no character pose worth a picture, or that hold one frame only.
SKIP = {"dead3", "paralyzed", "die3"}

SAMPLES_PER_SECOND = 30
TOTAL_SLOTS = 12
JA_SLOTS = 1


def slerp(a: tuple, b: tuple, t: float) -> tuple:
    dot = sum(x * y for x, y in zip(a, b))
    if dot < 0:
        b = tuple(-c for c in b)
        dot = -dot
    if dot > 0.9995:
        out = tuple(x + (y - x) * t for x, y in zip(a, b))
    else:
        theta = math.acos(min(1.0, dot))
        s = math.sin(theta)
        wa = math.sin((1 - t) * theta) / s
        wb = math.sin(t * theta) / s
        out = tuple(wa * x + wb * y for x, y in zip(a, b))
    n = math.sqrt(sum(c * c for c in out)) or 1.0
    return tuple(c / n for c in out)


def orientation_at(rows: list, time: float) -> tuple:
    """The (w, x, y, z) rotation of an orientation track at a time."""

    def wxyz(row):
        x, y, z, w = row[1:5]
        return (w, x, y, z)

    if time <= rows[0][0]:
        return wxyz(rows[0])
    for before, after in zip(rows, rows[1:]):
        if before[0] <= time <= after[0]:
            span = after[0] - before[0]
            t = 0.0 if span <= 0 else (time - before[0]) / span
            return slerp(wxyz(before), wxyz(after), t)
    return wxyz(rows[-1])


def position_at(rows: list, time: float) -> tuple:
    """The (x, y, z) of a position track at a time, from its keys' first three values."""
    if time <= rows[0][0]:
        return tuple(rows[0][1:4])
    for before, after in zip(rows, rows[1:]):
        if before[0] <= time <= after[0]:
            span = after[0] - before[0]
            t = 0.0 if span <= 0 else (time - before[0]) / span
            return tuple(a + (b - a) * t for a, b in zip(before[1:4], after[1:4]))
    return tuple(rows[-1][1:4])


def pose_points(body: mdl.Model, animation: mdl.Animation, time: float) -> dict[str, tuple]:
    """Where each node of the body is at a time of a clip, in the model's space.

    A node with an orientation track takes the track's rotation, because
    orientation keys hold the local rotation itself. A position key is an
    offset, so the node's place is its rest position plus the model's
    animation scale times the key. kjk and reone read the keys this way.
    """
    scale = body.animation_scale or 1.0
    tracks = {node.name.lower(): node.controllers for node in animation.nodes}
    world: dict[str, tuple[tuple, tuple]] = {}
    points = {}
    for node in body.nodes:
        key = node.name.lower()
        controllers = tracks.get(key, {})
        orientation_rows = controllers.get(mdl.CTRL_ORIENTATION)
        position_rows = controllers.get(mdl.CTRL_POSITION)
        local_q = orientation_at(orientation_rows, time) if orientation_rows else node.rest_orientation
        local_p = node.rest_position
        if position_rows:
            offset = position_at(position_rows, time)
            local_p = tuple(r + scale * o for r, o in zip(local_p, offset))
        parent = world.get(node.parent.lower()) if node.parent else None
        if parent is None:
            q, p = local_q, local_p
        else:
            pq, pp = parent
            q = mdl.quat_mul(pq, local_q)
            turned = mdl.quat_rotate(pq, local_p)
            p = tuple(a + b for a, b in zip(pp, turned))
        world[key] = (q, p)
        points[node.name] = p
    return points


# The bones that the skin follows, from the pelvis out to the toes, the neck and
# the hands. The root and the hooks are left out, because they do not move with
# the body. The root stays on the floor while she leaps, for example.
FRAME_BONES = {
    "pelvis_g", "torso_g", "torsoupr_g", "necklwr_g", "neck_g", "head_g",
    "rcollar_g", "rbicep_g", "rforearm_g", "rhand_g", "lcollar_g", "lbicep_g", "lforearm_g", "lhand_g",
    "rthigh_g", "rshin_g", "rfoot_g", "rfoott_g", "lthigh_g", "lshin_g", "lfoot_g", "lfoott_g",
}


def pose_frame(body: mdl.Model, animation: mdl.Animation, time: float) -> dict:
    """The box the body's bones fill in a pose: its centre and its half-size, in metres."""
    points = [p for name, p in pose_points(body, animation, time).items() if name.lower() in FRAME_BONES]
    low = [min(p[i] for p in points) for i in range(3)]
    high = [max(p[i] for p in points) for i in range(3)]
    return {
        "centre": [round((a + b) / 2, 4) for a, b in zip(low, high)],
        "half_size": [round((b - a) / 2, 4) for a, b in zip(low, high)],
    }


def resolve_clips(chain: list[mdl.Model]) -> dict[str, tuple[str, mdl.Animation]]:
    clips: dict[str, tuple[str, mdl.Animation]] = {}
    for model in chain:
        for animation in model.animations:
            clips.setdefault(animation.name.lower(), (model.name, animation))
    return clips


def scan(body: mdl.Model, chain: list[mdl.Model]) -> list[dict]:
    rest = {node.name.lower(): node.rest_orientation for node in body.nodes}
    missing = [name for names in JOINTS.values() for name in names if name not in rest]
    if missing:
        raise SystemExit(f"the body has no node named {', '.join(missing)}")
    frames = []
    for clip, (source, animation) in sorted(resolve_clips(chain).items()):
        if clip in SKIP:
            continue
        tracks = {}
        for node in animation.nodes:
            rows = node.controllers.get(mdl.CTRL_ORIENTATION)
            if rows:
                tracks[node.name.lower()] = rows
        # The viewer plays a clip in a loop, so a time equal to the clip's
        # length shows its first frame. The last sample therefore stays 10 ms
        # short of the end.
        steps = max(1, round(animation.length * SAMPLES_PER_SECOND))
        last = max(0.0, animation.length - 0.01)
        for step in range(steps + 1):
            time = min(last, step / SAMPLES_PER_SECOND)
            bends = {}
            for group, names in JOINTS.items():
                worst = (0.0, names[0])
                for name in names:
                    turned = tracks.get(name)
                    angle = mdl.quat_angle_deg(orientation_at(turned, time), rest[name]) if turned else 0.0
                    if angle > worst[0]:
                        worst = (angle, name)
                bends[group] = {"degrees": round(worst[0], 2), "node": worst[1]}
            frames.append(
                {
                    "clip": clip,
                    "from": source,
                    "length_s": round(animation.length, 4),
                    "time_s": round(time, 4),
                    "bends": bends,
                    "total": round(sum(b["degrees"] for b in bends.values()), 2),
                }
            )
    return frames


def choose(frames: list[dict]) -> list[dict]:
    chosen: list[dict] = []
    used: set[str] = set()

    def take(frame: dict, reason: str) -> None:
        chosen.append(dict(frame, reason=reason))
        used.add(frame["clip"])

    for kind, clips in KINDS.items():
        pool = [f for f in frames if f["clip"] in clips and f["clip"] not in used]
        if pool:
            take(max(pool, key=lambda f: f["total"]), f"the {kind} with the most bend")
    for group in JOINTS:
        pool = [f for f in frames if f["clip"] not in used]
        if pool and len(chosen) < TOTAL_SLOTS - JA_SLOTS:
            take(max(pool, key=lambda f: f["bends"][group]["degrees"]), f"the largest {group} bend")
    while len(chosen) < TOTAL_SLOTS - JA_SLOTS:
        pool = [f for f in frames if f["clip"] not in used]
        if not pool:
            break
        take(max(pool, key=lambda f: f["total"]), "the largest total bend")
    return chosen


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--body", required=True, help="the body model whose rest pose the bends are measured from")
    parser.add_argument("--chain", nargs="+", required=True, help="the supermodel chain, nearest first")
    parser.add_argument("--json", help="write the chosen poses and the scan's top frames here")
    parser.add_argument("--top", type=int, default=15, help="how many of the most bent frames to list")
    args = parser.parse_args()
    body = mdl.load(args.body)
    chain = [mdl.load(path) for path in args.chain]
    frames = scan(body, chain)
    chosen = choose(frames)
    clips = resolve_clips(chain)
    rest = pose_frame(body, mdl.Animation("rest", 0.0, 0.0, "", [], []), 0.0)
    print(f"{len(frames)} frames scanned in {len({f['clip'] for f in frames})} clips")
    print(f"       rest            centre {rest['centre']}  half size {rest['half_size']}")
    for pose in chosen:
        pose["frame"] = pose_frame(body, clips[pose["clip"]][1], pose["time_s"])
        b = pose["bends"]
        print(
            f"{pose['clip']:>11} at {pose['time_s']:6.3f} s  shoulder {b['shoulder']['degrees']:6.1f}  elbow {b['elbow']['degrees']:6.1f}"
            f"  hip {b['hip']['degrees']:6.1f}  knee {b['knee']['degrees']:6.1f}  ({pose['reason']}, from {pose['from']})"
        )
        print(f"{'':>24}centre {pose['frame']['centre']}  half size {pose['frame']['half_size']}")
    if args.json:
        best = {}
        for frame in frames:
            if frame["clip"] not in best or frame["total"] > best[frame["clip"]]["total"]:
                best[frame["clip"]] = frame
        top = sorted(best.values(), key=lambda f: -f["total"])[: args.top]
        Path(args.json).write_text(
            json.dumps({"body": str(args.body), "chain": [str(p) for p in args.chain], "poses": chosen, "top_clips": top}, indent=2),
            encoding="utf-8",
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
