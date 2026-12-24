"""Draws and counts for the tests on processor cores.

The cameras of the tests have no perspective, so each mesh is drawn only once for a camera, and the four pictures of the test are put
together from these layers. `Numbers` stands for the `numbers` of `Renderer` in `render.py`, and `Tally` has the same use as the class there,
which draws on the graphics card. On three garments the shares of the two differed by at most 0.0014 %. The test of one garment takes about two
minutes and 1 GB of memory here, so it needs no place in the job queue.
"""
from __future__ import annotations

import os
import tempfile
from pathlib import Path

# The compiled functions stay outside of the repository, so that they do not count as files that a garment is made from.
os.environ.setdefault("NUMBA_CACHE_DIR", str(Path(tempfile.gettempdir()) / "kjk-equipment-numba"))

import numba as nb
import numpy as np

STEPS = 256          # The corners of a triangle lie on a grid with this many steps for each dot, as on a graphics card.
FAR = np.float32(9.0)
quick = nb.njit(nogil=True, cache=True)


@quick
def place(cam, v, size, px, py, pz):
    """Where the points lie in the picture, in steps, and how far away they are."""
    half = size * STEPS / 2.0
    for i in range(len(v)):
        x, y, z = v[i, 0], v[i, 1], v[i, 2]
        px[i] = int(np.floor((cam[0, 0] * x + cam[0, 1] * y + cam[0, 2] * z + cam[0, 3] + 1.0) * half + 0.5))
        py[i] = int(np.floor((cam[1, 0] * x + cam[1, 1] * y + cam[1, 2] * z + cam[1, 3] + 1.0) * half + 0.5))
        pz[i] = cam[2, 0] * x + cam[2, 1] * y + cam[2, 2] * z + cam[2, 3]


@quick
def draw(px, py, pz, f, some, first, size, deep, ids):
    """Draws the triangles `some` of `f`. A dot gets twice the number of its triangle, plus 1 when the front is seen. The numbers begin with
    `first` + 1."""
    for j in range(len(some)):
        t = some[j]
        a, b, c = f[t, 0], f[t, 1], f[t, 2]
        x0, y0, x1, y1, x2, y2 = px[a], py[a], px[b], py[b], px[c], py[c]
        area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
        if area == 0:
            continue
        front = area > 0
        if not front:
            b, c, x1, y1, x2, y2, area = c, b, x2, y2, x1, y1, -area
        left, right = max((min(x0, x1, x2) + STEPS // 2 - 1) // STEPS, 0), min((max(x0, x1, x2) - STEPS // 2) // STEPS, size - 1)
        low, high = max((min(y0, y1, y2) + STEPS // 2 - 1) // STEPS, 0), min((max(y0, y1, y2) - STEPS // 2) // STEPS, size - 1)
        if left > right or low > high:
            continue
        # A dot on the border between two triangles belongs to one of them only.
        o0 = 0 if y2 < y1 or (y2 == y1 and x2 < x1) else -1
        o1 = 0 if y0 < y2 or (y0 == y2 and x0 < x2) else -1
        o2 = 0 if y1 < y0 or (y1 == y0 and x1 < x0) else -1
        qx, qy = left * STEPS + STEPS // 2, low * STEPS + STEPS // 2
        r0 = (x2 - x1) * (qy - y1) - (y2 - y1) * (qx - x1) + o0
        r1 = (x0 - x2) * (qy - y2) - (y0 - y2) * (qx - x2) + o1
        r2 = (x1 - x0) * (qy - y0) - (y1 - y0) * (qx - x0) + o2
        d0, d1, d2 = -(y2 - y1) * STEPS, -(y0 - y2) * STEPS, -(y1 - y0) * STEPS
        u0, u1, u2 = (x2 - x1) * STEPS, (x0 - x2) * STEPS, (x1 - x0) * STEPS
        z0, k1, k2 = pz[a], (pz[b] - pz[a]) / area, (pz[c] - pz[a]) / area
        name = (first + t + 1) * 2 + (1 if front else 0)
        for y in range(low, high + 1):
            w0, w1, w2 = r0, r1, r2
            for x in range(left, right + 1):
                if (w0 | w1 | w2) >= 0:
                    z = np.float32(z0 + w1 * k1 + w2 * k2)
                    if z < deep[y, x]:
                        deep[y, x], ids[y, x] = z, name
                w0, w1, w2 = w0 + d0, w1 + d1, w2 + d2
            r0, r1, r2 = r0 + u0, r1 + u1, r2 + u2


@nb.njit(nogil=True, cache=True, parallel=True)
def pictures(cams, points, starts, f, some, ends, size, out):
    """One picture for each camera with several meshes. `starts` tells where the points of each mesh begin, and `ends` where its triangles end."""
    for k in nb.prange(len(cams)):
        px, py, pz = np.empty(len(points), np.int64), np.empty(len(points), np.int64), np.empty(len(points))
        place(cams[k], points, size, px, py, pz)
        deep = np.full((size, size), FAR, np.float32)
        out[k, :, :] = 0
        at = 0
        for m in range(len(ends)):
            s = starts[m]
            draw(px[s:], py[s:], pz[s:], f, some[at : ends[m]], 0, size, deep, out[k])
            at = ends[m]


@quick
def closed(game, lost, whole, size):
    """How many dots of left out skin lie in an empty place with garment all around it, so that a camera looks right through the garment.
    `game` and `whole` are the pictures with the drawn skin and with all of the skin. An empty dot has a way to the outside when both
    are empty there."""
    seen, way = np.zeros((size, size), np.bool_), np.empty((size * size, 2), np.int32)
    n = 0
    for y in range(size):
        for x in range(size):
            if game[y, x] < 2 and whole[y, x] < 2:
                seen[y, x] = True
                # Only the dots at the border of the outside can lead further.
                for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
                    r, c = y + dy, x + dx
                    if 0 <= r < size and 0 <= c < size and game[r, c] < 2 and whole[r, c] >= 2:
                        way[n, 0], way[n, 1] = y, x
                        n += 1
                        break
    while n:
        n -= 1
        y, x = way[n, 0], way[n, 1]
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            r, c = y + dy, x + dx
            if 0 <= r < size and 0 <= c < size and game[r, c] < 2 and not seen[r, c]:
                seen[r, c] = True
                way[n, 0], way[n, 1] = r, c
                n += 1
    out = 0
    for y in range(size):
        for x in range(size):
            if game[y, x] < 2 and not seen[y, x] and lost[whole[y, x] >> 1]:
                out += 1
    return out


@nb.njit(nogil=True, cache=True, parallel=True)
def count(cams, xs, bodies, f, skin_f, upper, inner, drawn, alls, cover, lost, kind, near, both, push, size, out):
    """The seven numbers of `Tally` for each pose and camera."""
    poses, views, n = len(xs), cams.shape[1], len(f)
    for job in nb.prange(poses * views):
        pose, view = job // views, job % views
        x, body, cam = xs[pose], bodies[pose], cams[pose, view]
        px, py, pz = np.empty(len(x), np.int64), np.empty(len(x), np.int64), np.empty(len(x))
        sx, sy, sz = np.empty(len(body), np.int64), np.empty(len(body), np.int64), np.empty(len(body))
        place(cam, x, size, px, py, pz)
        place(cam, body, size, sx, sy, sz)
        deep, ids = np.full((4, size, size), FAR, np.float32), np.zeros((4, size, size), np.int32)
        draw(px, py, pz, f, upper, 0, size, deep[0], ids[0])
        draw(px, py, pz, f, inner, 0, size, deep[1], ids[1])
        draw(sx, sy, sz, skin_f, drawn, n, size, deep[2], ids[2])
        draw(sx, sy, sz, skin_f, alls, n, size, deep[3], ids[3])
        game, whole = ids[2], np.zeros((size, size), np.int32)
        base = skin = hole = under = some = past = through = 0
        for y in range(size):
            for c in range(size):
                up, low, bare = ids[0, y, c], ids[1, y, c], ids[3, y, c]
                if (up | low | bare) == 0:
                    continue
                if bare and cover[(bare >> 1) - 1 - n]:
                    base += 1
                zu, zl = deep[0, y, c], deep[1, y, c]
                coat, zc = (up, zu) if zu <= zl else (low, zl)
                g = coat if coat and zc <= deep[2, y, c] else game[y, c]
                w = coat if coat and zc <= deep[3, y, c] else bare
                game[y, c], whole[y, c] = g, w
                gone = w > 1 and lost[w >> 1]
                if g < 2:
                    past += gone
                    continue
                some += 1
                t, front = (g >> 1) - 1, both or (g & 1) == 1
                if t >= n:
                    skin += cover[t - n]
                    continue
                k = kind[t]
                if gone and not front:
                    hole += 1
                if front and k & 2:
                    under += 1
                if front and k & 8:
                    # The layer that comes to the front when the inner layers are pushed back a little.
                    o = up if zu <= zl + push else low
                    if o > 1:
                        q = kind[(o >> 1) - 1]
                        through += (q & 16) != 0 and (both or (o & 1) == 1) and near[t, q >> 8]
        if past:
            more = closed(game, lost, whole, size)
            hole, past = hole + more, past - more
        r = out[pose, view]
        r[0], r[1], r[2], r[3], r[4], r[5], r[6] = base, skin, hole, under, some, past, through


@nb.njit(nogil=True, cache=True, parallel=True)
def covered(p, way, a, ab, ac, middle, wide, reach, out):
    """Which points have a triangle at most `reach` away along `way`."""
    for i in nb.prange(len(p)):
        for t in range(len(a)):
            if hit(p[i], way[i], a[t], ab[t], ac[t], middle[t], wide[t], reach) >= 0:
                out[i] = True
                break


@nb.njit(nogil=True, cache=True, inline="always")
def hit(q, w, a, ab, ac, middle, wide, reach):
    """How far the way `w` from `q` is to a triangle, or -1 when it does not meet it within `reach`."""
    d0, d1, d2 = middle[0] - q[0], middle[1] - q[1], middle[2] - q[2]
    if d0 * d0 + d1 * d1 + d2 * d2 > (reach + wide) ** 2:
        return -1.0
    s0, s1, s2 = w[1] * ac[2] - w[2] * ac[1], w[2] * ac[0] - w[0] * ac[2], w[0] * ac[1] - w[1] * ac[0]
    flat = ab[0] * s0 + ab[1] * s1 + ab[2] * s2
    if abs(flat) < 1e-12:
        return -1.0
    o0, o1, o2 = q[0] - a[0], q[1] - a[1], q[2] - a[2]
    s = (o0 * s0 + o1 * s1 + o2 * s2) / flat
    if s < 0 or s > 1:
        return -1.0
    r0, r1, r2 = o1 * ab[2] - o2 * ab[1], o2 * ab[0] - o0 * ab[2], o0 * ab[1] - o1 * ab[0]
    t = (w[0] * r0 + w[1] * r1 + w[2] * r2) / flat
    if t < 0 or s + t > 1:
        return -1.0
    far = (ac[0] * r0 + ac[1] * r1 + ac[2] * r2) / flat
    return far if 0 <= far <= reach else -1.0


@nb.njit(nogil=True, cache=True, parallel=True)
def parts_above(q, way, own, shown, a, ab, ac, middle, wide, reach, out):
    """Which other parts lie over each triangle, at most `reach` away. Only triangles that a camera has `shown` count."""
    for i in nb.prange(len(q)):
        for t in range(len(a)):
            if own[t] == own[i] or not shown[t] or out[i, own[t]]:
                continue
            if way[i, 0] * way[t, 0] + way[i, 1] * way[t, 1] + way[i, 2] * way[t, 2] <= 0.3:
                continue
            if hit(q[i], way[i], a[t], ab[t], ac[t], middle[t], wide[t], reach) > 0:
                out[i, own[t]] = True


def sides(v, f):
    """The first corner of each triangle, its two sides, its middle, and how far its corners are from the middle."""
    a, b, c = (np.ascontiguousarray(v[f[:, k]], float) for k in range(3))
    middle = (a + b + c) / 3
    return a, b - a, c - a, middle, np.sqrt(np.max([((x - middle) ** 2).sum(1) for x in (a, b, c)], 0))


def below(p, way, v, f, under=0.015, room=0.03):
    """Which points `p` have a surface over them, at most `room` metres above or `under` metres below them along `way`."""
    out = np.zeros(len(p), bool)
    covered(np.ascontiguousarray(p - under * way, float), np.ascontiguousarray(way, float), *sides(v, f), under + room, out)
    return out


def above(corners, way, part, shown, parts, reach):
    """For each triangle, which other parts lie over it at most `reach` metres away. Only triangles that a camera has `shown` count."""
    out = np.zeros((len(corners), parts), bool)
    f = np.arange(3 * len(corners)).reshape(-1, 3)
    a, ab, ac, middle, wide = sides(corners.reshape(-1, 3), f)
    parts_above(middle, np.ascontiguousarray(way, float), part.astype(np.int64), np.asarray(shown, bool), a, ab, ac, middle, wide, reach, out)
    return out


class Numbers:
    """`Renderer.numbers` without a graphics card."""

    def numbers(self, meshes, cams, size=512):
        points, starts, faces, ends, n, m = [], [], [], [], 0, 0
        for v, f in meshes:
            points.append(np.asarray(v, float))
            starts.append(n)
            faces.append(np.asarray(f, np.int64))
            n, m = n + len(v), m + len(f)
            ends.append(m)
        out = np.empty((len(cams), size, size), np.int32)
        pictures(np.asarray(cams, float), np.concatenate(points), np.array(starts), np.concatenate(faces), np.arange(m), np.array(ends), size, out)
        return (out >> 1) - 1, (out & 1).astype(bool)


class Tally:
    """Counts what several cameras see of a garment on a body.

    There are four pictures for each camera: the body alone, the garment with the skin that the game draws, the garment with all of the
    skin, and the garment with its inner layers pushed back by `PUSH` metres. `layers` holds the inner triangles, the triangles that may
    lie above them, the part of each triangle, and which parts lie close above each triangle. `cover`, `gone` and `under` tell for each
    triangle of the body or of the garment whether it counts as covered skin, whether the game leaves it out, and whether it belongs below a
    plate. `both` counts back sides as front sides.
    """

    BATCH = 8
    PUSH = 0.015

    def __init__(self, f, skin_f, cover, gone, under, views: int, size: int, both: bool, layers) -> None:
        inner, outer, part, near = layers
        self.f, self.skin_f, self.size, self.both, self.views = np.asarray(f, np.int64), np.asarray(skin_f, np.int64), size, bool(both), views
        self.cover, self.near = np.asarray(cover, bool), np.ascontiguousarray(near, bool)
        self.upper, self.inner, self.drawn, self.all = np.nonzero(~inner)[0], np.nonzero(inner)[0], np.nonzero(~gone)[0], np.arange(len(skin_f))
        self.lost = np.r_[False, np.zeros(len(f), bool), gone].astype(bool)
        self.kind = (4 + 2 * under.astype(int) + 8 * inner + 16 * outer + 256 * part.astype(int)).astype(np.int64)

    def __call__(self, poses: list) -> list[list[int]]:
        """The numbers of dots for each pose, which is the points of the garment, those of the body, and the cameras: covered skin of the
        body alone, covered skin that shows, holes, things from below a plate, everything that is drawn, skin that is left out and
        sticks out past the outline, and inner layers that come through an outer layer."""
        out = []
        for i in range(0, len(poses), self.BATCH):
            some = poses[i : i + self.BATCH]
            got = np.zeros((len(some), self.views, 7), np.int64)
            count(np.array([p[2] for p in some], float), np.array([p[0] for p in some], np.float32), np.array([p[1] for p in some], np.float32), self.f, self.skin_f,
                  self.upper, self.inner, self.drawn, self.all, self.cover, self.lost, self.kind, self.near, self.both, np.float32(self.PUSH / 4), self.size, got)
            out += got.sum(1).tolist()
        return out
