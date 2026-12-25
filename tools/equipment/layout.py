"""Lays the texture of an outfit out flat.

Every part gets its own piece of the texture. A sleeve or a trouser leg is cut once along its inner side, as a tailor does
it, and a glove is cut into a palm and a back. The pieces are laid flat so that lengths and angles change as little as
possible, and no piece is mirrored or used twice.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.csgraph as cg
import scipy.sparse.linalg as sla

from common import core, say

WHY = False            # Set to True to print why pieces are cut.
WORST = 1.45           # A piece is cut in two when more than 1 % of it, and more than 2 square centimetres, are stretched by more than this.


def corners(f, cut):
    """New points for a mesh that is cut open along some of its sides.

    `cut` holds a yes or no for each side of each triangle: the sides 0-1, 1-2 and 2-0. Gives the new triangles, and the
    old point of each new point.
    """
    n = len(f)
    e = np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1)
    code = np.sort(e, 2) @ np.array([f.max() + 1, 1])
    order = np.argsort(code.ravel(), kind="stable")
    c = code.ravel()[order]
    same = np.nonzero(c[1:] == c[:-1])[0]
    a, b = order[same], order[same + 1]
    # Where three triangles meet at one side, or where two neighbours turn different ways, the mesh is always cut.
    _, back, many = np.unique(code.ravel(), return_inverse=True, return_counts=True)
    other = (e[..., 0] < e[..., 1]).ravel()
    ok = ~(cut.ravel()[a] | cut.ravel()[b]) & (many[back.ravel()[a]] == 2) & (other[a] != other[b])
    a, b = a[ok], b[ok]
    rows, cols = [], []
    for k in (0, 1):
        # The corner at the start of a side meets the corner at the end of its partner, since both triangles turn the same way.
        ca = a // 3 * 3 + (a % 3 + k) % 3
        for q in (0, 1):
            cb = b // 3 * 3 + (b % 3 + q) % 3
            hit = f.ravel()[ca] == f.ravel()[cb]
            rows.append(ca[hit]); cols.append(cb[hit])
    rows, cols = np.concatenate(rows), np.concatenate(cols)
    _, who = cg.connected_components(sp.coo_matrix((np.ones(len(rows)), (rows, cols)), (3 * n, 3 * n)), directed=False)
    _, first, new = np.unique(who, return_index=True, return_inverse=True)
    return new.reshape(-1, 3), f.ravel()[first]


def between(f, label):
    """The sides of triangles where the label changes."""
    e = np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1)
    code = (np.sort(e, 2) @ np.array([f.max() + 1, 1])).ravel()
    _, back = np.unique(code, return_inverse=True)
    lo, hi = np.full(back.max() + 1, np.inf), np.full(back.max() + 1, -np.inf)
    x = np.repeat(label, 3)
    np.minimum.at(lo, back, x)
    np.maximum.at(hi, back, x)
    return (lo != hi)[back].reshape(-1, 3)


def loops(f):
    """The open ends of a mesh, as lists of points."""
    e = core.open_edges(f)
    if not len(e):
        return []
    n = f.max() + 1
    _, who = cg.connected_components(sp.coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), (n, n)), directed=False)
    return [np.unique(e[who[e[:, 0]] == k]) for k in np.unique(who[e[:, 0]])]


def open_up(v, f, shy):
    """Cuts a piece until it can be laid flat: a closed ring is cut once from one end to the other.

    `shy` is large where a cut would be seen. Gives the new triangles and the old point of each new point.
    """
    old = np.arange(len(v))
    for _ in range(12):
        ends = loops(f)
        e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
        flat = len(np.unique(f)) - len(e) + len(f)
        if len(ends) == 1 and flat == 1:
            break
        long = np.linalg.norm(v[old][e[:, 0]] - v[old][e[:, 1]], axis=1) * (0.05 + shy[old][e].mean(1))
        n = len(old)
        g = sp.coo_matrix((np.r_[long, long], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
        if len(ends) >= 2:
            a = max(ends, key=len)
            rest = np.concatenate([x for x in ends if x is not a])
            d, before, _ = cg.dijkstra(g, indices=a, min_only=True, return_predecessors=True)
            at = rest[d[rest].argmin()]
        else:
            # A closed ball gets a cut between two points far from each other.
            a = np.unique(f)[:1]
            d, before = cg.dijkstra(g, indices=int(a[0]), return_predecessors=True)
            d = np.where(np.isfinite(d), d, -1)
            at = d.argmax()
        path = [at]
        while before[path[-1]] >= 0:
            path.append(before[path[-1]])
        if len(path) < 2:
            break
        p = np.sort(np.stack([path[:-1], path[1:]], 1), 1) @ np.array([n, 1])
        side = np.sort(np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1), 2) @ np.array([n, 1])
        f, back = corners(f, np.isin(side, p))
        old = old[back]
    return f, old


def turned(t, f):
    """Twice the area of each flat triangle. It is negative where a triangle is mirrored."""
    a, b = t[f[:, 1]] - t[f[:, 0]], t[f[:, 2]] - t[f[:, 0]]
    return a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]


def rim_of(f):
    """The open sides of a mesh, in the direction of their triangles."""
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    _, i, n = np.unique(np.sort(e, 1), axis=0, return_index=True, return_counts=True)
    return e[i[n == 1]]


def on_a_disc(v, f):
    """The piece with its rim on a circle. No triangle is mirrored there, but lengths are far from right."""
    e = rim_of(f)
    nxt = {int(a): int(b) for a, b in e}
    rim = [int(e[0, 0])]
    while nxt.get(rim[-1], rim[0]) != rim[0] and len(rim) <= len(e):
        rim.append(nxt[rim[-1]])
    if len(rim) != len(e):
        return None
    rim, n = np.array(rim), len(v)
    long = np.linalg.norm(v[rim] - v[np.roll(rim, -1)], axis=1) + 1e-6
    a = 2 * np.pi * np.r_[0, np.cumsum(long)[:-1]] / long.sum()
    area = np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1).sum() / 2
    t = np.zeros((n, 2))
    t[rim] = np.sqrt(area / np.pi) * np.stack([np.cos(a), np.sin(a)], 1)
    g = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
    w = 1 / np.maximum(np.linalg.norm(v[g[:, 0]] - v[g[:, 1]], axis=1), 1e-5)
    m = sp.coo_matrix((np.r_[w, w], (np.r_[g[:, 0], g[:, 1]], np.r_[g[:, 1], g[:, 0]])), (n, n)).tocsr()
    free = np.setdiff1d(np.arange(n), rim)
    if len(free):
        lap = sp.diags(np.asarray(m.sum(1)).ravel()) - m
        t[free] = sla.splu(lap[free][:, free].tocsc()).solve(-(lap[free][:, rim] @ t[rim]))
    if turned(t, f).sum() < 0:
        t[:, 1] *= -1
    return t if turned(t, f).min() > 0 else None


def relax(q, f, t, rounds: int = 60):
    """Makes lengths right without ever mirroring a triangle. `q` holds the true form of each triangle, and `t` is a start without
    mirrored triangles. The work grows without end both for a triangle that is stretched and for one that is pressed flat."""
    n, m = len(t), len(f)
    q = q.copy()
    # A triangle that is as thin as a needle gets a little width, because its angles mean nothing.
    q[:, 2, 1] = np.maximum(q[:, 2, 1], 0.04 * np.abs(q[:, 1, 0]))
    area = q[:, 1, 0] * q[:, 2, 1] / 2
    area = np.maximum(area, 1e-5 * area.max())
    q[:, 1, 0] = np.maximum(q[:, 1, 0], 1e-7)
    q[:, 2, 1] = np.maximum(q[:, 2, 1], 1e-7)
    # How the two directions of a triangle follow from its corners.
    det = q[:, 1, 0] * q[:, 2, 1]
    gx = np.stack([-q[:, 2, 1], q[:, 2, 1], 0 * det], 1) / det[:, None]
    gy = np.stack([q[:, 2, 0] - q[:, 1, 0], -q[:, 2, 0], q[:, 1, 0]], 1) / det[:, None]
    row, col = np.repeat(np.arange(m), 3), f.ravel()
    dx, dy = sp.csr_matrix((gx.ravel(), (row, col)), (m, n)), sp.csr_matrix((gy.ravel(), (row, col)), (m, n))

    def cost(t):
        j = np.stack([dx @ t, dy @ t], 2)
        d = j[:, 0, 0] * j[:, 1, 1] - j[:, 0, 1] * j[:, 1, 0]
        if d.min() <= 0:
            return np.inf, j
        s = (j**2).sum((1, 2))
        return float((area * (s + s / d**2)).sum()), j

    now, j = cost(t)
    if not np.isfinite(now):
        return t
    soft = 1e-6
    # The pattern of the equations stays the same in every round, so only their numbers are filled in again.
    grad = np.stack([gx, gy], 2)
    pair = np.einsum("nid,njd->nij", grad, grad)
    i6 = np.concatenate([f, f + n], 1)
    rows, cols = np.repeat(i6, 6, axis=1).ravel(), np.tile(i6, (1, 6)).ravel()
    key, back = np.unique(cols.astype(np.int64) * 2 * n + rows, return_inverse=True)
    ptr, idx = np.searchsorted(key // (2 * n), np.arange(2 * n + 1)), key % (2 * n)
    diagonal = np.nonzero(key // (2 * n) == key % (2 * n))[0]
    for k in range(rounds):
        u, s, w = np.linalg.svd(j)
        r = u @ w
        g = np.where(np.abs(s - 1) < 1e-4, 4.0, (s - s**-3.0) / np.where(np.abs(s - 1) < 1e-4, 1, s - 1))
        h = np.einsum("nik,nk,njk->nij", u, g, u) * area[:, None, None]
        rr = np.einsum("nij,njk->nik", h, r)
        value = np.bincount(back.ravel(), np.einsum("nab,nij->naibj", h, pair).ravel(), len(key))
        value[diagonal] += soft
        right = np.concatenate([np.bincount(col, np.einsum("nid,nd->ni", grad, rr[:, a]).ravel(), n) for a in (0, 1)]) + soft * t.T.ravel()
        try:
            way = sla.splu(sp.csc_matrix((value, idx, ptr), (2 * n, 2 * n))).solve(right).reshape(2, n).T - t
        except RuntimeError:
            break          # a tiny piece with triangles like needles has no answer. `lay_out` takes it apart when it is stretched too far
        # The longest step that turns no triangle over.
        a0, b0 = t[f[:, 1]] - t[f[:, 0]], t[f[:, 2]] - t[f[:, 0]]
        a1, b1 = way[f[:, 1]] - way[f[:, 0]], way[f[:, 2]] - way[f[:, 0]]
        x = lambda p, q: p[:, 0] * q[:, 1] - p[:, 1] * q[:, 0]  # noqa: E731
        c2, c1, c0 = x(a1, b1), x(a1, b0) + x(a0, b1), x(a0, b0)
        with np.errstate(all="ignore"):
            root = np.sqrt(c1**2 - 4 * c2 * c0)
            ends = np.stack([2 * c0 / (-c1 - root), 2 * c0 / (-c1 + root)])
        ends = ends[np.isfinite(ends) & (ends > 0)]
        step = min(1.0, 0.8 * ends.min()) if len(ends) else 1.0
        for _ in range(20):
            new, jj = cost(t + step * way)
            if new < now:
                break
            step /= 2
        else:
            break
        gain, now, j, t = now - new, new, jj, t + step * way
        if gain < 1e-3 * now:
            break
    return t


def flat(v, f, rounds: int = 25):
    """Lays a piece flat, first with equal angles, then as stiff as possible, and at last without mirrored triangles. Gives the places in metres."""
    a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    x = core.unit(b - a)
    y = np.cross(core.unit(np.cross(b - a, c - a)), x)
    q = np.zeros((len(f), 3, 2))
    q[:, 1, 0] = ((b - a) * x).sum(1)
    q[:, 2, 0], q[:, 2, 1] = ((c - a) * x).sum(1), ((c - a) * y).sum(1)
    area = np.maximum(q[:, 1, 0] * q[:, 2, 1], 1e-14)
    n, m = len(v), len(f)
    # Equal angles: the well known way with least squares, with two points held in place.
    z = (q[..., 0] + 1j * q[..., 1]) / np.sqrt(area)[:, None]
    w = np.stack([z[:, 2] - z[:, 1], z[:, 0] - z[:, 2], z[:, 1] - z[:, 0]], 1)
    row, col = np.repeat(np.arange(m), 3), f.ravel()
    big = sp.coo_matrix((w.ravel(), (row, col)), (m, n)).tocsc()
    rim = np.unique(core.open_edges(f))
    middle = v[rim].mean(0)
    p0 = rim[np.linalg.norm(v[rim] - middle, axis=1).argmax()]
    p1 = rim[np.linalg.norm(v[rim] - v[p0], axis=1).argmax()]
    free = np.setdiff1d(np.arange(n), (p0, p1))
    fix = np.array([0, np.linalg.norm(v[p1] - v[p0])], complex)
    left = big[:, free]
    right = -big[:, [p0, p1]] @ fix
    u = np.zeros(n, complex)
    u[[p0, p1]] = fix
    lh = left.conj().T
    u[free] = sla.splu((lh @ left + 1e-12 * sp.eye(len(free))).tocsc()).solve(lh @ right)
    t = np.stack([u.real, u.imag], 1)
    det = lambda t: (t[f[:, 1], 0] - t[f[:, 0], 0]) * (t[f[:, 2], 1] - t[f[:, 0], 1]) - (t[f[:, 2], 0] - t[f[:, 0], 0]) * (t[f[:, 1], 1] - t[f[:, 0], 1])  # noqa: E731
    if det(t).sum() < 0:
        t[:, 1] *= -1
    t *= np.sqrt(area.sum() / max(det(t).sum(), 1e-12))
    # As stiff as possible: every triangle is turned as well as it can be, and then all are joined again.
    cot = np.zeros((m, 3))
    for k in range(3):
        i, j = (k + 1) % 3, (k + 2) % 3
        r, s = q[:, i] - q[:, k], q[:, j] - q[:, k]
        cot[:, k] = np.clip((r * s).sum(1) / np.maximum(np.abs(r[:, 0] * s[:, 1] - r[:, 1] * s[:, 0]), 1e-12), 0.02, 50)
    ii = np.concatenate([f[:, (k + 1) % 3] for k in range(3)])
    jj = np.concatenate([f[:, (k + 2) % 3] for k in range(3)])
    ww = np.concatenate([cot[:, k] for k in range(3)])
    lap = sp.coo_matrix((np.r_[ww, ww, -ww, -ww], (np.r_[ii, jj, ii, jj], np.r_[ii, jj, jj, ii])), (n, n)).tocsc()
    solve = sla.splu((lap + 1e-9 * sp.eye(n)).tocsc())
    for _ in range(rounds):
        s = np.zeros((m, 2, 2))
        for k in range(3):
            i, j = (k + 1) % 3, (k + 2) % 3
            s += cot[:, k, None, None] * np.einsum("ni,nj->nij", t[f[:, i]] - t[f[:, j]], q[:, i] - q[:, j])
        # The best turn of two by two numbers.
        co, si = s[:, 0, 0] + s[:, 1, 1], s[:, 1, 0] - s[:, 0, 1]
        r = np.maximum(np.hypot(co, si), 1e-15)
        co, si = co / r, si / r
        turn = np.stack([np.stack([co, -si], 1), np.stack([si, co], 1)], 1)
        rhs = np.zeros((n, 2))
        for k in range(3):
            i, j = (k + 1) % 3, (k + 2) % 3
            d = cot[:, k, None] * np.einsum("nij,nj->ni", turn, q[:, i] - q[:, j])
            np.add.at(rhs, f[:, i], d)
            np.add.at(rhs, f[:, j], -d)
        t = solve.solve(rhs)
    if turned(t, f).min() <= 0:
        disc = on_a_disc(v, f)
        if disc is None:
            if WHY:
                x = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
                e = core.open_edges(f)
                print("no disc", len(f), "loops", len(loops(f)), "rim", len(e), len(np.unique(e)), "euler", len(v) - len(np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)) + len(f), "smallest", np.linalg.norm(x, axis=1).min())
            return t
        return relax(q, f, disc, 80)
    long = stretch(v, f, t)[0]
    if long[:, 0].max() > WORST or long[:, 1].min() < 1 / WORST:
        t = relax(q, f, t, 10)
    return t


def stretch(v, f, uv, size: float = 1.0):
    """For each triangle, how much longer lengths get along its two main directions, its area, and whether it is mirrored."""
    a, b = v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]
    x, n = core.unit(a), np.cross(a, b)
    y = np.cross(core.unit(n), x)
    q = np.stack([np.stack([(a * x).sum(1), (b * x).sum(1)], 1), np.stack([(a * y).sum(1), (b * y).sum(1)], 1)], 1)
    t = np.stack([uv[f[:, 1]] - uv[f[:, 0]], uv[f[:, 2]] - uv[f[:, 0]]], 2) * size
    ok = np.linalg.norm(n, axis=1) > 1e-10
    j = np.zeros((len(f), 2, 2))
    j[ok] = t[ok] @ np.linalg.inv(q[ok])
    return np.linalg.svd(j, compute_uv=False), np.linalg.norm(n, axis=1) / 2, np.linalg.det(j) < 0


def covered_twice(uv, f, size: int = 2048) -> np.ndarray:
    """The triangles whose middle is covered by another triangle that does not touch them."""
    from render import renderer

    lo, hi = uv.min(0), uv.max(0)
    q = (uv - lo) / (hi - lo).max() * 1.96 - 0.98
    got, _ = renderer().numbers([(np.c_[q, 0 * q[:, 0]], f)], [np.eye(4)], size)
    m = q[f].mean(1)
    px = np.clip(((m + 1) / 2 * size).astype(int), 0, size - 1)
    top = got[0][px[:, 1], px[:, 0]]
    ok = top >= 0
    touch = (f[:, :, None] == f[np.maximum(top, 0)][:, None, :]).any((1, 2))
    a, b = q[f[:, 1]] - q[f[:, 0]], q[f[:, 2]] - q[f[:, 0]]
    big = np.abs(a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]) * size * size / 8 > 6
    return ok & ~touch & big


def halves(v, f):
    """Splits a piece into two along its longest direction."""
    m = v[f].mean(1)
    c = m - m.mean(0)
    way = np.linalg.svd(c, full_matrices=False)[2][0]
    x = c @ way
    return (x > np.median(x)).astype(int)


def whole(v, f, label, least: float = 9e-4, group=None):
    """Gives small loose bits of a label to the neighbour with the longest common border. `least` is an area in square metres.

    Bits only go to neighbours of the same `group`."""
    label = label.copy()
    area = np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1) / 2
    group = np.zeros(len(f), int) if group is None else group
    e = np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1)
    code = (np.sort(e, 2) @ np.array([f.max() + 1, 1])).ravel()
    order = np.argsort(code, kind="stable")
    c = code[order]
    k = np.nonzero(c[1:] == c[:-1])[0]
    a, b = order[k] // 3, order[k + 1] // 3
    long = np.linalg.norm(v[e.reshape(-1, 2)[order[k], 0]] - v[e.reshape(-1, 2)[order[k], 1]], axis=1)
    for _ in range(40):
        same = label[a] == label[b]
        _, who = cg.connected_components(sp.coo_matrix((np.ones(same.sum()), (a[same], b[same])), (len(f), len(f))), directed=False)
        size = np.bincount(who, area)
        border = ~same & (group[a] == group[b])
        small = size[who] < least
        p, q, w = np.r_[a[border], b[border]], np.r_[b[border], a[border]], np.r_[long[border], long[border]]
        on = small[p] & (size[who[q]] > size[who[p]])
        if not on.any():
            break
        # The smallest bits go first, one border each.
        pair, back = np.unique(np.stack([who[p[on]], who[q[on]]], 1), axis=0, return_inverse=True)
        sums = np.bincount(back.ravel(), w[on])
        best = {}
        for (x, y), z in zip(pair, sums):
            if x not in best or z > best[x][1]:
                best[x] = (y, z)
        new = {who[i]: label[i] for i in range(len(f) - 1, -1, -1)}
        first = min(best, key=lambda x: size[x])
        for x, (y, _) in best.items():
            if x == first or y not in best:
                label[who == x] = new[y]
    return label


def upright(t):
    """Turns a flat piece so that it fills its box best, with the long side up."""
    q = t[np.unique(__import__("scipy.spatial", fromlist=["ConvexHull"]).ConvexHull(t).vertices)] if len(t) > 3 else t
    best = None
    for a in np.radians(np.arange(0, 180, 1.0)):
        r = np.array([[np.cos(a), -np.sin(a)], [np.sin(a), np.cos(a)]])
        w, h = np.ptp(q @ r.T, 0)
        if h >= w and (best is None or w * h < best[0]):
            best = (w * h, r)
    return t @ best[1].T


def lay_out(v, f, label, shy, density, split=None, padding: int = 3, resolution: int = 1024, way=None):
    """The whole layout. `label` tells for each triangle which triangles belong together, `shy` is large for points where a
    seam would be seen, and `density` makes the texture finer or coarser for each triangle.

    `way` gives triangles a direction for their threads (`cut.py`), and 0 leaves the choice to the packer.
    `split` names the second way to take a piece apart when it cannot be laid flat, for example into a top and a wall.

    Gives new triangles, the old point of each new point, texture places from 0 to 1, and the piece of each triangle.
    """
    import xatlas

    label = whole(v, f, label, group=(label >= 100) * (1 + label // 4))
    g, old = corners(f, between(f, label))
    who = core.pieces(g, len(old))[g[:, 0]]
    work = [np.nonzero(who == k)[0] for k in np.unique(who)]
    pieces = []
    while work:
        on = work.pop()
        used, new = np.unique(g[on], return_inverse=True)
        h, back = open_up(v[old[used]], new.reshape(-1, 3), shy[old[used]])
        x = v[old[used]][back]
        if len(h) > 1 and not loops(h):
            # A small closed bit has no two points that are far enough apart for a cut, so it is taken apart.
            sub, subold = corners(h, between(h, halves(x, h) if len(h) > 3 else np.arange(len(h))))
            w = core.pieces(sub, len(subold))[sub[:, 0]]
            work += [on[w == k] for k in np.unique(w)]
            continue
        t = flat(x, h) if len(h) > 1 else None
        if t is None:
            a, b, c = x[h[0]]
            e = core.unit(b - a)
            q = np.cross(core.unit(np.cross(b - a, c - a)), e)
            t = np.zeros((3, 2))
            t[h[0]] = [[0, 0], [(b - a) @ e, 0], [(c - a) @ e, (c - a) @ q]]
        s, area, mirrored = stretch(x, h, t)
        worst = np.maximum(s[:, 0], 1 / np.maximum(s[:, 1], 1e-6))
        poor = (worst > WORST) | mirrored
        bad = area[poor].sum() / area.sum()
        twice = covered_twice(t, h, 1024) if len(h) > 6 else np.zeros(len(h), bool)
        small = area[poor].sum() < 2e-4 and area[worst > 2.2].sum() < 3e-5
        if (bad > 0.01 and not small or twice.any() or area[mirrored].sum() > 5e-4 * area.sum()) and len(h) > 3:
            side = split[on] if split is not None and len(np.unique(split[on])) > 1 else None
            if side is None and twice.any():
                # Only the bits that lie on other bits are cut out, with their neighbours, when they are few.
                out = twice.copy()
                for _ in range(2):
                    near = np.zeros(len(x), bool)
                    near[h[out]] = True
                    out = near[h].any(1)
                if area[out].sum() < 0.25 * area.sum():
                    side = out.astype(int)
            least = 0.03 if side is not None else 0.15
            side = halves(x, h) if side is None else side
            if not twice.any():
                side = whole(x, h, side, least * area.sum())
            if WHY:
                say(f"    split: {len(h)} triangles, {area.sum() * 1e4:.0f} cm2, label {label[on[0]]}: {100 * bad:.1f} % stretched, {twice.sum()} covered twice, {100 * area[mirrored].sum() / area.sum():.2f} % mirrored")
            if len(np.unique(side)) < 2:
                side = halves(x, h)
            sub, subold = corners(h, between(h, side))
            w = core.pieces(sub, len(subold))[sub[:, 0]]
            # The halves go back onto the pile. A cut that was made to open the piece stays open only where it is needed.
            work += [on[w == k] for k in np.unique(w)]
            continue
        if way is not None and len(h) > 1 and np.abs(way[on]).max() > 0:
            import cut

            t = cut.along(t, x, h, way[on])
        else:
            t = upright(t)
        pieces.append((on, h, old[used][back], t * density[on].mean()))
    at = np.cumsum([0] + [len(p[2]) for p in pieces])
    order = np.concatenate([p[0] for p in pieces])
    h = np.concatenate([p[1] + a for p, a in zip(pieces, at)])
    back = np.concatenate([p[2] for p in pieces])
    t = np.concatenate([p[3] for p in pieces])
    name = np.concatenate([np.full(len(p[0]), k) for k, p in enumerate(pieces)])

    # Packing on a grid of half the size takes a small part of the time. The pieces then lie on every second dot, which costs no room worth
    # mentioning.
    grid = resolution // 2

    def pack(scale: float, t=t):
        a = xatlas.Atlas()
        # The packer leaves out triangles of less than 1e-7 square units. In metres these are triangles of 0.1 mm2, so it gets centimetres.
        a.add_uv_mesh((100 * t).astype("f4"), h.astype("u4"), name.astype("u4")[:, None])
        c, p = xatlas.ChartOptions(), xatlas.PackOptions()
        p.resolution, p.padding, p.bilinear, p.bruteForce, p.rotate_charts, p.rotate_charts_to_axis = grid, (padding + 1) // 2, True, True, False, False
        p.texels_per_unit = scale
        a.generate(c, p)
        return a

    # The packer's own guess often leaves a strip of the picture empty. So the largest scale that still fits into one square is
    # looked for around it.
    def fitted(t=t):
        a = pack(0.0, t)
        fine = a.texels_per_unit * grid / max(a.width, a.height)
        for scale in fine * np.arange(1.0, 1.2, 0.015):
            b = pack(float(scale), t)
            if b.atlas_count != 1 or max(b.width, b.height) > grid:
                break
            a = b
        return a

    a = fitted()
    if way is not None:
        # Long pieces that all stand upright can leave a strip of the picture empty. Threads look the same after a quarter turn, so some of
        # the largest pieces are laid down, in a few ways, and the way with the finest texture is taken.
        dense = lambda a: a.texels_per_unit * grid / max(a.width, a.height)  # noqa: E731
        large = np.argsort([-np.prod(np.ptp(p[3], 0)) for p in pieces], kind="stable")[:10]
        for lying in (large[:1], large[:2], large[:4], large[::2], large[1::2], large[2:6]):
            q = [p[3] @ np.array([[0.0, 1.0], [-1.0, 0.0]]) if k in lying else p[3] for k, p in enumerate(pieces)]
            b = fitted(np.concatenate([x - x.min(0) for x in q]))
            if b.atlas_count == 1 and dense(b) > dense(a):
                a = b
    link, q, uv = a[0]
    link, q = link.astype(int), q.astype(int)
    if a.atlas_count != 1 or len(q) != len(h):
        raise SystemExit("The pieces of the texture do not fit into one picture.")
    # The packer gives places from 0 to 1 in a picture that need not be square. All pieces would be stretched without this.
    uv = uv.astype(float) * np.array([a.width, a.height]) / max(a.width, a.height)
    undo = np.argsort(order)
    say(f"  {len(pieces)} pieces fill {100 * a.utilization:.0f} % of the texture")
    # The packer leaves no room at the edge of the picture. A texture repeats there, so a piece at the edge would show paint from
    # the opposite side.
    edge = 2.0 / resolution
    return q[undo], back[link], edge + uv * (1 - 2 * edge), name[undo]
