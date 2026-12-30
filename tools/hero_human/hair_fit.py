"""Fits a hair style to any head. A style is made on one head, and it follows the skull, the ears and the face of another.

The move of a hair point has two parts. Close to the skin it is the move of the skin under it. Farther out it is a smooth
blend of the moves of 160 points on the head. Both are weighted sums, so Studio can repeat them on every slider change.
"""
from __future__ import annotations

import json
from functools import lru_cache
from pathlib import Path

import numpy as np

import common as c

# The hair file's groups of triangles: the hair itself, thin loose strands with soft edges, and metal fittings.
PARTS = ("hair", "loose", "gold")
CONTROLS = 160
TEMPLE = 0.18  # how much of its swing a free lock in front of the ears keeps
NEAR, FAR = 0.002, 0.014  # metres from the skin: all of the skin's own move, and none of it
LIES = 0.006, 0.018  # Hair closer to the skin than the first number bends with it, and hair farther away than the second one does not.
REACH = 0.030  # Hair farther out than this moves like the hair that is this far out.


@lru_cache(2)
def skin(gender: str):
    """The points of the head model that the face part uses, and the triangles between them. The body's ring is left out."""
    import build_head

    p = build_head.Head(gender).parts
    n = len(c.gnm().template)
    f = p.skin_ids[p.skin_f]
    return p.skin_ids, f[np.all(f < n, axis=1)]


def rest_head(style: Path) -> np.ndarray:
    """The head model's points on the head that the style was made on. Points that the face part does not use stay at zero."""
    meta = json.loads((style / "hair.json").read_text(encoding="utf8"))
    v = np.load(style.parent / "_fit" / meta["head"] / "hd_face.npz")["v"].astype(np.float64)
    ids, _ = skin(meta["gender"])
    if len(v) != len(ids):
        # The points of a head that was made with the finer chin.
        import build_head

        ids = build_head.Head(meta["gender"]).parts.packed_ids
    n = len(c.gnm().template)
    out = np.zeros((n, 3))
    out[ids[ids < n]] = v[ids < n]
    return out


def spread(p: np.ndarray, n: int, first: int) -> np.ndarray:
    """`n` of the points, as far from one another as possible."""
    pick = [first]
    d = np.linalg.norm(p - p[first], axis=1)
    for _ in range(n - 1):
        pick.append(int(d.argmax()))
        d = np.minimum(d, np.linalg.norm(p - p[pick[-1]], axis=1))
    return np.array(pick)


class HairFit:
    def __init__(self, style: Path, level: int = 0) -> None:
        meta = json.loads((style / "hair.json").read_text(encoding="utf8"))
        self.d = dict(np.load(style / ("hair_lod1.npz" if level else "hair.npz")))
        self.v = self.d["v"].astype(np.float64)
        self.rest = rest = rest_head(style)
        _, f = skin(meta["gender"])
        foot, tri, bary = c.Surface(rest, f).closest(self.v)
        self.tri, self.bary = f[tri], bary
        out = self.v - foot
        dist = np.linalg.norm(out, axis=1)
        self.near = 1.0 - c.smoothstep(NEAR, FAR, dist)
        self.lies = 1.0 - c.smoothstep(*LIES, dist)
        ids = np.unique(f)
        chin = np.percentile(rest[ids][:, 1], 8)
        ids = ids[(rest[ids][:, 1] > chin - 0.02)]
        self.controls = ids[spread(rest[ids], CONTROLS, int(rest[ids][:, 1].argmax()))]
        at = foot + out * np.minimum(1.0, REACH / np.maximum(dist, 1e-9))[:, None]
        self.share = self._weights(rest[self.controls], at)

    @staticmethod
    def _weights(p: np.ndarray, q: np.ndarray) -> np.ndarray:
        """The share of each control point in the move at the places `q`. The kernel is the distance itself, plus a linear part."""
        n = len(p)
        mid, size = p.mean(0), np.ptp(p, axis=0).max()
        p, q = (p - mid) / size, (q - mid) / size
        a = np.zeros((n + 4, n + 4))
        # The small number on the diagonal lets the blend miss a control point a little, which keeps it smooth.
        a[:n, :n] = np.linalg.norm(p[:, None] - p[None], axis=2) - np.eye(n) * 0.02
        a[:n, n] = a[n, :n] = 1
        a[:n, n + 1 :] = p
        a[n + 1 :, :n] = p.T
        b = np.zeros((len(q), n + 4))
        b[:, :n] = np.linalg.norm(q[:, None] - p[None], axis=2)
        b[:, n] = 1
        b[:, n + 1 :] = q
        return np.linalg.solve(a.T, b.T).T[:, :n]

    def moved(self, full: np.ndarray) -> np.ndarray:
        """The hair's points on a head with the points `full`."""
        d = full - self.rest
        far = self.share @ d[self.controls]
        near = (d[self.tri] * self.bary[..., None]).sum(1)
        return self.v + far + self.near[:, None] * (near - far)


def bone_shares(fit: HairFit, skin_weights: np.ndarray) -> np.ndarray:
    """The shares of the lower neck, neck and head bones for each hair point. `skin_weights` holds the shares of the head model's points, as `build_head.point_weights` gives them.

    A tail at the back follows the neck, so it stays on the back when the head turns. Of the locks that hang free at the temples, the neck
    takes a small share. Hair that lies on the skin follows the same bones as that skin. The nape follows the lower neck by half, so
    without this it comes out through the hair as soon as the head bends. Everything else follows the head.

    In the hair that the game moves as strands, the share of the neck bone alone says how free a point is (`loose_wear::hair`).
    """
    g = c.gnm()
    eyes = fit.rest[g.group("left_eye") | g.group("right_eye")]
    eyes = eyes[np.abs(eyes).sum(1) > 0]
    front = np.percentile(fit.rest[fit.controls][:, 2], 95) if not len(eyes) else eyes[:, 2].mean()
    behind = c.smoothstep(0.075, 0.115, front - fit.v[:, 2])
    front = TEMPLE * (fit.d["tress"] > 0) if "tress" in fit.d else 0.0
    loose = fit.d["swing"] * (behind + front * (1 - behind))
    low = c.smoothstep(0.35, 1.0, loose)
    share = np.stack([low, (1 - low) * c.smoothstep(0.0, 0.5, loose), np.zeros(len(loose))], 1)
    share[:, 2] = 1 - share.sum(1)
    bends = fit.lies * (skin_weights[fit.tri][..., :2].sum(-1) * fit.bary).sum(1)
    if "tress" in fit.d:
        moved = fit.d["tress"] > 0
        share[moved] = np.stack([np.zeros(moved.sum()), 1 - share[moved, 2], share[moved, 2]], 1)
    share[:, 0] += share[:, 2] * bends
    share[:, 2] *= 1 - bends
    return share


def depth(v: np.ndarray, full: np.ndarray, gender: str) -> np.ndarray:
    """How far the points are outside the head's skin, in metres. Inside gives a negative number."""
    _, f = skin(gender)
    foot, tri, _ = c.Surface(full, f).closest(v)
    n = np.cross(full[f[:, 1]] - full[f[:, 0]], full[f[:, 2]] - full[f[:, 0]])
    n = c.smooth_normals(full, f)[f[tri]].mean(1) + 1e-3 * n[tri] / np.linalg.norm(n[tri], axis=1, keepdims=True)
    o = v - foot
    return np.linalg.norm(o, axis=1) * np.sign((o * n).sum(1))
