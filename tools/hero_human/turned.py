"""Finds skin that turns over: triangles that show their back to someone who looks at the face.

A triangle that merely turns far is no fault. The fold above an eye does that whenever the lid comes down. A fault is a triangle
whose back can be seen from outside, because the skin has gone through itself.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import common as c

# From where the face is looked at: from the front, from both sides, from above and from below.
VIEWS = np.array([[0, 0, 1], [0.5, 0, 0.87], [-0.5, 0, 0.87], [0, 0.4, 0.92], [0, -0.4, 0.92], [0.85, 0, 0.5], [-0.85, 0, 0.5]], float)
VIEWS /= np.linalg.norm(VIEWS, axis=1)[:, None]
# How wide (metres) a group of triangles is that are tested together.
CELL = 0.004


@lru_cache(maxsize=1)
def triangles() -> tuple[np.ndarray, np.ndarray]:
    """All triangles of the head, and those of its skin."""
    g = c.gnm()
    f = np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]])
    return f, f[g.group("skin_exterior")[f].all(1)]


def _normals(v: np.ndarray, f: np.ndarray) -> np.ndarray:
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    return n / np.maximum(np.linalg.norm(n, axis=1), 1e-18)[:, None]


def _touching(flat: np.ndarray, f: np.ndarray, cell: np.ndarray) -> np.ndarray:
    """The triangles whose frame touches one of the cells. The points `flat` are seen from the viewer."""
    first, size = cell.min(0), np.ptp(cell, axis=0) + 1
    used = np.zeros(size + 1, int)
    used[tuple((cell - first + 1).T)] = 1
    used = used.cumsum(0).cumsum(1)
    at = np.floor(flat / CELL).astype(int) - first
    i, j = (at[:, x][f] for x in (0, 1))
    i0, i1 = np.clip(i.min(1), 0, size[0]), np.clip(i.max(1) + 1, 0, size[0])
    j0, j1 = np.clip(j.min(1), 0, size[1]), np.clip(j.max(1) + 1, 0, size[1])
    return f[used[i1, j1] - used[i0, j1] - used[i1, j0] + used[i0, j0] > 0]


def _backs(v: np.ndarray, some: np.ndarray) -> np.ndarray:
    """Which of the triangles `some` show their back in one of the views, with nothing between them and the viewer."""
    f, n, mid = triangles()[0], _normals(v, some), v[some].mean(1)
    out = np.zeros(len(some), bool)
    for d in VIEWS:
        left = np.nonzero((n @ d < -0.1) & ~out)[0]
        if not len(left):
            continue
        x = np.cross([0, 1, 0], d)
        x /= np.linalg.norm(x)
        flat, deep = v @ np.stack([x, np.cross(d, x)], 1), v @ d
        # Small groups of neighbours are tested together, each against the triangles near it only.
        at = mid[left] @ np.stack([x, np.cross(d, x)], 1)
        cell = np.floor(at / CELL).astype(int)
        near = _touching(flat, f, cell)
        a, b, e = flat[near[:, 0]], flat[near[:, 1]], flat[near[:, 2]]
        low, high = np.minimum(np.minimum(a, b), e), np.maximum(np.maximum(a, b), e)
        order = np.lexsort((at[:, 0], cell[:, 1], cell[:, 0]))
        starts = np.nonzero(np.r_[True, (np.diff(cell[order], axis=0) != 0).any(1)])[0]
        for some_here in np.split(order, starts[1:]):
            p = at[some_here]
            k = np.nonzero(((low <= p.max(0)) & (high >= p.min(0))).all(1))[0]
            q, r, s = a[k], b[k] - a[k], e[k] - a[k]
            det = r[:, 0] * s[:, 1] - s[:, 0] * r[:, 1]
            ok = np.abs(det) > 1e-16
            det = np.where(ok, det, 1)
            o = p[:, None] - q[None]
            t, u = (o[..., 0] * s[:, 1] - s[:, 0] * o[..., 1]) / det, (r[:, 0] * o[..., 1] - o[..., 0] * r[:, 1]) / det
            z = deep[near[k, 0]] * (1 - t - u) + deep[near[k, 1]] * t + deep[near[k, 2]] * u
            i = left[some_here]
            out[i] = ~(ok & (t >= 0) & (u >= 0) & (t + u <= 1) & (z > (mid[i] @ d)[:, None] + 1e-5)).any(1)
    return out


def turned(v: np.ndarray, rest: np.ndarray) -> np.ndarray:
    """For each triangle of the skin, whether it shows its back on the face `v` and does not on the resting face."""
    skin = triangles()[1]
    out = np.zeros(len(skin), bool)
    k = np.nonzero((_normals(v, skin) * _normals(rest, skin)).sum(1) < 0.5)[0]
    out[k] = _backs(v, skin[k])
    k = np.nonzero(out)[0]
    out[k] &= ~_backs(rest, skin[k])
    return out


class Room:
    """How far triangles are from turning over. `settle.py` and `smooth_sliders.py` move skin by it until they have room.

    `rest` are the points at rest in millimetres. A triangle that is `strict` must stay within 56 degrees of its direction at rest,
    because `turned` never calls such a triangle a fault. The others only keep some area.
    """

    def __init__(self, rest: np.ndarray, tris: np.ndarray) -> None:
        n = np.cross(*(rest[tris[:, k]] - rest[tris[:, 0]] for k in (1, 2)))
        size = np.linalg.norm(n, axis=1)
        self.t, self.n, self.size = tris, n / np.maximum(size, 1e-9)[:, None], np.maximum(size, 0.02)

    def corners(self, v: np.ndarray) -> list[np.ndarray]:
        return [v[..., self.t[:, k], :] for k in range(3)]

    def left(self, a, b, c, strict: np.ndarray, some=slice(None)) -> tuple[np.ndarray, np.ndarray]:
        """The share of its area that each triangle has left, and how that changes with twice the triangle's own area vector."""
        x = np.cross(b - a, c - a)
        long = np.sqrt((x**2).sum(-1)) + 1e-12
        n, size, lean = self.n[some], self.size[some], np.where(strict, 0.56, 0.0)
        return ((x * n).sum(-1) - lean * long) / size, (n - (lean / long)[..., None] * x) / size[:, None]

    @staticmethod
    def pull(a, b, c, m) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        """How a cost changes with the three corners, when `m` is how it changes with the area vector."""
        return np.cross(b - c, m), np.cross(c - a, m), np.cross(a - b, m)


def area(v: np.ndarray, which: np.ndarray) -> float:
    """The size of the triangles `which` of the skin, in the unit of `v` squared."""
    f = triangles()[1][which]
    return float(0.5 * np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1).sum())
