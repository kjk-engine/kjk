"""The places on the body where equipment is worn: belt left and right, back, chest, thighs, hands, head and face.

A slot is a small patch of points on the skin. The points move with every slider and every bone, so the slot does too. A
flat plane is laid through the patch and is then moved outward until no point of the patch lies above it. An object with
its back on that plane stays outside of every body.

The frame of a slot has its X to the side, its Y up and its Z away from the body.
"""
from __future__ import annotations

import json
from functools import lru_cache
from pathlib import Path

import numpy as np

import core as c
import motion as mo
import register

# For each slot: the size of its patch (across, up, down) in metres, and the usual distance between skin and object.
SLOTS = {
    "belt_left": ((0.06, 0.03, 0.14), 0.006), "belt_right": ((0.06, 0.03, 0.14), 0.006),
    "back": ((0.27, 0.12, 0.24), 0.008), "chest": ((0.05, 0.02, 0.03), 0.004),
    "thigh_left": ((0.05, 0.07, 0.09), 0.006), "thigh_right": ((0.05, 0.07, 0.09), 0.006),
    "hand_left": ((0.035, 0.02, 0.02), 0.002), "hand_right": ((0.035, 0.02, 0.02), 0.002),
    "head": ((0.12, 0.07, 0.07), 0.004), "face": ((0.09, 0.02, 0.025), 0.003),
}
ACROSS, DOWN = 5, 6
FOLDER = c.HERE / "slots"


def starts(gender: str) -> dict:
    """For each slot, a point inside the base body, the way outward from it, and the way up."""
    v = c.body(gender)["v"]
    j = register.our_joints(gender)
    up = np.array([0.0, 1.0, 0.0])
    out = {}
    hip = j["thigh_l"][1]
    for side, name in ((1, "left"), (-1, "right")):
        s = "l" if side > 0 else "r"
        thigh, knee = j[f"thigh_{s}"], j[f"shin_{s}"]
        # The belt sits above the hip joint. A little to the back, a raised thigh does not reach the object.
        out[f"belt_{name}"] = (np.array([side * 0.03, hip + 0.105, thigh[2]]), c.unit(np.array([side * 1.0, 0, -0.30])), up)
        along = c.unit(thigh - knee)
        out[f"thigh_{name}"] = (0.55 * thigh + 0.45 * knee, c.unit(np.array([side * 1.0, 0, 0.05])), along)
        hand, a, b = j[f"hand_{s}"], j[f"index1_{s}"], j[f"pinky1_{s}"]
        palm = c.unit(np.cross(a - hand, b - hand)) * side
        # The palm is the side that the thumb bends to.
        if palm @ (j[f"thumb3_{s}"] - 0.5 * (a + b)) < 0:
            palm = -palm
        out[f"hand_{name}"] = (0.35 * hand + 0.325 * a + 0.325 * b, palm, c.unit(a - b))
    neck = j["neck"]
    out["back"] = (np.array([0, neck[1] - 0.13, neck[2]]), np.array([0, 0, -1.0]), up)
    out["chest"] = (np.array([0, neck[1] - 0.10, neck[2]]), np.array([0, 0, 1.0]), up)
    mid = np.abs(v[:, 0]) < 0.006
    crown = v[np.argmax(np.where(mid, v[:, 1], -9))]
    nose = v[np.argmax(np.where(mid & (v[:, 1] > neck[1] + 0.04), v[:, 2], -9))]
    out["head"] = (crown - [0, 0.06, 0], up, np.array([0, 0, 1.0]))
    out["face"] = (nose + [0, 0.042, -0.05], np.array([0, 0, 1.0]), up)
    return out


def make(gender: str) -> dict:
    """Finds the patch of every slot on the base body: triangles of our body and the shares of their corners."""
    import trimesh

    b = c.body(gender)
    mesh = trimesh.Trimesh(b["v"], b["f"], process=False)
    table = {}
    for name, (p, way, up) in starts(gender).items():
        (wide, above, below), gap = SLOTS[name]
        side = c.unit(np.cross(up, way))
        up = c.unit(np.cross(way, side))
        a = np.linspace(-wide / 2, wide / 2, ACROSS)
        d = np.linspace(above, -below, DOWN)
        o = np.array([p + x * side + y * up for y in d for x in a])
        o = np.concatenate([[p], o])
        # The rays come from outside. The patch lies on the first skin that they meet near the slot.
        far = 0.30 if name in ("back", "head", "chest", "face") else 0.16
        hit, ray, tri = mesh.ray.intersects_location(o + far * way, np.tile(-way, (len(o), 1)), multiple_hits=True)
        deep = ((o[ray] + far * way - hit) * way).sum(1)
        pick = {}
        for k in np.argsort(deep):
            pick.setdefault(int(ray[k]), k)
        if 0 not in pick or len(pick) < 0.7 * len(o):
            raise ValueError(f"The slot {name} was not found on the {gender} body.")
        k = [pick[i] for i in sorted(pick)]
        share = trimesh.triangles.points_to_barycentric(b["v"][b["f"][tri[k]]], hit[k])
        table[name] = {"gap": gap, "triangles": tri[k].tolist(), "shares": np.round(share, 5).tolist(),
                       "at": np.round([(o[i] - p) @ np.stack([side, up], 1) for i in sorted(pick)], 4).tolist()}
    return table


@lru_cache(maxsize=2)
def table(gender: str) -> dict:
    path = FOLDER / f"{gender}.json"
    if not path.is_file():
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(make(gender)).replace('"back"', '\n"back"'), encoding="utf-8")
    return json.loads(path.read_text(encoding="utf-8"))


def patch(gender: str, slot: str, v: np.ndarray) -> np.ndarray:
    """The points of a slot on a body `v`, which may be shaped and posed. The first one is the middle of the slot."""
    t = table(gender)[slot]
    return np.einsum("pk,pkx->px", np.array(t["shares"]), v[c.body(gender)["f"][t["triangles"]]])


def frame(p: np.ndarray, at: np.ndarray, gap: float) -> np.ndarray:
    """The 4x4 matrix of a slot from the points of its patch. `at` holds where they lay across and up on the base body.

    1. Side and up are the ways in which the patch grows across and upward.
    2. The way outward stands on both.
    3. The plane moves outward until all points lie below it, and then by `gap` more.
    """
    q = p - p.mean(0)
    a = at - at.mean(0)
    grow = np.linalg.solve(a.T @ a, a.T @ q)          # two rows: side, up
    out = c.unit(np.cross(grow[0], grow[1]))
    up = c.unit(grow[1] - (grow[1] @ out) * out)
    side = np.cross(up, out)
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2] = side, up, out
    m[:3, 3] = p[0] + (((p - p[0]) @ out).max() + gap) * out
    return m


def on(gender: str, slot: str, v: np.ndarray, more: float = 0.0) -> np.ndarray:
    """The matrix of a slot on a body. `more` is the thickness of the clothes at that place."""
    t = table(gender)[slot]
    return frame(patch(gender, slot, v), np.array(t["at"]), t["gap"] + more)


def lift(r) -> dict:
    """How far a fitted outfit stands above the plane of each slot, in metres. Equipment over the outfit is moved out by this much.

    The largest value of the base body and all heavy stacks counts, so one number is enough for every body.
    """
    from follow import shapes
    from place import Skin

    skin = Skin(r.gender, r.settings["chest_fit"])
    moves, out = skin.moves(), {}
    for parts in [[], *shapes(skin, 0)]:
        v = skin.v + sum((w * moves[n] for n, w in parts), np.zeros_like(skin.v))
        x = r.on([(n, w) for n, w in parts if n in r.at])
        for slot, ((wide, above, below), gap) in SLOTS.items():
            m = on(r.gender, slot, v)
            y = (x - m[:3, 3]) @ m[:3, :3]
            inside = (np.abs(y[:, 0]) < 0.5 * wide + 0.01) & (y[:, 1] < above) & (y[:, 1] > -below) & (np.abs(y[:, 2]) < 0.10)
            if inside.any():
                out[slot] = max(out.get(slot, 0.0), float(y[inside, 2].max()))
    return {k: round(x, 4) for k, x in out.items() if x > 0}


# ------------------------------------------------ the check

# Boxes around usual objects: across, up, away from the body, and the slot's middle in them from the top (0) to the bottom (1).
OBJECTS = {
    "belt_left": ("lightsaber hilt", (0.04, 0.26, 0.04), 0.15), "belt_right": ("holster", (0.07, 0.20, 0.05), 0.15),
    "back": ("backpack", (0.28, 0.36, 0.14), 0.35), "chest": ("badge", (0.05, 0.05, 0.01), 0.4),
    "thigh_left": ("thigh holster", (0.07, 0.18, 0.05), 0.45), "thigh_right": ("thigh holster", (0.07, 0.18, 0.05), 0.45),
    "hand_left": ("hilt in the hand", (0.10, 0.03, 0.03), 0.5), "hand_right": ("hilt in the hand", (0.10, 0.03, 0.03), 0.5),
    "head": ("cap", (0.10, 0.10, 0.06), 0.5), "face": ("visor", (0.09, 0.03, 0.02), 0.4),
}


def box(slot: str, step: float = 0.012) -> np.ndarray:
    """Points on the back and in the inside of an object, in the frame of its slot."""
    _, (x, y, z), top = OBJECTS[slot]
    n = [max(3, int(k / step)) for k in (x, y, z)]
    g = np.stack(np.meshgrid(np.linspace(-x / 2, x / 2, n[0]), np.linspace(top * y, (top - 1) * y, n[1]), np.linspace(0, z, n[2])), -1)
    return g.reshape(-1, 3)


def check(gender: str, count: int = 60) -> dict:
    """Hangs an object on every slot, on all slider ends, stacks and random bodies and in all poses, and measures the skin in it."""
    import rays
    from contact import torch
    from follow import shapes

    b, moves, m = c.body(gender), c.moves(gender), mo.motion(gender)
    ends = [[(n, 1.0)] for n in moves if not n.startswith("corr:")]
    bodies = [[]] + ends + shapes(type("S", (), {"gender": gender, "moves": lambda self: moves})(), count)
    out = {}
    # Arms and hands swing against objects as they do against the body itself, so only the rest of the skin is looked at.
    # The skin of the newer bodies hangs mostly on helper bones, such as lhlp_upper0_g.
    words = ("bicep", "forearm", "hand", "fngr", "thumb", *(f"hlp_{k}" for k in ("upper", "shoulder", "meshu", "elbow", "fore", "wrist", "meshf", "meshh", "finger")))
    arm = m.w[:, [i for i, n in enumerate(m.names) if any(k in n for k in words)]].sum(1) > 0.5
    trunk = b["f"][~arm[b["f"]].any(1)]
    jobs = [(p, None) for p in bodies] + [(p, i) for p in bodies[:1] + bodies[len(ends) + 1 : len(ends) + 6] for i in range(len(m.poses))]
    for p, pose in jobs:
        v = b["v"] + b["held"] + sum((w * moves[n] for n, w in p), np.zeros_like(b["v"]))
        if pose is not None:
            v = mo.skin(v, m.w, m.bones(pose, mo.joints_of(gender, p))[None])[0].cpu().numpy().astype(float)
        for slot in SLOTS:
            # A hand closes around what it holds.
            if slot.startswith("hand") and pose is not None:
                continue
            skin_f = b["f"] if slot.startswith("hand") else trunk
            f = on(gender, slot, v)
            x = box(slot)
            y = x @ f[:3, :3].T + f[:3, 3]
            # From each point on the back, a ray goes outward through the object. Skin inside the object stops it.
            back = np.abs(x[:, 2]) < 1e-9
            depth = OBJECTS[slot][1][2]
            hit = rays.first_hit(y[back], np.tile(f[:3, 2], (back.sum(), 1)), v, skin_f, depth, 0.0)[0]
            # The deepest skin counts, so a second ray comes from the front of the object.
            front = rays.first_hit(y[back] + depth * f[:3, 2], np.tile(-f[:3, 2], (back.sum(), 1)), v, skin_f, depth, 0.0)[0]
            deep = np.where(np.isfinite(front) & np.isfinite(hit), depth - front, 0)
            air = rays.first_hit(f[:3, 3][None], -f[:3, 2][None], v, b["f"], 0.2, 0.0)[0][0]
            out.setdefault((slot, pose is not None), []).append((1000 * deep.max(), 100 * (deep > 0).mean(), 1000 * air, p, pose))
    torch.cuda.empty_cache()
    for (slot, posed), got in out.items():
        i = int(np.argmax([g[0] for g in got]))
        c.say(f"  {gender} {slot:11s} {OBJECTS[slot][0]:16s} {'poses ' if posed else 'shapes'} {len(got):4d} bodies: skin inside the object on {sum(g[0] > 0.5 for g in got):3d}, "
              f"deepest {got[i][0]:5.1f} mm ({got[i][1]:.0f} percent of its back{', ' + m.poses[got[i][4]] if posed else ''}), "
              f"distance to the skin {np.median([g[2] for g in got]):.1f} mm, at most {max(g[2] for g in got if np.isfinite(g[2])):.1f} mm")
    return out


def write(gender: str, path: Path) -> None:
    """The slots for the engine: every point of a patch with its rest place, its bones and its movement for each channel.

    The skin below clothes is left out of the model, so the engine cannot read these points from the model itself. All
    places are in the axes of the game's meshes.
    """
    from model_space import to_mesh

    b, m = c.body(gender), mo.motion(gender)
    worn = b["v"] + b["held"]
    table_ = table(gender)
    out = {"version": 1, "model": c.BODY_MODEL[gender], "bones": m.names, "slots": {}}
    for slot, t in table_.items():
        corner, share = b["f"][t["triangles"]], np.array(t["shares"])
        mix = lambda x: np.einsum("pk,pkx->px", share, x[corner])  # noqa: E731
        w = mix(m.w)
        four = np.argsort(-w, axis=1)[:, :4]
        value = np.take_along_axis(w, four, 1)
        moves = {}
        for n, d in c.moves(gender).items():
            q = to_mesh(mix(d))
            if np.abs(q).max() > 5e-5:
                moves[n] = np.round(q, 5).tolist()
        out["slots"][slot] = {"gap": t["gap"], "across_and_up": t["at"], "rest": np.round(to_mesh(mix(worn)), 5).tolist(),
                              "bones": four.tolist(), "weights": np.round(value / value.sum(1, keepdims=True), 4).tolist(), "moves": moves}
    path.parent.mkdir(parents=True, exist_ok=True)
    new = path.with_name(path.name + ".new")
    new.write_text(json.dumps(out, separators=(",", ":")), encoding="utf-8")
    new.replace(path)


if __name__ == "__main__":
    for g in c.GENDERS:
        check(g)
