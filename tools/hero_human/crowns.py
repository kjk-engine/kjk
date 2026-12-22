"""Shapes the crowns of the teeth, gives them the size of real teeth and makes them rounder.

GNM's crowns have only about 50 points each. From close by they have corners, and there are gaps between them.
This script gives the front teeth the mean sizes of real teeth, fills the corners at the biting edge, closes the gaps, and divides
every quad of the front 20 teeth into four.

A head has no teeth of its own shape. Every head gets these teeth, and the jaw of the head only moves, turns and scales each row.
Before, a long face also had long teeth. The recipe is linear in the head's points, so a slider moves the teeth like the skin.
"""
from __future__ import annotations

from dataclasses import dataclass
from functools import lru_cache

import numpy as np
from scipy.interpolate import CubicSpline
from scipy.sparse import coo_matrix, csr_matrix, vstack
from scipy.sparse.csgraph import connected_components
from scipy.spatial import cKDTree

import common as c

# The teeth of one half of a jaw that get the finer shape, counted from the middle.
FRONT = 5
# How square the biting edge is for each of them: 2 is an ellipse, and a higher number has fuller corners.
SQUARE = {True: (3.0, 2.7, 2.2, 2.4, 2.5), False: (2.8, 2.7, 2.2, 2.5, 2.6)}
# The same for the side at the gum.
NECK = 2.8
# Half the width in mm of the gum between two teeth, and how square the line of the gum around a tooth is.
STRIP, NECK_CURVE = 0.28, 3.0
# The distance in mm that stays between two teeth.
GAP = 0.04
# The width and the height in mm of the first four teeth from the middle, for the upper and the lower jaw. The fifth tooth fills the rest
# of the row. Closing the gaps makes them a little wider, and rounding makes them a little lower. The finished upper teeth then have the
# mean sizes of a study of adults, https://pubmed.ncbi.nlm.nih.gov/25858215/.
SIZES = {True: ((8.4, 10.4), (6.5, 8.8), (7.4, 10.2), (7.3, 7.9)), False: ((5.2, 8.9), (5.9, 9.4), (6.7, 10.8), (7.2, 7.9))}
# How much of a longer or shorter jaw the height of the teeth follows.
TALLER = 0.25


@dataclass(eq=False)
class Tooth:
    ids: np.ndarray
    along: np.ndarray  # the direction of the row of teeth
    wide: np.ndarray  # how much each point moves away from the tooth's middle, sideways and up or down
    high: np.ndarray
    grow: float = 1.0  # makes the whole tooth wider until it touches its neighbours


def _teeth(g) -> list[tuple[bool, list[np.ndarray]]]:
    """The points of each tooth, for the upper and the lower jaw, in order from one side to the other."""
    teeth, own = g.group("teeth"), g.group("teeth") & ~g.group("gums")
    q = g.quads[teeth[g.quads].all(1)]
    e = np.concatenate([q[:, [0, 1]], q[:, [1, 2]], q[:, [2, 3]], q[:, [3, 0]]])
    e = e[own[e].any(1)]
    n = len(g.template)
    label = connected_components(coo_matrix((np.ones(len(e)), e.T), shape=(n, n)), directed=False)[1]
    rows = {True: [], False: []}
    for i in np.unique(label[own]):
        ids = np.nonzero(label == i)[0]
        if len(ids) >= 15:
            rows[bool(g.group("upper_teeth_and_gums")[ids].mean() > 0.5)].append(ids)
    return [(up, sorted(r, key=lambda k: _turn(g.template[k].mean(0), g))) for up, r in rows.items()]


def _turn(p: np.ndarray, g) -> float:
    """The place on the arch as an angle around a point in the back of the mouth."""
    back = g.template[g.group("teeth")][:, 2].min()
    return float(np.arctan2(p[0], p[2] - back))


def _divide(quads: np.ndarray, uvs: np.ndarray, part: np.ndarray, n: int):
    """One round of Catmull and Clark: the matrix from the old points to the new ones, the new quads and their places in the picture.

    The border between quads of two parts becomes a round line but stays sharp across.
    """
    m = len(quads)
    e = np.sort(np.stack([quads, np.roll(quads, -1, 1)], -1).reshape(-1, 2), 1)
    edges, at, count = np.unique(e, axis=0, return_inverse=True, return_counts=True)
    at = at.reshape(m, 4)
    used = np.unique(quads)
    face = csr_matrix((np.full(4 * m, 0.25), (np.repeat(np.arange(m), 4), quads.ravel())), shape=(m, n))
    k = len(edges)
    middle = csr_matrix((np.full(2 * k, 0.5), (np.repeat(np.arange(k), 2), edges.ravel())), shape=(k, n))
    side = csr_matrix((np.ones(4 * m), (at.ravel(), np.repeat(np.arange(m), 4))), shape=(k, m))
    inner = count == 2
    # An edge between a tooth and the gum has quads of both parts beside it.
    low, high = np.full(k, 9), np.full(k, -9)
    np.minimum.at(low, at.ravel(), np.repeat(part, 4))
    np.maximum.at(high, at.ravel(), np.repeat(part, 4))
    line = inner & (low != high)
    soft = inner & ~line
    pick = lambda x: csr_matrix((x, (np.arange(len(x)), np.arange(len(x)))))  # noqa: E731
    edge = pick(np.where(soft, 0.5, 1.0)) @ middle + pick(np.where(soft, 0.25, 0.0)) @ side @ face
    # The points on the outer border stay where they are, so no crack opens to the quads outside.
    border = np.zeros(n, bool)
    border[edges[~inner]] = True
    faces_at = csr_matrix((np.ones(4 * m), (quads.ravel(), np.repeat(np.arange(m), 4))), shape=(n, m))
    edges_at = csr_matrix((np.ones(2 * k), (edges.ravel(), np.repeat(np.arange(k), 2))), shape=(n, k))
    r = np.maximum(np.asarray(faces_at.sum(1)).ravel(), 1.0)
    on_line = np.zeros(n, bool)
    on_line[edges[line]] = True
    on_line &= ~border
    move = ~border & ~on_line
    point = pick(np.where(move, 1 / r**2, 0)) @ faces_at @ face + pick(np.where(move, 2 / r**2, 0)) @ edges_at @ middle + pick(np.where(move, (r - 3) / r, np.where(on_line, 0.75, 1.0)))
    ends = edges[line]
    beside = csr_matrix((np.full(2 * len(ends), 0.125), (ends.ravel(), ends[:, ::-1].ravel())), shape=(n, n))
    point = point + pick(on_line.astype(float)) @ beside
    where = np.full(n, -1)
    where[used] = np.arange(len(used))
    s = vstack([point[used], edge, face]).tocsr()
    a = len(used)
    corner, mid, centre = where[quads], a + at, np.repeat(a + k + np.arange(m)[:, None], 4, 1)
    new = np.stack([corner, mid, centre, np.roll(mid, 1, 1)], -1).reshape(-1, 4)
    uv_mid, uv_centre = 0.5 * (uvs + np.roll(uvs, -1, 1)), np.repeat(uvs.mean(1, keepdims=True), 4, 1)
    new_uv = np.stack([uvs, uv_mid, uv_centre, np.roll(uv_mid, 1, 1)], 2).reshape(-1, 4, 2)
    near = np.concatenate([used, edges[:, 0], quads[:, 0]])
    return s, new, new_uv, near


class Jaw:
    """Moves, turns and scales the teeth of one jaw together, as the best fit to the points of a head."""

    def __init__(self, ids: np.ndarray, t: np.ndarray) -> None:
        self.ids, self.middle = ids, t[ids].mean(0)
        self.at = np.concatenate([np.ones((len(ids), 1)), t[ids] - self.middle], 1)
        self.fit = np.linalg.pinv(self.at)
        self.fit[2] *= TALLER

    def moved(self, delta: np.ndarray) -> np.ndarray:
        return self.at @ (self.fit @ delta[self.ids])


def _sized(t: np.ndarray, g) -> np.ndarray:
    """GNM's own teeth in mm with the sizes of real teeth. They move along their row, and the gum follows them."""
    out = t.copy()
    on_gum = g.group("teeth") & g.group("gums")
    for up, row in _teeth(g):
        half = len(row) // 2
        middle = np.array([t[k].mean(0) for k in row])
        flat = middle[:, [0, 2]]
        s = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(flat, axis=0), axis=1))])
        curve = CubicSpline(s, flat)
        centre = 0.5 * (s[half - 1] + s[half])
        rings, push = [], []
        for side in (-1, 1):
            order = [half + k if side > 0 else half - 1 - k for k in range(FRONT)]
            wide = []
            for i in order:
                along = curve(s[i], 1)
                wide.append(np.ptp(t[row[i]][:, [0, 2]] @ (along / np.linalg.norm(along))))
            # The row's own spacing holds the widths that the teeth really take up.
            ends = [0.0]
            for k, i in enumerate(order):
                ends.append(2 * abs(s[i] - centre) - ends[-1])
            goal = [w for w, _ in SIZES[up]]
            goal.append(max(ends[-1] - sum(goal), 0.5 * wide[-1]))
            start = 0.0
            for k, i in enumerate(order):
                ids = row[i]
                new_s = centre + side * (start + 0.5 * goal[k])
                start += goal[k]
                a, b = curve(s[i], 1), curve(new_s, 1)
                a, b = a / np.linalg.norm(a), b / np.linalg.norm(b)
                p = t[ids] - middle[i]
                x, z = p[:, [0, 2]] @ a, p[:, [0, 2]] @ [-a[1], a[0]]
                x = x * goal[k] / wide[k]
                # The neck gets fuller, so only a narrow point of gum shows between two teeth.
                y = p[:, 1] * (1 if up else -1)
                ring = on_gum[ids]
                for s_ in (-1, 1):
                    own, edge = x * s_ > 0, ring & (x * s_ > 0) & (y > 0.5)
                    o = np.argsort(y[edge])
                    now = np.interp(y, y[edge][o], np.abs(x[edge][o]))
                    share = np.clip(y / (y[ring].max() + 0.4), 0, 1)
                    want = (0.5 * goal[k] - STRIP) * (1 - share**NECK_CURVE) ** (1 / NECK_CURVE)
                    fuller = np.minimum(np.abs(x) * np.clip(want / np.maximum(now, 0.3), 1, 1.5), np.maximum(np.abs(x), 0.5 * goal[k]))
                    x = np.where(own, x + (s_ * fuller - x) * c.smoothstep(-0.8, 1.2, y), x)
                new = curve(new_s) + np.outer(x, b) + np.outer(z, [-b[1], b[0]])
                out[ids, 0], out[ids, 2] = new[:, 0], new[:, 1]
                if k < len(SIZES[up]):
                    out[ids, 1] = middle[i, 1] + p[:, 1] * SIZES[up][k][1] / np.ptp(p[:, 1])
                rings.append(t[ids])
                push.append(out[ids] - t[ids])
        ring, push = np.concatenate(rings), np.concatenate(push)
        gum = g.group("upper_teeth_and_gums" if up else "lower_teeth_and_gums").copy()
        gum[np.concatenate(row)] = False
        gum = np.nonzero(gum)[0]
        d, at = cKDTree(ring).query(t[gum], 24)
        w = 1 / (d + 0.3) ** 2
        out[gum] += np.exp(-((d[:, 0] / 5) ** 2))[:, None] * (w[..., None] * push[at]).sum(1) / w.sum(1, keepdims=True)
    return out


class Crowns:
    def __init__(self) -> None:
        from head_parts import teeth_quads, triangles

        g = c.gnm()
        self.base = g.template.copy()
        self.jaws = [Jaw(np.nonzero(g.group(n))[0], g.template) for n in ("upper_teeth_and_gums", "lower_teeth_and_gums")]
        self.plain_teeth = _sized(g.template * 1000, g) / 1000
        t = self.plain_teeth * 1000
        keep, uv = teeth_quads()
        quads = g.quads[keep]
        self.teeth: list[Tooth] = []
        fine = np.zeros(len(t), bool)
        for up, row in _teeth(g):
            half = len(row) // 2
            middle = np.array([t[k].mean(0) for k in row])
            for i in range(half - FRONT, half + FRONT):
                ids = row[i]
                along = (middle[i + 1] - middle[i - 1]) * [1, 0, 1]
                along /= np.linalg.norm(along)
                p = t[ids] - middle[i]
                a, b = p @ along, p[:, 1] * (-1 if up else 1)
                a, b = a / np.abs(a).max(), (b - b.min()) / np.ptp(b) * 2 - 1
                kind = half - 1 - i if i < half else i - half
                bite = b > 0
                power = np.where(bite, SQUARE[up][kind], NECK)
                x, y = np.abs(a), np.abs(b)
                fill = np.hypot(x, y) / np.maximum((x**power + y**power) ** (1 / power), 1e-9)
                self.teeth.append(Tooth(ids, along, fill - 1, np.where(bite, fill - 1, 0)))
                fine[ids] = True
        tooth = fine[quads].all(1) & g.group("teeth")[quads].all(1)
        # The gum around these teeth gets finer too, two quads wide.
        beside = fine.copy()
        for _ in range(2):
            beside[quads[beside[quads].any(1) & ~g.group("tongue")[quads].any(1)]] = True
        crown = beside[quads].all(1) & ~g.group("tongue")[quads].any(1) & (tooth | ~(g.group("teeth") & ~g.group("gums"))[quads].any(1))
        self.s, new, new_uv, self.near = _divide(quads[crown], uv[crown], tooth[crown].astype(int), len(t))
        self.plain = np.unique(quads[~crown])
        # The gum and the crowns share the points of the gum line, so both name the same ones.
        n_new = self.s.shape[0]
        where = np.full(len(t), -1)
        where[self.plain] = n_new + np.arange(len(self.plain))
        shared = np.unique(quads[crown])
        both = np.isin(shared, self.plain)
        where[shared[both]] = np.nonzero(both)[0]
        self.source = np.concatenate([self.near, self.plain])
        # The gaps close step by step, because every tooth moves its neighbours' goal.
        owner = self.owner = np.full(len(t), -1)
        for k, x in enumerate(self.teeth):
            owner[x.ids] = k
        for _ in range(6):
            v = self.points(g.template) * 1000
            of = owner[self.near]
            for k, x in enumerate(self.teeth):
                # A row has twice `FRONT` teeth, and the two rows follow each other.
                beside = [j for j in (k - 1, k + 1) if 0 <= j < len(self.teeth) and j // (2 * FRONT) == k // (2 * FRONT)]
                own = v[: len(of)][of == k]
                d = min(cKDTree(v[: len(of)][of == j]).query(own)[0].min() for j in beside)
                width = np.ptp(own @ x.along)
                x.grow *= 1 + 0.6 * (d - GAP) / width
        v = self.points(g.template)
        self.quads = np.concatenate([new, where[quads[~crown]]])
        self.f, self.uv = triangles(self.quads, np.concatenate([new_uv, uv[~crown]]), v)

    def points(self, full: np.ndarray) -> np.ndarray:
        """The finished points of the teeth, the gums and the tongue from the points of a head."""
        v = full.copy()
        for jaw in self.jaws:
            v[jaw.ids] = self.plain_teeth[jaw.ids] + jaw.moved(full - self.base)
        for x in self.teeth:
            p = v[x.ids]
            d = p - p.mean(0)
            v[x.ids] = p + np.outer((d @ x.along) * ((1 + x.wide) * x.grow - 1), x.along)
            v[x.ids, 1] += d[:, 1] * x.high
        return np.concatenate([self.s @ v, v[self.plain]])


@lru_cache(maxsize=1)
def crowns() -> Crowns:
    return Crowns()
