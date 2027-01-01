"""Makes gloves for our own hands.

The hands of the original outfits have a few dozen triangles, and their fingers do not lie where ours do. So the glove is
sewn around our hand: a new closed form with an even wall, filled hollows between the fingers and no nails or skin folds.
It has its own points and does not copy the skin.
"""
from __future__ import annotations

import numpy as np

import onto_body
from common import BUILD, core, save, say

GRID = 0.0016


def solid(v, f, wall: float, soft: float):
    """The surface at the distance `wall` around a mesh, as a new mesh. `soft` smooths away details of that size."""
    from scipy.ndimage import binary_fill_holes, distance_transform_edt, gaussian_filter
    from skimage.measure import marching_cubes

    lo, hi = v.min(0) - 0.02, v.max(0) + 0.02
    size = np.ceil((hi - lo) / GRID).astype(int)
    # Points close together on every triangle mark the wall of the mesh in the grid.
    a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    n = int(np.ceil(np.sqrt(np.linalg.norm(np.cross(b - a, c - a), axis=1).max()) / (0.5 * GRID))) + 1
    grid = np.zeros(size, bool)
    for i in range(n + 1):
        for j in range(n + 1 - i):
            p = a * (i / n) + b * (j / n) + c * ((n - i - j) / n)
            grid[tuple(((p - lo) / GRID).astype(int).T)] = True
    # The arm is open, so the end is closed with a lid before the inside is filled.
    grid = binary_fill_holes(grid)
    out = distance_transform_edt(~grid) - distance_transform_edt(grid)
    field = gaussian_filter(out.astype(np.float32), soft / GRID) * GRID
    x, g, _, _ = marching_cubes(field, wall)
    # A form that is turned inside out has a negative volume.
    out = np.einsum("nk,nk->", x[g[:, 0]] - x.mean(0), np.cross(x[g[:, 1]] - x.mean(0), x[g[:, 2]] - x.mean(0)))
    return x * GRID + lo + 0.5 * GRID, g[:, :: 1 if out > 0 else -1].astype(int)


def lid(v, f):
    """Closes the open ends of a mesh with a point in the middle of each."""
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    _, i, n = np.unique(np.sort(e, 1), axis=0, return_index=True, return_counts=True)
    e = e[i[n == 1]]
    if not len(e):
        return v, f
    m = v[np.unique(e)].mean(0)
    return np.r_[v, m[None]], np.r_[f, np.c_[e[:, 1], e[:, 0], np.full(len(e), len(v))]]


def make(side: str, start: float = 0.90, wall: float = 0.0019) -> dict:
    """The left glove. `start` is where it begins on the forearm: 0 is the elbow and 1 the wrist."""
    path = BUILD / f"glove_{side}_{int(1000 * start)}_{int(1e5 * wall)}.npz"
    if path.is_file():
        with np.load(path) as z:
            return {k: z[k] for k in z.files}
    from register import our_joints

    from common import GENDER

    s, j = onto_body.skin(side), our_joints(GENDER[side])
    a, b = j["forearm_l"], j["hand_l"]
    way = core.unit(b - a)
    t = (s.v - a) @ way / np.linalg.norm(b - a)
    on = (t > start - 0.12) & (s.v[:, 0] > j["upperarm_l"][0] + 0.1)
    f = s.f[on[s.f].all(1)]
    used, new = np.unique(f, return_inverse=True)
    v, f = lid(s.v[used], new.reshape(-1, 3))
    x, g = solid(v, f, wall, 0.0016)
    # The grid leaves small steps, so the surface is smoothed a little.
    x = 0.2 * x + 0.8 * __import__("fine").fair(x, g, 0.009)
    t = (x - a) @ way / np.linalg.norm(b - a)
    import build

    x, g, _, d = build.cut(x, g, [], (t - start) * np.linalg.norm(b - a))
    x, g, (d,), _ = build.tidy(x, g[(d[g] >= 0).all(1) & (d[g] > 0).any(1)], [d])
    out = {"v": x, "f": g, "deep": d}
    save(path, **out)
    say(f"glove for the {GENDER[side]} hand: {len(g)} triangles")
    return out


if __name__ == "__main__":
    import sys

    from render import Mesh, renderer, sheet

    r = renderer()
    rows = []
    for side in "mf":
        m = make(side)
        c = m["v"].mean(0)
        rows.append([r.look([Mesh(m["v"], m["f"], colour=(0.45, 0.07, 0.05), rough=0.5)], yaw, pitch, c, 0.3, (700, 700)) for yaw, pitch in ((20, 60), (20, -40), (0, 0), (90, 10))])
    sheet(rows, sys.argv[1])
