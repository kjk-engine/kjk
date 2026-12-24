"""Sheets of cloth: even triangles, clean cuts, pattern pieces, and edges with a real thickness.

A sheet is an open surface with values on its points. It lies in the middle of the cloth. `thicken` turns it into a closed
form with an outer side, round edges and an inner side.
"""
from __future__ import annotations

import sys

import numpy as np

import build
import layout
from common import EQ, core

# The remesher is a Python package with the MIT licence. Its place is outside of the repository:
# python -m pip install --no-deps --target <EQ>/lib gpytoolbox
if str(EQ / "lib") not in sys.path:
    sys.path.append(str(EQ / "lib"))
STEP = core.smoothstep


def remesher():
    """The one function that is needed. The package itself would load many others that need more packages."""
    import importlib
    import os
    import types

    if hasattr(os, "add_dll_directory"):
        os.add_dll_directory(str(EQ / "lib"))
    if "gpytoolbox" not in sys.modules:
        m = types.ModuleType("gpytoolbox")
        m.__path__ = [str(EQ / "lib/gpytoolbox")]
        sys.modules["gpytoolbox"] = m
    return importlib.import_module("gpytoolbox.remesh_botsch").remesh_botsch


def evenly(v, f, size: float, rounds: int = 8, keep=None):
    """The same surface with triangles of nearly the same size. Open edges stay where they are."""
    remesh = remesher()
    keep = np.zeros(0, np.int32) if keep is None else np.asarray(keep, np.int32)
    x, g = remesh(np.asarray(v, np.float64), np.asarray(f, np.int32), i=int(rounds), h=float(size), feature=keep, project=True)
    used, new = np.unique(g, return_inverse=True)
    return x[used], new.reshape(-1, 3).astype(int)


def mended(v, f, more, reach: float = 0.007, most: float = 0.2):
    """Takes out the triangles around sides that more than two triangles share, and closes the small holes that this leaves."""
    v, more = np.asarray(v, float), [np.asarray(m, float) for m in more]
    for turn in range(6):
        way = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
        u, many = np.unique(np.sort(way, 1), axis=0, return_counts=True)
        w, twice = np.unique(way, axis=0, return_counts=True)
        rim = layout.rim_of(f)
        # A point where two open edges touch is a fault too.
        touch = np.nonzero(np.bincount(rim[:, 0], minlength=len(v)) > 1)[0]
        ids = np.unique(np.r_[u[many > 2].ravel(), w[twice > 1].ravel(), touch])
        if not len(ids):
            return v, f, more
        before = {tuple(x) for x in np.sort(rim, 1)}
        near = core.B.cKDTree(v[ids]).query(v)[0] < reach * (1 + 0.5 * turn)
        f = f[~near[f].any(1)]
        who = core.pieces(f, len(v))
        size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
        f = f[size[who[f[:, 0]]] > 0.05 * size.max()]
        for loop in layout.loops(f):
            r = layout.rim_of(f)
            r = r[np.isin(r[:, 0], loop)]
            if len(r) != len(loop) or np.linalg.norm(v[r[:, 0]] - v[r[:, 1]], axis=1).sum() > most or all(tuple(x) in before for x in np.sort(r, 1)):
                continue
            f = np.r_[f, np.c_[r[:, 1], r[:, 0], np.full(len(r), len(v))]]
            v, more = np.r_[v, v[loop].mean(0)[None]], [np.r_[m, m[loop].mean(0)[None]] for m in more]
    raise SystemExit("The surface still has sides that more than two triangles share.")


def carried(v, f, values, x, normals=None):
    """Values on the points of a surface, read at other places close to it."""
    _, tri, share, _ = core.B.Surface(v, f, 24).closest(x, normals, 0.1)
    return [np.einsum("pk,pk...->p...", share, np.asarray(q, float)[f[tri]]) for q in values]


def slope(v, f, d):
    """The direction in which a value grows, and how fast, at each point."""
    a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    n = np.cross(b - a, c - a)
    size = np.maximum((n * n).sum(1), 1e-20)
    g = (np.cross(n, c - b) * d[f[:, 0], None] + np.cross(n, a - c) * d[f[:, 1], None] + np.cross(n, b - a) * d[f[:, 2], None]) / size[:, None]
    w = np.sqrt(size)
    out = np.stack([np.bincount(f.ravel(), np.repeat(g[:, k] * w, 3), len(v)) for k in range(3)], 1)
    return out / np.maximum(np.bincount(f.ravel(), np.repeat(w, 3), len(v)), 1e-20)[:, None]


def cut(v, f, more, d, size: float, side: int = 0):
    """Cuts a sheet along the line where `d` is zero. Points close to the line move onto it first, so that no thin triangles appear.

    `d` must be close to a distance in metres. `side` 1 keeps the part with positive numbers, -1 the other part, 0 both.
    Gives the points, the triangles, the values, and `d`.
    """
    v, d, more = v.copy(), d.astype(float).copy(), [np.asarray(m, float) for m in more]
    rim = np.zeros(len(v), bool)
    rim[layout.rim_of(f).ravel()] = True
    g = slope(v, f, d)
    fast = np.maximum((g * g).sum(1), 1e-3)
    far = np.abs(d) / np.sqrt(fast)
    near = (far < 0.33 * size) & ~rim
    v[near] -= (d / fast)[near, None] * g[near]
    d[near] = 0
    d[rim & (far < 0.1 * size)] = 0
    v, f, more, d = build.cut(v, f, more, d, 1e-9)
    if side:
        on = (side * d[f] >= 0).all(1) & (side * d[f] > 0).any(1)
        f = f[on]
    v, f, more, _ = build.tidy(v, f, [*more, d])
    return v, f, more[:-1], more[-1]


def biggest(v, f, more, share: float = 0.2):
    """Drops loose bits that are smaller than `share` of the largest piece."""
    who = core.pieces(f, len(v))
    size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
    v, f, more, _ = build.tidy(v, f[size[who[f[:, 0]]] > share * size.max()], more)
    return v, f, more


def piece(outline: np.ndarray, size: float):
    """A flat pattern piece with even triangles inside an outline. Gives the flat places and the triangles."""
    from scipy.spatial import Delaunay
    from shapely import contains_xy
    from shapely.geometry import Polygon

    p = Polygon(outline)
    n = max(int(round(p.exterior.length / size)), 8)
    rim = np.array([p.exterior.interpolate(k / n, normalized=True).coords[0] for k in range(n)])
    inner = p.buffer(-0.62 * size)
    lo, hi = outline.min(0), outline.max(0)
    row = size * np.sqrt(3) / 2
    y = np.arange(lo[1], hi[1], row)
    x = np.arange(lo[0], hi[0] + size, size)
    grid = np.stack([(x[None] + (np.arange(len(y)) % 2)[:, None] * size / 2), np.repeat(y[:, None], len(x), 1)], -1).reshape(-1, 2)
    q = np.r_[rim, grid[contains_xy(inner, grid[:, 0], grid[:, 1])]]
    # The points next to the rim move a little until all sides are nearly as long as the others.
    for _ in range(12):
        f = Delaunay(q).simplices
        f = f[contains_xy(p.buffer(1e-9), *q[f].mean(1).T)]
        a = core.adjacency(f, len(q))
        a.data[:] = 1
        mean = (a @ q) / np.maximum(np.asarray(a.sum(1)), 1)
        q[n:] += 0.5 * (mean[n:] - q[n:])
    f = Delaunay(q).simplices
    f = f[contains_xy(p.buffer(1e-9), *q[f].mean(1).T)]
    a, b, c = q[f[:, 0]], q[f[:, 1]], q[f[:, 2]]
    area = (b - a)[:, 0] * (c - a)[:, 1] - (b - a)[:, 1] * (c - a)[:, 0]
    f = np.where((area < 0)[:, None], f[:, ::-1], f)[np.abs(area) > 0.02 * size * size]
    used, new = np.unique(f, return_inverse=True)
    return q[used], new.reshape(-1, 3)


def finer(v, f, more, rounds: int = 1):
    """Cuts every triangle into four and rounds the surface, as a subdivision surface does it. Open edges stay smooth lines."""
    for _ in range(rounds):
        n = len(v)
        e = np.sort(np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1), 2)
        code = e[..., 0].astype(np.int64) * n + e[..., 1]
        u, first, back, many = np.unique(code.ravel(), return_index=True, return_inverse=True, return_counts=True)
        ends = e.reshape(-1, 2)[first]
        back = back.reshape(-1, 3)
        across = np.zeros((len(u), 2), int)
        seen = np.zeros(len(u), int)
        other = f[:, [2, 0, 1]].ravel()
        order = np.argsort(back.ravel(), kind="stable")
        k = back.ravel()[order]
        first_of = np.r_[True, k[1:] != k[:-1]]
        across[k[first_of], 0] = other[order][first_of]
        across[k[~first_of], 1] = other[order][~first_of]
        inner = many == 2
        rim = ends[~inner]
        a = core.adjacency(f, n)
        a.data[:] = 1
        deg = np.asarray(a.sum(1)).ravel()
        beta = np.where(deg == 3, 3 / 16, 3 / (8 * np.maximum(deg, 1)))
        on = np.zeros(n, bool)
        on[rim.ravel()] = True

        def go(x):
            x = np.asarray(x, float)
            flat = x.reshape(n, -1)
            mid = np.where(inner[:, None], 0.375 * (flat[ends[:, 0]] + flat[ends[:, 1]]) + 0.125 * (flat[across[:, 0]] + flat[across[:, 1]]), 0.5 * (flat[ends[:, 0]] + flat[ends[:, 1]]))
            old = (1 - deg * beta)[:, None] * flat + beta[:, None] * (a @ flat)
            s = np.zeros_like(flat)
            c = np.zeros(n)
            for i, j in ((0, 1), (1, 0)):
                np.add.at(s, rim[:, i], flat[rim[:, j]])
                np.add.at(c, rim[:, i], 1)
            edge = np.where((c == 2)[:, None], 0.75 * flat + 0.125 * s, flat)
            old = np.where(on[:, None], edge, old)
            return np.concatenate([old, mid]).reshape(n + len(u), *x.shape[1:])

        v, more = go(v), [go(m) for m in more]
        m = back + n
        f = np.concatenate([np.stack([f[:, 0], m[:, 0], m[:, 2]], 1), np.stack([m[:, 0], f[:, 1], m[:, 1]], 1), np.stack([m[:, 2], m[:, 1], f[:, 2]], 1), m])
    return v, f, more


def dense_line(q, step: float = 0.0004):
    """Points spread closely along a line in space, to measure the distance to it."""
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
    s = np.arange(0, long[-1], step)
    return np.stack([np.interp(s, long, q[:, k]) for k in range(3)], 1)


def along(v, f, start, most: float):
    """How far each point lies from the points `start` along the sides of the triangles, at most `most` metres."""
    import scipy.sparse as sp
    import scipy.sparse.csgraph as cg

    e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1)
    g = sp.coo_matrix((np.r_[long, long], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (len(v), len(v))).tocsr()
    return np.minimum(cg.dijkstra(g, indices=start, min_only=True, limit=most), most)


def from_edge(v, f, most: float = 0.03):
    """How far each point lies from the open edge of its own sheet, along the surface."""
    import scipy.sparse as sp
    import scipy.sparse.csgraph as cg

    rim = np.unique(layout.rim_of(f))
    if not len(rim):
        return np.full(len(v), most)
    e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1)
    g = sp.coo_matrix((np.r_[long, long], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (len(v), len(v))).tocsr()
    d = np.minimum(cg.dijkstra(g, indices=rim, min_only=True, limit=1.6 * most), 1.6 * most)
    # The way along the sides of triangles is a little too long, so the straight distance to the edge counts close to it.
    return np.minimum(d, most) if len(rim) > 40000 else np.minimum(np.minimum(d, core.B.cKDTree(v[rim]).query(v)[0] * 1.15 + 1e-9), most)


def thicken(v, f, thick, round_: float = 0.0012, inside=None, source=None, relief=None, n=None, body: float = 0.5, hem=None) -> dict:
    """A sheet with thickness, in the form that `build.py` gives to parts.

    `thick` is the thickness in metres, one number or one for each point. `body` tells which share of it lies on the inner
    side. `inside` keeps the inner side only where it is true (one value for each point), and `None` keeps all of it.
    `relief` lifts the outer side, in metres. `hem` rounds the edge over this width and defaults to half of the thickness.
    """
    thick = np.broadcast_to(np.asarray(thick, float), (len(v),)).copy()
    source = v if source is None else source
    relief = np.zeros(len(v)) if relief is None else relief
    n = core.normals(v, f) if n is None else n
    keep = np.ones(len(v)) if inside is None else np.where(inside, 1.0, -1.0)
    r = max(round_, 1e-4)
    deep = from_edge(v, f)
    if np.unique(layout.rim_of(f)).size:
        for level in (0.35 * r, r, 2.2 * r):
            if deep.max() > 1.2 * level:
                d = np.where(np.abs(deep - level) < 0.12 * r, 0.0, deep - level)
                v, f, (n, source, thick, relief, keep, deep), k = build.cut(v, f, [n, source, thick, relief, keep, deep], d, 1e-9)
                deep = k + level
    n = core.unit(n)
    rim = np.unique(layout.rim_of(f))
    if len(rim):
        deep[rim] = 0
    t = np.clip(deep / r, 0, 1)
    bow = np.sqrt(np.maximum(1 - (1 - t) ** 2, 0))
    outer = v + n * ((1 - body) * thick * bow + relief * STEP(0, 1, t))[:, None]
    low = v - n * (body * thick * bow)[:, None]
    # A point of the edge belongs to both sides, so that the edge is round.
    g = f[(keep[f] > 0).any(1)]
    free = np.ones(len(v), bool)
    free[rim] = False
    ids = np.unique(g)
    new = np.arange(len(v))
    lower = ids[free[ids]]
    new[lower] = len(v) + np.arange(len(lower))
    ff = np.r_[f, new[g][:, ::-1]]
    face = np.r_[np.zeros(len(f), int), np.full(len(g), 2)]
    return {"v": np.r_[outer, low[lower]], "f": ff, "source": np.r_[source, source[lower]], "deep": np.r_[deep, np.full(len(lower), -2e-3)], "face": face, "face_points": np.arange(len(outer)),
            "sheet": np.r_[np.arange(len(v)), lower]}
