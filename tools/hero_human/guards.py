"""Limits for sliders that are used together. Each slider is safe on its own, but a low brow, a heavy brow ridge and a full lid
fold can add up until the brow covers the eye. A guard notices that and lifts the brow by the missing amount.

Everything here is a plain sum of the channel weights, so Studio can work it out at once for any mix of sliders and faces.
"""
from __future__ import annotations

import numpy as np
from scipy.spatial import cKDTree

import common as c
import expressions as ex

# How far, in mm, the skin above the eye may hang below the edge of the upper lid.
HANG = 0.9
LIFT = {"face:lid_fold:neg": 0.30, "face:brow_height:pos": 0.10, "face:brow_ridge:neg": 0.10}


class Brow:
    """Keeps the skin above the eye from covering the eye."""

    label = "The brow must not cover the eye"

    def __init__(self, v0: np.ndarray, lift: np.ndarray) -> None:
        """`v0` is the head without its place on a body, and `lift` is what the channels in `LIFT` do together."""
        g = c.gnm()
        skin = g.group("skin") & ~g.group("mouth_sock") & ~g.group("eye_sockets")
        self.rows = []
        x, y, z = v0.T
        for side in "lr":
            ring = ex.lid_ring(side)
            r = v0[ring]
            lo, hi = r[:, 0].min(), r[:, 0].max()
            lid = ring[r[:, 1] > r[:, 1].mean()]
            lid = lid[np.argsort(x[lid])]
            wide = hi - lo
            on = skin & (x > lo + 0.12 * wide) & (x < hi - 0.12 * wide) & (z > r[:, 2].min() - 0.004)
            on &= (y > np.interp(x, x[lid], y[lid]) - 0.0005) & (y < r[:, 1].max() + 0.016)
            at = np.nonzero(on)[0]
            k = np.clip(np.searchsorted(x[lid], x[at]), 1, len(lid) - 1)
            a, b = lid[k - 1], lid[k]
            self.rows.append((at, a, b, (x[at] - x[a]) / (x[b] - x[a])))
        self.at, self.a, self.b, self.t = (np.concatenate(q) for q in zip(*self.rows))
        now, gain = self.gap(v0), self.gap(lift)
        # Skin on the lid itself moves with the lid, so nothing has to lift it.
        use = gain > 0.25
        self.at, self.a, self.b, self.t = self.at[use], self.a[use], self.b[use], self.t[use]
        self.gain = gain[use]
        self.base = (now[use] - np.minimum(-HANG, now[use] - 0.4)) / self.gain

    def gap(self, v: np.ndarray) -> np.ndarray:
        """How far each point lies above the lid's edge below it, in mm."""
        return (v[self.at, 1] - (v[self.a, 1] * (1 - self.t) + v[self.b, 1] * self.t)) * 1000

    def of(self, move: np.ndarray, whole_face: bool = False) -> np.ndarray:
        """What one channel does to every row. A complete face may have a heavy brow of its own and never sets off the guard."""
        q = self.gap(move) / self.gain
        return np.maximum(q, -self.base) if whole_face else q


class Teeth:
    """Keeps the teeth, the gums and the lining of the mouth inside the cheeks and the chin when a face gets very narrow."""

    label = "The teeth must stay inside the cheeks"
    channel = "fix:teeth"
    # How much of the skin's thickness, in mm, must stay in front of the gums, and how much smaller one unit of the channel makes them.
    KEEP, SHRINK = 1.6, 0.03

    def __init__(self, v0: np.ndarray) -> None:
        """`v0` is the head on its body."""
        g = c.gnm()
        hard = g.group("upper_teeth_and_gums") | g.group("lower_teeth_and_gums") | g.group("tongue")
        skin = np.nonzero(g.group("skin_exterior"))[0]
        middle = v0[hard].mean(0) * [0, 1, 1]
        middle[2] = np.percentile(v0[hard, 2], 15)
        # The lining hangs on the lips. It follows the teeth from 6 mm behind the lips on.
        sock = g.group("mouth_sock")
        lips = g.group("upper_lip") | g.group("lower_lip")
        deep = c.smoothstep(0.003, 0.009, cKDTree(v0[lips]).query(v0)[0])
        follow = np.where(hard, 1.0, np.where(sock, deep, 0.0))
        self.lift = (follow * self.SHRINK)[:, None] * (middle - v0)
        f = np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]])
        self.faces, self.skin, self.inner = f[np.all(g.group("skin_exterior")[f], axis=1)], skin, np.nonzero(follow > 0.5)[0]
        self.middle = middle
        gap, near, normal = self.look(v0)
        on = np.isfinite(gap)
        self.p, self.s, self.n = self.inner[on], near[on], normal[on]
        gain = -np.einsum("ij,ij->i", self.n, self.lift[self.p]) * 1000
        use = gain > 0.3
        self.p, self.s, self.n, self.gain, gap = self.p[use], self.s[use], self.n[use], gain[use], gap[on][use]
        self.base = (gap - np.minimum(self.KEEP, gap - 0.4)) / self.gain

    def look(self, v: np.ndarray):
        """For every inner point the distance in mm to the outer skin in front of it, and the point and the normal of that skin."""
        normal = c.smooth_normals(v, self.faces)
        a, k = v[self.inner], self.skin
        if np.einsum("ij,ij->i", normal[k], v[k] - v[k].mean(0)).mean() < 0:
            normal = -normal
        far, i = cKDTree(v[k]).query(a, k=24)
        s = k[i]
        d = v[s] - a[:, None]
        along = np.einsum("ijk,ijk->ij", normal[s], d)
        aside = np.sqrt(np.maximum((d**2).sum(-1) - along**2, 0))
        out = a - self.middle
        out /= np.linalg.norm(out, axis=1, keepdims=True)
        # Skin that faces the teeth, such as the inside of a lip, does not count.
        ok = (far < 0.014) & (aside < 0.0035) & (np.einsum("ijk,ik->ij", normal[s], out) > 0.35)
        along = np.where(ok, along, np.inf)
        best = np.abs(along).argmin(1)
        row = np.arange(len(a))
        return along[row, best] * 1000, s[row, best], normal[s[row, best]]

    def of(self, move: np.ndarray, whole_face: bool = False) -> np.ndarray:
        """What one channel does to every row. A complete face may set off this guard, because its teeth are only an estimate."""
        return np.einsum("ij,ij->i", self.n, move[self.s] - move[self.p]) * 1000 / self.gain


def weight(base: np.ndarray, total: np.ndarray) -> float:
    return max(0.0, float(-(base + total).min()))


def table(guard: Brow | Teeth, channels: dict[str, np.ndarray], samples: np.ndarray) -> dict:
    """The guard for the bank. `samples` holds random channel weights, one line each, that show which rows ever matter."""
    names = list(channels)
    m = np.array([channels[n] for n in names])
    left = guard.base + samples @ m
    rows = np.unique(left.argmin(1)[left.min(1) < 0.3])
    return {
        "label": guard.label,
        "add": {guard.channel: 1.0} if isinstance(guard, Teeth) else LIFT,
        "rows": [
            {"base": round(float(guard.base[r]), 4), "of": {n: round(float(m[k, r]), 4) for k, n in enumerate(names) if abs(m[k, r]) > 2e-3}}
            for r in rows
        ],
    }
