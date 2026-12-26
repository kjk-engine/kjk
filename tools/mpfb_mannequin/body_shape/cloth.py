"""How the underwear follows a change of the body.

Every point of the underwear lies near a line between two points of the skin, and moves with them. That alone lets
the cloth sink into the skin where the skin bends more than the cloth, so each change also gets a smooth push outward
that brings back the distance the cloth had. The edges of the cloth get an extra smoothing, so that they stay straight.
That smoothing can leave an edge standing off the skin, so the edges are pulled back until they lie flat again.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import base as B


class Cloth:
    def __init__(self, v: np.ndarray, f: np.ndarray, undw: dict) -> None:
        """`v` is the skin that the underwear was made on."""
        self.v, self.f = np.asarray(v, np.float64), np.asarray(f)
        self.u, self.t = np.asarray(undw["V"], np.float64), np.asarray(undw["T"])
        self.a, self.b, self.m = undw["prov_a"], undw["prov_b"], np.asarray(undw["prov_t"], np.float64)[:, None]
        # Points that share a place belong together, also across texture seams.
        _, first, self.weld = np.unique(np.round(self.u * 1e4).astype(np.int64), axis=0, return_index=True, return_inverse=True)
        self.weld = self.weld.ravel()
        self.first = first
        n = len(first)
        e = B.edges(self.weld[self.t])
        e = e[e[:, 0] != e[:, 1]]
        g = sp.coo_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
        # Smooths over about three rows of points.
        lap = sp.diags(np.asarray(g.sum(1)).ravel()) - g
        soft = sp.eye(n) + 1.2 * lap
        self.lu = sla.splu(soft.tocsc())
        # The rims: the open edges and the rolled lips beside them. They are stiff, as elastic is.
        t = self.weld[self.t]
        k = np.sort(np.concatenate([t[:, [0, 1]], t[:, [1, 2]], t[:, [2, 0]]]), 1)
        k, times = np.unique(k[k[:, 0] != k[:, 1]], axis=0, return_counts=True)
        open_ = np.zeros(n, bool)
        open_[k[times == 1].ravel()] = True
        self.open = open_
        rim = open_ | (g @ open_.astype(float) > 0)
        r = e[rim[e].all(1)]
        gr = sp.coo_matrix((np.ones(2 * len(r)), (np.r_[r[:, 0], r[:, 1]], np.r_[r[:, 1], r[:, 0]])), (n, n)).tocsr()
        self.stiff = sla.splu((soft + 25.0 * (sp.diags(np.asarray(gr.sum(1)).ravel()) - gr)).tocsc())
        self.count = np.bincount(self.weld)
        # 1 on the rims, fading to 0 about four rows of points into the cloth.
        self.hem = np.clip(2.5 * self.lu.solve(rim.astype(float)), 0, 1)[self.weld]
        # Only the skin around the underwear is searched.
        near = B.cKDTree(self.u).query(self.v[self.f].mean(1), distance_upper_bound=0.045)[0] < 0.045
        self.skin = self.f[near]
        self.gap0 = self.gap(np.zeros_like(self.v), np.zeros_like(self.u))

    def smooth(self, x: np.ndarray, stiff: bool = False) -> np.ndarray:
        one = np.stack([np.bincount(self.weld, c) for c in np.atleast_2d(x.T)], 1) / self.count[:, None]
        return (self.stiff if stiff else self.lu).solve(one)[self.weld].reshape(x.shape)

    def at(self, x: np.ndarray) -> np.ndarray:
        """A field of the skin, read at the cloth's points."""
        return (1 - self.m) * x[self.a] + self.m * x[self.b]

    def gap(self, d: np.ndarray, du: np.ndarray) -> np.ndarray:
        """How far each point of the cloth is outside the skin, in metres."""
        x = self.v + d
        return B.Surface(x, self.skin, 12).closest(self.u + du, B.unit(self.at(B.normals(x, self.skin))), 0.0)[3]

    def follow(self, d: np.ndarray, push: bool = True) -> np.ndarray:
        """The movement of the cloth for a movement of the skin."""
        du = self.at(d)
        # A rim keeps its line: up and down it moves evenly, while it still follows the skin in and out.
        du = np.stack([self.smooth(du[:, 0]), self.smooth(du[:, 1], True), self.smooth(du[:, 2])], 1)
        if not push or np.abs(du).max() < 1e-5:
            return du
        n = B.unit(self.smooth(self.at(B.normals(self.v + d, self.skin))))
        # A little more room than before, because sliders add up: 6 percent of the outward movement.
        want = self.gap0 + 0.06 * np.maximum((du * n).sum(1), 0)
        du = self._push(d, du, n, want, True)
        for _ in range(4):
            off = np.maximum(self.gap(d, du) - want - 0.001, 0) * self.hem
            du = self._push(d, du - (0.8 * self.smooth(off))[:, None] * n, n, want, False)
        return du

    def _push(self, d, du, n, want, stiff: bool) -> np.ndarray:
        for _ in range(6):
            miss = np.maximum(want - self.gap(d, du), 0)
            if miss.max() < 1e-4:
                break
            near = miss
            # The push has to reach the worst point in full, so it is spread before it is smoothed.
            for _ in range(2):
                near = np.maximum(near, self.smooth(near))
            du = du + (1.15 * self.smooth(near, stiff))[:, None] * n
        return du
