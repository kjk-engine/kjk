"""Makes light meshes of moving cloth without long triangles.

The simplifier of `light.py` looks at a garment at rest. Along a fold a skirt is straight, so the simplifier leaves triangles that are 8 to
12 cm long and a few millimetres wide. In the game the same cloth goes around a knee or a heel, and a flat triangle of that length then cuts
up to 1 cm deep into the body.

`Sheet` takes points away in the order of the harm that it does to the form, like the other simplifier. But it never takes a point away when
an edge longer than a given length would come of it. The skirt of robe I1 then keeps its form with the same number of triangles, because
short triangles may be wider than long ones.

Narrow pleats and long coats need long triangles, because the short ones would be too many. `budget.py` therefore takes the short ones only
when the garment keeps its form with them and `dents` finds no dents in the light. Otherwise the triangles stay long, and `shorter.py` cuts
them as far as the number of triangles allows.

A length of 45 mm was tried for robe N and left out again. `dents` found only 1.1 % more dents, but the straight folds on the back of the coat
became wavy, and `check.py` found more clip frames over the limit at levels 1 and 2.
"""
from __future__ import annotations

import heapq
import os
import tempfile
from pathlib import Path

# The compiled functions stay outside of the repository, as in `render_cpu.py`.
os.environ.setdefault("NUMBA_CACHE_DIR", str(Path(tempfile.gettempdir()) / "kjk-equipment-numba"))

import numba as nb
import numpy as np
from scipy.spatial import cKDTree

LENGTHS = 0.0345,        # The longest edge, in metres. `shorter.py` cuts edges from 35 mm on.
WORSE = 1.05             # The whole garment may lose this many times the form that it loses with long triangles.
DENTS = 0.03             # This share of a part may get a wrong light that has the right one with long triangles.
WRONG = 0.35             # The light is wrong where its direction is off by more than this, which is an angle of 20 degrees.
SAME = 0.75              # The other simplifier measures the error in another way. With this share of it, the form suffers equally here.
TURN = 0.002             # Where the shading would look in a direction that differs by 1, the harm counts like this distance, in metres.
BENDS = 0.35             # The cosine of the largest angle by which a triangle may turn.
CROWD = 256              # No point has more neighbours than this.
quick = nb.njit(nogil=True, cache=True)


@quick
def plane(q, way, off, weight, area):
    """Adds the squared distance from a plane to the ten numbers `q[:10]`, and its area to `q[10]`. `shade` uses the others."""
    a, b, c = way
    for k, x in enumerate((a * a, a * b, a * c, a * off, b * b, b * c, b * off, c * c, c * off, off * off)):
        q[k] += weight * x
    q[10] += area


@quick
def shade(q, p, n, area):
    """Adds how the direction `n` changes over the triangle `p`. `away` then knows how wrong it would be at another place."""
    e, d = p[1] - p[0], p[2] - p[0]
    ee, ed, dd = (e * e).sum(), (e * d).sum(), (d * d).sum()
    whole = ee * dd - ed * ed
    if whole < 1e-16:
        return
    for k in range(3):
        a, b = TURN * (n[1, k] - n[0, k]), TURN * (n[2, k] - n[0, k])
        grows = (e * (dd * a - ed * b) + d * (ee * b - ed * a)) / whole
        off = TURN * n[0, k] - (grows * p[0]).sum()
        plane(q, grows, off, area, 0.0)
        for i in range(3):
            q[11 + 4 * k + i] += area * grows[i]
        q[14 + 4 * k] += area * off


@quick
def away(q, p, n):
    """The sum that `plane` and `shade` have collected, for a point at the place `p` with the direction `n`."""
    x, y, z = p
    out = q[0] * x * x + q[4] * y * y + q[7] * z * z + q[9] + 2 * (q[1] * x * y + q[2] * x * z + q[3] * x + q[5] * y * z + q[6] * y + q[8] * z)
    for k in range(3):
        own = TURN * n[k]
        out += own * (own * q[10] - 2 * (q[11 + 4 * k] * x + q[12 + 4 * k] * y + q[13 + 4 * k] * z + q[14 + 4 * k]))
    return out


@quick
def around(p, f, there, first, after, out):
    """Writes the neighbours of the point `p` into `out`, each of them once, and gives their number."""
    count, at = 0, first[p]
    while at >= 0:
        t = at // 3
        if there[t]:
            for k in range(3):
                q = f[t, k]
                new = q != p
                for j in range(count):
                    new = new and out[j] != q
                if new and count < CROWD:
                    out[count] = q
                    count += 1
        at = after[at]
    return count


@quick
def offer(heap, u, w, v, n, sums, stuck, gone, rim, age):
    """Puts the step from the point `u` to its neighbour `w` on the list, with the harm that it does."""
    if stuck[u] or gone[u] or gone[w] or (rim[u] and not rim[w]):
        return
    harm = max(away(sums[u], v[w], n[w]) + away(sums[w], v[w], n[w]), 0.0) / max(sums[u, 10] + sums[w, 10], 1e-18)
    heapq.heappush(heap, (harm, u, w, age[u], age[w]))


@quick
def allowed(u, w, v, n, f, there, first, after, rim, near_u, near_w, longest):
    """Whether the point `u` may move to its neighbour `w`."""
    here, there_too = around(u, f, there, first, after, near_u), around(w, f, there, first, after, near_w)
    if here >= CROWD or there_too >= CROWD:
        return False
    meets, common = False, 0
    for i in range(here):
        q = near_u[i]
        if q == w:
            meets = True
            continue
        d = v[q] - v[w]
        if (d * d).sum() > longest * longest:
            return False
        for j in range(there_too):
            common += q == near_w[j]
    if not meets:
        return False
    # The two points must share as many neighbours as triangles. Otherwise the cloth would fold onto itself.
    shared, at = 0, first[u]
    while at >= 0:
        t = at // 3
        if there[t]:
            if f[t, 0] == w or f[t, 1] == w or f[t, 2] == w:
                shared += 1
            else:
                a, b = f[t, (at % 3 + 1) % 3], f[t, (at % 3 + 2) % 3]
                old, new, mean = np.cross(v[a] - v[u], v[b] - v[u]), np.cross(v[a] - v[w], v[b] - v[w]), n[a] + n[b] + n[w]
                size = np.sqrt((new * new).sum())
                if size < 1e-12 or (old * new).sum() < BENDS * size * np.sqrt((old * old).sum()) or (new * mean).sum() < BENDS * size * np.sqrt((mean * mean).sum()):
                    return False
        at = after[at]
    return shared == common and shared == (1 if rim[u] else 2)


@quick
def thin(v, n, f, open_, stuck, longest):
    """Takes points away until none may go any more. Gives for each triangle and each point the harm at which it goes, and for each point
    the neighbour that takes its place."""
    f, there = f.copy(), np.ones(len(f), np.bool_)
    sums, rim = np.zeros((len(v), 23)), np.zeros(len(v), np.bool_)
    first, after = np.full(len(v), -1, np.int64), np.full(3 * len(f), -1, np.int64)
    for t in range(len(f)):
        for k in range(3):
            after[3 * t + k] = first[f[t, k]]
            first[f[t, k]] = 3 * t + k
        way = np.cross(v[f[t, 1]] - v[f[t, 0]], v[f[t, 2]] - v[f[t, 0]])
        size = np.sqrt((way * way).sum())
        if size < 1e-14:
            continue
        way = way / size
        for k in range(3):
            plane(sums[f[t, k]], way, -(way * v[f[t, 0]]).sum(), size / 6, size / 6)
            shade(sums[f[t, k]], v[f[t]], n[f[t]], size / 6)
        for k in range(3):
            a, b = f[t, k], f[t, (k + 1) % 3]
            along = v[b] - v[a]
            long = np.sqrt((along * along).sum())
            if open_[t, k]:
                rim[a] = rim[b] = True
                if long > 1e-9:
                    # The outline of the cloth counts as well.
                    side = np.cross(along / long, way)
                    for q in (a, b):
                        plane(sums[q], side, -(side * v[a]).sum(), long * long, 0.0)
    gone, age, into = first < 0, np.zeros(len(v), np.int64), np.arange(len(v))
    left_t, left_p = np.full(len(f), np.inf), np.full(len(v), np.inf)
    near_u, near_w = np.empty(CROWD, np.int64), np.empty(CROWD, np.int64)
    heap = [(0.0, 0, 0, 0, 0)]
    heap.pop()
    for u in range(len(v)):
        for k in range(around(u, f, there, first, after, near_u)):
            offer(heap, u, near_u[k], v, n, sums, stuck, gone, rim, age)
    most = 0.0
    while len(heap):
        harm, u, w, old_u, old_w = heapq.heappop(heap)
        if gone[u] or gone[w] or age[u] != old_u or age[w] != old_w or not allowed(u, w, v, n, f, there, first, after, rim, near_u, near_w, longest):
            continue
        most = max(most, harm)
        at = last = first[u]
        while at >= 0:
            t = at // 3
            if there[t]:
                if f[t, 0] == w or f[t, 1] == w or f[t, 2] == w:
                    there[t], left_t[t] = False, most
                else:
                    f[t, at % 3] = w
            last, at = at, after[at]
        after[last], first[w] = first[w], first[u]
        gone[u], into[u], left_p[u] = True, w, most
        sums[w] += sums[u]
        age[w] += 1
        for k in range(around(w, f, there, first, after, near_u)):
            q = near_u[k]
            offer(heap, w, q, v, n, sums, stuck, gone, rim, age)
            # A step of a neighbour can be allowed now that was not allowed before.
            for j in range(around(q, f, there, first, after, near_w)):
                offer(heap, q, near_w[j], v, n, sums, stuck, gone, rim, age)
    return left_t, left_p, into


def dents(v, n, f, light) -> float:
    """The share of the surface `light` that has a wrong light. `f` are all triangles of the same part."""
    fine, dice = np.unique(f), np.random.default_rng(1)
    at = v[light]
    size = np.linalg.norm(np.cross(at[:, 1] - at[:, 0], at[:, 2] - at[:, 0]), axis=1)
    t, a, b = dice.choice(len(light), 60000, p=size / size.sum()), np.sqrt(dice.random(60000)), dice.random(60000)
    w = np.stack([1 - a, a * (1 - b), a * b], 1)[..., None]
    way = (n[light[t]] * w).sum(1)
    way /= np.maximum(np.linalg.norm(way, axis=1), 1e-9)[:, None]
    right = n[fine[cKDTree(v[fine]).query((at[t] * w).sum(1))[1]]]
    return float((np.linalg.norm(way - right, axis=1) > WRONG).mean())


class Sheet:
    """The triangles of one piece of moving cloth, with no edge longer than `longest`. It has the same use as `budget.Piece`."""

    def __init__(self, v, f, n, longest: float) -> None:
        self.ids, g = np.unique(f, return_inverse=True)
        self.f, self.size = g.reshape(-1, 3).astype(np.int64), float(np.ptp(v, 0).max())
        e = np.stack([self.f, np.roll(self.f, -1, 1)], -1).reshape(-1, 2)
        _, at, count = np.unique(np.sort(e, 1), axis=0, return_inverse=True, return_counts=True)
        count = count[at.reshape(-1)]
        # A point where more than two triangles meet at an edge stays, and so does one where two outlines meet.
        stuck = np.bincount(e[count == 1].ravel(), minlength=len(self.ids)) > 2
        stuck[e[count > 2].ravel()] = True
        self.past = thin(np.ascontiguousarray(v[self.ids], float), np.ascontiguousarray(n[self.ids], float), self.f, (count == 1).reshape(-1, 3), stuck, longest)

    def lighter(self, error: float, options: int = 0) -> np.ndarray:
        """The triangles that stay when the form may be off by `error`, as a share of the size of the garment."""
        (left_t, left_p, into), harm = self.past, (SAME * error * self.size) ** 2
        to = np.where(left_p <= harm, into, np.arange(len(into)))
        while (to != to[to]).any():
            to = to[to]
        return self.ids[to[self.f[left_t > harm]]]
