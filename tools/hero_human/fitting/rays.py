"""Shoots many rays against a mesh on the graphics card."""
from __future__ import annotations

import numpy as np

from contact import tensor, torch


def first_hit(origin, way, v, f, far: float, near: float = 1e-5, group=None, block: int = 384):
    """The distance to the first triangle that each ray hits, and that triangle. Rays that hit nothing get inf and -1.

    `group` may hold two arrays, a number for each ray and one for each triangle. Rays pass through triangles of their own number.
    """
    o, d = tensor(origin), tensor(way)
    v, f = (v if torch.is_tensor(v) else tensor(v)), tensor(f, torch.long)
    n = len(o)
    dist = torch.full((n,), float("inf"), device=o.device)
    tri = torch.full((n,), -1, dtype=torch.long, device=o.device)
    if not n or not len(f):
        return dist.cpu().numpy(), tri.cpu().numpy()
    a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    low, high = torch.minimum(torch.minimum(a, b), c), torch.maximum(torch.maximum(a, b), c)
    # Rays that start close to each other share one list of triangles.
    order = torch.argsort(_code(o))
    own = None if group is None else (tensor(group[0], torch.long), tensor(group[1], torch.long))
    for i in range(0, n, block):
        k = order[i : i + block]
        p, w = o[k], d[k]
        q = p + far * w
        lo, hi = torch.minimum(p, q).amin(0) - 1e-4, torch.maximum(p, q).amax(0) + 1e-4
        t = torch.nonzero(((low <= hi) & (high >= lo)).all(1)).squeeze(1)
        for j in range(0, len(t), 24000):
            s = t[j : j + 24000]
            e1, e2 = (b[s] - a[s])[None], (c[s] - a[s])[None]
            h = torch.linalg.cross(w[:, None].expand(-1, len(s), -1), e2.expand(len(k), -1, -1))
            det = (e1 * h).sum(2)
            inv = 1 / torch.where(det.abs() < 1e-14, torch.full_like(det, float("inf")), det)
            r = p[:, None] - a[s][None]
            x = (r * h).sum(2) * inv
            g = torch.linalg.cross(r, e1.expand(len(k), -1, -1))
            y = (w[:, None] * g).sum(2) * inv
            z = (e2 * g).sum(2) * inv
            ok = (x >= -1e-5) & (y >= -1e-5) & (x + y <= 1 + 1e-5) & (z > near) & (z < far) & (inv != 0)
            if own is not None:
                ok &= own[0][k][:, None] != own[1][s][None]
            z = torch.where(ok, z, torch.full_like(z, float("inf")))
            m, at = z.min(1)
            better = m < dist[k]
            dist[k] = torch.where(better, m, dist[k])
            tri[k] = torch.where(better, s[at], tri[k])
    return dist.cpu().numpy().astype(np.float64), tri.cpu().numpy()


def _code(p):
    """A number for each place, so that close places get close numbers."""
    q = ((p - p.amin(0)) / (p.amax(0) - p.amin(0)).amax().clamp(min=1e-9) * 1023).long()
    out = torch.zeros(len(p), dtype=torch.long, device=p.device)
    for bit in range(10):
        for ax in range(3):
            out |= ((q[:, ax] >> bit) & 1) << (3 * bit + ax)
    return out


def shares_at(p: np.ndarray, v: np.ndarray, f3: np.ndarray) -> np.ndarray:
    """The shares of the three corners in points that lie on their triangles."""
    a, b, c = v[f3[:, 0]], v[f3[:, 1]], v[f3[:, 2]]
    n = np.cross(b - a, c - a)
    k = np.maximum((n * n).sum(1), 1e-30)
    u = (np.cross(c - b, p - b) * n).sum(1) / k
    w = (np.cross(a - c, p - c) * n).sum(1) / k
    s = np.clip(np.stack([u, w, 1 - u - w], 1), 0, 1)
    return s / np.maximum(s.sum(1, keepdims=True), 1e-9)


def inside(p: np.ndarray, v: np.ndarray, f: np.ndarray, count: int = 9) -> np.ndarray:
    """Whether each point lies inside a body. From inside, most lines first meet the back of a triangle."""
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    way = np.random.default_rng(5).normal(size=(count, 3))
    back = np.zeros(len(p))
    for w in way / np.linalg.norm(way, axis=1, keepdims=True):
        t = first_hit(p, np.tile(w, (len(p), 1)), v, f, 3.0, 1e-5)[1]
        back += (t >= 0) & ((n[t] @ w) > 0)
    return back > 0.6 * count


def backed(v: np.ndarray, f: np.ndarray, room: float = 0.004) -> np.ndarray:
    """The triangles that have more cloth of the same garment close behind them. Their back is never seen, and a lining would poke out."""
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
    out = np.zeros(len(f), int)
    for s in ((1 / 3, 1 / 3, 1 / 3), (0.8, 0.1, 0.1), (0.1, 0.8, 0.1), (0.1, 0.1, 0.8)):
        p = np.einsum("k,fkc->fc", np.array(s), v[f])
        out += first_hit(p - 2e-5 * n, -n, v, f, room, 1e-5)[1] >= 0
    return out >= 2
