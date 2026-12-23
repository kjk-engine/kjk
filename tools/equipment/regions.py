"""Cuts the surface of an outfit into numbered regions along the painted lines and colour borders of its original texture.

    python regions.py k1 pmbhm m pmbh01 [number of regions]

The result is `regions.npz` and `regions.png`. A person or an agent reads the numbers from the picture and writes into
the outfit file which regions form which plate, strap or piece of cloth.
"""
from __future__ import annotations

import heapq
import sys

import numpy as np
import scipy.sparse as sp

import fine
import originals
from common import BUILD, core, save, say


def lab(rgb: np.ndarray) -> np.ndarray:
    c = np.where(rgb > 0.04045, ((rgb + 0.055) / 1.055) ** 2.4, rgb / 12.92)
    x = c @ np.array([[0.4124, 0.2126, 0.0193], [0.3576, 0.7152, 0.1192], [0.1805, 0.0722, 0.9505]]) / [0.9505, 1.0, 1.089]
    f = np.where(x > 0.008856, np.cbrt(np.maximum(x, 1e-9)), 7.787 * x + 16 / 116)
    return np.stack([116 * f[:, 1] - 16, 500 * (f[:, 0] - f[:, 1]), 200 * (f[:, 1] - f[:, 2])], 1)


def spread(v, f):
    """The mean over the neighbours of each point."""
    a = core.adjacency(f, len(v))
    a.data[:] = 1
    a = a + sp.eye(len(v))
    return (sp.diags(1 / np.asarray(a.sum(1)).ravel()) @ a).tocsr()


def border(s, colour) -> np.ndarray:
    """How much each point looks like a border: a dark line, or a place where the colour changes."""
    m = spread(s.v0, s.f)
    c = lab(colour[:, :3])
    c = m @ (m @ c)
    wide = c
    for _ in range(14):
        wide = m @ wide
    line = np.maximum(wide[:, 0] - c[:, 0], 0)
    near = core.adjacency(s.f, len(s.v))
    coo = near.tocoo()
    far = np.maximum(np.linalg.norm(s.v0[coo.row] - s.v0[coo.col], axis=1), 1e-3)
    step = np.linalg.norm((c[coo.row] - c[coo.col]) * [1, 1.6, 1.6], axis=1) / far * 0.004
    turn = np.zeros(len(s.v))
    np.maximum.at(turn, coo.row, step)
    n = core.normals(s.v0, s.f)
    fold = np.zeros(len(s.v))
    np.maximum.at(fold, coo.row, (1 - (n[coo.row] * n[coo.col]).sum(1)) / far * 0.004)
    return m @ (1.4 * line + 1.6 * turn + 90 * fold), c


def flood(s, h) -> np.ndarray:
    """Water rises from every low place. Where two waters meet, a border stays."""
    near = core.adjacency(s.f, len(s.v))
    m = spread(s.v0, s.f)
    low = h.copy()
    for _ in range(3):
        low = m @ low
    coo = near.tocoo()
    least = np.full(len(h), np.inf)
    np.minimum.at(least, coo.row, low[coo.col])
    of = np.full(len(h), -1)
    seeds = np.nonzero(low <= least)[0]
    heap = []
    for k, i in enumerate(seeds):
        of[i] = k
        heap.append((h[i], int(i)))
    heapq.heapify(heap)
    ptr, ind = near.indptr, near.indices
    while heap:
        x, i = heapq.heappop(heap)
        for j in ind[ptr[i] : ptr[i + 1]]:
            if of[j] < 0:
                of[j] = of[i]
                heapq.heappush(heap, (max(x, h[j]), int(j)))
    return of


def merge(s, of, h, c, count: int, least: float = 3e-4) -> np.ndarray:
    """Joins the regions with the weakest border between them, and all that are smaller than `least` square metres."""
    e = np.unique(np.sort(np.concatenate([s.f[:, [0, 1]], s.f[:, [1, 2]], s.f[:, [2, 0]]]), 1), axis=0)
    area = np.bincount(s.f.ravel(), np.repeat(core.B.areas(s.v0, s.f) if len(core.B.areas(s.v0, s.f)) == len(s.f) else np.linalg.norm(np.cross(s.v0[s.f[:, 1]] - s.v0[s.f[:, 0]], s.v0[s.f[:, 2]] - s.v0[s.f[:, 0]]), axis=1) / 2, 3) / 3, len(s.v))
    n = of.max() + 1
    size = np.bincount(of, area, n)
    mean = np.stack([np.bincount(of, area * c[:, k], n) for k in range(3)], 1) / np.maximum(size, 1e-12)[:, None]
    a, b = of[e[:, 0]], of[e[:, 1]]
    on = a != b
    lo, hi = np.minimum(a, b)[on], np.maximum(a, b)[on]
    strength = np.maximum(h[e[on, 0]], h[e[on, 1]])
    links = [dict() for _ in range(n)]                    # neighbour -> [sum of strength, number]
    for x, y, q in zip(lo, hi, strength):
        for p, r in ((x, y), (y, x)):
            t = links[p].setdefault(r, [0.0, 0])
            t[0] += q; t[1] += 1
    alive = np.ones(n, bool)
    up = np.arange(n)

    def cost(p, r):
        t = links[p][r]
        small = min(size[p], size[r])
        return (t[0] / t[1] + 0.35 * np.linalg.norm((mean[p] - mean[r]) * [0.6, 1.5, 1.5])) * min(1.0, 0.25 + small / 4e-3)

    heap = [(cost(p, r), p, r) for p in range(n) for r in links[p] if p < r]
    heapq.heapify(heap)
    left = n
    while heap:
        x, p, r = heapq.heappop(heap)
        if not (alive[p] and alive[r]) or r not in links[p]:
            continue
        now = cost(p, r)
        if now > x + 1e-9:
            heapq.heappush(heap, (now, p, r))
            continue
        if left <= count and min(size[p], size[r]) > least:
            if x > 1e8:
                break
            # Only the small ones still have to go.
            if not (alive & (size < least)).any():
                break
            continue
        alive[r] = False
        up[r] = p
        mean[p] = (mean[p] * size[p] + mean[r] * size[r]) / (size[p] + size[r])
        size[p] += size[r]
        for q, t in links[r].items():
            if q == p:
                continue
            o = links[p].setdefault(q, [0.0, 0])
            o[0] += t[0]; o[1] += t[1]
            links[q][p] = [o[0], o[1]]
            links[q].pop(r, None)
        links[p].pop(r, None)
        left -= 1
        for q in links[p]:
            heapq.heappush(heap, (cost(p, q), min(p, q), max(p, q)))
    while (up[up] != up).any():
        up = up[up]
    # From the top of the body to the bottom, so that the numbers are easy to find.
    out = up[of]
    ids = np.unique(out)
    high = np.array([s.v[out == i, 1].mean() for i in ids])
    order = ids[np.argsort(-high)]
    new = np.zeros(n, int)
    new[order] = np.arange(len(order))
    return new[out]


def draw(s, of, colour, path, zooms) -> None:
    from PIL import Image, ImageDraw, ImageFont

    from render import Mesh, camera, renderer, sheet

    rng = np.random.default_rng(4)
    paint = rng.uniform(0.15, 1.0, (of.max() + 1, 3))
    r = renderer()
    rows = []
    font = ImageFont.truetype("arialbd.ttf", 17)
    e = np.zeros(len(s.v), bool)
    k = np.concatenate([s.f[:, [0, 1]], s.f[:, [1, 2]], s.f[:, [2, 0]]])
    k = k[of[k[:, 0]] != of[k[:, 1]]]
    e[k.ravel()] = True
    c = 0.72 * colour[:, :3] + 0.28 * paint[of]
    c[e] = [1.0, 0.05, 0.6]
    for row in zooms:
        pics = []
        for yaw, pitch, middle, wide in row:
            n = 1000
            a = r.look([Mesh(s.v, s.f, colour=c, plain=True)], yaw, pitch, middle, wide, (n, n))
            cam, back = camera(yaw, pitch, middle, wide)
            tri, front = r.numbers([(s.v, s.f)], [cam], n)
            seen = np.where(front[0], tri[0], -1)
            im = Image.fromarray(a)
            d = ImageDraw.Draw(im)
            y, x = np.nonzero(seen >= 0)
            who = of[s.f[seen[y, x], 0]]
            for i in np.unique(who):
                on = who == i
                if on.sum() < 150:
                    continue
                # The pixel in the middle of the region, so that the number lies on it.
                j = np.argmin((x[on] - x[on].mean()) ** 2 + (y[on] - y[on].mean()) ** 2)
                d.text((x[on][j], n - 1 - y[on][j]), str(i), fill=(255, 255, 0), font=font, anchor="mm", stroke_width=2, stroke_fill=(0, 0, 0))
            pics.append(np.asarray(im))
        rows.append(pics)
    sheet(rows, path)


BODY = [[(0, 0, (0, 1.28, 0), 0.95), (180, 0, (0, 1.28, 0), 0.95), (75, 5, (0, 1.25, 0), 0.95)],
        [(0, 0, (0, 0.5, 0), 1.08), (180, 0, (0, 0.5, 0), 1.08), (75, 5, (0.05, 0.5, 0), 1.08)]]


def main() -> None:
    game, name, side, tex = sys.argv[1:5]
    count = int(sys.argv[5]) if len(sys.argv) > 5 else 90
    s = fine.load(game, name, side)
    colour = fine.at_points(s, originals.picture(game, tex))
    h, c = border(s, colour)
    of = merge(s, flood(s, h), h, c, count)
    say(f"{of.max() + 1} regions")
    folder = BUILD / f"{game}_{name}"
    save(folder / "regions.npz", of=of, h=h)
    draw(s, of, colour, folder / "regions.png", BODY)


if __name__ == "__main__":
    main()
