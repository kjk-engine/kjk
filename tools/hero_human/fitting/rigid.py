"""Finds the hard parts of a garment, such as buckles, buttons and soles, and lets them move only as one piece.

Connected pieces under 10 cm are hard. An outfit file can name more: {"piece": 3}, {"material": "metal"} or
{"box": [[x, y, z], [x, y, z]]} in metres on our body. "soft" takes the same entries and makes a part soft again.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp

import core as c

SMALL = 0.10


def chosen(g: c.Garment, v: np.ndarray, part: np.ndarray, rule: dict) -> np.ndarray:
    """The points that one entry of an outfit file means."""
    on = np.ones(len(v), bool)
    if "piece" in rule:
        on &= np.isin(part, np.atleast_1d(rule["piece"]))
    if "material" in rule:
        ids = [i for i, m in enumerate(g.materials) if rule["material"].lower() in m.name.lower()]
        used = np.zeros(len(v), bool)
        used[g.f[np.isin(g.mat, ids)].ravel()] = True
        on &= used
    if "box" in rule:
        lo, hi = np.sort(np.array(rule["box"], float), 0)
        on &= ((v >= lo) & (v <= hi)).all(1)
    return on


def find(g: c.Garment, v: np.ndarray, part: np.ndarray, settings: dict) -> np.ndarray:
    """A number for the hard part of each point, or -1 where the garment is soft."""
    out = np.full(len(v), -1)
    count = 0
    for p in np.unique(part):
        i = np.nonzero(part == p)[0]
        if len(i) > 2 and np.ptp(v[i], axis=0).max() < SMALL:
            out[i], count = count, count + 1
    near = c.adjacency(g.f, len(v))
    for rule in settings.get("rigid", []):
        on = chosen(g, v, part, rule)
        # Each connected part of the choice is a hard part of its own, for example the left and the right knee plate.
        from scipy.sparse.csgraph import connected_components

        ids = np.nonzero(on)[0]
        k, of = connected_components(near[ids][:, ids], directed=False)
        out[ids] = count + of
        count += k
    for rule in settings.get("soft", []):
        out[chosen(g, v, part, rule)] = -1
    if c.has_shoes(settings) and settings.get("soles", True):
        out = soles(v, g.f, out, count)
    return out


def soles(v, f, out, count, height: float = 0.022):
    """The lowest 2.2 cm of each shoe are its sole."""
    for sign in (1, -1):
        foot = sign * v[:, 0] > 0
        if foot.any():
            on = foot & (v[:, 1] < v[foot, 1].min() + height)
            out[on & (out < 0)] = count
            count += 1
    return out


class Rigid:
    """Turns any movement of the garment into one that keeps its hard parts in form."""

    def __init__(self, v: np.ndarray, f: np.ndarray, of: np.ndarray, border: float = 0.015) -> None:
        self.of, self.parts = of, []
        n = len(v)
        near = c.adjacency(f, n)
        for k in np.unique(of[of >= 0]):
            i = np.nonzero(of == k)[0]
            a, middle = self._ways(v[i])
            w = np.full(len(i), 1.0 / len(i))
            inv = np.linalg.pinv(a.T @ (np.repeat(w, 3)[:, None] * a), rcond=1e-7) @ (a.T * np.repeat(w, 3))
            # A hard part inside soft cloth goes over into the cloth within a narrow border.
            soft = np.zeros(n, bool)
            soft[near[i].indices] = True
            soft &= of < 0
            edge = np.zeros(0, int)
            if soft.any():
                d = c.B.cKDTree(v[i]).query(v, distance_upper_bound=border)[0]
                edge = np.nonzero(np.isfinite(d) & (of < 0) & self._linked(near, soft, d))[0]
                fade = 1 - c.smoothstep(0, border, d[edge])
            else:
                fade = np.zeros(0)
            self.parts.append((i, a, inv, edge, self._ways(v[edge], middle)[0], fade))

    @staticmethod
    def _linked(near, start, d):
        """The points that can be reached from the hard part without leaving its border."""
        ok = np.isfinite(d)
        on = start & ok
        while True:
            more = (near @ on.astype(float) > 0) & ok | on
            if more.sum() == on.sum():
                return on
            on = more

    @staticmethod
    def _ways(p, middle=None):
        """The seven ways a stiff body can go: three moves, three turns and a change of size."""
        m = p.mean(0) if middle is None else middle
        q = p - m
        a = np.zeros((len(p), 3, 7))
        a[:, range(3), range(3)] = 1
        for k, e in enumerate(np.eye(3)):
            a[:, :, 3 + k] = np.cross(e, q)
        a[:, :, 6] = q
        return a.reshape(-1, 7), m

    def hold(self, d: np.ndarray) -> np.ndarray:
        """`d` is points x 3 or bodies x points x 3."""
        one = d.ndim == 2
        out = np.array(d[None] if one else d, float)
        for i, a, inv, edge, ae, fade in self.parts:
            x = np.einsum("kr,br->bk", inv, out[:, i].reshape(len(out), -1))
            out[:, i] = np.einsum("rk,bk->br", a, x).reshape(len(out), -1, 3)
            if len(edge):
                e = np.einsum("rk,bk->br", ae, x).reshape(len(out), -1, 3)
                out[:, edge] += fade[None, :, None] * (e - out[:, edge])
        return out[0] if one else out

    def place(self, source: np.ndarray, goal: np.ndarray) -> np.ndarray:
        """The hard parts of `source`, turned and sized as a whole so that they lie where `goal` has them."""
        out = goal.copy()
        for i, *_ in self.parts:
            k, r, t = c.similarity(source[i], goal[i])
            out[i] = k * source[i] @ r.T + t
        return out


def mean_of(of: np.ndarray, w: np.ndarray) -> np.ndarray:
    """Gives all points of a hard part the same values, such as one set of skin weights."""
    out = w.copy()
    hard = of >= 0
    if hard.any():
        ids, slot = np.unique(of[hard], return_inverse=True)
        slot = slot.ravel()
        m = sp.coo_matrix((np.ones(len(slot)), (slot, np.arange(len(slot)))), (len(ids), len(slot))).tocsr()
        out[hard] = (m @ w[hard] / np.bincount(slot)[:, None])[slot]
    return out
