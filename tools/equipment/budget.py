"""Shares the triangles of a light mesh between its parts.

The simplifier alone allows the same error everywhere. A wide sleeve can lose three millimetres without harm, but a trim that
is two millimetres thick falls apart. Here every part has a number `worth`. A part with the number 0.4 may lose 0.4 times as
much of its form as a part with the number 1. The common error is then made as small as the number of triangles allows.

In the largest mesh, `even.py` takes the place of the simplifier for cloth that the game moves, because that cloth bends in places where it
is flat at rest. This happens only when the garment keeps its form.
"""
from __future__ import annotations

import ctypes as c
from concurrent.futures import ThreadPoolExecutor

import numpy as np

THREADS = 4
HANGS = "skirt", "coat", "shawl"         # The names of the parts that move as cloth in the game begin with one of these.


class Piece:
    """The triangles of one part with their own list of points."""

    def __init__(self, v, f, a, w) -> None:
        self.ids, g = np.unique(f, return_inverse=True)
        # Two corners of the box around the whole garment, so that errors have the same unit in all parts.
        self.v = np.ascontiguousarray(np.r_[v[self.ids], [v.min(0), v.max(0)]], "f4")
        self.a = np.ascontiguousarray(np.r_[a[self.ids], np.zeros((2, a.shape[1]))], "f4")
        self.f, self.w = np.ascontiguousarray(g.ravel(), "u4"), w

    def lighter(self, error: float, options: int) -> np.ndarray:
        """The triangles that stay when the form may be off by `error`, as a share of the size of the garment."""
        import light

        out, err = np.zeros(len(self.f), "u4"), np.zeros(1, "f4")
        k = light.library().simplify_with_attributes(out, self.f, self.v, self.a, self.w, attribute_count=self.a.shape[1], vertex_lock=None, target_index_count=0, target_error=float(error),
                                                     options=options, result_error=err)
        return self.ids[out[:k].reshape(-1, 3)]


class Pairs:
    """The parts whose inner side has the same points and triangles as the outer side, such as a skirt.

    The game moves the two sides of a cloth as one when they fit together. It takes the triangles of the outer side, looks for the
    point on the other side of the cloth for each corner, and turns the triangle around."""

    def __init__(self, m: dict) -> None:
        self.on = m["pair"] >= 0
        # Which share of the outer side of each part has an inner side. A skirt has the number 1, and a tunic with an inner side only at
        # its openings has a small one. The second value tells whether the part hangs and moves as cloth.
        own, back = m["point_part"][m["f"][:, 0]], m["face"] == 2
        self.parts = {int(k): (float((back & (own == k)).sum() / max((~back & (own == k)).sum(), 1)), str(m["names"][k]).startswith(HANGS)) for k in np.unique(m["point_part"][self.on])}
        size = len(m["pair"])
        above, below = np.zeros(size, bool), np.zeros(size, bool)
        above[m["f"][m["face"] != 2].ravel()] = True
        below[m["f"][m["face"] == 2].ravel()] = True
        self.inner = self.on & below & ~above
        # A point of the edge belongs to both sides.
        self.twin = np.where(self.on & below & above, np.arange(size), -1)
        key = m["pair"].astype(np.int64) + (m["point_part"].astype(np.int64) << 32)
        low, up = np.nonzero(self.inner)[0], np.nonzero(self.on & ~self.inner)[0]
        order = up[np.argsort(key[up])]
        at = np.searchsorted(key[order], key[low]).clip(0, len(order) - 1)
        fits = key[order[at]] == key[low]
        self.twin[order[at[fits]]] = low[fits]

    def outer(self, f, of=None):
        """The triangles without the inner sides of these parts."""
        g = f if of is None else of[f]
        return f[~(self.on[g].all(1) & self.inner[g].any(1))]

    def normals(self, v, n, deep, far: float = 0.0022):
        """The normals `n` with those at the edge leaning toward the outer side. The game sorts the points of a cloth by their normals,
        and a normal that points out of the hem belongs to no side."""
        from common import core

        edge = np.nonzero(self.on & (self.twin == np.arange(len(v))))[0]
        flat = np.nonzero(self.on & ~self.inner & (deep >= far))[0]
        if not len(edge):
            return n
        out = n.copy()
        out[edge] = core.unit(0.45 * n[edge] + n[flat[core.B.cKDTree(v[flat]).query(v[edge])[1]]])
        return out

    def both(self, f, of=None, piece=None):
        """The triangles together with their inner sides. `of` tells the point of the garment for each point of a mesh with a texture,
        and `piece` the piece of the texture that each of its points lies in."""
        g = f if of is None else of[f]
        t = self.twin[g]
        ok = self.on[g].all(1) & (t >= 0).all(1) & (t != g).any(1)
        low = t[ok][:, ::-1]
        if of is None:
            return np.r_[f, low]
        # The corners must lie in one piece of the texture. The inner side is its own piece, also at the edge.
        inside = np.unique(piece[np.nonzero(self.inner[of])[0]])
        known = {}
        for k in np.nonzero(self.on[of])[0]:
            if piece[k] in inside:
                known.setdefault(int(of[k]), {})[int(piece[k])] = k
        out, lost = [], 0
        for tri in low:
            rows = [known.get(int(p), {}) for p in tri]
            same = set(rows[0]) & set(rows[1]) & set(rows[2])
            if same:
                k = min(same)
                out.append([r[k] for r in rows])
            else:
                lost += 1
        if lost:
            print(f"  {lost} of {len(low)} triangles have no inner side")
        return np.r_[f, np.array(out, int).reshape(-1, 3)]


def simplify(v, f, n, count: int, weight: float, part, worth, bend_weight: float, uv=None, options: int = 0, bend=None, twice=()):
    """Like `light.simplify`. `part` tells the part of each triangle, and `worth` holds one number for each part. The triangles of
    the parts in `twice` count more, because `Pairs` makes their inner side afterwards. This is `Pairs.parts`, which also tells which parts
    hang. In the largest mesh, which has no `uv` yet, their triangles get no long edges when that is possible."""
    twice = dict(twice)
    a = [n] + ([uv] if uv is not None else []) + ([bend] if bend is not None else [])
    w = np.concatenate([np.full(3, weight, "f4")] + ([np.full(2, 0.6 if weight else 0, "f4")] if uv is not None else []) + ([np.full(bend.shape[1], bend_weight, "f4")] if bend is not None else []))
    a, size = np.concatenate(a, 1), float(np.ptp(v, 0).max())
    ids = np.unique(part)

    def shared(pool, pieces):
        """The triangles of all parts with the smallest common error, and this error. None when there are too many with any error."""
        lo, hi, best = np.log(1e-4), np.log(0.2), None
        for _ in range(11):
            e = np.exp((lo + hi) / 2)
            got = list(pool.map(lambda q: q[0].lighter(e * worth[q[1]] / size, options), zip(pieces, ids)))
            if sum(len(g) * (1 + twice.get(k, (0, False))[0]) for g, k in zip(got, ids)) > count:
                lo = np.log(e)
            else:
                hi, best = np.log(e), (got, float(e))
        return best

    with ThreadPoolExecutor(THREADS) as pool:
        pieces = list(pool.map(lambda k: Piece(v, f[part == k], a, w), ids))
        best = shared(pool, pieces)
        hang = [i for i, k in enumerate(ids) if uv is None and twice.get(k, (0, False))[1]]
        if hang:
            import even

            def dents(got):
                return np.array([even.dents(v, n, f[part == ids[i]], got[i]) for i in hang])

            before = dents(best[0])
            for longest in even.LENGTHS:
                sheets = pool.map(lambda i: even.Sheet(v, f[part == ids[i]], n, longest), hang)
                own = dict(zip(hang, sheets))
                new = shared(pool, [own.get(i, p) for i, p in enumerate(pieces)])
                if new is None:
                    continue
                more = (dents(new[0]) - before).max()
                good = new[1] <= even.WORSE * best[1] and more <= even.DENTS
                print(f"  hanging cloth without edges over {longest * 1000:.1f} mm: {new[1] / best[1]:.2f} times the error, {more:.1%} more dents, {'taken' if good else 'not taken'}")
                if good:
                    best = new
                    break
    return np.concatenate(best[0]).astype(int), best[1]
