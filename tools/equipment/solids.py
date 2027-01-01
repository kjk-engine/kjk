"""Makes the solid things that an outfit carries, such as a backpack, a rolled blanket, a canister or a metal ring.

A plate follows the form of the original, but these things have a form of their own. A part with the kind "solid" has these fields
besides the ones that `parts.py` describes. All lengths are in centimetres except where millimetres are named.

    shape     "slab": a flat piece with an outline, a thickness and a slope at its edge
              "turned": a round piece like from a lathe, such as a canister or a rolled blanket
              "wire": a ring or a bow of round wire, such as a D-ring
    at        the place of its middle: to the character's left, above the floor, and to the front
    place     instead of `at`: an angle and a height on the chart `on`. The piece stands on the surface there, and its front looks away from
              the body. "lift" gives millimetres between the two
    turn      three angles in degrees: around the axis to the left (its front looks up), around the upright axis (180 looks to the back),
              and around its own front axis
    form      slab: the outline in its own plane, to its right as one looks at its front turned to the character's left, and up
              turned: the places along its own upright axis with the radius at each of them
              wire: the points of the ring in its own plane; "closed": false makes a bow with two ends
    thick     slab: millimetres from its back, which lies at `at`, to its front; wire: millimetres of the wire
    slope     slab: millimetres of the slope at the edge of its front, inward and in depth. One number stands for both
    bow       slab: millimetres by which its sides and its upper and lower end lie farther back than its middle
    corner    slab: millimetres of the rounded corners of the outline
    sides     turned: the number of flat sides, such as 6 for a tool with six edges; without it the piece is round

The details of a slab with `at` take `inset`, and lines in the centimetres of its own plane, as its `form` does.
"""
from __future__ import annotations

import numpy as np

import layout
import outlines
import sheets as sh
from common import core


def turn(angles) -> np.ndarray:
    """The matrix that takes the piece's own axes to those of the body."""
    a, b, c = np.radians(angles)
    x = np.array([[1, 0, 0], [0, np.cos(a), np.sin(a)], [0, -np.sin(a), np.cos(a)]])
    y = np.array([[np.cos(b), 0, np.sin(b)], [0, 1, 0], [-np.sin(b), 0, np.cos(b)]])
    z = np.array([[np.cos(c), -np.sin(c), 0], [np.sin(c), np.cos(c), 0], [0, 0, 1]])
    return y @ x @ z


def rows_of(rows: list, closed: bool = True) -> np.ndarray:
    """The triangles between rows of points that all have the same count."""
    out = []
    for a, b in zip(rows[:-1], rows[1:]):
        a1, b1 = np.roll(a, -1), np.roll(b, -1)
        i = slice(None) if closed else slice(0, -1)
        out += [np.stack([a[i], a1[i], b1[i]], 1), np.stack([a[i], b1[i], b[i]], 1)]
    return np.concatenate(out)


def slab(p: dict, size: float = 0.004) -> tuple:
    q = np.array(p["form"], float) / 100
    thick = p["thick"] / 1000
    inward, down = np.array(np.broadcast_to(p.get("slope", 2.0), 2), float) / 1000
    line = outlines.rounded(q, p["corner"] / 1000)
    from shapely.geometry import Polygon

    inner = Polygon(line).buffer(-inward, join_style="mitre")
    inner = inner if inner.geom_type == "Polygon" else max(inner.geoms, key=lambda g: g.area)
    x, f = sh.piece(np.array(inner.exterior.coords)[:-1], size)
    rim = layout.rim_of(f)
    # The edge of the face in order, so that the rows of the slope and the wall run beside it.
    way = dict(rim.tolist())
    order = [int(rim[0, 0])]
    while way[order[-1]] != order[0]:
        order.append(way[order[-1]])
    order = np.array(order)
    e = x[order]
    outer = Polygon(line).exterior
    from shapely.geometry import Point

    # Each point of the inner edge gets its place on the outline: the way straight outward, spread evenly at the corners.
    s = np.array([outer.project(Point(*c)) for c in e])
    long = outer.length
    step = (np.diff(np.r_[s, s[0]]) + long / 2) % long - long / 2
    s = s[0] + np.r_[0, np.cumsum(step)[:-1]]
    o = np.array([outer.interpolate(c % long).coords[0] for c in s])
    half = np.maximum(np.abs(q - 0.5 * (q.min(0) + q.max(0))).max(0), 1e-6)
    middle = 0.5 * (q.min(0) + q.max(0))
    bow = np.array(np.broadcast_to(p.get("bow", 0.0), 2), float) / 1000
    back = lambda c: -(bow * ((c - middle) / half) ** 2).sum(1)  # noqa: E731
    n = len(order)
    low, high = np.c_[o, back(o)], np.c_[o, back(o) + thick - down]
    v = np.r_[np.c_[x, back(x) + thick], high, low]
    ids = [order, len(x) + np.arange(n), len(x) + n + np.arange(n)]
    wall = rows_of(ids[::-1])
    # The back is closed with the same points, a little inside of the wall.
    m = np.full(len(x), -1)
    m[order] = ids[2]
    free = np.setdiff1d(np.arange(len(x)), order)
    m[free] = len(v) + np.arange(len(free))
    v = np.r_[v, np.c_[x[free], back(x[free])]]
    ff = np.r_[f, wall, m[f][:, ::-1]]
    face = np.r_[np.zeros(len(f), int), np.ones(len(wall), int), np.full(len(f), 2)]
    deep = np.r_[np.maximum(outlines.distance(x, line), 0), np.zeros(n), np.full(n, -1e-3), np.full(len(free), -2e-3)]
    return v, ff, face, deep


def turned(p: dict) -> tuple:
    q = np.array(p["form"], float) / 100
    radius = q[:, 1].max()
    around = p.get("sides", int(np.clip(round(2 * np.pi * radius / 0.004), 20, 72)))
    a = np.arange(around) * 2 * np.pi / around
    ring = np.stack([np.cos(a), np.zeros(around), -np.sin(a)], 1)
    rows, v, deep = [], [], []
    long = [q[0]]
    # Long straight sides get more rows, because details need even triangles.
    for b, c in zip(q[:-1], q[1:]):
        k = max(1, int(np.ceil(np.linalg.norm(c - b) / 0.008)))
        long += [b + (c - b) * i / k for i in range(1, k + 1)]
    q = np.array(long)
    corner = np.linalg.norm(q[:, None] - np.array(p["form"], float)[None] / 100, axis=2).min(1)
    for k, (y, r) in enumerate(q):
        if r < 1e-5:
            rows.append(np.full(around, len(v)))
            v.append([0, y, 0])
            deep.append(0.01)
        else:
            rows.append(len(v) + np.arange(around))
            v += (ring * r + [0, y, 0]).tolist()
            deep += [float(corner[k])] * around
    f = rows_of(rows)
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]
    return np.array(v), f, np.zeros(len(f), int), np.array(deep)


def wire(p: dict) -> tuple:
    q, closed = np.array(p["form"], float) / 100, p.get("closed", True)
    r = p["thick"] / 2000
    if closed:
        q = outlines.rounded(q, p["corner"] / 1000, 0.002)
    else:
        s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
        t = np.linspace(0, s[-1], max(int(s[-1] / 0.002), 4))
        q = np.stack([np.interp(t, s, q[:, k]) for k in (0, 1)], 1)
    way = np.roll(q, -1, 0) - np.roll(q, 1, 0) if closed else np.gradient(q, axis=0)
    way = core.unit(way)
    out = np.c_[way[:, 1], -way[:, 0], np.zeros(len(q))]
    a = np.arange(12) * 2 * np.pi / 12
    v = np.c_[q, np.zeros(len(q))][:, None] + r * (np.cos(a)[None, :, None] * out[:, None] + np.sin(a)[None, :, None] * np.array([0, 0, 1.0]))
    i = np.arange(len(q) * 12).reshape(len(q), 12)
    rows = [*i, i[0]] if closed else list(i)
    f = rows_of(rows)
    v = v.reshape(-1, 3)
    if not closed:
        v = np.r_[v, np.c_[q[[0, -1]], [0, 0]]]
        for row, c, sign in ((i[0], len(v) - 2, -1), (i[-1], len(v) - 1, 1)):
            f = np.r_[f, np.stack([row, np.roll(row, -1), np.full(12, c)], 1)[:, ::sign]]
    return v, f, np.zeros(len(f), int), np.full(len(v), 0.002)


SHAPES = {"slab": slab, "turned": turned, "wire": wire}


def ground(p: dict, s, high, n, charts: dict) -> tuple:
    """The place on the left side of the body where a piece with `place` stands, and the matrix whose third axis leads away from the body there."""
    c = charts[p.get("on", "trunk"), 1]
    i = np.nonzero(c.on)[0]
    q = c.metres(c.u[i], c.t[i]) - c.metres(*p["place"])
    k = i[(q**2).sum(1).argmin()]
    near = i[np.linalg.norm(s.v[i] - s.v[k], axis=1) < 0.02]
    out = core.unit(n[near].sum(0)[None])[0]
    up = np.array([0.0, 1.0, 0.0])
    up = core.unit((up - (up @ out) * out)[None])[0]
    x = s.v[k] + high[k] * n[k] + p.get("lift", 0) / 1000 * out
    return x, np.stack([np.cross(up, out), up, out], 1)


def plane(p: dict, sign: int, q) -> np.ndarray:
    """Places in space as places in the plane of a piece that stands `at` a place, in metres. The details of the piece are drawn there."""
    return ((q * [sign, 1, 1] - np.array(p["at"], float) / 100) @ turn(p.get("turn", (0, 0, 0))))[:, :2]


def rim(p: dict, sign: int, q) -> tuple:
    """How far places lie inside the outline of a slab, and where along the outline its nearest point lies."""
    line = outlines.rounded(np.array(p["form"], float) / 100, p["corner"] / 1000)
    return outlines.distance(plane(p, sign, q), line), outlines.along(plane(p, sign, q), line)[1]


def make(p: dict, sign: int = 1, stand=None) -> dict:
    """A solid part in the form that `build.plate` gives to the other parts. With `sign` -1 it stands on the other side of the body.
    `stand` is the place and the matrix from `ground`."""
    v, f, face, deep = SHAPES[p["shape"]](p)
    x, y, z = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    if np.einsum("ij,ij->", x, np.cross(y, z)) < 0:
        f = f[:, ::-1]
    v = v @ turn(p.get("turn", (0, 0, 0))).T
    v = v @ stand[1].T + stand[0] if stand else v + np.array(p["at"], float) / 100
    if sign < 0:
        v, f = v * [-1, 1, 1], f[:, ::-1]
    used = np.arange(len(v))
    # `light.py` gives the sides of a part their own directions when some of its points stand for others.
    merge = used.copy()
    if p["shape"] != "wire":
        v, deep, used = np.r_[v, v[:1]], np.r_[deep, deep[:1]], np.arange(len(v) + 1)
        merge = np.r_[merge, 0]
    return {"v": v, "f": f, "source": v.copy(), "deep": deep, "face": face, "face_points": np.unique(f[face == 0]), "merge": merge, "foot": used.copy(), "flat": used.copy()}
