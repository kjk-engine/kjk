"""Finds which place on our body belongs to each point of another body.

The other body is first posed like ours, limb by limb, with its own joints. Then it is wrapped onto our body: each point
moves toward the nearest skin that faces the same way, while neighbours keep moving together. The hold between
neighbours starts stiff and becomes looser, so large differences settle first and details last.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import core as c
from core import B

# Our bones for each part of a body. The names on the left are used for every source body.
OURS = {
    "hips": "pelvis_g", "chest": "torsoupr_g", "neck": "necklwr_g", "head": "head_g",
    "upperarm_l": "lbicep_g", "forearm_l": "lforearm_g", "hand_l": "lhand_g",
    "thigh_l": "lthigh_g", "shin_l": "lshin_g", "foot_l": "lfoot_g", "toe_l": "ltoe_g",
}
FINGERS = ("thumb", "index", "middle", "ring", "pinky")
for _f in FINGERS:
    for _k, _j in enumerate("btd", 1):
        OURS[f"{_f}{_k}_l"] = f"l{_f}_{_j}_g"
OURS.update({k[:-1] + "r": "r" + v[1:] for k, v in list(OURS.items()) if k.endswith("_l")})
# The next joint of each limb part. It gives the direction and the length of the part.
NEXT = {"upperarm": "forearm", "forearm": "hand", "hand": "middle1", "thigh": "shin", "shin": "foot", "foot": "toe"}
NEXT.update({f"{f}{k}": f"{f}{k + 1}" for f in FINGERS for k in (1, 2)})
PARENT = {"forearm": "upperarm", "hand": "forearm", "shin": "thigh", "foot": "shin", "toe": "foot"}
PARENT.update({f"{f}1": "hand" for f in FINGERS} | {f"{f}{k}": f"{f}{k - 1}" for f in FINGERS for k in (2, 3)})


def our_joints(gender: str) -> dict:
    at = c.body(gender)["at"]
    return {k: at[v] for k, v in OURS.items()}


def turn_between(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    a, b = B.unit(a), B.unit(b)
    v, k = np.cross(a, b), float(a @ b)
    if k < -0.999:
        return np.eye(3)
    x = np.array([[0, -v[2], v[1]], [v[2], 0, -v[0]], [-v[1], v[0], 0]])
    return np.eye(3) + x + x @ x / (1 + k)


def limb_moves(joints: dict, goal: dict) -> dict:
    """For each part of the body, the turn, stretch and move that lay the source's part along ours."""
    core = [k for k in ("hips", "chest", "neck", "head", "upperarm_l", "upperarm_r", "thigh_l", "thigh_r") if k in joints]
    out = {}
    # The trunk keeps its form. It is moved, and stretched along its height and its width.
    s, g = np.array([joints[k] for k in core]), np.array([goal[k] for k in core])
    m = np.eye(4)
    for ax in (0, 1):
        a = np.c_[s[:, ax], np.ones(len(s))]
        k, t = np.linalg.lstsq(a, g[:, ax], rcond=None)[0]
        m[ax, ax], m[ax, 3] = np.clip(k, 0.6, 1.6), t
    m[0, 3] = 0 if abs(m[0, 3]) < 0.02 else m[0, 3]
    # Joints lie at different depths in different skeletons, so the depth comes from their middle only.
    deep = 0.5 * (m[0, 0] + m[1, 1])
    m[2, 2] = deep
    m[2, 3] = float(np.mean(g[:, 2] - deep * s[:, 2]))
    out["trunk"] = m
    for side in "lr":
        for part in [*PARENT, "upperarm", "thigh"]:
            k = f"{part}_{side}"
            if k not in joints or k not in goal:
                continue
            nxt = f"{NEXT[part]}_{side}" if part in NEXT else None
            up = PARENT.get(part)
            if nxt and nxt in joints and nxt in goal:
                a, b = joints[nxt] - joints[k], goal[nxt] - goal[k]
                r = turn_between(a, b)
                along = B.unit(a)
                stretch = np.linalg.norm(b) / max(np.linalg.norm(a), 1e-9)
                wide = np.sqrt(np.clip(stretch, 0.7, 1.4)) if part not in ("hand", "foot") else stretch
                lin = r @ (wide * np.eye(3) + (stretch - wide) * np.outer(along, along))
            elif up and f"{up}_{side}" in out:
                lin = out[f"{up}_{side}"][:3, :3]
            else:
                continue
            m = np.eye(4)
            m[:3, :3] = lin
            m[:3, 3] = goal[k] - lin @ joints[k]
            out[k] = m
    return out


def limb_shares(v: np.ndarray, joints: dict, moves: dict) -> tuple[list, np.ndarray]:
    """How much each point follows each part, from its distance to the parts' own lines."""
    names = ["trunk"]
    dist = []
    trunk = [joints[k] for k in ("hips", "chest", "neck", "head") if k in joints]
    lines = [np.array([trunk[i], trunk[i + 1]]) for i in range(len(trunk) - 1)] or [np.array([[0, 0, 0], [0, 1, 0]]) + trunk[0]]
    for side in "lr":
        for a, b in (("neck", f"upperarm_{side}"), ("hips", f"thigh_{side}")):
            if a in joints and b in joints:
                lines.append(np.array([joints[a], joints[a] + 0.85 * (joints[b] - joints[a])]))
    dist.append(np.min([to_line(v, *l) for l in lines], 0) - 0.06)
    for k in moves:
        if k == "trunk":
            continue
        part, side = k.rsplit("_", 1)
        nxt = f"{NEXT.get(part, '')}_{side}"
        if nxt in joints:
            end = joints[nxt]
        else:
            up = joints.get(f"{PARENT.get(part, '')}_{side}", joints[k])
            end = joints[k] + 0.9 * (joints[k] - up)
        d = to_line(v, joints[k], end)
        # A point left of the middle never belongs to a right limb.
        wrong = v[:, 0] * (1 if side == "l" else -1) < -0.01
        names.append(k)
        dist.append(np.where(wrong, 9.0, d - (0.05 if part == "thigh" else 0.02 if part in ("upperarm", "shin") else 0.0)))
    d = np.maximum(np.stack(dist, 1), 0.004)
    w = d ** -4.0
    w /= w.sum(1, keepdims=True)
    return names, w


def to_line(p: np.ndarray, a: np.ndarray, b: np.ndarray) -> np.ndarray:
    ab = b - a
    t = np.clip((p - a) @ ab / max(float(ab @ ab), 1e-12), 0, 1)
    return np.linalg.norm(p - a - t[:, None] * ab, axis=1)


def smooth_shares(w: np.ndarray, v: np.ndarray, f: np.ndarray, strength: float = 25.0) -> np.ndarray:
    lap = c.edge_laplacian(v, f)
    w = sla.splu((sp.eye(len(v)) + strength * lap).tocsc()).solve(w)
    w = np.maximum(w, 0)
    return w / w.sum(1, keepdims=True)


def pose(p: np.ndarray, names: list, w: np.ndarray, moves: dict) -> np.ndarray:
    m = np.stack([moves[n] for n in names])
    return np.einsum("pj,jab,pb->pa", w, m[:, :3], np.c_[p, np.ones(len(p))])


class Wrap:
    """A source body on our body: `at[i]` is the place on our skin that belongs to the source's point `i`."""

    def __init__(self, v, f, joints: dict, gender: str, held: np.ndarray, marks=(), log=True) -> None:
        b = c.body(gender)
        self.v, self.f, self.joints = v, f, joints
        goal = our_joints(gender)
        self.moves = limb_moves(joints, goal)
        self.names, w = limb_shares(v, joints, self.moves)
        self.w = smooth_shares(w, v, f)
        self.posed = pose(v, self.names, self.w, self.moves)
        self.skin = b["v"] + held
        self.at, self.miss, self.agree = self._wrap(b["f"], marks, log)

    def _wrap(self, tf, marks, log):
        x, f = self.posed.copy(), self.f
        surf = B.Surface(self.skin, tf, 16)
        n = len(x)
        lap = c.edge_laplacian(x, f)
        ids = np.array([i for i, _ in marks], int)
        goal = np.array([g for _, g in marks]).reshape(-1, 3)
        pin = np.zeros(n)
        pin[ids] = 1.0
        to = np.zeros((n, 3))
        to[ids] = goal
        steps = 30
        for it in range(steps):
            t = it / (steps - 1)
            hold = 60.0 * (0.4 / 60.0) ** t
            reach = 0.16 * (0.02 / 0.16) ** t
            vn = B.normals(x, f)
            q, tri, _, d = surf.closest(x, vn, 0.35)
            face = (surf.fn[tri] * vn).sum(1)
            w = np.where((np.abs(d) < reach) & (face > 0.35), 0.3 + 0.7 * face, 0.0)
            # A plain step toward the nearest skin lets the points slide along it, so mostly the outward part counts.
            pull = q - x
            out = surf.fn[tri]
            goal_x = x + 0.35 * pull + 0.65 * (pull * out).sum(1, keepdims=True) * out if t < 0.85 else q
            big = 8.0 * (1 - 0.6 * t)
            a = sp.diags(w + big * pin) + hold * lap + 1e-3 * sp.eye(n)
            u = sla.splu(a.tocsc()).solve(w[:, None] * (goal_x - x) + (big * pin)[:, None] * (to - x))
            x = x + u
        vn = B.normals(x, f)
        q, tri, _, d = surf.closest(x, vn, 0.2)
        miss = np.linalg.norm(q - x, axis=1)
        agree = (surf.fn[tri] * vn).sum(1)
        if log:
            c.say(f"  source body on our body: middle distance {1000 * np.median(miss):.2f} mm, 95 percent under {1000 * np.percentile(miss, 95):.2f} mm, "
                  f"points that face another way {100 * (agree < 0.3).mean():.1f} percent")
        return np.where((miss < 0.02)[:, None], q, x), miss, agree
