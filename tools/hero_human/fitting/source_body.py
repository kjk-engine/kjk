"""Finds the body that a garment was made on, and brings the garment into the pose and size of our body.

There are five kinds of source body.
- `ours`: The garment was made on our own female or male base body.
- `makehuman`: The MakeHuman or MPFB base body. An .mhclo file tells how the garment hangs on it, so the exact body of the
  garment's author can be worked out from the garment itself.
- `own body`: The file holds the body that the garment was made on, and the outfit file names its meshes in "body_meshes".
- `skeleton`: The file holds a skeleton. The garment is bent limb by limb until its joints lie on ours. Stock KOTOR
  outfits are brought in this way.
- `landmarks`: The file holds only the garment. Its form tells where it belongs. The arms must hang at about the same angle
  as those of our body.
"""
from __future__ import annotations

import gzip
import json
import re
from functools import lru_cache
from pathlib import Path

import numpy as np

import core as c
import register as r
from core import B, Garment
from read_files import FileProblem, read_mhclo, without

MPFB = c.WORK / "mpfb2/src/mpfb/data"
BODY_POINTS = 13380          # the points of the MakeHuman body; the rest are helpers for clothes and joints
TARGETS = ("caucasian-{g}-young", "african-{g}-young", "asian-{g}-young", "universal-{g}-young-averagemuscle-averageweight",
           "universal-{g}-young-averagemuscle-maxweight", "universal-{g}-young-averagemuscle-minweight",
           "universal-{g}-young-maxmuscle-averageweight", "universal-{g}-young-minmuscle-averageweight")


class Source:
    """A garment and its source body in one space. `v` and `f` are the body, or None when there is no body."""

    def __init__(self, kind, garment: Garment, v=None, f=None, joints=None, marks=None, note="") -> None:
        self.kind, self.garment, self.v, self.f, self.joints, self.note = kind, garment, v, f, joints or {}, note
        self.marks = marks or {}
        # The garment after its limbs were laid along ours, when there is no body to go by.
        self.bent = None


# ---------------------------------------------------------------- MakeHuman


@lru_cache(maxsize=1)
def makehuman():
    v, q = [], []
    for line in (MPFB / "3dobjs/base.obj").open(encoding="utf-8", errors="replace"):
        if line.startswith("v "):
            v.append([float(x) for x in line.split()[1:4]])
        elif line.startswith("f "):
            p = [int(x.split("/")[0]) - 1 for x in line.split()[1:]]
            if max(p) < BODY_POINTS:
                q.append(p)
    q = np.array(q)
    groups = json.loads((MPFB / "mesh_metadata/basemesh_vertex_groups.json").read_text(encoding="utf-8"))
    ids = {k: np.concatenate([np.arange(a, b + 1) for a, b in g]) for k, g in groups.items() if g}
    return np.array(v), np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]]), ids


@lru_cache(maxsize=1)
def makehuman_targets() -> dict:
    out = {}
    for g in ("female", "male"):
        for t in TARGETS:
            name = t.format(g=g)
            d = np.zeros_like(makehuman()[0])
            for line in gzip.open(MPFB / f"targets/macrodetails/{name}.target.gz", "rt", encoding="utf-8"):
                a = line.split()
                if len(a) == 4 and a[0].isdigit():
                    d[int(a[0])] = [float(x) for x in a[1:]]
            out[name] = d
    return out


def makehuman_joints(v: np.ndarray) -> dict:
    ids = makehuman()[2]
    at = lambda n: v[ids[f"joint-{n}"]].mean(0)  # noqa: E731
    out = {"hips": at("pelvis"), "chest": at("spine-2"), "neck": at("neck"), "head": at("head")}
    for s in "lr":
        for k, n in (("upperarm", "shoulder"), ("forearm", "elbow"), ("hand", "hand"), ("thigh", "upper-leg"), ("shin", "knee"),
                     ("foot", "ankle"), ("toe", "foot-1")):
            out[f"{k}_{s}"] = at(f"{s}-{n}")
        for i, f in enumerate(r.FINGERS, 1):
            for k in (1, 2, 3):
                out[f"{f}{k}_{s}"] = at(f"{s}-finger-{i}-{k}")
    return out


def from_makehuman(path: Path) -> Source:
    """Works out the author's body: the mix of MakeHuman's own body shapes that puts the garment's points where they are."""
    g, ids, shares, offsets = read_mhclo(path)
    base, f, _ = makehuman()
    names = list(makehuman_targets())
    at = lambda x: np.einsum("nk,nkc->nc", shares, x[ids])  # noqa: E731
    cols = [at(d).ravel() for d in makehuman_targets().values()]
    # The author may have moved the whole body, for example to stand on the floor.
    cols += [np.tile(e, (len(g.v), 1)).ravel() for e in np.eye(3)]
    a = np.stack(cols, 1)
    want = g.v - offsets - at(base)
    size = np.trace(a[:, :-3].T @ a[:, :-3]) / len(names)
    hold = np.diag([1e-3 * size] * len(names) + [1e-9 * size] * 3)
    keep = np.ones(len(g.v), bool)
    for _ in range(4):
        k = np.repeat(keep, 3)
        x = np.linalg.solve(a[k].T @ a[k] + hold, a[k].T @ want.ravel()[k])
        miss = np.linalg.norm((want.ravel() - a @ x).reshape(-1, 3), axis=1)
        keep = miss < max(3 * np.median(miss), 0.02)
    v = base + sum(w * d for w, d in zip(x, makehuman_targets().values())) + x[-3:]
    # MakeHuman counts in decimetres.
    v, g.v = 0.1 * v, 0.1 * g.v
    female = sum(w for w, n in zip(x, names) if "-female-" in n and "universal" not in n)
    male = sum(w for w, n in zip(x, names) if "-male-" in n and "universal" not in n)
    note = f"MakeHuman body, {'female' if female > male else 'male'}, found within {100 * np.median(miss):.2f} mm (middle)"
    if np.median(miss) > 0.05:
        raise FileProblem(f"{path.name} does not hang on the MakeHuman body as its file says ({100 * np.median(miss):.0f} mm away).")
    s = Source("makehuman", g, v[:BODY_POINTS], f, makehuman_joints(v), note=note)
    s.gender = "female" if female > male else "male"
    s.marks = body_marks(s.v, s.f, s.joints, s.gender)
    return s


def body_marks(v, f, joints: dict, gender: str) -> dict:
    """Places that are easy to find on every body: the crown, the crotch, the heels, the toes and the tips of the breasts."""
    out = {}
    mid = np.abs(v[:, 0]) < 0.012
    out["crown"] = int(np.argmax(np.where(mid, v[:, 1], -9)))
    hip, knee = joints["thigh_l"], joints["shin_l"]
    for s, sign in (("l", 1), ("r", -1)):
        foot = joints[f"foot_{s}"]
        near = (np.abs(v[:, 0] - foot[0]) < 0.08) & (v[:, 1] < foot[1] + 0.02)
        out[f"heel_{s}"] = int(np.argmin(np.where(near & (v[:, 1] < foot[1] - 0.02), v[:, 2], 9)))
        out[f"toes_{s}"] = int(np.argmax(np.where(near & (np.abs(v[:, 0]) > 0.02), v[:, 2], -9)))
        if gender == "female":
            low, high = 0.45 * hip[1] + 0.55 * joints["neck"][1], joints["neck"][1] - 0.06
            zone = (v[:, 1] > low) & (v[:, 1] < high) & (sign * v[:, 0] > 0.03) & (sign * v[:, 0] < abs(joints["upperarm_l"][0]) * 0.95)
            out[f"bust_{s}"] = int(np.argmax(np.where(zone, v[:, 2], -9)))
    # The crotch is the lowest point of the trunk on the middle line, above the knees.
    zone = mid & (v[:, 1] > 0.5 * (hip[1] + knee[1])) & (np.abs(v[:, 2] - hip[2]) < 0.05)
    out["crotch"] = int(np.argmin(np.where(zone, v[:, 1], 9)))
    return out


# ---------------------------------------------------------------- skeletons with other names

PATTERNS = {
    "hips": r"^(hips?|pelvis|pelvis_g|root_pelvis|cog)$", "chest": r"(spine_?0?[23]|chest|torsoupr|upperchest)", "neck": r"^(neck(_?0?1)?|necklwr)$",
    "head": r"^head$", "upperarm": r"^(upper_?arm|arm|bicep|shoulder_?joint)$", "forearm": r"^(fore_?arm|lower_?arm|elbow)$",
    "hand": r"^(hand|wrist)$", "thigh": r"^(thigh|up_?leg|upper_?leg|hip)$", "shin": r"^(shin|calf|leg|lower_?leg|knee)$",
    "foot": r"^(foot|ankle)$", "toe": r"^(toe|toe_?base|ball|toes|foott)$",
}


def plain(name: str) -> tuple[str, str]:
    """A bone's name without prefixes and side marks, and its side."""
    n = re.sub(r"^(mixamorig\d*[:_]?|bip0?1[ _]?|def[-_]|b_|jnt_|c_|cc_base_)", "", name.strip().lower())
    n = re.sub(r"(_g|_jnt|_joint|_bone|\.x)$", "", n)
    side = ""
    m = re.search(r"(^|[ _.\-])(left|right|l|r)($|[ _.\-])", n)
    if m:
        side = m.group(2)[0]
        n = (n[: m.start()] + "_" + n[m.end():]).strip("_ .-")
    elif n.startswith(("left", "right")):
        side = n[0]
        n = n[4:] if side == "l" else n[5:]
    elif re.match(r"^[lr](bicep|forearm|hand|thigh|shin|foot|toe|collar)", n):
        side, n = n[0], n[1:]
    return n.strip("_ .-").replace(" ", "_"), side


def skeleton_joints(bones: list, at: np.ndarray) -> dict:
    out = {}
    for name, p in zip(bones, at):
        n, side = plain(name)
        for part, pattern in PATTERNS.items():
            if re.search(pattern, n):
                k = part if part in ("hips", "chest", "neck", "head") else f"{part}_{side}"
                if (side or "_" not in k) and k not in out:
                    out[k] = np.asarray(p, float)
        for f in r.FINGERS:
            m = re.match(rf"^(hand_?)?{f}(_finger)?[_.]?0?([123])", n)
            if m and side:
                out.setdefault(f"{f}{m.group(3)}_{side}", np.asarray(p, float))
    return out


AXES = {
    "y up, z front": np.eye(3),
    "y up, z back": np.diag([-1.0, 1.0, -1.0]),
    "z up, y back": np.array([[1.0, 0, 0], [0, 0, 1], [0, -1, 0]]),
    "z up, y front": np.array([[-1.0, 0, 0], [0, 0, 1], [0, 1, 0]]),
    "y up, x front": np.array([[0, 0, -1.0], [0, 1, 0], [1, 0, 0]]),
    "y up, x back": np.array([[0, 0, 1.0], [0, 1, 0], [-1, 0, 0]]),
}
UNITS = {"metres": 1.0, "centimetres": 0.01, "decimetres": 0.1, "inches": 0.0254, "millimetres": 0.001}


def from_skeleton(g: Garment, gender: str) -> Source | None:
    """Turns and sizes the garment so that its joints lie on ours."""
    j = skeleton_joints(g.bones, g.joints) if g.joints is not None else {}
    goal = r.our_joints(gender)
    keys = [k for k in j if k in goal]
    big = [k for k in keys if k.split("_")[0] in ("hips", "chest", "neck", "head", "upperarm", "thigh", "shin", "foot", "forearm")]
    if len(big) < 4 or not any(k.endswith("_l") for k in big) or not any(k.endswith("_r") for k in big):
        return None
    s, t = np.array([j[k] for k in big]), np.array([goal[k] for k in big])
    # Arms may be raised in the source, so the trunk and the legs decide.
    w = np.array([0.15 if k.startswith("forearm") else 1.0 for k in big])
    k, rot, move = c.similarity(s, t, w)
    # Clothes stand upright and look along an axis. The closest straight turn is taken, unless the file really leans.
    near = min(AXES.values(), key=lambda a: np.linalg.norm(a - rot))
    if np.linalg.norm(near - rot) < 0.35:
        rot = near
        a, b = s @ rot.T, t
        k = float(np.linalg.norm(b - b.mean(0)) / np.linalg.norm(a - a.mean(0)))
        move = np.average(b - k * a, axis=0, weights=w)
    out = g.copy(v=k * g.v @ rot.T + move, joints=k * g.joints @ rot.T + move)
    return Source("skeleton", out, joints=skeleton_joints(out.bones, out.joints), note=f"placed by {len(big)} of its own joints, scale {k:.4g}")


def bend(g: Garment, joints: dict, gender: str) -> np.ndarray:
    """The points of the garment after each limb was laid along ours."""
    moves = r.limb_moves(joints, r.our_joints(gender))
    names, w = r.limb_shares(g.v, joints, moves)
    w = r.smooth_shares(w, g.v, g.f, 8.0)
    return centre(g, r.pose(g.v, names, w, moves), w, gender)


def centre(g: Garment, x: np.ndarray, w: np.ndarray, gender: str, rounds: int = 12) -> np.ndarray:
    """Skeletons differ in how deep their joints lie. Each limb is moved as a whole until the skin lies in the middle of it."""
    b = c.body(gender)
    surf = B.Surface(b["v"] + b["held"], b["f"], 16)
    area = c.B.areas(x, g.f)
    for _ in range(rounds):
        q, tri, _, _ = surf.closest(x, B.normals(x, g.f), 0.35)
        n = surf.fn[tri]
        gap = ((x - q) * n).sum(1)
        k = area / (1 + (gap / 0.03) ** 2) * ((n * B.normals(x, g.f)).sum(1) > 0.4)
        a = (w[:, :, None] * n[:, None]).reshape(len(x), -1)            # points x (parts x 3)
        hold = np.eye(a.shape[1]) * 0.02 * k.sum() / w.shape[1]
        middle = np.average(gap, weights=k)
        d = np.linalg.solve(a.T @ (k[:, None] * a) + hold, a.T @ (k * (middle - gap))).reshape(-1, 3)
        x = x + 0.7 * w @ d
    return x


def limbs_onto(g: Garment, x: np.ndarray, gender: str, rounds: int = 40) -> np.ndarray:
    """Turns the sleeves and legs of a garment without a skeleton until our limbs lie in the middle of them.

    Every limb may turn around its joint. Joints hold together, so a forearm follows its upper arm.
    """
    b = c.body(gender)
    surf = B.Surface(b["v"] + b["held"], b["f"], 16)
    joints = {k: p.copy() for k, p in r.our_joints(gender).items() if k.split("_")[0] in ("hips", "chest", "neck", "head", *LIMBS)}
    names, w = r.limb_shares(x, joints, dict.fromkeys(["trunk", *(k for k in joints if k.split("_")[0] in LIMBS)]))
    w = r.smooth_shares(w, x, g.f, 8.0)
    at = np.array([joints["hips"] if n == "trunk" else joints[n] for n in names])
    up = [0 if n == "trunk" else names.index(f"{r.PARENT[n[:-2]]}{n[-2:]}") if n[:-2] in r.PARENT else 0 for n in names]
    area = B.areas(x, g.f)
    many = len(names)
    for i in range(rounds):
        n_x = B.normals(x, g.f)
        q, tri, _, _ = surf.closest(x, n_x, 0.35)
        n = surf.fn[tri]
        gap = ((x - q) * n).sum(1)
        wide = 0.03 + 0.07 * (1 - i / rounds)
        k = area / (1 + (gap / wide) ** 2) * ((n * n_x).sum(1) > 0.35)
        arm = x[:, None] - at[None]
        a = (w[:, :, None] * np.concatenate([np.repeat(n[:, None], many, 1), np.cross(arm, np.repeat(n[:, None], many, 1))], 2)).reshape(len(x), -1)
        size = k.sum()
        hold = np.diag(np.tile([0.01, 0.01, 0.01, 0.0004, 0.0004, 0.0004], many)) * size
        # The joint of a limb goes where its parent takes it.
        for m in range(1, many):
            o = at[m] - at[up[m]]
            for ax, e in enumerate(np.eye(3)):
                row = np.zeros(6 * many)
                row[6 * m + ax] = 1
                row[6 * up[m] + ax] -= 1
                row[6 * up[m] + 3 : 6 * up[m] + 6] -= np.cross(o, e)
                hold += 0.5 * size * np.outer(row, row)
        d = np.linalg.solve(a.T @ (k[:, None] * a) + hold, a.T @ (k * (np.average(gap, weights=k) - gap))).reshape(many, 6)
        d[:, 3:] = np.clip(d[:, 3:], -0.12, 0.12)
        new = np.zeros_like(x)
        for m in range(many):
            t = np.linalg.norm(d[m, 3:])
            turn = _turn(d[m, 3:] / max(t, 1e-9), t)
            new += w[:, m, None] * ((x - at[m]) @ turn.T + at[m] + d[m, :3])
        x, at = new, at + d[:, :3]
    return x


LIMBS = ("upperarm", "forearm", "hand", "thigh", "shin", "foot")


def _turn(axis, angle) -> np.ndarray:
    k = np.array([[0, -axis[2], axis[1]], [axis[2], 0, -axis[0]], [-axis[1], axis[0], 0]])
    return np.eye(3) + np.sin(angle) * k + (1 - np.cos(angle)) * k @ k


def from_landmarks(g: Garment, gender: str, zone=None) -> Source:
    """Tries every axis, facing and unit, and keeps the one whose surface lies closest around our skin and faces the same way.

    `zone` names the points to go by. For a file with its own body, those are the points of that body.
    """
    b = c.body(gender)
    surf = B.Surface(b["v"], b["f"], 10)
    zone = np.arange(len(g.v)) if zone is None else zone
    pick = np.random.default_rng(3).choice(zone, min(len(zone), 900), replace=False)
    out_way = B.normals(g.v, g.f)[pick]
    near = []
    for axis, rot in AXES.items():
        n = out_way @ rot.T
        for unit, k in UNITS.items():
            v = k * g.v[pick] @ rot.T
            size = np.ptp(v, axis=0)
            if not 0.08 < size.max() < 2.4:
                continue
            # A whole outfit stands on the ground or hangs from the shoulders. Smaller things may be anywhere.
            for y in ([0.0] if size[1] > 0.9 and v[:, 1].min() > -0.2 else [0.0, *(np.arange(0.05, 1.9, 0.12) - v[:, 1].mean())]):
                x = v + [0, y, 0]
                gap, i = surf.tree.query(x)
                near.append((miss(gap, n, surf.fn[i]), axis, unit, rot, k, y))
    if not near:
        raise FileProblem(f"{g.name}: its size fits no unit. Give the scale by hand with \"scale\" in the outfit file.")
    near.sort(key=lambda q: q[0])
    best = []
    for _, axis, unit, rot, k, y in near[:12]:
        best.append((*slide(k * g.v[pick] @ rot.T, out_way @ rot.T, surf, y), axis, unit, rot, k))
    cost, scale, move, axis, unit, rot, k = min(best, key=lambda q: q[0])
    v = scale * k * g.v @ rot.T + move
    return Source("landmarks", g.copy(v=v), note=f"placed by its form: {axis}, {unit}, further scale {scale:.3f}, middle distance to the skin {1000 * cost:.0f} mm")


def miss(gap, n, skin_n) -> float:
    """How badly cloth fits a skin: its distance, and 15 cm more for every place that faces another way than the skin below it."""
    return float((np.minimum(np.abs(gap), 0.25) + 0.15 * ((n * skin_n).sum(1) < 0.3)).mean())


def slide(x, n, surf, y):
    """Moves and sizes a cloud of points until it lies around the skin. Returns what is left, the scale and the move."""
    move, scale = np.array([0.0, y, 0.0]), 1.0
    middle = x.mean(0)
    for _ in range(60):
        p = scale * (x - middle) + middle + move
        q, t, _, d = surf.closest(p)
        # The garment belongs about 1 cm outside the skin.
        goal = q + 0.01 * surf.fn[t]
        w = ((n * surf.fn[t]).sum(1) > 0.2) / (1.0 + (d / 0.03) ** 2) + 1e-6
        step = np.average(goal - p, axis=0, weights=w)
        move = move + step
        a, b = p + step - np.average(p + step, axis=0, weights=w), goal - np.average(goal, axis=0, weights=w)
        scale *= float(np.clip((w * (a * b).sum(1)).sum() / (w * (a * a).sum(1)).sum(), 0.97, 1.03))
        scale = float(np.clip(scale, 0.75, 1.35))
    p = scale * (x - middle) + middle + move
    q, t, _, d = surf.closest(p)
    return miss(d, n, surf.fn[t]), scale, middle + move - scale * middle


# ---------------------------------------------------------------- the choice


def find(path: Path, gender: str, settings: dict) -> Source:
    """Reads a garment file and finds the body that it was made on."""
    from read_files import clean, read

    if path.suffix.lower() == ".mhclo":
        return from_makehuman(path)
    g = clean(read(path, settings.get("meshes"), settings.get("body_meshes", ())), settings, path)
    if settings.get("scale"):
        g = g.copy(v=g.v * settings["scale"], joints=None if g.joints is None else g.joints * settings["scale"])
    if settings.get("made_on") == "ours":
        b = c.body(gender)
        return Source("ours", g, b["v"], b["f"], r.our_joints(gender), note="made on our own body")
    s = from_skeleton(g, gender) if g.joints is not None else None
    if s is None:
        body = set(settings.get("body_meshes", ()))
        skin = np.isin(g.mesh, [i for i, n in enumerate(g.meshes) if n in body]) if body else np.zeros(len(g.f), bool)
        s = from_landmarks(g, gender, np.unique(g.f[skin]) if skin.any() else None)
    if settings.get("body_meshes"):
        return own_body(s, set(settings["body_meshes"]), gender)
    if s.kind == "skeleton":
        s.bent = bend(s.garment, s.joints, gender)
    elif np.ptp(s.garment.v[:, 1]) > 0.3 and not settings.get("slot") == "head":
        s.bent = limbs_onto(s.garment, s.garment.v, gender)
    return s


def own_body(s: Source, names: set, gender: str) -> Source:
    """Takes the body out of the garment and uses it as the source body."""
    g = s.garment
    skin = np.isin(g.mesh, [i for i, n in enumerate(g.meshes) if n in names])
    if not skin.any() or skin.all():
        raise FileProblem(f"\"body_meshes\" fits {'all' if skin.all() else 'none'} of the meshes in the file. They are: {', '.join(g.meshes)}.")
    used, new = np.unique(g.f[skin], return_inverse=True)
    v, f = g.v[used], new.reshape(-1, 3)
    joints = s.joints or r.our_joints(gender)
    out = Source("own body", without(g, skin), v, f, joints, note=f"{s.note}, with its own body of {len(v)} points")
    out.marks = body_marks(v, f, joints, gender)
    return out
