"""Lets loose cloth span the hollows of the body, such as the one between the breasts, instead of clinging to them.

The cloth is treated like a sheet that is stretched around the trunk or the limb. It may leave the body, but it never goes
closer to it. Folds and seams are taken out before the sheet is stretched, so they are not pulled flat.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import core as c
import register as r

# How much of each hollow the cloth spans, for every layer.
TAUT = {"skin": 0.0, "under": 0.35, "middle": 0.7, "outer": 0.9, "belt": 0.9}


def limb_way(x: np.ndarray, joints: dict) -> np.ndarray:
    """The direction of the trunk or the limb at each point."""
    parts = {k: None for k in joints if k[:-2] in ("upperarm", "forearm", "hand", "thigh", "shin", "foot")}
    names, w = r.limb_shares(x, joints, {"trunk": None, **parts})
    ways = [np.array([0.0, 1.0, 0.0])]
    for k in names[1:]:
        part, side = k.rsplit("_", 1)
        ways.append(-c.unit(joints[f"{r.NEXT[part]}_{side}"] - joints[k]))
    return c.unit(w @ np.array(ways))


def hoop(x: np.ndarray, f: np.ndarray, around: np.ndarray, across: float = 0.04) -> sp.csr_matrix:
    """The stiffness of a sheet that is stretched around the body and only weakly along it."""
    p = x[f]
    n = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    twice = np.maximum(np.linalg.norm(n, axis=1), 1e-12)
    n = n / twice[:, None]
    grad = np.stack([np.cross(n, p[:, (k + 2) % 3] - p[:, (k + 1) % 3]) / twice[:, None] for k in range(3)], 1)
    h = around[f].mean(1)
    h = c.unit(h - (h * n).sum(1, keepdims=True) * n)
    along = np.einsum("tkc,tc->tk", grad, h)
    k = along[:, :, None] * along[:, None] + across * np.einsum("tic,tjc->tij", grad, grad)
    k *= 0.5 * twice[:, None, None]
    i, j = np.repeat(f, 3, 1).ravel(), np.tile(f, (1, 3)).ravel()
    return sp.csr_matrix((k.ravel(), (i, j)), (len(x), len(x)))


class Hollows:
    def __init__(self, fit) -> None:
        self.fit = fit
        self.much = fit.settings.get("taut", TAUT[fit.settings.get("layer", "middle")])
        if fit.settings.get("slot") in ("feet", "hands", "head") and "taut" not in fit.settings:
            self.much = 0.0
        if not self.much:
            return
        x, n = fit.x, fit.out
        around = c.unit(np.cross(limb_way(x, fit.skin.joints), n))
        k = hoop(x, fit.f, around)
        area = np.maximum(c.B.areas(x, fit.f), 1e-9)
        q = sum(a @ k @ a for a in (sp.diags(n[:, i]) for i in range(3)))
        # A weak pull back keeps the sheet from filling very wide hollows.
        self.q = (q + sp.diags(area / 0.12**2)).tocsc()
        self.k, self.n = k, n
        self.rho = sp.diags(area * 400.0)
        self.lu = sla.splu((self.q + self.rho).tocsc())
        self.free = self.off_the_edges()
        self.base = self.fill(x[None])[0]

    def off_the_edges(self, wide: float = 0.08) -> np.ndarray:
        """The edge of a panel that lies on another piece of cloth stays down on it, or one could look in below it."""
        lay, x = self.fit.layers, self.fit.x
        upper = lay.up[lay.apart][lay.uw[lay.apart] > 0.5]
        # Free edges over lower outfits stay down as well.
        rim = np.intersect1d(np.unique(c.open_edges(self.fit.f)), upper)
        if not len(rim):
            return np.ones(len(x))
        return c.smoothstep(0.01, wide, c.B.cKDTree(x[rim]).query(x)[0])

    def fill(self, x: np.ndarray, rounds: int = 40) -> np.ndarray:
        """How far the cloth stands off its own form on each body: bodies x points."""
        s = self.fit.lift.smooth(x.transpose(1, 0, 2).reshape(len(self.n), -1)).reshape(len(self.n), len(x), 3)
        pull = -np.stack([(self.n * (self.k @ s[:, b])).sum(1) for b in range(len(x))], 1)
        z = np.zeros_like(pull)
        u = np.zeros_like(pull)
        for _ in range(rounds):
            h = self.lu.solve(pull + self.rho @ (z - u))
            z = np.maximum(h + u, 0)
            u += h - z
        # The sheet itself is smooth. The cut at zero is not, so its edge is rounded.
        return self.much * self.free * np.maximum(self.fit.lift.smooth(z), 0).T

    def on_base(self) -> None:
        if self.much:
            self.fit.x = self.fit.x + self.base[:, None] * self.n

    def on_channels(self, d: np.ndarray, start: np.ndarray) -> np.ndarray:
        """The change of the spanned hollows for the moves `d` of all channels. `start` is the cloth before it spanned anything."""
        if not self.much:
            return d
        more = self.fill(start + d) - self.base
        more[np.abs(more) < 2e-5] = 0
        return d + more[..., None] * self.n
