"""Lifts a garment off the surfaces below it without lumps.

Every point has a smallest lift that it needs. The lift of the whole garment is the smoothest one that is nowhere smaller
than that, like a sheet of springy cloth laid over the places that stick out. Rigid parts share one lift.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

from core import B


class Lift:
    """`reach` is how far a push spreads over the cloth, in metres. It can differ from point to point."""

    def __init__(self, v: np.ndarray, f: np.ndarray, reach=0.025, rigid: np.ndarray | None = None) -> None:
        n = len(v)
        # Rigid parts become one unknown each. `rigid` holds -1 for soft points and a number for each rigid part.
        rigid = np.full(n, -1) if rigid is None else np.asarray(rigid)
        soft = np.nonzero(rigid < 0)[0]
        kinds, of = np.unique(rigid[rigid >= 0], return_inverse=True)
        slot = np.empty(n, int)
        slot[soft] = np.arange(len(soft))
        slot[rigid >= 0] = len(soft) + of.ravel()
        self.slot, self.size = slot, len(soft) + len(kinds)
        p = sp.csr_matrix((np.ones(n), (np.arange(n), slot)), (n, self.size))
        area = np.maximum(B.areas(v, f), 1e-3 * np.median(B.areas(v, f)) + 1e-12)
        lap = B.laplacian(v, f)
        r = np.broadcast_to(np.asarray(reach, float), (n,))
        root = sp.diags(r)
        stiff = root @ lap @ root
        m = sp.diags(area)
        a = m + stiff
        # The energy of a sheet that resists bending and wants to go back: bends spread over about `reach`.
        k = a @ sp.diags(1 / area) @ a
        self.m = np.asarray(p.T @ area).ravel()
        self.k = (p.T @ k @ p).tocsc()
        self.rho = 12.0
        self.lu = sla.splu((self.k + self.rho * sp.diags(self.m)).tocsc())
        self.even = sla.splu((p.T @ (m + stiff) @ p).tocsc())
        self.area = area
        self.p = p

    def smooth(self, x: np.ndarray) -> np.ndarray:
        """The field `x` (points, or points x anything) without its small bumps."""
        y = np.asarray(x, float).reshape(len(x), -1)
        return self.even.solve(np.asarray(self.p.T @ (self.area[:, None] * y)))[self.slot].reshape(x.shape)

    def solve(self, need: np.ndarray, rounds: int = 60) -> np.ndarray:
        """The smoothest lift that is at least `need` everywhere. `need` is points, or points x bodies."""
        y = np.asarray(need, float).reshape(len(need), -1)
        low = np.full((self.size, y.shape[1]), -np.inf)
        np.maximum.at(low, self.slot, y)
        on = low.max(0) > 0
        z = np.zeros_like(low)
        if on.any():
            lo = low[:, on]
            x = np.maximum(lo, 0)
            u = np.zeros_like(x)
            for _ in range(rounds):
                s = self.lu.solve(self.rho * self.m[:, None] * (x - u))
                h = 1.6 * s + (1 - 1.6) * x
                x = np.maximum(h + u, lo)
                u += h - x
            # The last bit is taken from the sheet itself where it is free, so only the touching places are exact.
            z[:, on] = np.maximum(s, lo)
        return z[self.slot].reshape(need.shape)
