"""Joins a placed GNM head to the ring of points where the body's neck ends.

The neck of the head model is a regular tube of 110 columns. The tube is kept down to one row of points. This row is laid
on the body's own skin just above the ring, and the next one goes on in the direction of the body's neck. The rows between
them and the jaw bend smoothly, and one strip of triangles closes the gap to the ring. Every step is linear in the head's
and the body's points, so slider channels of both can be carried through the join exactly.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import common as c

COLUMNS = 110
# The lowest row that is kept, and its height above the ring in metres.
LOWEST = {"female": 15, "male": 12}
LAID = 0.006
# The body has 44 points around the neck. This mean of nine neighbours takes their corners away and keeps a circle a circle.
ROUND = np.array([-21, 14, 39, 54, 59, 54, 39, 14, -21]) / 231
# Up to this height the neck may bend. The back has more room than the front, where the chin is.
BEND_FRONT = 0.055
BEND_BACK = 0.125


def tube_rows(count: int = 34):
    """Rows of neighbouring points from the lower border of the head's skin upward: `(rows, 110)`."""
    g = c.gnm()
    skin = g.group("skin")
    quads = g.quads[np.all(skin[g.quads], axis=1)]
    edges: dict[tuple, int] = {}
    for f in quads.tolist():
        for k in range(4):
            a, b = f[k], f[(k + 1) % 4]
            edges[a, b] = 1
    border = {a: b for (a, b) in edges if (b, a) not in edges}
    v = g.template
    start = max(border, key=lambda i: v[i, 2] - 10 * abs(v[i, 0]))
    row = [start]
    while border[row[-1]] != start:
        row.append(border[row[-1]])
    if len(row) != COLUMNS:
        raise ValueError(f"the head's lower border has {len(row)} points")
    of_edge = {}
    for f in quads.tolist():
        for k in range(4):
            of_edge[f[k], f[(k + 1) % 4]] = (f[(k + 2) % 4], f[(k + 3) % 4])
    rows = [row]
    for _ in range(count - 1):
        row = rows[-1]
        up = []
        for a, b in zip(row, row[1:] + row[:1]):
            if (a, b) not in of_edge:
                return np.asarray(rows)
            up.append(of_edge[a, b][1])
        if len(set(up)) != COLUMNS or any(of_edge[a, b][0] != up[(i + 1) % COLUMNS] for i, (a, b) in enumerate(zip(row, row[1:] + row[:1]))):
            break
        rows.append(up)
    return np.asarray(rows)


class NeckJoin:
    """The new head's skin, joined once per gender. Shapes can then be evaluated for any identity."""

    def __init__(self, gender: str, placed: np.ndarray) -> None:
        g = c.gnm()
        self.gender = gender
        b = self.body = c.body(gender)
        self.loop = b["loop"]
        ring = b["v"][self.loop]
        self.centre = ring.mean(0)
        self.placed = placed
        rows = self.rows = tube_rows()
        low = LOWEST[gender]
        self.cut = rows[low]

        def angle(p):
            return np.arctan2(p[..., 0] - self.centre[0], p[..., 2] - self.centre[2])

        # The lowest row lies on the body's skin, each point in the direction it already has.
        a = angle(placed[rows[low : low + 3]].mean(0))
        a = np.unwrap(a)
        for _ in range(6):
            a = a + 0.25 * (np.roll(np.r_[a], -1) + np.roll(a, 1) - 2 * a + self._wrap(a))
        ra = angle(ring)
        o = np.argsort(ra)
        self._ra, self._ry = ra[o], ring[o, 1]
        # The rows follow the ring's general height, not its single points.
        x = np.linspace(-np.pi, np.pi, 720, endpoint=False)
        y = np.interp(x, self._ra, self._ry, period=2 * np.pi)
        k = np.exp(-0.5 * (np.arange(-60, 61) / 20.0) ** 2)
        soft = np.convolve(np.r_[y[-60:], y, y[:60]], k / k.sum(), "valid")
        self._ra, self._ry = x, soft + np.maximum(0.0, (y - soft).max() - 0.002)
        self.pins = rows[low : low + 2].ravel()
        # The body's skin bends sharply a little higher up, under its own chin. The second row therefore does not lie on it, but goes
        # on straight from the ring through the lowest row.
        first, ring_skin = self._skin_at(a, LAID), self._skin_at(a, 0.0)
        self.lay = sp.vstack([first, 2 * first - ring_skin]).tocsr()

        # The skin between bends smoothly: the second differences of its moves are as small as possible.
        skin = g.group("skin")
        e = np.concatenate([g.quads[:, [k, (k + 1) % 4]] for k in range(4)])
        above = np.zeros(len(placed), bool)
        above[self._above(low)] = True
        e = np.unique(np.sort(e[np.all(above[e], axis=1)], 1), axis=0)
        front = 0.5 + 0.5 * np.cos(np.arctan2(placed[:, 0], placed[:, 2] - self.centre[2]))
        room = BEND_BACK + (BEND_FRONT - BEND_BACK) * c.smoothstep(0.25, 0.9, front)
        height = placed[:, 1] - self.ring_height(angle(placed))
        self.region = above & (height < room) & ~g.group("ears")
        pinned = np.zeros(len(placed), bool)
        pinned[self.pins] = True
        self.free = np.nonzero(self.region & ~pinned)[0]
        w = 1.0 / np.maximum(np.linalg.norm(placed[e[:, 0]] - placed[e[:, 1]], axis=1), 1e-3)
        n = len(placed)
        adj = sp.coo_matrix((np.r_[w, w], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
        deg = np.asarray(adj.sum(1)).ravel()
        lap = sp.identity(n, format="csr") - sp.diags(1 / np.maximum(deg, 1e-9)) @ adj
        lap = lap.tocsr()[np.nonzero(above & ~np.isin(np.arange(n), rows[low]))[0]]
        q = (lap.T @ lap).tocsr()
        self.spread = -sla.splu(q[self.free][:, self.free].tocsc()).solve(q[self.free][:, self.pins].toarray())

        keep = np.all(skin[g.quads] & above[g.quads], axis=1)
        self.quads, self.uvs = g.quads[keep], g.quad_uvs[keep]
        self._sew(a, ring, rows, low)

    def _wrap(self, a):
        """Corrects the ends of an unwrapped circle for `np.roll`."""
        turn = np.sign(a[-1] - a[0]) * 2 * np.pi
        out = np.zeros_like(a)
        out[-1] += turn
        out[0] -= turn
        return out

    def _above(self, low):
        """All skin points that are not below a row of the tube."""
        skin = np.nonzero(c.gnm().group("skin"))[0]
        return skin[~np.isin(skin, self.rows[:low])]

    def ring_height(self, a):
        return np.interp(a, self._ra, self._ry, period=2 * np.pi)

    def _cast(self, a, h):
        """The body's outer skin in the direction `a` around the neck, `h` metres above the ring."""
        v, f = self.body["v"], self.body["f"]
        origin = np.stack([np.full_like(a, self.centre[0]), self.ring_height(a) + h, np.full_like(a, self.centre[2])], 1)
        d = np.stack([np.sin(a), np.zeros_like(a), np.cos(a)], 1)
        near = np.nonzero(np.abs(v[f].mean(1) - self.centre).max(1) < 0.14)[0]
        t0, e1, e2 = v[f[near, 0]], v[f[near, 1]] - v[f[near, 0]], v[f[near, 2]] - v[f[near, 0]]
        tri, bary = np.zeros(len(a), np.int64), np.zeros((len(a), 3))
        for i in range(len(a)):
            pv = np.cross(d[i], e2)
            det = (e1 * pv).sum(1)
            ok = np.abs(det) > 1e-12
            inv = 1 / np.where(ok, det, 1)
            s = origin[i] - t0
            u = (s * pv).sum(1) * inv
            qv = np.cross(s, e1)
            w = (qv * d[i]).sum(1) * inv
            t = (e2 * qv).sum(1) * inv
            hit = np.nonzero(ok & (u >= -1e-9) & (w >= -1e-9) & (u + w <= 1 + 1e-9) & (t > 0.02))[0]
            k = hit[t[hit].argmin()]
            tri[i], bary[i] = near[k], (1 - u[k] - w[k], u[k], w[k])
        return tri, bary

    def _skin_at(self, a, h):
        """Makes the points of the body's skin `h` metres above the ring from the body's points, one for each column."""
        tri, bary = self._cast(a, np.full(COLUMNS, h))
        at = np.repeat(np.arange(COLUMNS), 3)
        m = sp.csr_matrix((bary.ravel(), (at, self.body["f"][tri].ravel())), (COLUMNS, len(self.body["v"])))
        k = np.arange(COLUMNS)
        r = sum(sp.csr_matrix((np.full(COLUMNS, x), (k, (k + i - 4) % COLUMNS)), (COLUMNS, COLUMNS)) for i, x in enumerate(ROUND))
        return r @ m

    def _sew(self, a, ring, rows, low):
        """Closes the gap between the lowest row and the body's ring, and gives the strip its texture places."""
        way = np.sign(a[-1] - a[0])
        pa = (a - a[0]) * way
        ra = np.arctan2(ring[:, 0] - self.centre[0], ring[:, 2] - self.centre[2])
        s = np.mod((ra - a[0]) * way, 2 * np.pi)
        order = np.argsort(s)
        s = s[order]
        steps = np.mod(np.diff(order), len(ring))
        if len(np.unique(steps)) != 1:
            raise ValueError("the body's ring folds back on itself")
        pa, pb = np.r_[pa, 2 * np.pi], np.r_[s, s[0] + 2 * np.pi]
        nr = len(ring)
        i, j, tris, cols = 0, 0, [], []
        # Points are numbered with the lowest row first and the ring after it. `cols` holds each corner's place along the row.
        col = np.interp(np.r_[pb, pb[1:] + 2 * np.pi], np.r_[pa, pa[1:] + 2 * np.pi], np.arange(2 * COLUMNS + 1))
        while i < COLUMNS or j < nr:
            if j >= nr or (i < COLUMNS and pa[i] + pa[i + 1] <= pb[j] + pb[j + 1]):
                tris.append((i % COLUMNS, COLUMNS + order[j % nr], (i + 1) % COLUMNS))
                cols.append((i, col[j], i + 1))
                i += 1
            else:
                tris.append((i % COLUMNS, COLUMNS + order[j % nr], COLUMNS + order[(j + 1) % nr]))
                cols.append((i, col[j], col[j + 1]))
                j += 1
        t, cols = np.asarray(tris, np.int32), np.asarray(cols, np.float64)
        p = np.concatenate([self.lay[:COLUMNS] @ self.body["v"], ring])
        n = np.cross(p[t[:, 1]] - p[t[:, 0]], p[t[:, 2]] - p[t[:, 0]])
        if ((n * (p[t].mean(1) - self.centre))[:, [0, 2]].sum(1)).sum() < 0:
            t, cols = t[:, ::-1], cols[:, ::-1]
        self.strip = t
        # Texture places come from the two tube rows around the gap, on the same side of the texture's cut.
        g = c.gnm()
        at = {tuple(sorted(q)): k for k, q in enumerate(map(tuple, g.quads.tolist()))}
        upper, lower = rows[low], rows[low - 2]
        cells = np.zeros((COLUMNS, 2, 2, 2))
        for k in range(COLUMNS):
            m = (k + 1) % COLUMNS
            for r, (hi, lo) in enumerate(((rows[low], rows[low - 1]), (rows[low - 1], rows[low - 2]))):
                q = at[tuple(sorted((hi[k], hi[m], lo[k], lo[m])))]
                uv = dict(zip(g.quads[q].tolist(), g.quad_uvs[q]))
                if r == 0:
                    cells[k, 0] = uv[hi[k]], uv[hi[m]]
                cells[k, 1] = uv[lo[k]], uv[lo[m]]
        gap = np.linalg.norm(self.placed[upper] - self.placed[lower], axis=1).mean()
        down = min(LAID / gap, 1.0)
        jump = np.nonzero(np.linalg.norm(cells[:, 0, 1] - np.roll(cells[:, 0, 0], -1, 0), axis=1) > 1e-4)[0]
        self.strip_uv = np.zeros((len(t), 3, 2))
        for k, (tri, co) in enumerate(zip(t, cols)):
            mid = co.mean()
            for x in range(3):
                cell = int(np.clip(np.floor(co[x]), 0, 2 * COLUMNS - 1))
                if co[x] == cell and mid < co[x]:
                    cell -= 1
                # Do not cross the texture's cut inside one triangle: go on along the cell next to it instead.
                for cut in np.r_[jump + 1, jump + 1 + COLUMNS]:
                    if mid < cut <= cell:
                        cell = cut - 1
                    if mid >= cut > cell:
                        cell = cut
                f = co[x] - cell
                hi, lo = cells[cell % COLUMNS]
                d = down if tri[x] >= COLUMNS else 0.0
                self.strip_uv[k, x] = (1 - d) * (hi[0] + f * (hi[1] - hi[0])) + d * (lo[0] + f * (lo[1] - lo[0]))

    def blend(self, placed: np.ndarray, body_v: np.ndarray) -> np.ndarray:
        """Joins a placed head to the body, whose shape may have been changed by sliders."""
        out = placed.copy()
        laid = self.lay @ body_v
        out[self.free] += self.spread @ (laid - placed[self.pins])
        out[self.pins] = laid
        return out

    def blend_move(self, head_move: np.ndarray, body_move: np.ndarray | None) -> np.ndarray:
        """The same join for a change of shape. The result is exact because the join is linear."""
        body_move = np.zeros_like(self.body["v"]) if body_move is None else body_move
        return self.blend(head_move, body_move)


def spread_evenly(v: np.ndarray, f: np.ndarray, known: np.ndarray, values: np.ndarray) -> np.ndarray:
    """Fills in the values of the points between the known ones, so that they change as evenly as possible over the skin."""
    n = len(v)
    f = f.astype(np.int64)
    at, to, w = [], [], []
    for a, b, o in ((0, 1, 2), (1, 2, 0), (2, 0, 1)):
        p, q = v[f[:, a]] - v[f[:, o]], v[f[:, b]] - v[f[:, o]]
        # The cotangent of the corner across from an edge. The limits keep very thin triangles harmless.
        k = np.clip((p * q).sum(1) / np.maximum(np.linalg.norm(np.cross(p, q), axis=1), 1e-12), 0.02, 20.0)
        at += [f[:, a], f[:, b]]
        to += [f[:, b], f[:, a]]
        w += [k, k]
    adj = sp.coo_matrix((np.concatenate(w), (np.concatenate(at), np.concatenate(to))), (n, n)).tocsr()
    lap = (sp.diags(np.asarray(adj.sum(1)).ravel()) - adj).tocsr()
    used = np.zeros(n, bool)
    used[f] = True
    free, held = np.nonzero(used & ~known)[0], np.nonzero(used & known)[0]
    out = values.astype(np.float64).copy()
    out[free] = sla.spsolve(lap[free][:, free].tocsc(), -(lap[free][:, held] @ out[held]))
    return out


def check(join: NeckJoin, full: np.ndarray, ring: np.ndarray) -> dict:
    """Counts strip and neck triangles that face inward or are nearly flat lines."""
    p = np.concatenate([full, ring])
    idx = np.concatenate([join.cut, len(full) + np.arange(len(ring))])
    low = join.quads[np.any(np.isin(join.quads, join.rows[:22]), axis=1)]
    f = np.concatenate([idx[join.strip], low[:, [0, 1, 2]], low[:, [0, 2, 3]]])
    a, b, c_ = p[f[:, 0]], p[f[:, 1]], p[f[:, 2]]
    n = np.cross(b - a, c_ - a)
    out = (a + b + c_) / 3 - join.centre
    size = np.linalg.norm(n, axis=1)
    longest = np.max([np.linalg.norm(a - b, axis=1), np.linalg.norm(b - c_, axis=1), np.linalg.norm(c_ - a, axis=1)], 0)
    return {"inward": int(((n * out)[:, [0, 2]].sum(1) < 0).sum()), "thinnest": float((size / longest**2).min()), "smallest_mm2": float(size.min() * 5e5)}


if __name__ == "__main__":
    for gd in c.GENDERS:
        base = np.load(c.HERO / f"base_{gd}.npz")
        nj = NeckJoin(gd, base["placed"])
        body = nj.body
        full = nj.blend(base["placed"], body["v"])
        su = nj.strip_uv
        move = np.linalg.norm(full - base["placed"], axis=1)[np.r_[nj.free, nj.pins]].max()
        print(f"{gd}: {len(nj.quads)} quads, {len(nj.strip)} strip triangles, neck moves {move*1000:.1f} mm at most, "
              f"widest strip texture jump {np.abs(su - su.mean(1, keepdims=True)).max():.4f}, {check(nj, full, body['v'][nj.loop])}")
        np.savez(c.HERO / f"neck_{gd}.npz", full=full, quads=nj.quads, strip=nj.strip, cut=nj.cut, ring=body["v"][nj.loop], body_v=body["v"],
                 body_f=body["f"][~body["head_faces"]], old_f=body["f"][body["head_faces"]])
