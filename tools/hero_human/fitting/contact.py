"""Measures how far the points of a garment are outside the surfaces below it, for many bodies at once.

Each garment point knows a fixed list of triangles that it may touch. The list is made once on the base body, so a point
on the inside of the left trouser leg never mistakes the right leg for its own.
"""
from __future__ import annotations

import numpy as np
import torch

from core import B

DEVICE = "cuda" if torch.cuda.is_available() else "cpu"


def tensor(x, kind=torch.float32) -> torch.Tensor:
    return torch.as_tensor(np.asarray(x), dtype=kind, device=DEVICE)


def vertex_normals(v: torch.Tensor, f: torch.Tensor) -> torch.Tensor:
    """Smooth normals of many bodies with the same triangles: bodies x points x 3."""
    p = v[:, f]
    n = torch.linalg.cross(p[:, :, 1] - p[:, :, 0], p[:, :, 2] - p[:, :, 0])
    out = torch.zeros_like(v)
    for k in range(3):
        out.index_add_(1, f[:, k], n)
    return torch.nn.functional.normalize(out, dim=2, eps=1e-20)


def closest_bary(p, a, b, c):
    """The shares of the corners a, b and c in the point of the triangle that is closest to p."""
    ab, ac, ap = b - a, c - a, p - a
    d1, d2 = (ab * ap).sum(-1), (ac * ap).sum(-1)
    bp, cp = p - b, p - c
    d3, d4, d5, d6 = (ab * bp).sum(-1), (ac * bp).sum(-1), (ab * cp).sum(-1), (ac * cp).sum(-1)
    va, vb, vc = d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2

    def ratio(x, y):
        return (x / torch.where(y.abs() < 1e-20, torch.ones_like(y), y)).clamp(0, 1)

    den = va + vb + vc
    v, w = ratio(vb, den), ratio(vc, den)
    z, o = torch.zeros_like(v), torch.ones_like(v)
    t1, t2, t3 = ratio(d4 - d3, (d4 - d3) + (d5 - d6)), ratio(d2, d2 - d6), ratio(d1, d1 - d3)
    for m, x, y in (
        ((va <= 0) & (d4 - d3 >= 0) & (d5 - d6 >= 0), 1 - t1, t1),
        ((vb <= 0) & (d2 >= 0) & (d6 <= 0), z, t2),
        ((vc <= 0) & (d1 >= 0) & (d3 <= 0), t3, z),
        ((d6 >= 0) & (d5 <= d6), z, o),
        ((d3 >= 0) & (d4 <= d3), o, z),
        ((d1 <= 0) & (d2 <= 0), z, z),
    ):
        v, w = torch.where(m, x, v), torch.where(m, y, w)
    return 1 - v - w, v, w


class Contact:
    """The points `p` of one mesh over the triangles `f` of another one, at rest at `v`.

    `toward` is each point's own outward direction. Only triangles that face about the same way are kept in its list.
    """

    def __init__(self, p, v, f, toward=None, near: int = 40, far: int = 16, cos: float = -0.2) -> None:
        p, v, f = np.asarray(p, float), np.asarray(v, float), np.asarray(f)
        mid = v[f].mean(1)
        fn = B.unit(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]))
        wide = min(len(f), 420)
        tree = B.cKDTree(mid)
        ids = np.empty((len(p), near + far), np.int64)
        for i in range(0, len(p), 4000):
            d, cand = tree.query(p[i : i + 4000], k=wide, workers=B.THREADS)
            if toward is not None:
                bad = (fn[cand] * toward[i : i + 4000, None]).sum(2) < cos
                order = np.argsort(d + 10.0 * bad, axis=1, kind="stable")
                cand = np.take_along_axis(cand, order, 1)
                good = wide - bad.sum(1)
            else:
                good = np.full(len(cand), wide)
            # The nearest ones, and some that are spread over the wider surroundings.
            spread = np.linspace(near, np.maximum(good - 1, near), far, axis=1).astype(int)
            near_ids = np.minimum(np.arange(near)[None], np.maximum(good - 1, 0)[:, None])
            pick = np.minimum(np.c_[near_ids, np.minimum(spread, np.maximum(good - 1, 0)[:, None])], wide - 1)
            ids[i : i + 4000] = np.take_along_axis(cand, pick, 1)
        self.ids, self.f = tensor(ids, torch.long), tensor(f, torch.long)
        self.count = len(p)

    def measure(self, p, v, more: bool = False):
        """The distance outside the surface for bodies x points. A point inside has a negative distance.

        With `more` it also returns the outward direction, the triangle and the corner shares of the closest place.
        """
        one = p.ndim == 2
        p, v = (x if torch.is_tensor(x) else tensor(x) for x in (p, v))
        if one:
            p, v = p[None], v[None]
        gaps, dirs, tris, shares = [], [], [], []
        step = max(1, int(1.2e6 / max(self.ids.numel(), 1)))
        for i in range(0, len(p), step):
            q, s = p[i : i + step], v[i : i + step]
            vn = vertex_normals(s, self.f)
            t = self.f[self.ids]                                       # points x list x 3
            a, b, c = (s[:, t[..., k]] for k in range(3))
            x, y, z = closest_bary(q[:, :, None], a, b, c)
            at = x[..., None] * a + y[..., None] * b + z[..., None] * c
            d = ((at - q[:, :, None]) ** 2).sum(-1)
            k = d.argmin(2)
            g = lambda m: torch.gather(m, 2, k[..., None]).squeeze(2)  # noqa: E731
            g3 = lambda m: torch.gather(m, 2, k[..., None, None].expand(-1, -1, 1, 3)).squeeze(2)  # noqa: E731
            tri = torch.gather(self.ids[None].expand(len(q), -1, -1), 2, k[..., None]).squeeze(2)
            w = torch.stack([g(x), g(y), g(z)], -1)
            corner = self.f[tri]
            n = sum(w[..., j, None] * torch.gather(vn, 1, corner[..., j, None].expand(-1, -1, 3)) for j in range(3))
            n = torch.nn.functional.normalize(n, dim=2, eps=1e-20)
            out = q - g3(at)
            far = d.gather(2, k[..., None]).squeeze(2).sqrt()
            # Only a point straight below the skin is inside. A point beside the edge of its list of triangles is not.
            gaps.append(torch.where((out * n).sum(-1) < -0.4 * far, -far, far))
            if more:
                dirs.append(n)
                tris.append(tri)
                shares.append(w)
        cat = lambda x: (torch.cat(x)[0] if one else torch.cat(x)).cpu().numpy()  # noqa: E731
        if not more:
            return cat(gaps).astype(np.float64)
        return cat(gaps).astype(np.float64), cat(dirs).astype(np.float64), cat(tris), cat(shares).astype(np.float64)
