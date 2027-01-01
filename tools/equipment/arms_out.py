"""The poses of the test clips as the game draws them, with the turn of the upper arms in thick clothes.

`played` gives the poses that `check.py` looks at. They come from `posedump.exe` in `pose_play`, which plays each clip as the game
does and corrects the feet and the arms with the program of the game (`body_motion`). `pose_play/engine.json` names the commit that
it was built from. `docs/EQUIPMENT-BUILD.md` says how it is built. The steps that make the shape of a garment (`build.py`, `bind.py`
and `light.py`) read the poses of `clips.motion`. On a body with helper bones these are the same, because `new_body.py` gives both
folders the same program. They have no commit in their name, so a new program alone does not renew them.

The turn works as in `crates/character_gen/src/arms_out.rs`.

An outfit says by how many degrees the upper arms go outward while it is worn (`arms_out` in its file, see `parts.py`).
`poses` gives the poses of the clips with this turn. The rule and its limits are described in the Rust file. A change
there needs the same change here.

    python arms_out.py                    compares the bones with those of the Rust program, for both bodies and every clip
"""
from __future__ import annotations

import copy
import zlib
from functools import lru_cache

import numpy as np

HANGS_DEG, RAISED_DEG = 30.0, 60.0
HANDS_ON_ONE_M, HANDS_APART_M = 0.33, 0.45
# A body that dies gives the turn up within this time in seconds (`GOES_OVER_S` in `crates/game/src/arms_out.rs`). In the second clip it is dead
# from the start.
GOES_OVER_S, DIES, DEAD = 0.2, "die", "BOTH_FALLDEATH1LAND"
CHEST, ARMS = "torsoupr_g", (("lbicep_g", "lforearm_g", "lhand_g", 1.0), ("rbicep_g", "rforearm_g", "rhand_g", -1.0))


def share(x, a, b):
    """How far `x` is on its way from `a` to `b`, from 0 to 1, with a soft start and a soft end."""
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def turn_about(axis, angle):
    """Rotations about unit axes by angles in radians: ... x 3 x 3."""
    x, y, z = np.moveaxis(axis, -1, 0)
    o = np.zeros_like(x)
    k = np.stack([np.stack([o, -z, y], -1), np.stack([z, o, -x], -1), np.stack([-y, x, o], -1)], -2)
    s, c = np.sin(angle)[..., None, None], np.cos(angle)[..., None, None]
    return np.eye(3) + s * k + (1 - c) * (k @ k)


def about(turn, centre):
    """The 4x4 matrices that turn about a point."""
    out = np.tile(np.eye(4), (len(turn), 1, 1))
    out[:, :3, :3] = turn
    out[:, :3, 3] = centre - np.einsum("pij,pj->pi", turn, centre)
    return out


def degrees_of(names, rest, world, degrees):
    """How far each arm is turned in each pose, in degrees: poses x 2. `world` is poses x bones x 4 x 4 in the axes of the game."""
    at = {n.lower(): i for i, n in enumerate(names)}
    place = lambda n: world[:, at[n], :3, 3]
    down = world[:, at[CHEST], :3, :3] @ (rest[at[CHEST]][:3, :3].T @ np.array([0.0, 0, -1]))
    apart = share(np.linalg.norm(place("lhand_g") - place("rhand_g"), axis=1), HANDS_ON_ONE_M, HANDS_APART_M)
    out = []
    for upper, fore, _, _ in ARMS:
        way = place(fore) - place(upper)
        raised = np.degrees(np.arctan2(np.linalg.norm(np.cross(way, down), axis=1), (way * down).sum(1)))
        out.append(degrees * (1 - share(raised, HANGS_DEG, RAISED_DEG)) * apart)
    return np.stack(out, 1)


def changes(names, parent, rest, world, degrees, free=(1.0, 1.0), keeps=(0.0, 0.0)):
    """What the turn adds to the movement of each bone: poses x bones x 4 x 4 in the axes of the game."""
    at = {n.lower(): i for i, n in enumerate(names)}
    front = world[:, at[CHEST], :3, :3] @ (rest[at[CHEST]][:3, :3].T @ np.array([0.0, 1, 0]))
    angles = np.radians(degrees_of(names, rest, world, degrees) * np.asarray(free))
    out = np.tile(np.eye(4), (*world.shape[:2], 1, 1))

    def below(bone):
        found = {bone}
        for i in range(len(names)):
            if parent[i] in found:
                found.add(i)
        return sorted(found)

    for k, (upper, _, hand, side) in enumerate(ARMS):
        whole = about(turn_about(front, side * angles[:, k]), world[:, at[upper], :3, 3])
        out[:, below(at[upper])] = whole[:, None]
        if keeps[k]:
            wrist = np.einsum("pij,pj->pi", whole, world[:, at[hand], :, 3])[:, :3]
            out[:, below(at[hand])] = (about(turn_about(front, -side * angles[:, k] * keeps[k]), wrist) @ whole)[:, None]
    return out


def turned(m, degrees, free=(1.0, 1.0), keeps=(0.0, 0.0)):
    """The poses `m` (`motion.Motion`) with the turn. Without a number they stay as they are."""
    if not degrees:
        return m
    add = changes(m.names, m.parent, m.rest, m.world, degrees, free, keeps)
    m = copy.copy(m)
    m.world = add @ m.world
    m.move = np.concatenate([(add[:, :, :3, :3] @ m.move[..., :3]), (add[:, :, :3, :3] @ m.move[..., 3:]) + add[:, :, :3, 3:]], -1)
    return m


def alive(poses):
    """How much of the turn each pose keeps, because a dead body has none: poses x 1."""
    out = np.ones((len(poses), 1))
    for i, pose in enumerate(poses):
        clip, at = pose.split(":")[-1].split("@")
        if clip in (DIES, DEAD):
            out[i] = 0 if clip == DEAD else share(1 - float(at) / GOES_OVER_S, 0, 1)
    return out


@lru_cache(maxsize=2)
def played(side: str):
    """The poses of all clips as the game draws them. They are read once and kept, with the commit of the program in the name of their folder."""
    import clips
    import motion as mo
    import posed
    from common import EQ, GENDER, core, read_json

    kit, specs = EQ / "pose_play", [p for _, p in clips.frames(side)]
    commit, old = read_json(kit / "engine.json")["commit"], (mo.CACHE, posed.CLIPS, posed.KIT)
    mo.CACHE = core.OUTFITS / f"cache/play_{zlib.crc32(repr(specs).encode()):08x}_{commit[:9]}"
    posed.CLIPS, posed.KIT = {GENDER[side]: tuple(specs)}, kit
    try:
        return mo.Motion(GENDER[side])
    finally:
        mo.CACHE, posed.CLIPS, posed.KIT = old


@lru_cache(maxsize=4)
def motion(side: str, degrees: float = 0.0):
    """The poses of all clips for a garment of this side that asks for `degrees`."""
    m = played(side)
    return turned(m, degrees, alive(m.poses))


def poses(name: str):
    """The poses of all clips for the outfit `name`."""
    import parts

    o = parts.load(name)
    return motion(o["side"], float(o.get("arms_out", 0)))


def quaternion(turn):
    """Rotations as quaternions (x, y, z, w): ... x 4."""
    from scipy.spatial.transform import Rotation

    return Rotation.from_matrix(turn.reshape(-1, 3, 3)).as_quat().reshape(*turn.shape[:-2], 4)


def rust(m, some, degrees, free, keeps):
    """The bones of the poses `some` from the Rust program: their places and their rotations as quaternions."""
    import json
    import subprocess

    from common import REPO

    world, up = m.world[some], np.asarray(m.parent)
    local = np.where((up >= 0)[None, :, None, None], np.linalg.inv(world[:, np.maximum(up, 0)]) @ world, world)
    told = lambda x: [[p, q] for p, q in zip(x[..., :3, 3].tolist(), quaternion(x[..., :3, :3]).tolist())]
    nodes = [{"name": n, "parent": int(u) if u >= 0 else None, "place": p, "rotation": q} for n, u, (p, q) in zip(m.names, up, told(m.rest))]
    asked = {"degrees": degrees, "free": free, "keeps_way": keeps, "nodes": nodes, "poses": [told(x) for x in local]}
    ran = subprocess.run(["cargo", "run", "-q", "-p", "character_gen", "--example", "arms_out"], cwd=REPO, input=json.dumps(asked), capture_output=True, text=True, encoding="utf-8")
    assert ran.returncode == 0, ran.stderr[-2000:]
    out = json.loads(ran.stdout)
    return np.array([[b[0] for b in p] for p in out]), np.array([[b[1] for b in p] for p in out])


def main() -> None:
    wrong = 0
    for side in "fm":
        m = played(side)
        some = np.arange(0, len(m.poses), max(1, len(m.poses) // 250))
        for degrees, free, keeps in ((4.0, (1.0, 1.0), (0.0, 0.0)), (6.0, (1.0, 0.4), (1.0, 0.3))):
            place, turn = rust(m, some, degrees, free, keeps)
            own = (changes(m.names, m.parent, m.rest, m.world[some], degrees, free, keeps) @ m.world[some])
            off = np.linalg.norm(own[..., :3, 3] - place, axis=-1) * 1e3
            way = np.degrees(2 * np.arcsin(np.clip(np.minimum(np.linalg.norm(quaternion(own[..., :3, :3]) - turn, axis=-1), np.linalg.norm(quaternion(own[..., :3, :3]) + turn, axis=-1)) / 2, 0, 1)))
            moved = np.linalg.norm(own[..., :3, 3] - m.world[some][..., :3, 3], axis=-1) * 1e3
            good = off.max() < 0.05 and way.max() < 0.02
            wrong += not good
            print(f"{side}, {degrees:.0f} degrees, {len(some)} poses: a bone moves up to {moved.max():.1f} mm; Python and Rust differ by at most {off.max():.4f} mm and {way.max():.4f} degrees", "" if good else "TOO MUCH")
    raise SystemExit(wrong)


if __name__ == "__main__":
    main()
