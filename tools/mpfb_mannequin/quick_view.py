"""Draws a mesh into a small picture without a graphics card, for a quick look at the shape of a joint."""
from __future__ import annotations

import numpy as np


def draw(V: np.ndarray, F: np.ndarray, look, ahead, up=(0.0, 1.0, 0.0), tall: float = 0.6, size: int = 360, tint=(0.86, 0.70, 0.60), paint=None) -> np.ndarray:
    """The mesh as seen along `ahead`, with `look` in the middle. `paint` holds a colour for each point (0 to 1)."""
    ahead = np.asarray(ahead, float) / np.linalg.norm(ahead)
    right = np.cross(ahead, up)
    right /= np.linalg.norm(right)
    up = np.cross(right, ahead)
    scale = size / tall
    p = V - look
    xyz = np.stack([size / 2 + p @ right * scale, size / 2 - p @ up * scale, p @ ahead], 1)
    n = np.zeros_like(V)
    fn = np.cross(V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]])
    for c in range(3):
        np.add.at(n, F[:, c], fn)
    n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
    tri = xyz[F]
    keep = (tri[:, :, 0].max(1) > 0) & (tri[:, :, 0].min(1) < size) & (tri[:, :, 1].max(1) > 0) & (tri[:, :, 1].min(1) < size)
    f, tri = F[keep], tri[keep]
    span = np.linalg.norm(tri - np.roll(tri, 1, 1), axis=2)[:, :].max(1)
    colour = np.full((size * size, 3), 0.93)
    depth = np.full(size * size, np.inf)
    light = np.array([0.35, 0.75, 0.0]) @ np.stack([right, up, ahead]) - 0.6 * ahead
    light /= np.linalg.norm(light)
    for low, high, k in ((0, 2, 3), (2, 6, 8), (6, 14, 18), (14, 40, 48), (40, 1e9, 120)):
        use = np.nonzero((span >= low) & (span < high))[0]
        if not len(use):
            continue
        a, b = np.meshgrid(np.linspace(0, 1, k + 1), np.linspace(0, 1, k + 1))
        m = a + b <= 1.0001
        w = np.stack([1 - a[m] - b[m], a[m], b[m]], 1)
        for part in np.array_split(use, max(1, len(use) * len(w) // 3_000_000)):
            q = np.einsum("sk,tkc->tsc", w, tri[part]).reshape(-1, 3)
            nn = np.einsum("sk,tkc->tsc", w, n[f[part]]).reshape(-1, 3)
            x, y = np.floor(q[:, 0]).astype(int), np.floor(q[:, 1]).astype(int)
            ok = (x >= 0) & (x < size) & (y >= 0) & (y < size)
            at, z = (y * size + x)[ok], q[ok, 2]
            order = np.lexsort((z, at))
            first = np.unique(at[order], return_index=True)[1]
            s = order[first]
            at, z = at[s], z[s]
            closer = z < depth[at]
            at, s = at[closer], s[closer]
            depth[at] = z[closer]
            nn = nn[ok][s]
            nn /= np.maximum(np.linalg.norm(nn, axis=1, keepdims=True), 1e-9)
            shade = 0.35 + 0.65 * np.clip(nn @ light, 0, 1)
            base = np.asarray(tint)[None]
            if paint is not None:
                base = np.einsum("sk,tkc->tsc", w, paint[f[part]]).reshape(-1, 3)[ok][s]
            colour[at] = np.where((nn @ ahead > 0.05)[:, None], [[0.45, 0.1, 0.1]], base * shade[:, None])
    return (np.clip(colour, 0, 1).reshape(size, size, 3) * 255).astype(np.uint8)
