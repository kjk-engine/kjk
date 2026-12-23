"""Makes the woman's briefs on the finished body.

They are ordinary full briefs. The waistband covers the top of the cleft, the back covers the whole buttock and ends in
the curve below it, and the front edge follows the groin. There is no leg part. `sculpt_female_low_back.py` runs this
after the body has its final shape, and puts the result in the place of the old shorts.

The cloth is a mesh of its own. It is cut out along the lines below, and then pulled tight like elastic cloth: it
spans hollows, such as the cleft and the groin, and it rests on the skin everywhere else. Like real briefs it is sewn
from a front and a back piece, a waistband and two leg bands. Each piece is laid flat for the knit, so the knit is not
stretched anywhere.

All shapes are in metres in the MHR bind pose: Y up, +Z to the front.
"""
from __future__ import annotations

from functools import lru_cache
from pathlib import Path
import sys

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla
from scipy.interpolate import PchipInterpolator

sys.path.insert(0, str(Path(__file__).resolve().parent / "body_shape"))
import base as B  # noqa: E402

MM = 0.001
# The edge of a leg opening: its height (mm) by the angle around the thigh (degrees). 180 is the inner thigh,
# 90 the front, 0 the outer side and -90 the back.
THIGH = (100.0, -5.0)
LEG = {180: 834, 150: 838, 128: 856, 112: 877, 95: 898, 78: 911, 55: 918, 30: 919, 8: 914, -15: 902, -38: 879,
       -60: 850, -82: 826, -102: 813, -120: 811, -140: 820, -160: 830}
# The top edge: its height (mm) by the angle from the middle of the back.
WAIST = {0: 1006, 60: 1002, 110: 994, 180: 984}
WAISTBAND, LEGBAND = 0.028, 0.010  # how wide the bands are
SKIRT = 0.005  # the skin goes on this far under the edges, and is left out further in
EDGE, CLOTH = 0.0019, 0.0024  # how far the edges and the cloth are off the skin
COVER = 0.0010  # no place of the skin comes closer than this to the cloth over it
TUCK = 0.00035  # the edges are rolled in to this distance
STIFF, STIFF_ROUNDS = 0.030, 16  # this far from skin that is drawn the cloth is stiff, and how stiff it is
TENSION = 200  # rounds of pulling tight; more rounds span deeper hollows
# Places in the knit picture, from top to bottom of each piece. The two bands share its ribbed stripe.
WAIST_V, LEG_V, PANEL_V = (0.496, 0.420), (0.4235, 0.4465), (0.412, 0.054)
KNIT = 1.3  # picture widths per metre
RIBS = 180  # ribs per picture width


@lru_cache(maxsize=4)
def _curve(knots):
    k = sorted({a % 360: v for a, v in knots}.items())
    a, v = np.array(k, float).T
    fine = np.arange(-360, 720, 1.0)
    y = PchipInterpolator(np.r_[a - 720, a - 360, a, a + 360, a + 720], np.tile(v, 5))(fine)
    g = np.exp(-0.5 * (np.arange(-24, 25) / 8.0) ** 2)
    return fine, np.convolve(np.pad(y, 24, mode="edge"), g / g.sum(), "valid")


def periodic(knots: dict, x):
    """A smooth closed curve through `knots`, from degrees to mm."""
    return np.interp(np.asarray(x) % 360, *_curve(tuple(knots.items())))


def leg_height(p):
    x, z = np.abs(p[:, 0]) / MM, p[:, 2] / MM
    return periodic(LEG, np.degrees(np.arctan2(z - THIGH[1], x - THIGH[0]))) * MM


def waist_height(p):
    a = np.degrees(np.arctan2(p[:, 0], -p[:, 2]))
    return periodic({**WAIST, **{-k: v for k, v in WAIST.items()}}, a) * MM


def seam(p):
    """Zero at the seams between the front and the back piece: at both sides, and below the crotch."""
    x = np.abs(p[:, 0])
    return p[:, 2] - (-0.020 + 0.032 * B.smoothstep(0.040, 0.120, x))


def level_line(v, f, g):
    """The pieces of the line g = 0 on a mesh, as pairs of points."""
    t, s = v[f], g[f]
    ends = []
    for i in range(3):
        j = (i + 1) % 3
        on = (s[:, i] > 0) != (s[:, j] > 0)
        m = np.where(on, s[:, i] / np.where(on, s[:, i] - s[:, j], 1), np.nan)[:, None]
        ends.append(t[:, i] * (1 - m) + t[:, j] * m)
    e = np.stack(ends, 1)
    e = e[np.isfinite(e[..., 0]).sum(1) == 2]
    return e[np.isfinite(e[..., 0])].reshape(-1, 2, 3)


def loops(pairs):
    """Joins the pieces of a line into closed loops."""
    _, first, at = np.unique(np.round(pairs.reshape(-1, 3) * 1e7).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    p, at = pairs.reshape(-1, 3)[first], at.reshape(-1, 2)
    near = [[] for _ in p]
    for a, b in at:
        if a != b:
            near[a].append(b)
            near[b].append(a)
    left, out = set(range(len(p))), []
    while left:
        way = [left.pop()]
        while True:
            n = next((q for q in near[way[-1]] if q in left), None)
            if n is None:
                break
            left.remove(n)
            way.append(n)
        out.append(p[way])
    return [o for o in out if len(o) > 8]


def even(loop, step=0.0005, soft=0.006):
    """The loop with evenly spaced points, slightly rounded."""
    q = np.r_[loop, loop[:1]]
    s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
    n = int(s[-1] / step)
    p = np.stack([np.interp(np.arange(n) * s[-1] / n, s, q[:, k]) for k in range(3)], 1)
    r = int(4 * soft / step)
    g = np.exp(-0.5 * (np.arange(-r, r + 1) * step / soft) ** 2)
    return np.stack([np.convolve(np.r_[p[-r:, k], p[:, k], p[:r, k]], g / g.sum(), "valid") for k in range(3)], 1)


class Mesh:
    """Triangles that can be cut along level lines. `mix` says how each point is mixed from the points of the body."""

    def __init__(self, n, f, **values):
        self.f, self.mix, self.val = f, sp.identity(n, format="csr"), values

    def refine(self, long):
        """Puts a point in the middle of some edges. `long(a, b)` says which. The values of new points have to be set again."""
        e = B.edges(self.f)
        e = e[long(e[:, 0], e[:, 1])]
        n = self.mix.shape[0]
        at = {tuple(k): n + i for i, k in enumerate(np.sort(e, 1).tolist())}
        out = []
        for tri in self.f.tolist():
            m = [at.get((min(a, b), max(a, b))) for a, b in zip(tri, tri[1:] + tri[:1])]
            have = sum(k is not None for k in m)
            if have == 3:
                (a, b, c), (p, q, r) = tri, m
                out += [(a, p, r), (p, b, q), (r, q, c), (p, q, r)]
            elif have:
                i = next(i for i in range(3) if m[i] is not None and (have == 1 or m[(i + 1) % 3] is not None))
                a, b, c = tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]
                p, q = m[i], m[(i + 1) % 3]
                out += [(a, p, c), (p, b, c)] if have == 1 else [(p, b, q), (a, p, q), (a, q, c)]
            else:
                out.append(tuple(tri))
        k = np.arange(len(e))
        half = sp.csr_matrix((np.full(2 * len(e), 0.5), (np.r_[k, k], np.r_[e[:, 0], e[:, 1]])), (len(e), n))
        self.mix = sp.vstack([sp.identity(n, format="csr"), half]).tocsr() @ self.mix
        self.f = np.array(out)

    def cut(self, name, level, snap):
        x = self.val[name] - level
        x[np.abs(x) < snap] = 0
        self.val[name] = x + level
        new, rows, out = {}, [], []
        n = len(x)

        def mid(a, b):
            k = (a, b) if a < b else (b, a)
            if k not in new:
                new[k] = n + len(rows)
                t = x[k[0]] / (x[k[0]] - x[k[1]])
                rows.append((k[0], k[1], t))
            return new[k]

        for tri in self.f:
            s = np.sign(x[tri])
            if (s >= 0).all() or (s <= 0).all():
                out.append(tuple(tri))
                continue
            if (s == 0).any():
                i = int(np.nonzero(s == 0)[0][0])
                a, b, c = tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]
                m = mid(b, c)
                out += [(a, b, m), (a, m, c)]
                continue
            i = int(np.nonzero(s == -np.sign(s.sum()))[0][0])  # the point that is alone on its side
            a, b, c = tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]
            p, q = mid(a, b), mid(a, c)
            out += [(a, p, q), (p, b, c), (p, c, q)]
        if rows:
            a, b, t = (np.array(r) for r in zip(*rows))
            k = np.arange(len(rows))
            step = sp.vstack([sp.identity(n, format="csr"), sp.csr_matrix((np.r_[1 - t, t], (np.r_[k, k], np.r_[a, b])), (len(rows), n))]).tocsr()
            self.mix = step @ self.mix
            self.val = {m: step @ v for m, v in self.val.items()}
            self.val[name][n:] = level
        self.f = np.array(out)

    def keep(self, on):
        """Keeps some triangles, and only the points that they use."""
        used, f = np.unique(self.f[on], return_inverse=True)
        self.f, self.mix = f.reshape(-1, 3), self.mix[used]
        self.val = {m: v[used] for m, v in self.val.items()}


def cotan(v, f):
    """How strongly neighbours pull on each other. No weight is negative."""
    n = len(v)
    w = sp.csr_matrix((n, n))
    for i in range(3):
        a, b, c = f[:, i], f[:, (i + 1) % 3], f[:, (i + 2) % 3]
        p, q = v[b] - v[a], v[c] - v[a]
        k = 0.5 * (p * q).sum(1) / np.maximum(np.linalg.norm(np.cross(p, q), axis=1), 1e-12)
        w = w + sp.csr_matrix((np.r_[k, k], (np.r_[b, c], np.r_[c, b])), (n, n))
    w.data = np.clip(w.data, 0.02, 5)
    return w


def rim(f):
    """The open edges, in the direction of their triangles."""
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    have = set(map(tuple, e))
    return np.array([(a, b) for a, b in e if (b, a) not in have])


def flat(v, f):
    """Lays a piece of cloth flat with as little stretch as possible. Returns metres."""
    n, m = len(v), len(f)
    a, b, c = v[f[:, 0]], v[f[:, 1]], v[f[:, 2]]
    ex = B.unit(b - a)
    ey = np.cross(B.unit(np.cross(b - a, c - a)), ex)
    local = np.stack([np.zeros((m, 2)), np.stack([((b - a) * ex).sum(1), np.zeros(m)], 1), np.stack([((c - a) * ex).sum(1), ((c - a) * ey).sum(1)], 1)], 1)
    # First a map that keeps the angles, with two far points held.
    z = local[..., 0] + 1j * local[..., 1]
    area = np.abs(((b - a) * ex).sum(1) * ((c - a) * ey).sum(1))
    w = np.stack([z[:, 2] - z[:, 1], z[:, 0] - z[:, 2], z[:, 1] - z[:, 0]], 1) / np.sqrt(np.maximum(area, 1e-14))[:, None]
    M = sp.csr_matrix((w.ravel(), (np.repeat(np.arange(m), 3), f.ravel())), (m, n))
    p, q = int(v[:, 0].argmin()), int(v[:, 0].argmax())
    held = np.zeros(n, complex)
    held[[p, q]] = 0, np.linalg.norm(v[p] - v[q])
    free = np.setdiff1d(np.arange(n), [p, q])
    A = M[:, free]
    u = held.copy()
    u[free] = sla.spsolve((A.conj().T @ A).tocsc(), -(A.conj().T @ (M @ held)))
    # Then lengths count as well: each triangle asks for a turn of its true shape, and the points settle in between.
    k = np.stack([0.5 * ((local[:, (i + 1) % 3] - local[:, i]) * (local[:, (i + 2) % 3] - local[:, i])).sum(1) / np.maximum(area, 1e-14) for i in range(3)], 1)
    k = np.maximum(k, 0.01)
    G = sp.csr_matrix((n, n))
    for i in range(3):
        s, t = f[:, (i + 1) % 3], f[:, (i + 2) % 3]
        G = G + sp.csr_matrix((np.r_[k[:, i], k[:, i], -k[:, i], -k[:, i]], (np.r_[s, t, s, t], np.r_[s, t, t, s])), (n, n))
    lu = sla.splu((G + 1e-9 * sp.identity(n)).tocsc())
    for _ in range(60):
        turn = np.zeros(m, complex)
        for i in range(3):
            s, t = (i + 1) % 3, (i + 2) % 3
            turn += k[:, i] * (u[f[:, s]] - u[f[:, t]]) * np.conj(z[:, s] - z[:, t])
        turn /= np.maximum(np.abs(turn), 1e-15)
        rhs = np.zeros(n, complex)
        for i in range(3):
            s, t = (i + 1) % 3, (i + 2) % 3
            d = k[:, i] * turn * (z[:, s] - z[:, t])
            np.add.at(rhs, f[:, s], d)
            np.add.at(rhs, f[:, t], -d)
        u = lu.solve(rhs.real) + 1j * lu.solve(rhs.imag)
    return np.stack([u.real, u.imag], 1)


def upright(uv, side, up):
    """Turns a flat piece so that `up` grows upward and `side` to the right."""
    c = uv - uv.mean(0)
    s = c.T @ (side - side.mean())
    t = c.T @ (up - up.mean())
    if s[0] * t[1] - s[1] * t[0] < 0:
        c = c * [-1, 1]
        t = c.T @ (up - up.mean())
    a = np.linalg.solve(c.T @ c, t)
    a /= np.linalg.norm(a)
    return np.stack([c @ np.array([a[1], -a[0]]), c @ a], 1)


def make(v, f, idx, w, fine: bool) -> tuple[dict, dict]:
    """The briefs on the skin `v`, and some measurements. `idx` and `w` are the bones of the skin."""
    mid = v[f].mean(1)
    zone = (np.abs(mid[:, 0]) < 0.25) & (mid[:, 1] > 0.74) & (mid[:, 1] < 1.08)
    fz = f[zone]
    n = B.normals(v, f)
    near = np.unique(fz)
    # Distances from the edges, more is further inside.
    g, h = np.full(len(v), 1.0), np.full(len(v), 1.0)
    g[near], h[near] = v[near, 1] - leg_height(v[near]), waist_height(v[near]) - v[near, 1]
    leg_lines = [even(o) for o in loops(level_line(v, fz, g))]
    waist_lines = [even(o) for o in loops(level_line(v, fz, h))]
    assert len(leg_lines) == 2 and len(waist_lines) == 1, (len(leg_lines), len(waist_lines))
    leg_lines.sort(key=lambda p: p[:, 0].mean())
    leg_tree, waist_tree = B.cKDTree(np.concatenate(leg_lines)), B.cKDTree(waist_lines[0])

    def values(p):
        return {"legs": np.sign(p[:, 1] - leg_height(p)) * leg_tree.query(p)[0], "waist": np.sign(waist_height(p) - p[:, 1]) * waist_tree.query(p)[0], "seam": seam(p)}

    inside = np.full(len(v), -1.0)
    inside[near] = np.minimum(*(values(v[near])[k] for k in ("legs", "waist")))
    keep_faces = ~(zone & (inside[f].min(1) >= SKIRT))

    m = Mesh(len(v), fz)
    if not fine:
        # The medium mesh of the body has points about 19 mm apart. The edges and the cleft need more to look round.
        def long(a, b):
            c = 0.5 * (v[a] + v[b])
            k = values(c)
            crease = (np.abs(c[:, 0]) < 0.045) & (c[:, 2] < 0.02)
            return (np.linalg.norm(v[a] - v[b], axis=1) > 0.011) & (k["legs"] > -0.02) & (k["waist"] > -0.02) & ((np.abs(k["legs"]) < 0.02) | (np.abs(k["waist"]) < 0.012) | crease)

        m.refine(long)
    m.val = values(m.mix @ v)
    snap = 0.0008 if fine else 0.0014
    m.cut("legs", 0, snap)
    m.cut("waist", 0, snap)
    # A triangle with all its points on an edge is only a sliver, so it goes too.
    m.keep(np.all([(m.val[k][m.f].min(1) >= 0) & (m.val[k][m.f].max(1) > 0) for k in ("legs", "waist")], 0))
    m.cut("legs", LEGBAND, snap)
    m.cut("waist", WAISTBAND, snap)
    m.cut("seam", 0, snap)
    t, L, W, S = m.f, m.val["legs"], m.val["waist"], m.val["seam"]
    kind = np.where(W[t].max(1) <= WAISTBAND + 1e-9, 0, np.where(L[t].max(1) <= LEGBAND + 1e-9, 1, np.where(S[t].min(1) >= 0, 2, 3)))

    # Put the edges on their smooth lines, and lift the cloth off the skin.
    p, nn = m.mix @ v, B.unit(m.mix @ n)
    edge = rim(t)
    low, top = (L == 0) & np.isin(np.arange(len(p)), edge), (W == 0) & np.isin(np.arange(len(p)), edge)
    # The lines between the bands and the cloth inside them.
    low2, top2 = (np.abs(L - LEGBAND) < 1e-9) & (W > WAISTBAND), np.abs(W - WAISTBAND) < 1e-9
    for on, tree, wide in ((low, leg_tree, 0), (top, waist_tree, 0), (low2, leg_tree, LEGBAND), (top2, waist_tree, WAISTBAND)):
        c = tree.data[tree.query(p[on])[1]]
        p[on] = c + B.unit(p[on] - c) * wide
    # The waistband's lower line runs straight over the cleft.
    e = B.edges(t)
    e = e[top2[e].all(1)]
    row = sp.csr_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (len(p), len(p)))
    for _ in range(30):
        p[top2, 1] += 0.5 * ((row @ p[:, 1])[top2] / np.asarray(row.sum(1)).ravel()[top2] - p[top2, 1])
    skin = B.Surface(v, fz, 16)
    p = skin.closest(p, nn, 0.0)[0]
    want = np.where(low | top, EDGE, CLOTH)
    x = p + nn * want[:, None]
    k = cotan(x, t)
    e = np.concatenate([edge, edge[:, ::-1]])
    # Near neighbours pull harder, so that the points of an edge do not slide along it.
    along = sp.csr_matrix((1 / np.linalg.norm(x[e[:, 0]] - x[e[:, 1]], axis=1), (e[:, 0], e[:, 1])), k.shape)
    pull = sp.diags((~(low | top)).astype(float)) @ k + sp.diags((low | top).astype(float)) @ along
    pull = sp.diags(1 / np.asarray(pull.sum(1)).ravel()) @ pull

    # The lines stay where they are on the body: they may move off the skin and along themselves, but not up or down.
    ahead = np.concatenate([np.roll(o, -1, axis=0) - np.roll(o, 1, axis=0) for o in leg_lines])
    start, across = x, np.zeros_like(x)
    across[low | low2] = B.unit(np.cross(nn, ahead[leg_tree.query(p)[1]]))[low | low2]
    across[top | top2] = 0, 1, 0

    def rest(x):
        """Moves the cloth out of the skin, and the leg edges back to it."""
        q, tri, _, d = skin.closest(x, nn, 0.0)
        out = B.unit(np.where(np.abs(d)[:, None] > 1e-5, (x - q) * np.sign(d)[:, None], skin.fn[tri]))
        d2 = np.maximum(d, want)
        d2 = np.where(low, np.minimum(d2, EDGE + 0.0004), d2)
        x = x + out * (d2 - d)[:, None]
        return x - ((x - start) * across).sum(1)[:, None] * across, d2

    for _ in range(TENSION):
        x, gap = rest(x + 0.5 * (pull @ x - x))
    for _ in range(3):
        x, gap = rest(x)

    # Between its points the cloth is straight, so rounded skin can still come through. Places spread over the skin
    # that is left under the cloth are tested, and the cloth is lifted where one of them is too close.
    under = fz[keep_faces[zone]]
    share = np.array([(i, j, 6 - i - j) for i in range(7) for j in range(7 - i)]) / 6
    dots = np.einsum("ki,tij->tkj", share, v[under]).reshape(-1, 3)
    faces_out = B.unit(np.einsum("ki,tij->tkj", share, n[under]).reshape(-1, 3))
    close = B.cKDTree(x).query(dots)[0] < 0.03
    dots, faces_out = dots[close], faces_out[close]
    for _ in range(12):
        cloth = B.Surface(x, t, 16)
        q, tri, bary, d = cloth.closest(dots, faces_out, 0.3)
        # Only places right under a triangle count, not those beside the edge of the cloth.
        beside = np.linalg.norm((dots - q) - ((dots - q) * cloth.fn[tri]).sum(1)[:, None] * cloth.fn[tri], axis=1) > 2e-4
        miss = np.where(beside, 0, d + COVER)
        worst_cover = float(miss.max())
        if worst_cover < 5e-5:
            break
        on = miss > 0
        lift = np.zeros(len(x))
        for i in range(3):
            np.maximum.at(lift, t[tri[on], i], (miss[on] * bary[on, i] / (bary[on] ** 2).sum(1)))
        x = x + nn * lift[:, None]

    slide = np.linalg.norm((x - start) - ((x - start) * nn).sum(1)[:, None] * nn, axis=1)
    # The rolled edge goes back to the skin.
    r = np.unique(edge)
    q, tri, _, _ = skin.closest(x[r], nn[r], 0.0)
    inner = q + skin.fn[tri] * TUCK

    normal = B.normals(x, t)
    out = dict(V=[], N=[], UV=[], T=[], src=[])

    def add(tris, uv, wrap=None):
        """Adds one flat piece. Where it closes a ring, points left of the closing line are used again one turn later."""
        at = {}
        rows = []
        for tri in tris:
            c = uv[tri, 0]
            shift = np.zeros(3) if wrap is None or c.max() - c.min() < wrap / 2 else np.where(c < c.max() - wrap / 2, wrap, 0)
            row = []
            for i, s in zip(tri, shift):
                key = (int(i), float(s))
                if key not in at:
                    at[key] = len(out["V"])
                    out["V"].append(x[i])
                    out["N"].append(normal[i])
                    out["UV"].append(uv[i] + [s, 0])
                    out["src"].append(i)
                row.append(at[key])
            rows.append(row)
        out["T"] += rows
        return at

    def around(line, points, start):
        """How far each point lies along a closed line, from 0 to 1."""
        first = int(start(line))
        o = np.roll(line, -first, axis=0)
        if np.sum(np.cross(o, np.roll(o, -1, axis=0))[:, 1]) < 0:
            o = np.r_[o[:1], o[:0:-1]]
        s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(np.r_[o, o[:1]], axis=0), axis=1))]
        q, d = np.r_[o, o[:1]], points[:, None]
        i = B.cKDTree(o).query(points)[1]
        best, far = np.zeros(len(points)), np.full(len(points), np.inf)
        for j in (i - 1, i):
            j = j % len(o)
            a, b = q[j], q[j + 1]
            u = np.clip(((points - a) * (b - a)).sum(1) / ((b - a) ** 2).sum(1), 0, 1)
            c = np.linalg.norm(points - a - u[:, None] * (b - a), axis=1)
            better = c < far
            best, far = np.where(better, s[j] + u * (s[j + 1] - s[j]), best), np.minimum(c, far)
        return best / s[-1] % 1, s[-1]

    tubes = []
    s, _ = around(waist_lines[0], p, lambda o: np.where(np.abs(o[:, 0]) < 0.01, o[:, 2], 9).argmin())
    uv = np.stack([s, np.interp(W, [0, WAISTBAND], WAIST_V)], 1)
    tubes.append((kind == 0, uv, 1.0))
    for line, side in zip(leg_lines, (-1, 1)):
        s, size = around(line, p, lambda o: np.abs(o[:, 0]).argmin())
        turns = round(size * 1.05 * RIBS) / RIBS
        uv = np.stack([s * turns, np.interp(L, [0, LEGBAND], LEG_V)], 1)
        tubes.append(((kind == 1) & (np.sign(p[t].mean(1)[:, 0]) == side), uv, turns))
    lips = {}
    for on, uv, wrap in tubes:
        at = add(t[on], uv, wrap)
        lips.update({key: (j, uv) for key, j in at.items()})
    fit = KNIT
    panels = []
    for kd in (2, 3):
        use, tt = np.unique(t[kind == kd], return_inverse=True)
        tt = tt.reshape(-1, 3)
        side = p[use, 0] * (1 if kd == 2 else -1)
        a = upright(flat(x[use], tt), side, -W[use])
        fit = min(fit, (PANEL_V[0] - PANEL_V[1]) / np.ptp(a[:, 1]))
        size = np.linalg.norm(a[tt[:, 1]] - a[tt[:, 0]], axis=1) / np.linalg.norm(x[use][tt[:, 1]] - x[use][tt[:, 0]], axis=1)
        panels.append((kd, use, a, size))
    for kd, use, a, _ in panels:
        uv = np.zeros((len(p), 2))
        uv[use] = np.stack([0.5 + a[:, 0] * fit, PANEL_V[0] + (a[:, 1] - a[:, 1].max()) * fit], 1)
        add(t[kind == kd], uv)

    # The rolled edges use the points of the bands again, one turn later where the band does.
    place = {int(i): j for j, i in enumerate(r)}
    tris = {}
    for tri in out["T"]:
        for i in range(3):
            tris[(out["src"][tri[i]], out["src"][tri[(i + 1) % 3]])] = (tri[i], tri[(i + 1) % 3])
    low_at = {}
    for a, b in edge:
        oa, ob = tris[(a, b)]
        ids = []
        for o, i in ((oa, a), (ob, b)):
            if o not in low_at:
                low_at[o] = len(out["V"])
                out["V"].append(inner[place[int(i)]])
                out["N"].append(nn[i])
                out["UV"].append(out["UV"][o])
                out["src"].append(i)
            ids.append(low_at[o])
        out["T"] += [[ob, oa, ids[0]], [ob, ids[0], ids[1]]]

    src = np.array(out["src"])
    # Each point is written down as a place between two points of the skin, and carries the bones of the skin there.
    # Cloth that rests on the skin takes the skin right under it. Cloth over a hollow keeps the bottom of the hollow, which
    # lies between both sides.
    mix = m.mix.tolil()
    _, tri, bary, gap = skin.closest(x, nn, 0.0)
    for i in np.nonzero((gap < 0.004) & ~(low | top))[0]:
        mix[i] = 0
        mix[i, fz[tri[i]]] = bary[i]
    mix = mix.tocsr()
    mix.eliminate_zeros()
    pa, pb, pt = np.zeros(len(p), np.int32), np.zeros(len(p), np.int32), np.zeros(len(p), np.float32)
    for i in range(len(p)):
        row = mix[i]
        o = np.argsort(-row.data)[:2]
        a, b = row.indices[o[0]], row.indices[o[-1]]
        pa[i], pb[i] = a, b
        pt[i] = 0 if a == b else row.data[o[1]] / (row.data[o[0]] + row.data[o[1]])
    # Over skin that is still drawn, the cloth follows the skin exactly, or the skin would come through in a pose. Where
    # the skin is left out, the cloth is stiffer than skin: it spans the hip crease and does not fold into it.
    bones = mix @ sp.csr_matrix((w.ravel(), (np.repeat(np.arange(len(v)), w.shape[1]), idx.ravel())))
    bones = np.asarray(bones.todense())
    e = B.edges(t)
    link = sp.csr_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), k.shape)
    link = sp.diags(1 / np.asarray(link.sum(1)).ravel()) @ link
    free = B.smoothstep(0.5 * STIFF, STIFF, np.abs(B.Surface(v, under, 16).closest(x)[3]))[:, None]
    for _ in range(STIFF_ROUNDS):
        bones += 0.5 * free * (link @ bones - bones)
    J = np.argsort(-bones, axis=1, kind="stable")[:, :4]
    WW = np.take_along_axis(bones, J, 1)
    WW /= WW.sum(1, keepdims=True)
    V, T = np.array(out["V"]), np.array(out["T"], np.int32)
    cloth = dict(V=V, N=np.array(out["N"]), UV=np.array(out["UV"]), T=T, J=J[src], W=WW[src], prov_a=pa[src], prov_b=pb[src], prov_t=pt[src], keep=keep_faces)
    q = V[T]
    area = 0.5 * np.linalg.norm(np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0]), axis=1)
    longest = np.max([np.linalg.norm(q[:, i] - q[:, i - 1], axis=1) for i in range(3)], 0)
    body = len(T) - 2 * len(edge)
    stretch = np.concatenate([s for *_, s in panels])
    report = dict(points=len(V), triangles=len(T), lowest_mm=float((V[:, 1].min() * 1000).round(1)), highest_mm=float((V[:, 1].max() * 1000).round(1)),
                  gap_min_mm=float((gap.min() * 1000).round(2)), gap_max_mm=float((gap.max() * 1000).round(1)), cover_missing_mm=round(worst_cover * 1000, 3), slide_mm=[round(float(np.percentile(slide, k)) * 1000, 1) for k in (50, 95, 100)], edge_slide_mm=round(float(slide[low | top].max()) * 1000, 1), knit_per_metre=round(float(fit), 3),
                  knit_stretch=[float(np.percentile(stretch, k).round(2)) for k in (1, 50, 99)], thinnest_mm=float((2 * area[:body] / longest[:body]).min().round(5) * 1000),
                  skin_left_out=int((~keep_faces).sum()))
    return cloth, report
