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
# How round the two corners of the biting edge are in mm: on the side of the middle of the mouth, and on the other side. The canine and the
# premolar have a point in the middle and no edge, so for them it is the height of the slopes beside it. The inner corners of the two teeth in
# the middle stay small. Rounder ones leave a hole between them, and a lower tooth shows through it in a smile.
CORNERS = {True: ((0.45, 1.9), (1.0, 2.3), (2.1, 2.9), (2.0, 2.2), (2.2, 2.2)), False: ((0.45, 0.5), (0.45, 0.8), (1.2, 1.7), (1.5, 1.8), (1.8, 1.8))}
# The row of the upper teeth is an arc, not a straight line. This is how far in mm the lowest point of each tooth lies above the lowest one of
# the middle teeth, for the teeth from the right premolar to the left one. The two sides differ a little, as in every real mouth. The lower
# row is nearly level at the front. Its canines would look like fangs behind the lower lip if they stood up over the teeth beside them.
LEVELS = {True: (2.0, 1.4, 0.45, 1.0, 0.0, 0.1, 0.85, 0.35, 1.5, 1.9), False: (1.4, 0.8, 0.0, 0.1, 0.0, 0.05, 0.0, -0.1, 0.7, 1.3)}
# How much higher in mm the outer end of a biting edge lies than its lowest place, which is `LOWEST` of half the tooth's width nearer to the
# middle of the mouth. The canine and the premolar have a point instead.
BOWS, LOWEST = {True: (0.95, 1.2, 0.0, 0.0, 0.0), False: (0.2, 0.3, 0.0, 0.0, 0.0)}, 0.25
# How far from the biting edge two neighbours touch, as a share of the tooth's height. Dentists know it as the rule of 50, 40 and 30: the
# two teeth in the middle touch along half of their height, the next pair along 40 percent, and the pair after that along 30 percent.
TOUCH = 0.60
# How much of a longer or shorter jaw the height of the teeth follows.
TALLER = 0.25
# How much less the sides of a tooth turn away from the light than their shape does. Light goes through enamel from one tooth to the next, so
# the sides of real teeth are not dark.
CLEAR_SIDES = 0.78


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
        part = tooth[crown].astype(int)
        self.s, new, new_uv, self.first = _divide(quads[crown], uv[crown], part, len(t))
        # The outlines are made on the points of this first round. A second round makes them round.
        self.round, newer, newer_uv, near = _divide(new, new_uv, np.repeat(part, 4), len(self.first))
        self.near = self.first[near]
        self.plain = np.unique(quads[~crown])
        # The gum and the crowns share the points of the gum line, so both name the same ones.
        n_new = self.round.shape[0]
        where = np.full(len(t), -1)
        where[self.plain] = n_new + np.arange(len(self.plain))
        shared = np.unique(quads[crown])
        both = np.isin(shared, self.plain)
        where[shared[both]] = np.nonzero(both)[0]
        self.source = np.concatenate([self.near, self.plain])
        self.shape = None
        # The gaps close step by step, because every tooth moves its neighbours' goal.
        owner = self.owner = np.full(len(t), -1)
        for k, x in enumerate(self.teeth):
            owner[x.ids] = k
        for _ in range(6):
            v = self._first(self._plain(g.template)) * 1000
            of = owner[self.first]
            for k, x in enumerate(self.teeth):
                # A row has twice `FRONT` teeth, and the two rows follow each other.
                beside = [j for j in (k - 1, k + 1) if 0 <= j < len(self.teeth) and j // (2 * FRONT) == k // (2 * FRONT)]
                own = v[: len(of)][of == k]
                d = min(cKDTree(v[: len(of)][of == j]).query(own)[0].min() for j in beside)
                width = np.ptp(own @ x.along)
                x.grow *= 1 + 0.6 * (d - GAP) / width
        self.shape = self._outlines(new, self._first(self._plain(g.template)) * 1000) / 1000
        v = self.points(g.template)
        self.quads = np.concatenate([newer, where[quads[~crown]]])
        self.f, self.uv = triangles(self.quads, np.concatenate([newer_uv, uv[~crown]]), v)
        # What each triangle belongs to: 0 the gums, 1 a tooth, 2 the tongue.
        kinds = np.where(g.group("tongue")[quads].all(1), 2, g.group("teeth")[quads].all(1).astype(int))
        self.part = np.repeat(np.concatenate([np.repeat(part, 16), kinds[~crown]]), 2)

    def points(self, full: np.ndarray) -> np.ndarray:
        """The finished points of the teeth, the gums and the tongue from the points of a head."""
        v = self._plain(full)
        return np.concatenate([self.round @ self._first(v), v[self.plain]])

    def _first(self, v: np.ndarray) -> np.ndarray:
        """The points of the first round, with the outlines of the teeth once these are known."""
        fine = self.s @ v
        return fine if self.shape is None else fine + self.shape

    def _plain(self, full: np.ndarray) -> np.ndarray:
        """The points of a head with its teeth in their places and at their sizes."""
        v = full.copy()
        for jaw in self.jaws:
            v[jaw.ids] = self.plain_teeth[jaw.ids] + jaw.moved(full - self.base)
        for x in self.teeth:
            p = v[x.ids]
            d = p - p.mean(0)
            v[x.ids] = p + np.outer((d @ x.along) * ((1 + x.wide) * x.grow - 1), x.along)
            v[x.ids, 1] += d[:, 1] * x.high
        return v

    def lit(self, n: np.ndarray) -> np.ndarray:
        """The normals of the finished points, with the sides of the front teeth turned towards the front."""
        n = n.copy()
        of = self.owner[self.near]
        for k, x in enumerate(self.teeth):
            own = np.nonzero(of == k)[0]
            n[own] -= CLEAR_SIDES * np.outer(n[own] @ x.along, x.along)
        return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)

    def _outlines(self, quads: np.ndarray, v: np.ndarray) -> np.ndarray:
        """What brings the outline of each front tooth to that of a real one, in mm: small corners at the biting edge, and long sides that
        run along the neighbour's."""
        out = np.zeros((self.s.shape[0], 3))
        of = self.owner[self.first]
        e = np.unique(np.sort(np.concatenate([np.stack([quads[:, i], quads[:, (i + 1) % 4]], 1) for i in range(4)]), 1), axis=0)
        lowest = {up: min(((1 if up else -1) * v[: len(of)][of == first + k][:, 1]).min() for k in (FRONT - 1, FRONT)) for up, first in ((True, 0), (False, 2 * FRONT))}
        for k, x in enumerate(self.teeth):
            up, place = k < 2 * FRONT, k % (2 * FRONT)
            kind = FRONT - 1 - place if place < FRONT else place - FRONT
            own = np.nonzero(of == k)[0]
            a, y = v[own] @ x.along, v[own, 1] * (1 if up else -1)
            h = y - y.min()
            mid = 0.5 * (a.min() + a.max())
            height = SIZES[up][min(kind, 3)][1]
            at = np.concatenate([[0.0], np.geomspace(0.06, h.max() * 0.97, 60)])
            ends = e[(of[e] == k).all(1)]
            (pa, ha), (pb, hb) = ((v[i] @ x.along - mid, v[i, 1] * (1 if up else -1) - y.min()) for i in ends.T)
            for side in (-1, 1):
                # The row runs from one cheek to the other, so the middle of the mouth lies on different sides.
                inner = (side > 0) == (place < FRONT)
                corner = CORNERS[up][kind][0 if inner else 1]
                now = np.zeros(len(at))
                for i, level in enumerate(at):
                    cut = (ha - level) * (hb - level) <= 0
                    share = (level - ha[cut]) / np.where(hb[cut] == ha[cut], 1, hb[cut] - ha[cut])
                    now[i] = max((side * (pa[cut] + (pb[cut] - pa[cut]) * share)).max(initial=0.0), 0.05)
                # The long sides meet the neighbour's. Any gap is a black line, because the dark mouth lies behind it.
                most = now.max() + 1.2 * GAP
                bend = 1 - np.clip(at / corner, 0, 1)
                if kind < 2:
                    want = most - corner * (1 - np.sqrt(1 - bend**2))
                else:
                    want = most * (1 - 0.86 * bend**1.35)
                stays = c.smoothstep(TOUCH - 0.12, TOUCH + 0.12, at / height)
                want = want * (1 - stays) + now * stays
                mine = side * (a - mid) > 0
                ratio = np.interp(h[mine], at, np.clip(want / now, 0.75, 2.2))
                out[own[mine]] = np.outer((a[mine] - mid) * (ratio - 1), x.along)
            # The edge gets its curve and its place in the row. The gum line stays where it is.
            outwards = (a - mid) / (0.5 * np.ptp(a)) * (1 if place >= FRONT else -1)
            lift = BOWS[up][kind] * ((outwards + LOWEST) / (1 + LOWEST)) ** 2 * (1 - c.smoothstep(0, 0.45, h / height))
            lift += (LEVELS[up][place] - (y.min() - lowest[up])) * (1 - c.smoothstep(0, 0.85, h / height))
            out[own, 1] += lift if up else -lift
        return out


@lru_cache(maxsize=1)
def crowns() -> Crowns:
    return Crowns()
