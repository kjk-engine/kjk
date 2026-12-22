"""Keeps the layers of clothes in order: a jacket stays over its shirt, and a pocket stays on its trousers.

From every point of the cloth, a ray goes inward to the skin and another one goes outward. Where a ray meets cloth, those
two places belong together for good. The upper one must stay above the lower one on every body.
"""
from __future__ import annotations

import numpy as np

import rays

DEEP = 0.009       # Parts of one outfit that pass deeper through each other have no clear order there.
DEEP_BELOW = 0.030  # Between two outfits the order is known, so a hem is brought out of a shoe from this deep.


class Layers:
    """`below` holds the outfits that are worn under this one. They always lie further in, and they never move."""

    def __init__(self, v, f, out, part, below=None, reach: float = 0.07, want: float = 2e-3) -> None:
        self.own, self.low = len(v), None
        above = None
        if below is not None:
            above = np.r_[np.ones(part.max() + 1), np.zeros(below.part.max() + 1)]
            f, part = np.concatenate([f, below.f + len(v)]), np.concatenate([part, below.part + part.max() + 1])
            v, out = np.concatenate([v, below.v]), np.concatenate([out, below.out])
            self.low = below.v, below.out
        n = len(v)
        rows = []
        for sign in (-1.0, 1.0):
            way = sign * out
            # A ray starts a little way off, so it does not meet the triangles around its own point.
            d, t = rays.first_hit(v + 2e-4 * way, way, v, f, reach)
            own = np.isfinite(d)
            own[own] = ~(f[t[own]] == np.nonzero(own)[0][:, None]).any(1)
            i = np.nonzero(own)[0]
            hit = v[i] + (d[i, None] + 2e-4) * way[i]
            s = rays.shares_at(hit, v, f[t[i]])
            # Layers lie flat on each other and face the same way outward. The other trouser leg does not.
            flat = np.abs((_face_normals(v, f)[t[i]] * out[i]).sum(1)) > 0.25
            flat &= (np.einsum("mk,mkc->mc", s, out[f[t[i]]]) * out[i]).sum(1) > 0.6
            i, t3, s, h = i[flat], f[t[i]][flat], s[flat], d[i][flat] + 2e-4
            me = np.stack([i, i, i], 1)
            one = np.tile([1.0, 0, 0], (len(i), 1))
            rows.append((me, one, t3, s, h) if sign < 0 else (t3, s, me, one, h))
        up, uw, lo, lw, h = (np.concatenate([r[k] for r in rows]) for k in range(5))
        a, b = part[up[:, 0]], part[lo[:, 0]]
        flip = self._wrong(a, b, above)
        # Parts that pass deep through each other are no layers at that place, for example two collars.
        two = np.zeros(len(a), bool) if above is None else above[a] != above[b]
        ok = ~flip | (h < np.where(two, DEEP_BELOW, DEEP))
        up, uw, lo, lw, h, a, b, flip = (x[ok] for x in (up, uw, lo, lw, h, a, b, flip))
        self.up, self.uw = np.where(flip[:, None], lo, up), np.where(flip[:, None], lw, uw)
        self.lo, self.lw = np.where(flip[:, None], up, lo), np.where(flip[:, None], uw, lw)
        if below is not None:
            # The lower outfits are in order among themselves.
            mine = self.up[:, 0] < self.own
            for k in ("up", "uw", "lo", "lw"):
                setattr(self, k, getattr(self, k)[mine])
            flip, h, a, b = flip[mine], h[mine], a[mine], b[mine]
        # Layers that nearly touch in the original may stay that close.
        self.want = np.where(flip, want, np.clip(h, 5e-4, want))
        self.start = np.where(flip, -h, h)
        self.count = n
        self.apart = a != b

    def add(self, other: "Layers") -> None:
        """Takes over the pairs of places that were found on a later form of the same garment."""
        for k in ("up", "uw", "lo", "lw", "want", "start", "apart"):
            setattr(self, k, np.concatenate([getattr(self, k), getattr(other, k)]))

    @staticmethod
    def _wrong(a, b, above):
        """Where two parts pass through each other in the original, the order of most of their points decides."""
        flip = np.zeros(len(a), bool)
        for x, y in {(min(p), max(p)) for p in zip(a.tolist(), b.tolist()) if p[0] != p[1]}:
            xy, yx = (a == x) & (b == y), (a == y) & (b == x)
            if above is not None and above[x] != above[y]:
                flip |= yx if above[x] > above[y] else xy
            else:
                flip |= yx if xy.sum() >= yx.sum() else xy
        return flip

    def with_low(self, x: np.ndarray, out: np.ndarray):
        """The garment together with the lower outfits, as they were set with `put_low`."""
        return (x, out) if self.low is None else (np.concatenate([x, self.low[0]]), np.concatenate([out, self.low[1]]))

    def put_low(self, v: np.ndarray, out: np.ndarray) -> None:
        """Tells where the lower outfits are on the body or in the pose that is looked at next."""
        self.low = v, out

    def levels(self, part) -> np.ndarray:
        """For each point, how many pieces of cloth lie below its own piece."""
        if self.low is not None:
            part = np.concatenate([part, np.full(len(self.low[0]), part.max() + 1)])
        pairs = {(int(a), int(b)) for a, b in zip(part[self.up[self.apart][:, 0]], part[self.lo[self.apart][:, 0]])}
        level = {int(p): 0 for p in np.unique(part)}
        for _ in range(len(level)):
            for a, b in pairs:
                if (b, a) not in pairs:
                    level[a] = min(max(level[a], level[b] + 1), len(level))
        return np.array([level[int(p)] for p in part[: self.own]])

    def apart_by(self, x: np.ndarray, out: np.ndarray) -> np.ndarray:
        """How far each upper place is above its lower place now."""
        x, out = self.with_low(x, out)
        d = np.einsum("mk,mkc->mc", self.uw, x[self.up]) - np.einsum("mk,mkc->mc", self.lw, x[self.lo])
        n = np.einsum("mk,mkc->mc", self.uw, out[self.up])
        return (d * n).sum(1) / np.maximum(np.linalg.norm(n, axis=1), 1e-9)

    def need(self, x: np.ndarray, out: np.ndarray) -> np.ndarray:
        """How far each point has to be lifted so that every upper place lies above its lower place."""
        miss = self.want - self.apart_by(x, out)
        need = np.full(self.count, -1.0)
        for k in range(3):
            on = self.uw[:, k] > 1e-3
            np.maximum.at(need, self.up[on, k], miss[on])
        return need[: self.own]


def _face_normals(v, f):
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-20)
