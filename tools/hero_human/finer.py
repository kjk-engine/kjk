"""A finer mesh for the parts of the skin whose outline would show corners: the chin, the edge of the jaw and the throat.

The head model has about 5 mm between two points there. Its outline is then a row of straight pieces. This module puts a new point in
the middle of every edge and of every quad of that area. The new points do not lie on the straight pieces but on a smooth curve through
the points around them. The old points stay where they are, so everything that is fitted to them still fits.
"""
from __future__ import annotations

import numpy as np
from scipy.sparse import csr_matrix, vstack

import common as c
import face_measures as ms

# A quad gets new points when one of them would lie at least this far (metres) from the straight piece.
BEND = 0.0001
# The skin this near to the red of the lips (metres) stays as it is.
LIPS = 0.012


def below_mouth(v: np.ndarray) -> np.ndarray:
    """The points of the outer skin below the corners of the mouth, without the skin close to the lips."""
    g = c.gnm()
    names, _, _ = ms.places()
    red = ms.place_matrix(v)[[names.index(f"l{k}") for k in range(48, 60)]]
    # Points between the twelve places around the red.
    red = np.concatenate([red + t * (np.roll(red, -1, axis=0) - red) for t in (0, 0.25, 0.5, 0.75)])
    height = 0.5 * (red[0, 1] + red[6, 1])
    far = np.linalg.norm(v[:, None] - red[None], axis=2).min(1)
    return g.group("skin_exterior") & (v[:, 1] < height) & (far > LIPS)


def _key(a, b):
    return (a, b) if a < b else (b, a)


class Finer:
    """`s` makes the new points from the old ones. `faces` are the corners of all quads and polygons after that, new points numbered after `first`."""

    def __init__(self, quads: np.ndarray, base: np.ndarray, where: np.ndarray, first: int, bend: float = BEND) -> None:
        self.quads, self.n, self.first = quads, len(base), first
        around: dict[int, list[int]] = {}
        for k, q in enumerate(quads.tolist()):
            for v in q:
                around.setdefault(v, []).append(k)
        self.around = around
        edges = {_key(q[i], q[(i + 1) % 4]) for q in quads.tolist() for i in range(4)}
        rows = {e: self._middle(*e) for e in edges if where[e[0]] and where[e[1]]}
        off = {e: np.linalg.norm(sum(x * base[v] for v, x in r.items()) - 0.5 * (base[e[0]] + base[e[1]])) for e, r in rows.items()}
        sides = [[_key(q[i], q[(i + 1) % 4]) for i in range(4)] for q in quads.tolist()]
        can = np.array([all(e in rows for e in s) for s in sides])
        use = np.array([ok and max(off[e] for e in s) > bend for ok, s in zip(can, sides)])
        # A quad between two finer ones becomes finer as well, so that the area has no holes.
        for _ in range(3):
            split = {e for k in np.nonzero(use)[0] for e in sides[k]}
            use |= can & (np.array([sum(e in split for e in s) for s in sides]) >= 2)
        self.use = use
        split = sorted({e for k in np.nonzero(use)[0] for e in sides[k]})
        self.edge = {e: k for k, e in enumerate(split)}
        inner = {int(k): len(split) + i for i, k in enumerate(np.nonzero(use)[0])}
        i, j, x = [], [], []
        for e, k in self.edge.items():
            for v, a in rows[e].items():
                i.append(k), j.append(v), x.append(a)
        for k, at in inner.items():
            # The middle of a quad comes from the middles of its sides, as on a sheet that is bent both ways.
            for e in sides[k]:
                for v, a in rows[e].items():
                    i.append(at), j.append(v), x.append(0.5 * a)
            for v in quads[k]:
                i.append(at), j.append(int(v)), x.append(-0.25)
        self.count = len(split) + len(inner)
        self.s = csr_matrix((x, (i, j)), (self.count, self.n))
        self.inner = inner
        self.sides = sides

    def _middle(self, a: int, b: int) -> dict[int, float]:
        """The middle of the edge from `a` to `b` on the curve through these two points and the next one on each side."""
        out = {a: 9 / 16, b: 9 / 16}
        for v, u in ((a, b), (b, a)):
            w = self._beyond(v, u)
            if w is None:
                # No clear next point: the curve goes straight on there.
                out[v] -= 2 / 16
                out[u] += 1 / 16
            else:
                out[w] = out.get(w, 0.0) - 1 / 16
        return out

    def _beyond(self, v: int, u: int) -> int | None:
        """The point after `v` when one comes from `u` and goes straight on."""
        k = self.around[v]
        if len(k) != 4:
            return None
        near = {}
        for q in k:
            q = self.quads[q].tolist()
            i = q.index(v)
            for w in (q[i - 1], q[(i + 1) % 4]):
                near.setdefault(w, set()).add(tuple(q))
        if len(near) != 4 or any(len(x) != 2 for x in near.values()):
            return None
        other = [w for w, x in near.items() if w != u and not x & near[u]]
        return other[0] if len(other) == 1 else None

    def mesh(self, uvs: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
        """The new quads with their texture places, and the triangles that join them to the quads outside the area."""
        quads, quad_uv, tri, tri_uv = [], [], [], []
        for k, (q, uv) in enumerate(zip(self.quads.tolist(), uvs)):
            mid = [self.edge.get(e) for e in self.sides[k]]
            if self.use[k]:
                m = [self.first + x for x in mid]
                mu = [0.5 * (uv[i] + uv[(i + 1) % 4]) for i in range(4)]
                o, ou = self.first + self.inner[k], uv.mean(0)
                for i in range(4):
                    quads.append([q[i], m[i], o, m[i - 1]])
                    quad_uv.append([uv[i], mu[i], ou, mu[i - 1]])
            elif any(x is not None for x in mid):
                t, tu = self.fan(q, uv)
                tri += t
                tri_uv += tu
            else:
                quads.append(q)
                quad_uv.append(uv)
        return np.array(quads), np.array(quad_uv), np.array(tri).reshape(-1, 3), np.array(tri_uv).reshape(-1, 3, 2)

    def fan(self, corners: list[int], uv) -> tuple[list, list]:
        """Triangles for one face outside the area, whose sides may have new points in the middle."""
        ring, ring_uv, start, n = [], [], 0, len(corners)
        for i in range(n):
            ring.append(corners[i]), ring_uv.append(uv[i])
            mid = self.edge.get(_key(corners[i], corners[(i + 1) % n]))
            if mid is not None:
                start = start or len(ring)
                ring.append(self.first + mid), ring_uv.append(0.5 * (uv[i] + uv[(i + 1) % n]))
        ring, ring_uv = ring[start:] + ring[:start], ring_uv[start:] + ring_uv[:start]
        k = range(1, len(ring) - 1)
        return [[ring[0], ring[i], ring[i + 1]] for i in k], [[ring_uv[0], ring_uv[i], ring_uv[i + 1]] for i in k]

    def links(self) -> np.ndarray:
        """Pairs of neighbours in the finer mesh. New points are numbered from `n` on here."""
        out = []
        for k, s in enumerate(self.sides):
            for e in s:
                m = self.edge.get(e)
                out += [e] if m is None else [(e[0], self.n + m), (self.n + m, e[1])]
                if self.use[k]:
                    out.append((self.n + m, self.n + self.inner[k]))
        return np.unique(np.sort(np.array(out), 1), axis=0)

    def add(self, x: np.ndarray) -> np.ndarray:
        """Values of the old points, followed by those of the new points."""
        return np.concatenate([x, self.s @ x])
