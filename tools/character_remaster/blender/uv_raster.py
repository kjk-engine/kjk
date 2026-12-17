"""Draw triangles into a texture sheet by their texture coordinates.

This is plain numpy, so the paint step and the tests can use it outside
Blender. The image rows run from the bottom up, as Blender's pixel arrays
do. A texel belongs to a triangle when its centre lies inside it.
"""

from __future__ import annotations

import numpy as np


def sample(image: np.ndarray, uv: np.ndarray) -> np.ndarray:
    """Bilinear samples of `image` (rows from the bottom up) at `uv`."""
    h, w = image.shape[:2]
    x = np.clip(uv[:, 0] * w - 0.5, 0, w - 1)
    y = np.clip(uv[:, 1] * h - 0.5, 0, h - 1)
    x0, y0 = np.floor(x).astype(np.int64), np.floor(y).astype(np.int64)
    x1, y1 = np.minimum(x0 + 1, w - 1), np.minimum(y0 + 1, h - 1)
    fx, fy = (x - x0)[:, None], (y - y0)[:, None]
    top = image[y0, x0] * (1 - fx) + image[y0, x1] * fx
    low = image[y1, x0] * (1 - fx) + image[y1, x1] * fx
    return top * (1 - fy) + low * fy


def rasterize(size: int, uv: np.ndarray, corners: np.ndarray | None = None, values: np.ndarray | None = None):
    """Yield, for each triangle, the texels it covers.

    `uv` holds the corners of each triangle on the sheet, shape (T, 3, 2).
    `corners` holds a value at each corner to interpolate, shape (T, 3, K).
    `values` holds one value per triangle, shape (T, K).
    Each item is (triangle, rows, columns, interpolated corner values or
    None).
    """
    for t in range(len(uv)):
        a, b, c = uv[t] * size
        lo = np.floor(np.minimum(np.minimum(a, b), c) - 0.5).astype(int)
        hi = np.ceil(np.maximum(np.maximum(a, b), c) - 0.5).astype(int)
        lo = np.maximum(lo, 0)
        hi = np.minimum(hi, size - 1)
        if hi[0] < lo[0] or hi[1] < lo[1]:
            continue
        xs = np.arange(lo[0], hi[0] + 1) + 0.5
        ys = np.arange(lo[1], hi[1] + 1) + 0.5
        px, py = np.meshgrid(xs, ys)
        v0, v1 = b - a, c - a
        den = v0[0] * v1[1] - v1[0] * v0[1]
        if abs(den) < 1e-12:
            continue
        dx, dy = px - a[0], py - a[1]
        wb = (dx * v1[1] - v1[0] * dy) / den
        wc = (v0[0] * dy - dx * v0[1]) / den
        wa = 1.0 - wb - wc
        inside = (wa >= -1e-6) & (wb >= -1e-6) & (wc >= -1e-6)
        if not inside.any():
            continue
        rows = (py[inside] - 0.5).astype(np.int64)
        cols = (px[inside] - 0.5).astype(np.int64)
        mixed = None
        if corners is not None:
            k = corners[t]
            mixed = wa[inside, None] * k[0] + wb[inside, None] * k[1] + wc[inside, None] * k[2]
        yield t, rows, cols, mixed


def islands(vertex_of_loop: np.ndarray, uv: np.ndarray, face_of_loop: np.ndarray, faces: int) -> np.ndarray:
    """The texture island of each face: faces that share a vertex with the
    same texture coordinates belong to one island."""
    parent = np.arange(faces)

    def find(x: int) -> int:
        root = x
        while parent[root] != root:
            root = parent[root]
        while parent[x] != root:
            parent[x], x = root, parent[x]
        return root

    key = np.stack([vertex_of_loop, np.round(uv[:, 0] * 1e5).astype(np.int64), np.round(uv[:, 1] * 1e5).astype(np.int64)], axis=1)
    _, first = np.unique(key, axis=0, return_inverse=True)
    owner: dict[int, int] = {}
    for loop, k in enumerate(first.ravel()):
        f = int(face_of_loop[loop])
        if k in owner:
            ra, rb = find(owner[k]), find(f)
            if ra != rb:
                parent[rb] = ra
        else:
            owner[k] = f
    roots = np.array([find(f) for f in range(faces)])
    _, index = np.unique(roots, return_inverse=True)
    return index


def cover(size: int, uv: np.ndarray, small: int = 8, chunk: int = 150000) -> tuple[np.ndarray, np.ndarray]:
    """The triangle under every texel and its barycentric weights, for many triangles at once.

    `uv` holds the corners of each triangle on the sheet, shape (T, 3, 2).
    Returns a (size, size) array of triangle numbers, with -1 where no triangle
    lies, and a (size, size, 3) array of the weights of the three corners.
    Rows run from the bottom up. A texel belongs to a triangle when its centre
    lies inside it. Where triangles overlap, the later triangle wins.

    Triangles whose box spans at most `small` texels on each side are handled
    together, `chunk` triangles at a time. The few bigger ones go through
    rasterize() one by one.
    """
    owner = np.full((size, size), -1, np.int64)
    weights = np.zeros((size, size, 3), np.float32)
    p = uv * size
    lo = np.floor(p.min(1) - 0.5).astype(np.int64)
    hi = np.ceil(p.max(1) - 0.5).astype(np.int64)
    lo = np.maximum(lo, 0)
    hi = np.minimum(hi, size - 1)
    span = hi - lo + 1
    tiny = np.nonzero((span[:, 0] <= small) & (span[:, 1] <= small) & (span > 0).all(1))[0]
    grid_x, grid_y = np.meshgrid(np.arange(small), np.arange(small))
    grid_x, grid_y = grid_x.ravel(), grid_y.ravel()
    for begin in range(0, len(tiny), chunk):
        t = tiny[begin:begin + chunk]
        cols = lo[t, 0:1] + grid_x[None, :]
        rows = lo[t, 1:2] + grid_y[None, :]
        a, b, c = p[t, 0], p[t, 1], p[t, 2]
        v0, v1 = b - a, c - a
        den = v0[:, 0] * v1[:, 1] - v1[:, 0] * v0[:, 1]
        good = np.abs(den) > 1e-12
        den = np.where(good, den, 1.0)[:, None]
        dx = cols + 0.5 - a[:, 0:1]
        dy = rows + 0.5 - a[:, 1:2]
        wb = (dx * v1[:, 1:2] - v1[:, 0:1] * dy) / den
        wc = (v0[:, 0:1] * dy - dx * v0[:, 1:2]) / den
        wa = 1.0 - wb - wc
        inside = ((wa >= -1e-6) & (wb >= -1e-6) & (wc >= -1e-6) & good[:, None]
                  & (cols <= hi[t, 0:1]) & (rows <= hi[t, 1:2]))
        which = np.broadcast_to(t[:, None], inside.shape)[inside]
        r, q = rows[inside], cols[inside]
        owner[r, q] = which
        weights[r, q] = np.stack([wa[inside], wb[inside], wc[inside]], 1)
    big = np.setdiff1d(np.nonzero((span > 0).all(1))[0], tiny)
    one = np.zeros((1, 3, 3))
    one[0] = np.eye(3)
    for t in big:
        for _t, r, q, mixed in rasterize(size, uv[t:t + 1], np.eye(3)[None, :, :]):
            owner[r, q] = t
            weights[r, q] = mixed
    return owner, weights
