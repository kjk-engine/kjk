"""Builds the parts of an outfit as real meshes: the suit, and plates, straps and boxes with thickness on top of it.

    python build.py h_m [picture.png]

The result `parts.npz` holds one mesh with all parts, on the base body. The next steps make it lighter, unwrap it, bind it
to the body and paint it.
"""
from __future__ import annotations

import sys
import time

import numpy as np
import scipy.sparse as sp
import scipy.sparse.csgraph as cg

import charts
import fine
import layout
import onto_body
import parts as pt
from common import BUILD, core, save, say, solver

HIDE = 0.014             # The suit is left out where it lies this far inside the edge of a plate, in metres.
SLIDE = 0.060            # Where the suit slides below the plate in the clips, it stays for this much longer at most. `slides` measures the way.
SINK = 0.0045            # The suit lies this much lower where a plate covers it.
PLAIN = 0.04             # Bends smaller than this are taken out of the surface before the parts are drawn on it.
STEP = core.smoothstep


def tidy(v, f, more):
    used, new = np.unique(f, return_inverse=True)
    return v[used], new.reshape(-1, 3), [m[used] for m in more], used


def cut(v, f, more, field, snap: float = 3e-4):
    """Cuts the triangles along the line where `field` is zero. Gives the mesh with new points, and the field with zeros on that line."""
    d = np.where(np.abs(field) < snap, 0.0, field)
    s = np.sign(d)
    e = np.sort(np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1), 2)
    cross = s[e[..., 0]] * s[e[..., 1]] < 0
    if not cross.any():
        return v, f, more, d
    code = e[..., 0].astype(np.int64) * len(v) + e[..., 1]
    u, first = np.unique(code[cross], return_index=True)
    ends = e[cross][first]
    t = d[ends[:, 0]] / (d[ends[:, 0]] - d[ends[:, 1]])
    mix = lambda x: x[ends[:, 0]] * (1 - t.reshape(-1, *[1] * (x.ndim - 1))) + x[ends[:, 1]] * t.reshape(-1, *[1] * (x.ndim - 1))  # noqa: E731
    number = np.where(cross, len(v) + np.searchsorted(u, code), -1)
    n = cross.sum(1)
    out = [f[n == 0]]
    one = n == 1
    if one.any():
        # The line runs through a corner and the side across from it.
        k = cross[one].argmax(1)
        r = np.arange(one.sum())
        q, m = f[one], number[one][r, k]
        a, b, c = q[r, k], q[r, (k + 1) % 3], q[r, (k + 2) % 3]
        out += [np.stack([a, m, c], 1), np.stack([m, b, c], 1)]
    two = n == 2
    if two.any():
        # The side that is not cut lies across from the corner that is alone.
        k = (~cross[two]).argmax(1)
        r = np.arange(two.sum())
        q, w = f[two], number[two]
        a, b, c = q[r, (k + 2) % 3], q[r, k], q[r, (k + 1) % 3]          # `a` is alone, the side b-c is whole
        ab, ca = w[r, (k + 2) % 3], w[r, (k + 1) % 3]
        out += [np.stack([a, ab, ca], 1), np.stack([ab, b, c], 1), np.stack([ab, c, ca], 1)]
    return np.concatenate([v, mix(v)]), np.concatenate(out), [np.concatenate([m, mix(m)]) for m in more], np.concatenate([d, np.zeros(len(ends))])


def onto_line(v, f, x, d, far: float):
    """Moves the points that lie closer than `far` metres to the line where `d` is zero onto this line, on the plain form `v` and on the
    form `x`. Without this, a cut leaves tiny triangles beside the line, and the rounded edge of a part looks ragged there."""
    import sheets

    g = sheets.slope(v, f, d)
    fast = np.maximum((g * g).sum(1), 0.05)
    near = (np.abs(d) / np.sqrt(fast) < far) & (d != 0)
    # A triangle with all three points on the line would leave a hole beside it, so its farthest point stays where it is.
    for _ in range(20):
        flat = f[(near | (d == 0))[f].all(1)]
        if not len(flat):
            break
        near[flat[np.arange(len(flat)), np.abs(d)[flat].argmax(1)]] = False
    step = np.where(near, -d / fast, 0)[:, None] * g
    return v + step, x + step, np.where(near, 0.0, d)


def one_line(v, f, d):
    """Makes the border of a part, where `d` is zero, one clean line. Where the original has a steep step, the surface folds a little below
    the outline, and the outline meets it several times there. This left thin slits and a ragged edge. The numbers are smoothed over as few
    millimetres as it takes to bring the lines down to the lowest number. A narrow part vanishes when it is smoothed too far, and no line at
    all does not count as a clean one."""
    tries = [d] + [even(v, f, d, reach) for reach in (0.003, 0.006, 0.009)]
    count = [len(lines_of(layout.rim_of(f[(q[f] > 0).all(1)]))) or len(f) for q in tries]
    return tries[int(np.argmin(count))]


def apart_at_points(f, count: int):
    """Gives two pieces of a mesh that hang together at one point only a point of their own each, so that every edge is one closed line.
    The result is the triangles and the old point of each new point."""
    old, out = [np.arange(count)], f.copy()
    for p in np.nonzero(np.bincount(layout.rim_of(f)[:, 0], minlength=count) > 1)[0]:
        at = np.nonzero((f == p).any(1))[0]
        # Triangles belong together when they also share a second point.
        a, b = np.nonzero([[len(set(f[i]) & set(f[j])) > 1 for j in at] for i in at])
        parts, group = cg.connected_components(sp.coo_matrix((np.ones(len(a)), (a, b)), (len(at), len(at))), directed=False)
        for g in range(1, parts):
            k = at[group == g]
            out[k] = np.where(f[k] == p, sum(map(len, old)), out[k])
            old.append(np.array([p]))
    return out, np.concatenate(old)


def along(rim, x, value, reach: float):
    """Evens out values at the points of an edge along that edge. `rim` holds the sides of the edge."""
    ids, at = np.unique(rim, return_inverse=True)
    at = at.reshape(-1, 2)
    long = np.maximum(np.linalg.norm(x[rim[:, 0]] - x[rim[:, 1]], axis=1), 1e-5)
    k, n = 1 / long, len(ids)
    a, b = at[:, 0], at[:, 1]
    stiff = sp.coo_matrix((np.r_[k, k, -k, -k], (np.r_[a, b, a, b], np.r_[a, b, b, a])), (n, n))
    mass = np.bincount(at.ravel(), np.repeat(long / 2, 2), n)
    out = value.copy()
    out[ids] = solver(sp.diags(mass) + reach**2 * stiff).solve(mass[:, None] * value[ids])
    return out


def to_line(p, v, e):
    """The distance of points to the sides `e`, measured to points spread over them."""
    q = np.concatenate([v[e[:, 0]] * (1 - k) + v[e[:, 1]] * k for k in np.linspace(0, 1, 5)[:-1]])
    return core.B.cKDTree(q).query(p)[0]


def even(v, f, x, reach: float):
    """Spreads values over a surface, so that bends smaller than `reach` metres are gone."""
    e = v[f[:, 0]] - v[f[:, 1]]
    long = float(np.median(np.linalg.norm(e, axis=1)))
    return solver(sp.eye(len(v)) + (reach / long) ** 2 / 6 * core.edge_laplacian(v, f)).solve(x)


def arm_of(s, ch, side, sign):
    """The points of a sleeve below the elbow, with its end at the wrist, which belongs to no limb."""
    return np.nonzero(ch["forearm", sign].own | (charts.parts_of(s, side) < 0) & (s.v[:, 0] * sign > 0))[0]


def sleeve_ends(s, ch, side):
    """Keeps the ends of the sleeves at their places along the arms. Gives a function that takes the movement along the arm out of a form.

    The free end of a tube holds nothing back, so every step that smooths the suit would pull it along the arm, up to 6 cm in all. The
    end of the sleeve then lies on the hand, or its triangles are torn over the glove."""
    share, way = np.zeros(len(s.v)), np.zeros((len(s.v), 3))
    rim = np.unique(core.open_edges(s.f))
    for sign in (1, -1):
        c = ch["forearm", sign]
        i = arm_of(s, ch, side, sign)
        end = np.intersect1d(rim, i[c.t[i] > 60])
        if len(end) < 8:
            continue
        # The arm runs where the place along it grows.
        d = s.v[i] - s.v[i].mean(0)
        way[i] = core.unit((d * (c.t[i] - c.t[i].mean())[:, None]).sum(0)[None])[0]
        share[i] = 1 - STEP(0.02, 0.08, core.B.cKDTree(s.v[end]).query(s.v[i])[0])
    return lambda x: x - (share * ((x - s.v) * way).sum(1))[:, None] * way


def out_of_skin(v, f, skin, want, reach: float = 0.03, rounds: int = 4, ends=None, hidden: float | None = None):
    """Lifts a surface smoothly until it lies at least `want` metres outside the skin.

    A sheet that reaches deeper than `hidden` metres into the body is one that nobody sees, such as the cover of a hole below a shoulder cap.
    It stays where it is, up to the places where it comes out of the skin."""
    surf = core.B.Surface(skin.v, skin.f, 16)
    n = core.normals(v, f)
    lap = core.edge_laplacian(v, f)
    long = float(np.median(np.linalg.norm(v[f[:, 0]] - v[f[:, 1]], axis=1)))
    solve = solver(sp.eye(len(v)) + (reach / long) ** 2 / 6 * lap).solve
    x = v.copy()
    rest = np.zeros(len(v), bool)
    if hidden is not None:
        d = surf.closest(v, n, 0.2)[3]
        a, c = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]).T
        both = (d < want)[a] & (d < want)[c]
        _, sheet = cg.connected_components(sp.coo_matrix((np.ones(both.sum()), (a[both], c[both])), (len(v), len(v))), directed=False)
        rest = np.isin(sheet, sheet[d < -hidden])
    for _ in range(rounds):
        now = core.normals(x, f)
        _, tri, _, d = surf.closest(x, now, 0.2)
        # Skin that faces another way belongs to another limb, for example the other thigh.
        need = np.where((surf.fn[tri] * now).sum(1) > 0.2, np.clip(want - d, 0, 0.04), 0)
        need[rest] = 0
        if need.max() < 3e-4:
            break
        # Smoothing lowers the peaks, so the lift is made larger until it reaches them again.
        up = need.copy()
        for _ in range(12):
            s = np.maximum(solve(up), 0)
            up += np.maximum(need - s, 0)
        s[rest] = 0
        x = x + np.minimum(s, 0.03)[:, None] * n
        x = ends(x) if ends else x
    return x


def unfold(v, f, skin, want: float, rounds: int = 8, ends=None):
    """Smooths the places where a soft surface folds over itself, and keeps it `want` metres outside the skin.

    The surface of the original can have a deep crease, for example between a shoulder and the pad beside it. Where the crease
    lies below our skin, its two sides are lifted through each other.
    """
    x, before = v.copy(), -1
    for turn in range(rounds):
        n = core.unit(even(x, f, core.normals(x, f), 0.02))
        flat = core.unit(np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]]))
        bad = (flat * n[f].mean(1)).sum(1) < 0.35
        if turn == 0:
            before = int(bad.sum())
        if not bad.any():
            break
        d = core.B.cKDTree(x[np.unique(f[bad])]).query(x, distance_upper_bound=0.05)[0]
        near = np.where(np.isfinite(d), d, 1.0)
        # Far from the fold every point stays where it is, so the large number has to win against the smoothing.
        x = np.where((near < 0.045)[:, None], fine.fair(x, f, 0.03, 1e-3 + 1e6 * STEP(0.006, 0.02 + 0.004 * turn, near) ** 3), x)
        x = np.where((near < 0.045)[:, None], out_of_skin(x, f, skin, np.full(len(x), want), 0.02, 3, ends), x)
    if before > 0:
        say(f"  {before} folded triangles of the soft surface were smoothed, and {int(bad.sum())} are left")
    return x


def patch_folds(v, f, skin=None, want: float = 0.0, reach: float = 0.03):
    """Puts new cloth where a soft surface folds over itself. An outfit file asks for it with "patch_folds": true.

    `unfold` smooths the old cloth, and in a narrow place such as the crotch the two sides can then pass through each other. Here the
    cloth up to `reach` metres around a fold is forgotten. A patch is stretched from the ring around it, and it leaves the skin on
    the shortest way in small steps.
    """
    n = core.unit(even(v, f, core.normals(v, f), 0.02))
    flat = core.unit(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]))
    bad = (flat * n[f].mean(1)).sum(1) < 0.35
    if not bad.any():
        return v
    near = core.B.cKDTree(v[np.unique(f[bad])]).query(v)[0]
    ids, h = np.unique(f[(near < reach + 0.05)[f].all(1)], return_inverse=True)
    h = h.reshape(-1, 3)
    free = near[ids] < reach
    free[np.isin(ids, layout.rim_of(f))] = False
    hold = np.where(free, 1e-6, 1e4)
    hold[np.unique(layout.rim_of(h))] = 1e6
    old = v[ids]
    y = np.where(free[:, None], fine.fair(old, h, 0.05, hold), old)
    if skin is not None:
        surf = core.B.Surface(skin.v, skin.f, 16)
        long = float(np.median(np.linalg.norm(y[h[:, 0]] - y[h[:, 1]], axis=1)))
        soft = solver(sp.eye(len(y)) + (0.008 / long) ** 2 / 6 * core.edge_laplacian(y, h)).solve
        for _ in range(40):
            _, tri, _, d = surf.closest(y, core.normals(y, h), 0.0)
            need = np.clip(want - d, 0, 0.0015) * free
            if need.max() < 3e-4:
                break
            push = need[:, None] * surf.fn[tri]
            y = y + np.where((need > 0)[:, None], push, soft(push)) * free[:, None]
            y = np.where(free[:, None], fine.fair(y, h, 0.012, np.where(free, 1.0, 1e4)), y)
    out = v.copy()
    out[ids] = y
    say(f"  {int(bad.sum())} folded triangles got new cloth around them, which lies up to {1000 * np.linalg.norm(out - v, axis=1).max():.0f} mm from the old one")
    return out


def calm(v, f, high, reach: float, hold, most: float = 0.006):
    """Takes the bumps out of a zone. `hold` is large where the old values stay.

    A round form can swing far out where the surface is steep at the edge of the zone. So it stays within `most` metres of
    a skin that is stretched between the edges. Such a skin never rises above them.
    """
    long = float(np.median(np.linalg.norm(v[f[:, 0]] - v[f[:, 1]], axis=1)))
    tight = solver(sp.diags(hold) + (reach / long) ** 2 / 6 * core.edge_laplacian(v, f)).solve(hold * high)
    return tight + most * np.tanh((fine.fair(high[:, None], f, reach, hold, v)[:, 0] - tight) / most)


def keep_off_skin(v, f, before, high, n, skin, far: float):
    """Gives a smoothed zone back what the smoothing took away, where it came nearer to the skin than `far` metres.

    Smoothing goes straight over the hollows of the body, but also straight through its bulges, such as the lower edge of the chest. Only
    places that lay clear of the skin before are lifted, and only where the surface faces the same way as the skin. In the armpit of a
    wide sleeve, the original folds back below itself. Smoothing takes these folds away, and they must not come back.
    """
    surf = core.B.Surface(skin.v, skin.f, 16)
    i = np.nonzero(before - high > 1e-4)[0]
    if not len(i):
        return high

    def room(x):
        _, tri, _, d = surf.closest(v[i] + x[i, None] * n[i], n[i], 0.2)
        return d, (surf.fn[tri] * n[i]).sum(1)

    (d, facing), (_, still) = room(before), room(high)
    clear, out, most = (d > far - 0.001) & (np.minimum(facing, still) > 0.7), high.copy(), 0.0
    long = float(np.median(np.linalg.norm(v[f[:, 0]] - v[f[:, 1]], axis=1)))
    solve = solver(sp.eye(len(v)) + (0.02 / long) ** 2 / 6 * core.edge_laplacian(v, f)).solve
    for _ in range(4):
        need = np.zeros(len(v))
        need[i] = np.where(clear, np.clip(np.minimum(far - room(out)[0], before[i] - out[i]), 0, None), 0)
        if need.max() < (3e-4 if most else 0.0015):          # A millimetre of room is enough below the parts, which have a lift of their own.
            break
        most = max(most, need.max())
        # Smoothing lowers the peaks, so the lift is made larger until it reaches them again.
        up = need.copy()
        for _ in range(12):
            soft = np.maximum(solve(up), 0)
            up += np.maximum(need - soft, 0)
        out += soft
    if most:
        say(f"  a smoothed zone came up to {1000 * most:.0f} mm too near to the skin and was lifted off it")
    return out


def pull_to_skin(v, f, high, n, skin, share, far: float):
    """Changes how far a surface stands out, so that it lies `far` metres above the skin where `share` is 1."""
    surf = core.B.Surface(skin.v, skin.f, 16)
    out = high.copy()
    i = np.nonzero(share > 0)[0]
    for _ in range(4):
        _, tri, _, d = surf.closest(v[i] + out[i, None] * n[i], n[i], 0.2)
        # Below a ledge of the original the skin faces another way. A step along `n` would lead away from it, so such a point waits.
        out[i] += share[i] * ((surf.fn[tri] * n[i]).sum(1) > 0.2) * np.clip(far - d, -0.03, 0.03)
    soft = even(v, f, out, 0.02)
    return np.where(share > 0, share * soft + (1 - share) * high, high)


def lay_on_skin(x, f, skin, share, far, ends=None):
    """Lays a soft surface `far` metres above the skin where `share` is 1. `far` has one number for each point.

    A wide sleeve can have a ledge that folds back below itself, where no height above the plain form reaches the skin. So the surface
    is stretched smoothly between the borders of the zone first, and then it settles on the skin.
    """
    i = np.nonzero(share > 0)[0]
    if not len(i):
        return x
    surf, up = core.B.Surface(skin.v, skin.f, 16), core.normals(skin.v, skin.f)
    y = x.copy()
    for reach in (0.08, 0.04, 0.03, 0.02, 0.015, 0.01):
        y = fine.fair(y, f, reach, 0.02 + 1e6 * (1 - share) ** 3, x)
        y = ends(y) if ends else y
        q, tri, part, _ = surf.closest(y[i])
        goal = q + far[i, None] * core.unit(np.einsum("pk,pki->pi", part, up[skin.f[tri]]))
        y[i] += share[i, None] * (goal - y[i])
        y = ends(y) if ends else y
    return y


def below_parts(x, s, n, made, ps, inside, share, reach: float = 0.02, seen: float = 0.0025):
    """Presses the suit below the parts that it comes through in a zone with `snug`, where `share` is above 0.

    Such a zone lays the suit a certain distance above the skin. A part on it keeps the form of the original. Where the original is narrower than
    the zone, the suit came out through the part. On the armor `g_f` the sleeve cut a ring on the forearm in two, and on the armor J it lay
    in ragged tips over the upper wrapping. Below such a part the suit now lies `SINK` deeper than its inner side, and the way down is evened
    out over `reach` metres. When the suit comes nowhere more than `seen` metres out through a part, the garment stays exactly as it is."""
    high, need, most = ((x - s.v) * n).sum(1), np.zeros(len(x)), {}
    for p, q in made:
        if p.kind == "solid" or p.limb == "hand":
            continue
        i, top = np.nonzero((share > 0) & (inside[ps.index(p)] > -0.004))[0], q["face_points"]
        top = top[q["deep"][top] > p.p["round"] / 1000]          # the rounded edge lies lower than the face
        if not len(i) or not len(top):
            continue
        near = top[core.B.cKDTree(q["source"][top]).query(s.v[i])[1]]
        out = high[i] - ((q["v"][near] - s.v[i]) * n[i]).sum(1)
        if (out > 0).any():
            most[p.name] = out.max()
            low = out + p.p["thick"] / 1000
            need[i] = np.maximum(need[i], np.where(low > -0.001, low + SINK, 0))
    if not most:
        return x
    small = max(most.values()) < seen
    say("  the suit comes out through " + ", ".join(f"{k} {1000 * v:.1f} mm" for k, v in most.items())
        + (", which is too little to be seen" if small else " and is pressed below"))
    if small:
        return x
    long = float(np.median(np.linalg.norm(s.v[s.f[:, 0]] - s.v[s.f[:, 1]], axis=1)))
    solve, up = solver(sp.eye(len(x)) + (reach / long) ** 2 / 6 * core.edge_laplacian(s.v, s.f)).solve, need.copy()
    # Smoothing lowers the peaks, so the way down is made larger until it reaches them again.
    for _ in range(12):
        down = np.maximum(solve(up), 0)
        up += np.maximum(need - down, 0)
    return x - down[:, None] * n


def chart_edge(ch, s):
    """How far each point lies inside the area that a chart covers, in metres, with a smooth line at zero."""
    if getattr(ch, "edge", None) is None:
        ch.edge = 0.012 * (even(s.v, s.f, np.where(ch.on, 1.0, -1.0), 0.02) - 0.45)
    return ch.edge


def lines_of(rim) -> list:
    """The points of each closed line of an edge, in their order along it."""
    after = {int(a): int(b) for a, b in rim}
    out = []
    while after:
        a, b = after.popitem()
        line = [a]
        while b != a and b in after:
            line.append(b)
            b = after.pop(b)
        out.append(np.array(line))
    return out


def rounded(x, v, n, f, deep, rim, r: float):
    """The strip of `strip`, as wide as the rounding if the part has room for it, and narrower otherwise."""
    for share in (1.0, 0.7, 0.5):
        wide = share * min(r + 0.0004, 0.75 * deep.max())
        got = strip(x, v, n, f, deep, rim, wide, np.array([0, 0.08, 0.25, 0.55, 1.0]) * min(r, 0.93 * wide))
        if got:
            return got
    return None


def sloped(x, v, n, f, deep, rim, r: float):
    """The strip of a hard edge, and the width of its slope. `r` is the width that the outfit file wants."""
    for share in (1.0, 0.75, 0.5, 0.3):
        wide = share * r
        if wide + 0.0006 < 0.8 * deep.max():
            got = strip(x, v, n, f, deep, rim, wide + 0.0006, slope(wide)[0])
            if got:
                return got, wide
    return None, min(r, 0.4 * deep.max())


def fewer_points(x, rim, close: float = 0.0003) -> np.ndarray:
    """For each point of an edge the point of the same edge that stands for it. The points that stay follow the edge within `close` metres."""
    to = np.arange(len(x))
    for line in lines_of(rim):
        q = x[np.r_[line, line[0]]]
        n, keep = len(line), np.zeros(len(line) + 1, bool)
        far = int(np.linalg.norm(q - q[0], axis=1).argmax())
        keep[[0, far, n]] = True
        work = [(0, far), (far, n)]
        while work:
            a, b = work.pop()
            if b - a < 2:
                continue
            p, way = q[a + 1 : b] - q[a], q[b] - q[a]
            off = np.linalg.norm(p - np.clip(p @ way / max(way @ way, 1e-12), 0, 1)[:, None] * way, axis=1)
            k = int(off.argmax())
            if off[k] > close:
                keep[a + 1 + k] = True
                work += [(a, a + 1 + k), (a + 1 + k, b)]
        run, at = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))], np.nonzero(keep)[0]
        k = np.minimum(np.searchsorted(run[at], run[:n], side="right") - 1, len(at) - 2)
        to[line] = line[np.where(run[:n] - run[at[k]] < run[at[k + 1]] - run[:n], at[k], at[k + 1]) % n]
    return to


def crisp(p: dict) -> bool:
    """Hard parts have a crisp edge and soft parts a round one. The key `edge` of a part can say "crisp" or "round" for the other way."""
    return p.get("edge", "crisp" if p["hard"] else "round") == "crisp"


def width(p: dict) -> float:
    """The width of the slope at the edge of a hard part, in metres. At least 60 % of the thickness stays as a straight wall below it."""
    return min(p["round"], 2.5, 0.4 * p["thick"] - 0.17) / 1000


def slope(wide: float) -> tuple:
    """The edge of a hard plate: the distances from the edge, and how far the outside lies below the face there. It is a flat slope of 45
    degrees between a straight wall and a flat face. Both corners are rounded by about 0.4 mm, so that the light catches them."""
    c = min(0.00012, 0.2 * wide)
    return np.array([0, c, wide - c, wide + 1.4 * c]), np.array([wide + 1.4 * c, wide - c, c, 0])


def strip(x, v, n, f, deep, rim, wide: float, rows):
    """Replaces the strip along the edge of a part, as wide as its rounding, with even rows of triangles that run along the edge. `rows` are
    their distances from the edge.

    The triangles of a cut have all shapes. The light runs over a rounded edge made of them in small steps, and the edge looks ragged.
    Gives nothing when the part is too narrow somewhere for a strip `wide` metres wide."""
    if wide < 0.0005:
        return None
    y, g, (w, m), k = cut(x, f, [v, n], deep - wide, 0.0003)
    y, g, (w, m), _ = tidy(y, g[(k[g] >= -1e-9).all(1)], [w, m])
    if not len(g):
        return None
    # At a sharp corner a crumb of the face can be cut off.
    size = np.bincount(core.pieces(g, len(y))[g[:, 0]])
    if (size > 0).sum() > 1 and size[size < 0.02 * size.max()].any():
        y, g, (w, m), _ = tidy(y, g[(size >= 0.02 * size.max())[core.pieces(g, len(y))[g[:, 0]]]], [w, m])
    side = layout.rim_of(g)
    lines, inner = lines_of(rim), lines_of(side)
    if len(np.unique(core.pieces(g, len(y))[g[:, 0]])) != len(np.unique(core.pieces(f, len(x))[f[:, 0]])) or len(lines) != len(inner):
        return None
    y, w = along(side, y, y, 0.0025), along(side, y, w, 0.0025)
    ids, at = np.unique(side, return_inverse=True)
    at = at.reshape(-1, 2)
    # The nearest place on the edge for each point of the inner line.
    a, b = x[rim[:, 0]], x[rim[:, 1]]
    mid = core.B.cKDTree(np.concatenate([a * (1 - s) + b * s for s in (0.0, 0.25, 0.5, 0.75)]))
    near = mid.query(y[ids], 12)[1] % len(rim)
    way = b[near] - a[near]
    s = np.clip(((y[ids][:, None] - a[near]) * way).sum(2) / np.maximum((way * way).sum(2), 1e-16), 0, 1)
    far = np.linalg.norm(a[near] + way * s[..., None] - y[ids][:, None], axis=2)
    best = far.argmin(1)
    row = np.arange(len(ids))
    e, s, far = rim[near[row, best]], s[row, best][:, None], far[row, best]
    out = [q[e[:, 0]] * (1 - s) + q[e[:, 1]] * s for q in (x, v, n)]
    # At a corner the nearest place jumps from one side to the other. The places are spread along the edge, so the corner stays.
    start = {int(q): (k, i) for k, line in enumerate(lines) for i, q in enumerate(line)}
    ways = [np.r_[0, np.cumsum(np.linalg.norm(np.diff(x[np.r_[line, line[0]]], axis=0), axis=1))] for line in lines]
    number = np.full(len(y), -1)
    number[ids] = row
    for line in inner:
        i = number[line]
        k, _ = start[int(e[i[0], 0])]
        if any(start[int(q)][0] != k for q in e[i, 0]):
            return None
        at_edge = np.array([ways[k][start[int(q)][1]] for q in e[i, 0]])
        at_edge += s[i, 0] * np.linalg.norm(x[e[i, 0]] - x[e[i, 1]], axis=1)
        whole = ways[k][-1]
        step = np.diff(np.r_[at_edge, at_edge[0]])
        step -= whole * np.round(step / whole)
        if abs(step.sum() - whole) > 1e-6:
            return None
        far_in = np.r_[0, np.cumsum(np.linalg.norm(np.diff(y[np.r_[line, line[0]]], axis=0), axis=1))]
        even_ = whole * far_in[:-1] / far_in[-1]
        rest = np.zeros((len(y), 1))
        rest[line, 0] = at_edge[0] + np.r_[0, np.cumsum(step)[:-1]] - even_
        ring = np.stack([line, np.roll(line, -1)], 1)
        place = (along(ring, y, rest, 0.7 * wide)[line, 0] + even_) % whole
        for o, q in zip(out, (x, v, n)):
            values = q[np.r_[lines[k], lines[k][0]]]
            o[i] = np.stack([np.interp(place, ways[k], values[:, j]) for j in range(3)], 1)
    # The strip must reach the whole edge, also at narrow ends.
    line = np.concatenate([out[0][at[:, 0]] * (1 - q) + out[0][at[:, 1]] * q for q in (0.0, 0.25, 0.5, 0.75)])
    if far.max() > 2.5 * wide or core.B.cKDTree(line).query(x[rim[:, 0]])[0].max() > max(0.0022, 1.6 * wide):
        return None
    count, first = len(ids), len(y)
    new = [np.concatenate([o * (1 - d / wide) + q[ids] * (d / wide) for d in rows]) for o, q in zip(out, (y, w, m))]
    number = np.concatenate([first + np.arange(len(rows) * count).reshape(len(rows), count), ids[None]])
    tri = []
    for low, high in zip(number[:-1], number[1:]):
        # `side` runs in the direction of the triangles inside, so the strip runs against it.
        p, q = at[:, 1], at[:, 0]
        tri += [np.stack([high[p], high[q], low[q]], 1), np.stack([high[p], low[q], low[p]], 1)]
    f = np.concatenate([g, *tri])
    x, v, n = (np.concatenate([q, o]) for q, o in zip((y, w, m), new))
    deep = np.concatenate([np.maximum(to_line(y, line, np.stack([np.arange(len(line))] * 2, 1)), wide), np.repeat(rows, count)])
    # Where the edge turns sharply, the outer ends of some rows fall together. They become one point.
    _, one, same = np.unique(np.round(x[first : first + count] / 2e-6).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    new = np.arange(len(x))
    new[first : first + count] = first + one[same.ravel()]
    f = new[f]
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]
    x, f, (v, n, deep), _ = tidy(x, f, [v, n, deep])
    return x, v, n, f, deep


def sheet_form(part: pt.Part, ch, s, high, way, d) -> np.ndarray:
    """How far the form of a hard part moves outward or inward, so that it is a bent sheet and does not show the body below it.

    The sheet has the simplest form that follows the original: a curve with few bends along both directions of the chart. The part moves
    by about `stiff` millimetres from the form of the original, and nowhere more than 1 mm closer to the clothes below it."""
    most, out = part.p.get("stiff", 0) / 1000, np.zeros(len(s.v))
    i = np.nonzero((d > 0) & ch.on)[0]
    if most <= 0 or part.ring is not None or part.limb in charts.VIEW or len(i) < 60:
        return out
    x = s.v + high[:, None] * way
    u, t = ch.place(s.v)
    middle = np.degrees(np.angle(np.exp(1j * np.radians(u[i])).mean()))
    q = ch.metres((u - middle + 180) % 360 - 180, t)
    low, size = q[i].min(0), np.ptp(q[i], axis=0)
    a = (q - low) / size * 2 - 1
    # One more bend for each 12 cm.
    bends = 2 + (size / 0.12).astype(int)
    terms = lambda k: np.stack([a[k, 0] ** g * a[k, 1] ** h for g in range(bends[0] + 1) for h in range(bends[1] + 1)], 1)  # noqa: E731
    fit = np.linalg.lstsq(terms(i), x[i], rcond=None)[0]
    k = np.nonzero((d > -0.012) & ch.on & (np.abs(a) < 1.2).all(1))[0]
    move = most * np.tanh(((terms(k) @ fit - x[k]) * way[k]).sum(1) / most)
    # `hold` is 1 inside the part and ends a little outside of it.
    hold = STEP(-0.012, -0.002, d[k])
    out[k] = np.maximum(move - np.percentile(move[d[k] > 0], 12), -0.001) * hold
    say(f"  {part.name}: as a stiff sheet with {bends[0]} and {bends[1]} bends it moves out by {1000 * np.median(out[i]):.1f} mm, at most {1000 * out[i].max():.1f} mm")
    return out


def outer_sheet(ch, v, f, n) -> np.ndarray:
    """Which triangles belong to the outermost sheet. The original can have two sheets above each other, such as a loose shoulder shell
    over the sleeve, and an outline on a chart then cuts a piece out of both."""
    who = core.pieces(f, len(v))[f[:, 0]]
    at, keep = ch.metres(*ch.place(v)), np.ones(len(f), bool)
    for a in np.unique(who):
        i, others = np.unique(f[who == a]), np.unique(f[who != a])
        if len(others):
            far, k = core.B.cKDTree(at[others]).query(at[i])
            above = (far < 0.006) & (((v[others[k]] - v[i]) * n[i]).sum(1) > 0.001)
            keep[who == a] = above.mean() < 0.5
    return keep


def plate(part: pt.Part, ch, s, high, way, height, hidden=None, moved=None, lower=None):
    """One part as a mesh: its rounded outside and the wall at its edge.

    `s.v` is the plain form without any steps, `way` its direction outward, and `high` how far the original stands out from
    it at each point. `height` is where the inner side of the part begins. It is a number, or a function of places on `s.v`.
    `hidden` is 1 where a hard plate covers the part. A layer of clothing is drawn smoothly through there, so it does not bulge at
    the edge of the plate. `moved` is how far `sheet_form` has moved the part away from the clothes. The wall goes down as much farther.
    `lower` is the finished part below a part with `clears`.
    """
    p = part.p
    bent, height = (height, 0.0) if callable(height) else (None, height)
    lift, thick, r = height + p["lift"] / 1000, p["thick"] / 1000, p["round"] / 1000
    d0 = np.full(len(s.v), -1.0)
    i = np.nonzero(ch.on)[0]
    d0[i] = part.depth(ch, s.v[i])
    f = s.f[(d0 > -0.028)[s.f].any(1) & ch.on[s.f].all(1)]
    if not (d0 > 0).any():
        raise SystemExit(f"{part.name}: nothing of the surface lies inside its outline.")
    none = np.zeros(len(s.v))
    v, f, (h, n, edge, free, gone), _ = tidy(s.v, f, [high, way, chart_edge(ch, s), 1 - 0.99 * (none if hidden is None else hidden), none if moved is None else moved])
    # A part with `clears` needs points close together, because a large triangle would cut through a sharp edge below it.
    long = 0.012 if part.p["hard"] else 0.002 if lower else 0.009

    def most(q):
        d, least = np.abs(part.depth(ch, q)), 0.0015 if p.get("across") else 0.003
        return np.clip(least + 0.5 * np.maximum(d - 0.002, 0), least, long)

    v, f, _, (h, n, edge, free, gone), _ = fine.split(v, f, np.zeros((len(f), 3, 2)), [h, n, edge, free, gone], most)
    n = core.unit(even(v, f, core.unit(n), 0.012))
    # The new points lie on flat triangles. This gives them the curve back.
    v = v + ((fine.fair(v, f, 0.022) - v) * n).sum(1)[:, None] * n
    d = part.depth(ch, v)
    edge = even(v, f, edge, 0.012)
    # Where the outline runs beyond the end of the chart, the part ends at a smooth line there.
    d = np.where(edge < 0.008, np.minimum(d, edge), d)
    if not p.get("across"):
        # A single cord is so narrow that the smoothing would leave only crumbs of it.
        d = one_line(v, f, d)
    down = core.B.cKDTree(v), gone
    # The form of a part comes only from the original inside its outline, so a step at its edge does not bend it.
    hold = np.where(d > 0, 0.05 + 0.95 * STEP(0.001, 0.008, d), 0.004 + 0.046 * STEP(-0.012, 0, d))
    x = v + fine.fair(h[:, None], f, max(p["fair"], 8) / 1000, hold * free, v) * n
    n = core.unit(even(v, f, core.normals(x, f), 0.012))
    v, x, d = onto_line(v, f, x, d, 0.0011)
    v, f, (x, n), d = cut(v, f, [x, n], d, 2e-5)
    v, f, (x, n, d), _ = tidy(v, f[(d[f] >= 0).all(1) & (d[f] > 0).any(1)], [x, n, d])
    # Another sheet of the original can be glued to the inner side of the part, such as the sleeve below a shoulder plate.
    f, sheet = unglue(x, f, every=True)
    f, old = apart_at_points(f, len(sheet))
    v, x, n, d = (q[sheet[old]] for q in (v, x, n, d))
    # The outline has the depth 0. A slit where another sheet was taken off lies deeper, and it is closed.
    for line in lines_of(layout.rim_of(f)):
        if d[line].min() > 0.003 and len(line) < 60:
            f = np.r_[f, np.stack([np.roll(line, -1), line, np.full(len(line), len(v))], 1)]
            v, x, n, d = (np.r_[q, q[line].mean(0)[None]] for q in (v, x, n, d))
    # Loose bits come from folds of the chart, or from another sheet below the part, such as the chest below an arm. A part that
    # lies on both sides of the body has two pieces of the same size.
    who = core.pieces(f, len(v))
    size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
    f = f[size[who[f[:, 0]]] > 0.6 * size.max()]
    if p.get("outer"):
        f = f[outer_sheet(ch, v, f, n)]
    v, f, (x, n, d), _ = tidy(v, f, [x, n, d])
    rim = layout.rim_of(f)
    # The cut has small steps from triangle to triangle. This makes the edge a clean line.
    x, v = along(rim, x, x, 0.0035), along(rim, x, v, 0.0035)
    n = core.unit(along(rim, x, n, 0.015))
    deep = to_line(x, x, rim)
    deep[rim.ravel()] = 0
    sharp = crisp(p)
    if sharp:
        band, r = sloped(x, v, n, f, deep, rim, width(p))
    else:
        band = rounded(x, v, n, f, deep, rim, r)
    if band:
        x, v, n, f, deep = band
    else:
        for level in (r,) if sharp else (0.3 * r, r):
            if level > 4e-4 and deep.max() > level * 1.3:
                x, f, (v, n, deep), k = cut(x, f, [v, n, deep], deep - level, max(0.15 * r, 1e-4))
                deep = k + level
    n = core.unit(n)
    t = np.clip(deep / max(r, 1e-5), 0, 1)
    up = lift + (thick - np.interp(deep, *slope(r)) if sharp else thick * (0.35 + 0.65 * np.sqrt(np.maximum(1 - (1 - t) ** 2, 0))))
    if bent:
        if lower:
            # The evened form lies below the edges of a thick pouch, and the pouch would come through. So the higher one of both counts.
            # Evening out the step takes a little of the height away again, and a few rounds bring it back.
            real = np.maximum(bent(v), above(x, n, lower, thick + 0.001))[:, None]
            # At the wall of the pouch the edge would jump up and down from point to point. It takes the highest value within 4 mm, which is
            # evened out along the edge, and the points beside the edge are at least as high.
            line = np.unique(rim := layout.rim_of(f))
            real[line, 0] = [real[line[k], 0].max() for k in core.B.cKDTree(x[line]).query_ball_point(x[line], 0.004)]
            real = np.where(np.isin(np.arange(len(x)), line)[:, None], along(rim, x, real, 0.006), real)
            far, k = core.B.cKDTree(x[line]).query(x)
            real = np.where(far[:, None] < 0.005, np.maximum(real, real[line[k]]), real)
            below = real
            for _ in range(4):
                below = fine.fair(np.maximum(below, real), f, p["clears"] / 1000, None, x)
        else:
            below = fine.fair(bent(v)[:, None], f, 0.004, None, x)
        up = up + below[:, 0]
    outer = x + n * up[:, None]
    # The wall goes down into the suit, so no gap shows between the two.
    foot = -0.003 if height == 0 else height - 0.003
    rim = layout.rim_of(f)
    ids, place = np.unique(rim, return_inverse=True)
    place = place.reshape(-1, 2) + len(outer)
    ground = below[ids] if bent else 0.0
    foot = foot - down[1][down[0].query(v[ids])[1]][:, None]
    lows = [x[ids] + n[ids] * (ground + foot)]
    if sharp and p["hard"] and p["lift"] >= 1:
        # The wall of a plate that lies above the cloth ends at its lower corner. From there it runs into the cloth 2 mm farther inside,
        # so a dark gap shows.
        ends = np.zeros((len(x), 3))
        for a in (0, 1):
            np.add.at(ends, rim[:, a], x[rim[:, 1]] - x[rim[:, 0]])
        in_ = core.unit(np.cross(n[ids], ends[ids])) * min(0.002, 0.3 * deep.max())
        lows = [x[ids] + n[ids] * (ground + lift), lows[0] + in_]
    wall, upper = [], rim
    for k in range(len(lows)):
        lower = place + k * len(ids)
        wall += [np.stack([upper[:, 1], upper[:, 0], lower[:, 0]], 1), np.stack([upper[:, 1], lower[:, 0], lower[:, 1]], 1)]
        upper = lower
    low, wall = np.concatenate(lows), np.concatenate(wall)
    vv, ff = [outer, low], [f, wall]
    face = np.r_[np.zeros(len(f), int), np.ones(len(wall), int)]
    src = [v, np.tile(v[ids], (len(lows), 1))]
    dd = [deep, np.full(len(low), -1e-3)]
    # The light meshes do without the tiny roundings at both corners of the slope, and their edges have only as many points as the outline
    # needs. `merge` tells which point stands for each point there. The coarse ones also do without the gap below a plate. `foot` is the point in the cloth below each point at the lower corner.
    # The smallest one does without the slope. `flat` is the point at the edge beside each point where the slope meets the face.
    merge, feet, flat = (np.arange(len(outer) + len(low)) for _ in range(3))
    if sharp and band:
        rows, few, column = slope(r)[0], fewer_points(outer, rim), core.B.cKDTree(x[ids])
        for a, b in ((rows[0], rows[1]), (rows[2], rows[3])):
            i, j = (np.nonzero(np.abs(deep - q) < 1e-8)[0] for q in (a, b))
            for k in (i, j):
                merge[k] = j[core.B.cKDTree(x[j]).query(x[few[ids[column.query(x[k])[1]]]])[1]]
        a, b = (np.nonzero(np.abs(deep - q) < 1e-8)[0] for q in (rows[1], rows[3]))
        flat[b] = merge[a[core.B.cKDTree(x[a]).query(x[b])[1]]]
        for k in range(len(lows)):
            merge[len(outer) + k * len(ids) + np.arange(len(ids))] = len(outer) + k * len(ids) + np.searchsorted(ids, few[ids])
    if len(lows) == 2:
        feet[len(outer) : len(outer) + len(ids)] += len(ids)
    if p.get("inside"):
        # The inner side of a part that stands away from the body, such as a shoulder plate seen from below.
        g = f[(deep[f] < p["inside"] / 1000).any(1)]
        k, new = np.unique(g, return_inverse=True)
        at = len(outer) + len(low)
        vv.append(x[k] + n[k] * lift)
        src.append(v[k])
        dd.append(np.full(len(k), -2e-3))
        to = np.searchsorted(k, merge[k]).clip(0, len(k) - 1)
        merge, feet = np.r_[merge, at + np.where(k[to] == merge[k], to, np.arange(len(k)))], np.r_[feet, at + np.arange(len(k))]
        flat = np.r_[flat, at + np.arange(len(k))]
        ff.append(new.reshape(-1, 3)[:, ::-1] + at)
        face = np.r_[face, np.full(len(g), 2)]
    return {"v": np.concatenate(vv), "f": np.concatenate(ff), "source": np.concatenate(src), "deep": np.concatenate(dd), "face": face, "face_points": np.arange(len(outer)), "merge": merge, "foot": feet, "flat": flat}


def new_form(s, o: dict, side: str):
    """Lays the surface smoothly over the skin in all zones with `form`. The ledges and the bumps of the original are forgotten there."""
    if not any("form" in d for d in o["parts"]):
        return s
    ch, skin = charts.every(s, side), onto_body.skin(side)
    share, far = np.zeros(len(s.v)), np.zeros(len(s.v))
    known = np.any([c.on for (limb, _), c in ch.items() if limb in charts.LIMBS], axis=0)
    for p in pt.make(o, ch):
        if "form" not in p.p:
            continue
        c, rows, w = pt.chart_of(p, ch), np.array(p.p["form"], float), np.zeros(len(s.v))
        i = np.nonzero(c.on)[0]
        w[i] = STEP(0.0, 0.03, p.depth(c, s.v[i]))
        far = np.where(w >= share, np.interp(c.place(s.v)[1], rows[:, 0], rows[:, 1]) / 1000, far)
        share = np.maximum(share, w)
    # A few points lie on no chart, such as in an armpit. They take the numbers of their neighbours.
    near = core.B.cKDTree(s.v[known]).query(s.v)[1]
    part = charts.parts_of(s, side)
    share, far = (np.where(known | (part < 0), a, a[known][near]) for a in (share, far))
    ends = sleeve_ends(s, ch, side)
    x = lay_on_skin(s.v, s.f, skin, share, far, ends)
    # Cloth does not follow every muscle. It is pulled straight, and it only leaves the places where it would come too close to the skin.
    for reach in (0.08, 0.06, 0.045, 0.03):
        x = np.where((share > 0)[:, None], fine.fair(x, s.f, reach, 0.05 + 1e6 * (1 - share) ** 3, s.v), x)
        x = np.where((share > 0)[:, None], out_of_skin(x, s.f, skin, share * far, 0.04, 4, ends), x)
    # The ledges of the original leave folds in the cloth. New cloth takes their place.
    x = out_of_skin(patch_folds(x, s.f), s.f, skin, share * far, 0.04, 4, ends)
    # All other places keep their form. A garment with one small zone would otherwise change at its elbows too.
    x = np.where((share > 0)[:, None], x, s.v)
    say(f"  a smooth form took the place of the original, up to {1000 * np.linalg.norm(x - s.v, axis=1).max():.0f} mm from it")
    return fine.Surface(s.v0 + share[:, None] * (x - s.v0), x, s.f, s.uv, s.old, s.piece, s.w, s.bones)


def build(name: str) -> dict:
    t0 = time.time()
    o = pt.load(name)
    if o.get("layers"):
        # Robes and other garments of cloth are made in layers. Their parts have the same form as the parts below.
        import cloth_layers

        return cloth_layers.make(name, o)
    side = o["side"]
    # The lid inside the neck and the hands are taken away. The hands get gloves of their own.
    s = new_form(plain(o), o, side)
    s.write(BUILD / name / "plain.npz")
    ch = charts.every(s, side)
    ps = pt.make(o, ch)
    skin = onto_body.skin(side)
    inside = np.full((len(ps), len(s.v)), -1.0)
    for k, p in enumerate(ps):
        if p.kind == "solid":
            continue
        c = pt.chart_of(p, ch)
        i = np.nonzero(c.on)[0]
        inside[k, i] = p.depth(c, s.v[i])
    solid = np.array([p.p["thick"] > 0 for p in ps])
    hard = np.array([p.p["hard"] for p in ps])
    cover = inside[solid].max(0)
    stiff = inside[hard].max(0) if hard.any() else np.full(len(s.v), -1.0)
    # Everything keeps a little room to the skin, and plates keep more, because the suit lies below them.
    want = 0.0035 + 0.0065 * STEP(-0.02, 0.0, stiff)
    ends = sleeve_ends(s, ch, side)
    x = out_of_skin(ends(s.v0), s.f, skin, want, ends=ends)
    n = core.unit(even(s.v, s.f, core.normals(s.v, s.f), 0.02))
    high = ((x - s.v) * n).sum(1)
    for k, p in enumerate(ps):
        if p.p["thick"] <= 0 and p.p["fair"] > 0:
            w = STEP(0.0, 0.015, inside[k])
            before, high = high, calm(s.v, s.f, high, p.p["fair"] / 1000, 2e-3 + 1e2 * (1 - w))
            if p.p.get("keep_off", True):
                high = keep_off_skin(s.v, s.f, before, high, n, skin, 0.0025)
    snug = lambda x, w, far: pull_to_skin(s.v, s.f, x, n, skin, w, far)  # noqa: E731
    for k, p in enumerate(ps):
        if "snug" in p.p and p.p["thick"] > 0:
            w = STEP(-0.004, 0.02, inside[k])
            if "taper" in p.p:
                # A cuff keeps its width at one end and closes around the glove at the other.
                w = STEP(-0.012, -0.002, inside[k])
                i = np.nonzero(w > 0)[0]
                w[i] *= STEP(*p.p["taper"], pt.chart_of(p, ch).place(s.v[i])[1])
            high = snug(high, w, p.p["snug"] / 1000)
    say(f"  the surface was lifted off the skin by up to {1000 * np.linalg.norm(x - s.v0, axis=1).max():.0f} mm")
    glove = hands = None
    if o.get("gloves"):
        import gloves

        glove = gloves.make(side, o["gloves"].get("start", 0.88))
        if any(p.limb == "hand" for p in ps):
            hands = {sign: hand(side, glove, sign) for sign in (1, -1)}
    made, tops, overs = [], {}, {}
    for p in ps:
        if p.p["thick"] <= 0:
            continue
        if p.kind == "solid":
            import solids

            made.append((p, solids.make(p.p, p.sign, solids.ground(p.p, s, high, n, ch) if "place" in p.p else None)))
            continue
        below = p.p.get("on_top_of")
        tag = p.name[len(p.p["name"]):]
        height, over = 0.0, high
        if below:
            base = next(k for k in (below + tag, below, below + "_l") if k in tops)
            height, over = tops[base], overs[base]
            if p.p.get("drape"):
                height = top_of(next(q for q in ps if q.name == base), ch, tops)
        tops[p.name] = (tops[base] if below else 0.0) + (p.p["lift"] + p.p["thick"]) / 1000
        for q in p.p.get("over", []):
            # Parts that lie partly below this one lift it only where they are.
            for k, b in enumerate(ps):
                if b.p["name"] == q:
                    over = over + (b.p["lift"] + b.p["thick"]) / 1000 * STEP(-0.014, -0.004, inside[k])
        if p.p.get("taut"):
            over = bridge(s.v, over, np.nonzero(inside[ps.index(p)] > -0.03)[0], p.p["taut"] / 1000)
        overs[p.name] = over
        moved, lower = None, next(q for k, q in made if k.name == base) if below and p.p.get("drape") and p.p.get("clears") else None
        if p.p["hard"] and p.limb != "hand":
            moved = sheet_form(p, pt.chart_of(p, ch), s, over, n, inside[ps.index(p)])
            overs[p.name] = over = over + moved
        # A plate on the back of the hand lies on the glove, because the original hand is taken away.
        made.append((p, plate(p, *hands[p.sign], height) if p.limb == "hand" else plate(p, pt.chart_of(p, ch), s, over, n, height, STEP(-0.014, -0.004, stiff) if p.p.get("layer") else None, moved, lower)))
    # An outline on a chart can also reach places that the part does not cover, such as the sleeve beside a chest plate.
    for p, q in made:
        k = ps.index(p)
        i = np.nonzero(inside[k] > -0.02)[0]
        gap = core.B.cKDTree(q["source"][q["face_points"]]).query(s.v[i])[0]
        inside[k, i] = np.minimum(inside[k, i], 0.02 - 2 * gap)
    cover = inside[solid].max(0)
    # Below an `open` plate the suit stays, because a camera can look under it.
    bare = inside[solid & [not p.p.get("open") for p in ps]].max(0)
    # The suit has no steps where plates begin, so it is drawn smoothly through below them.
    hold = 0.03 + 0.97 * (1 - STEP(-0.012, -0.004, cover))
    # A sleeve that can be seen inside a wide cuff lies close to the arm there, and it is never left out.
    close, far = np.zeros(len(s.v)), np.zeros(len(s.v))
    for k, p in enumerate(ps):
        if "snug" in p.p and p.p["thick"] <= 0:
            w = STEP(-0.002, 0.02, inside[k])
            close, far = np.maximum(close, w), np.where(w >= close, p.p["snug"] / 1000, far)
            high, hold = snug(high, w, p.p["snug"] / 1000 + SINK), np.maximum(hold, w)
            # "stays": false on the part lets the suit end below other parts there all the same, such as at an elbow below a ribbed sleeve.
            if p.p.get("stays", True):
                cover, bare = (np.where(inside[k] > 0, np.minimum(c, 0.0), c) for c in (cover, bare))
    suit = s.v + fine.fair((high - SINK * STEP(-0.022, -0.004, cover))[:, None], s.f, 0.02, hold, s.v) * n
    suit = lay_on_skin(suit, s.f, skin, close, far, ends)
    suit = below_parts(suit, s, n, made, ps, inside, close)
    suit = out_of_skin(suit, s.f, skin, np.full(len(suit), 0.0025), 0.015, 3, ends, o["hidden_below"] / 1000 if "hidden_below" in o else None)
    suit = patch_folds(suit, s.f, skin, 0.0025) if o.get("patch_folds") else unfold(suit, s.f, skin, 0.0025, ends=ends)
    bones = main_bones(ps, s, inside)
    for k, (p, q) in enumerate(made):
        if p.p.get("layer"):
            made[k] = p, below_plates(q, made, ps, ch, side, hard, bones)
    # The hole below a plate is cut along a smooth line. Small holes stay closed, because they would only cost triangles.
    room = HIDE + np.minimum(slides(side, suit, n, inside, hard, bones, ps), SLIDE) - bare
    for k, p in enumerate(ps):
        # A layer with "stays": false covers the suit on its own, also where a plate slides above both, such as trousers behind a knee plate.
        if solid[k] and p.p.get("layer") and not p.p.get("stays", True):
            room = np.minimum(room, HIDE - inside[k])
        # "seal": 3 lets it end 3 mm inside the edge. Then no narrow ring of the suit stays where two layers overlap by a centimetre at a knee.
        if p.p.get("seal"):
            room = np.minimum(room, p.p["seal"] / 1000 - inside[k])
    room = even(s.v, s.f, room, 0.006)
    # Inside a cuff the sleeve ends before the glove does, so that the two never lie on each other in sight.
    if o.get("sleeve"):
        for sign in (1, -1):
            c, arm = ch["forearm", sign], arm_of(s, ch, side, sign)
            room[arm] = np.minimum(room[arm], (o["sleeve"] - c.t[arm]) / 100 * c.length)
    v, f, (src, cov, near), room = cut(suit, s.f, [s.v, cover, inside.T], room, 4e-4)
    keep = ~((room[f] <= 0).all(1) & (room[f] < 0).any(1))
    v, f, (src, cov, near), used = tidy(v, f[keep], [src, cov, near])
    zone = np.full(len(used), -1)
    for k, p in enumerate(ps):
        if p.p["thick"] <= 0:
            zone[near[:, k] > 0] = k
    meshes = [{"v": v, "f": f, "source": src, "deep": np.full(len(v), 1.0), "face": np.zeros(len(f), int), "part": -1}]
    meshes += [{**m, "part": ps.index(p)} for p, m in made]
    # For the suit below plates: which hard part lies above each point, and how far inside its edge the point lies.
    stiff_ones = np.nonzero(hard)[0]
    by = stiff_ones[near[:, stiff_ones].argmax(1)] if len(stiff_ones) else np.zeros(len(used), int)
    deep_by = near[:, stiff_ones].max(1) if len(stiff_ones) else np.full(len(used), -1.0)
    names, materials = [p.name for p in ps], [p.p["material"] for p in ps]
    if glove:
        g = glove
        for sign in (1, -1):
            names.append("glove_l" if sign > 0 else "glove_r")
            materials.append(o["gloves"].get("material", "glove"))
            bones.append("")
            v = g["v"] * [sign, 1, 1]
            meshes.append({"v": v, "f": g["f"][:, ::sign], "source": v, "deep": g["deep"], "face": np.zeros(len(g["f"]), int), "part": len(names) - 1})
    at = np.cumsum([0] + [len(m["v"]) for m in meshes])
    more = lambda key, none: [m.get(key, np.full(len(m["v"]), none)) for m in meshes[1:]]  # noqa: E731
    own = lambda key: np.concatenate([m.get(key, np.arange(len(m["v"]))) + a for m, a in zip(meshes, at)])  # noqa: E731
    out = {"merge": own("merge"), "foot": own("foot"), "flat": own("flat"), "v": np.concatenate([m["v"] for m in meshes]), "f": np.concatenate([m["f"] + a for m, a in zip(meshes, at)]), "source": np.concatenate([m["source"] for m in meshes]),
           "deep": np.concatenate([m["deep"] for m in meshes]), "face": np.concatenate([m["face"] for m in meshes]),
           "part": np.concatenate([np.full(len(m["f"]), m["part"]) for m in meshes]), "point_part": np.concatenate([np.full(len(m["v"]), m["part"]) for m in meshes]),
           "names": np.array(names), "material": np.array(materials), "zone": np.r_[zone, np.full(at[-1] - len(zone), -1)],
           "cover": np.r_[cov, np.full(at[-1] - len(cov), -1.0)], "by": np.concatenate([by, *more("by", -1)]), "deep_by": np.concatenate([deep_by, *more("deep_by", -1.0)]),
           "bone": np.array(bones), "hard": np.r_[hard, np.zeros(len(names) - len(ps), bool)],
           "on": np.array([p.p.get("on_top_of", "") + (p.name[len(p.p["name"]):] if p.p.get("on_top_of") else "") for p in ps] + [""] * (len(names) - len(ps)))}
    say(f"{name}: {len(ps)} parts, {len(out['f'])} triangles, {time.time() - t0:.0f} s")
    return out


def bridge(v, high, i, reach: float):
    """The height of a tight belt: it touches the highest places below it and goes straight over the gaps between them."""
    tree = core.B.cKDTree(v[i])
    near = tree.sparse_distance_matrix(tree, reach, output_type="coo_matrix")
    a, b = np.r_[near.row, np.arange(len(i))], np.r_[near.col, np.arange(len(i))]
    top = high[i].copy()
    np.maximum.at(top, a, high[i][b])
    out = high.copy()
    # The mean of these heights is nowhere lower than the height at the place itself.
    out[i] = np.maximum(np.bincount(a, top[b], len(i)) / np.bincount(a, minlength=len(i)), high[i])
    return out


def above(x, n, part: dict, far: float) -> np.ndarray:
    """How high the outside of a finished part lies above the places `x` in the directions `n`, and -1 where it does not lie above them.

    The highest value within `far` metres counts. A lid that hangs down the wall of a pouch lies outside of that wall by its own thickness,
    so it goes down that much later than the pouch."""
    v, f = part["v"], part["f"][part["face"] == 0]
    a, b, c = (v[f[:, k]] for k in range(3))
    b, c = b - a, c - a
    middle, size = a + (b + c) / 3, np.sqrt(np.maximum((b**2).sum(1), (c**2).sum(1)).max())
    # Only the triangles near the line through a place can lie on it. The search runs in the plane across the mean direction.
    out, way = np.full(len(x), -1.0), core.unit(n.mean(0))
    flat = lambda q: q - (q @ way)[:, None] * way  # noqa: E731
    lean = np.linalg.norm(flat(n), axis=1).max() / max((n @ way).min(), 0.2)
    reach = size + lean * np.ptp(np.r_[x, v] @ way)
    near = core.B.cKDTree(flat(middle)).query_ball_point(flat(x), reach)
    for i, k in enumerate(near):
        if not k:
            continue
        to, q = x[i] - a[k], np.cross(n[i], c[k])
        turn = (b[k] * q).sum(1)
        with np.errstate(divide="ignore", invalid="ignore"):
            r = np.cross(to, b[k])
            u, w, h = (to * q).sum(1) / turn, (r @ n[i]) / turn, (c[k] * r).sum(1) / turn
            # Only triangles that look outward count, so the wall and the inner side of the part do not.
            on = (turn < 0) & (u >= -1e-6) & (w >= -1e-6) & (u + w <= 1 + 1e-6)
        if on.any():
            out[i] = h[on].max()
    return np.array([out[k].max() for k in core.B.cKDTree(x).query_ball_point(x, far)])


def top_of(p: pt.Part, ch: dict, tops: dict):
    """The outside of a part as a function of places on the plain form. It goes down at the edge of the part."""
    c, thick, r = pt.chart_of(p, ch), (p.p["lift"] + p.p["thick"]) / 1000, max(p.p["round"] / 1000, 1e-4)
    low = tops[p.name] - thick

    def height(q):
        d = p.depth(c, q)
        if crisp(p.p):
            return low + STEP(-0.003, 0.0, d) * (thick - np.interp(d, *slope(width(p.p))))
        t = np.clip(d / r, 0, 1)
        return low + thick * STEP(-0.003, 0.0, d) * (0.35 + 0.65 * np.sqrt(np.maximum(1 - (1 - t) ** 2, 0)))

    return height


def hand(side: str, glove: dict, sign: int) -> tuple:
    """The back of a glove as a surface for `plate`: the chart of the hand, the surface, its height and its directions."""
    import bind
    import motion as mo
    from common import GENDER

    def surface(v0, v, f):
        w = bind.body_weights(side, v, core.normals(v, f))[0]
        return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, mo.motion(GENDER[side]).names)

    v, f = glove["v"] * [sign, 1, 1], glove["f"][:, ::sign]
    u, t = charts.views(surface(v, v, f), side)["hand", sign].place(v)
    v, f, _, _ = tidy(v, f[((np.abs(u) < 7) & (t > -6) & (t < 11))[f].all(1)], [])
    s = surface(v, fine.fair(v, f, PLAIN), f)
    n = core.unit(even(s.v, f, core.normals(s.v, f), 0.012))
    return charts.views(s, side)["hand", sign], s, ((v - s.v) * n).sum(1), n


def below_plates(q: dict, made: list, ps: list, ch: dict, side: str, hard, bones: list) -> dict:
    """Leaves a layer of clothing out where plates cover it, by the same rule as the suit. It also tells which plate lies above each point."""
    near = np.full((len(q["v"]), len(ps)), -1.0)
    for p, m in made:
        if p.p["hard"]:
            gap = core.B.cKDTree(m["source"][m["face_points"]]).query(q["source"], distance_upper_bound=0.03)[0]
            i = np.nonzero(np.isfinite(gap))[0]
            if len(i):
                near[i, ps.index(p)] = np.minimum(p.depth(pt.chart_of(p, ch), q["source"][i]), 0.02 - 2 * gap[i])
    stiff = np.nonzero(hard)[0]
    room = HIDE + np.minimum(slides(side, q["v"], core.normals(q["v"], q["f"]), near.T, hard, bones, ps), SLIDE) - near[:, [k for k in stiff if not ps[k].p.get("open")]].max(1)
    v, f, (src, deep, near), room = cut(q["v"], q["f"], [q["source"], q["deep"], near], even(q["v"], q["f"], room, 0.006), 4e-4)
    v, f, (src, deep, near), _ = tidy(v, f[~((room[f] <= 0).all(1) & (room[f] < 0).any(1))], [src, deep, near])
    # The wall at the edge is the part whose points lie below the outside.
    wall = (deep[f] < -1e-6).any(1)
    return {"v": v, "f": f, "source": src, "deep": deep, "face": wall.astype(int), "face_points": np.unique(f[~wall]), "by": stiff[near[:, stiff].argmax(1)], "deep_by": near[:, stiff].max(1)}


def main_bones(ps: list, s, inside) -> list:
    """The bone of each part. It is the one that carried the largest part of the original there. The two parts of a pair get
    the same bone, one on the left and one on the right. Some women of the game have a bone in the breast. Our woman has none, so what
    hangs on it there hangs on the chest."""
    import bind

    other, ours = bind.mirrored(list(s.bones)), {"breastbone": "torsoupr_g"}
    share = {p.name: s.w[inside[k] > 0].sum(0) for k, p in enumerate(ps)}
    out = []
    for p in ps:
        w, twin = share[p.name], p.name[:-2] + {"_l": "_r", "_r": "_l"}.get(p.name[-2:], "")
        if twin != p.name and twin in share:
            w = w + share[twin][other]
        # The field `bone` names the bone on the left side for a pair, and the right part takes the bone on its own side.
        fixed = p.p.get("bone", "")
        fixed = "r" + fixed[1:] if fixed[:1] == "l" and p.name.endswith("_r") and twin in share else fixed
        out.append(fixed or (f"{'l' if p.sign > 0 else 'r'}hand_g" if p.limb == "hand" else ours.get(str(s.bones[int(w.argmax())]), s.bones[int(w.argmax())])))
    return out


def slides(side: str, x, n, inside, hard, bones: list, ps: list) -> np.ndarray:
    """How far the suit slides below the plate above it in the clips, in metres. `bind.py` uses the same rule for its weights.

    A plate with a helper joint (joints.py) turns away from the plate next to it. A knee guard lifts off the shin plate in a bent leg, and a
    camera then sees what lies between the two. So below such a plate the whole way counts that the skin moves, and more of the suit stays."""
    import bind
    import clips
    import joints

    out = np.zeros(len(x))
    if not hard.any():
        return out
    plates = np.nonzero(hard)[0]
    top = plates[inside[plates].argmax(0)]
    near = np.nonzero(inside[plates].max(0) > 0)[0]
    mot = clips.motion(side)
    own_bones, move = list(mot.names), clips.moves(side, 3).astype(np.float32)                           # frames x bones x 3 x 4
    w = bind.body_weights(side, x[near], n[near])[0]
    main = np.array([own_bones.index(b) if b in own_bones else 0 for b in bones])[top[near]]
    one = np.zeros_like(w)
    one[np.arange(len(near)), main] = 1
    agree = STEP(*bind.AGREE, 1 - np.abs(w - one).sum(1) / 2)[:, None]
    skin, w = w, agree * one + (1 - agree) * w
    for k in np.unique(main):
        i = np.nonzero(main == k)[0]
        q = np.c_[x[near[i]], np.ones(len(i))].astype(np.float32)
        far = np.zeros(len(i))
        used = np.nonzero(w[i].max(0) > 1e-3)[0]
        for f in range(0, len(move), 40):
            m = move[f : f + 40][:, used] - move[f : f + 40, k][:, None]
            d = np.einsum("fbij,pb,pj->fpi", m, w[i][:, used].astype(np.float32), q, optimize=True)
            far = np.maximum(far, np.linalg.norm(d, axis=2).max(0))
        out[near[i]] = far
    for k in plates:
        i = np.nonzero(top[near] == k)[0]
        if ps[k].p.get("joint") is None or not len(i):
            continue
        # The binding fits the helper joint to the finished plate. Here the skin below the plate has to do.
        own = np.nonzero(inside[k][near] > 0)[0]
        own = own[:: len(own) // 300 + 1]
        at, up = x[near[own]], n[near[own]].mean(0)
        mix, more = bind.hang(side, own_bones, [(at, skin[own], own_bones.index(bones[k]))], 0.0)[0], ps[k].p.get("hang", {})
        mix = (1 - sum(more.values())) * mix
        for b, share in more.items():
            mix[own_bones.index("r" + b[1:] if ps[k].name.endswith("_r") and b.startswith("l") else b)] += share
        plate = joints.one(move, mix, at.mean(0) - up / np.linalg.norm(up) * ps[k].p["joint"] / 1000)
        q, far = np.c_[x[near[i]], np.ones(len(i))], np.zeros(len(i))
        for f in range(0, len(move), 40):
            d = np.einsum("fbij,pb,pj->fpi", move[f : f + 40], skin[i], q, optimize=True) - np.einsum("fij,pj->fpi", plate[f : f + 40], q)
            far = np.maximum(far, np.linalg.norm(d, axis=2).max(0))
        out[near[i]] = far
    return out


def lips(v, rim, most: float = 0.012, twice: bool = False):
    """The points of a hole that belong together when the hole is only a slit, as pairs. `most` is the widest gap of a slit.

    The edge of a slit may touch itself, and it then passes one point twice. Such a slit is only found with `twice`."""
    nxt = {}
    for a, b in rim.tolist():
        nxt.setdefault(a, []).append(b)
    if len(nxt) < len(rim) and not twice or not set(rim[:, 1].tolist()) <= set(nxt):
        # An edge that ends somewhere does not go around a hole.
        return None
    # The way along the whole edge. It takes every side once, also when it comes to a point for the second time.
    way, p = [int(rim[0, 0])], []
    while way:
        if nxt[way[-1]]:
            way.append(nxt[way[-1]].pop())
        else:
            p.append(way.pop())
    p = p[:0:-1]
    if len(p) != len(rim):
        return None
    x, n, best = v[p], len(p), None
    d = np.linalg.norm(x[:, None] - x[None], axis=2)
    for i in range(n):
        for j in range(i + n // 4, min(n, i + n - n // 4)):
            a, b = [k % n for k in range(i, j + 1)], [k % n for k in range(i + n, j - 1, -1)]
            e = d[np.ix_(a, b)] ** 2
            c = np.full(e.shape, np.inf)
            c[0] = np.cumsum(e[0])
            c[:, 0] = np.cumsum(e[:, 0])
            for r in range(1, len(a)):
                for q in range(1, len(b)):
                    c[r, q] = e[r, q] + min(c[r - 1, q - 1], c[r - 1, q], c[r, q - 1])
            if best is None or c[-1, -1] < best[0]:
                best = (c[-1, -1], a, b, c)
    _, a, b, c = best
    r, q, out = len(a) - 1, len(b) - 1, []
    while True:
        out.append((a[r], b[q]))
        if r == 0 and q == 0:
            break
        way = [(c[r - 1, q - 1], r - 1, q - 1) if r and q else (np.inf, 0, 0), (c[r - 1, q], r - 1, q) if r else (np.inf, 0, 0), (c[r, q - 1], r, q - 1) if q else (np.inf, 0, 0)]
        _, r, q = min(way)
    out = np.array(out)
    if d[out[:, 0], out[:, 1]].max() > most:
        return None
    return np.array(p)[out]


def unglue(v, f, every: bool = False):
    """Separates sheets that the original has glued together along a line, such as the arm and the chest in an armpit.

    Three triangles meet at such a line, and the rim of a hole then ends there instead of going around. The two triangles
    that go on most evenly stay together. The third one gets points of its own. Only lines at which the rim of a hole ends
    are changed, or `every` such line. The result is the triangles and the old point of each new point.
    """
    old, rim = np.arange(len(v)), layout.rim_of(f)
    ends = np.bincount(rim[:, 0], minlength=len(v)) != np.bincount(rim[:, 1], minlength=len(v))
    ends &= (np.abs(v[:, 0]) < 0.45) & (v[:, 1] > 0.5) & (v[:, 1] < 1.48)
    if not ends.any() and not every:
        return f, old
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    t = np.tile(np.arange(len(f)), 3)
    side, back, many = np.unique(np.sort(e, 1), axis=0, return_inverse=True, return_counts=True)
    back = back.ravel()
    order, start = np.argsort(back, kind="stable"), np.r_[0, np.cumsum(many)]
    three = np.nonzero(many > 2)[0]
    if not len(three):
        return f, old
    _, line = cg.connected_components(sp.coo_matrix((np.ones(len(three)), side[three].T), (len(v), len(v))), directed=False)
    three = three if every else three[np.isin(line[side[three, 0]], line[ends])]
    n = core.unit(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]))
    apart = {}
    for k in three:
        us = order[start[k]:start[k + 1]]
        pairs = [(float(n[t[a]] @ n[t[b]]), a, b) for i, a in enumerate(us) for b in us[i + 1:] if e[a, 0] == e[b, 1]]
        apart[int(k)] = {int(t[a]) for a in max(pairs)[1:]} if pairs else set()
    # Triangles around a point belong together when they share a side there. Each group gets a point of its own.
    f = f.copy()
    for p in np.unique(side[three]):
        at = np.nonzero((f == p).any(1))[0]
        place = {int(q): i for i, q in enumerate(at)}
        link = []
        for k in np.unique(back[np.nonzero(np.isin(t, at) & (e == p).any(1))[0]]):
            q = [int(x) for x in t[order[start[k]:start[k + 1]]]]
            q = [x for x in q if int(k) not in apart or x in apart[int(k)]]
            link += [(place[a], place[b]) for a, b in zip(q, q[1:])]
        _, group = cg.connected_components(sp.coo_matrix((np.ones(len(link)), np.array(link).T), (len(at), len(at))), directed=False)
        for g in range(1, group.max() + 1):
            f[at[group == g]] = np.where(f[at[group == g]] == p, len(old), f[at[group == g]])
            old = np.r_[old, p]
    if not every:
        say(f"  separated two sheets that were glued together along {len(three)} sides")
    return f, old


def close_holes(s, most: float = 0.55, armpit: float = 0.9, top: float = 1.48, slits: bool = True, twice: bool | float = False):
    """Closes the holes that the original has where nobody looked, such as in the armpits. The neck, the hands and the legs stay open.

    `most` is the longest edge of a hole in meters. A hole in the armpit may have an edge of up to `armpit` meters, because some
    suits are open from the chest to the shoulder blade there. The opening of a sleeve lies farther out and stays open. Holes above `top`
    stay open too. Without `slits`, no hole is taken for a slit, which saves minutes for a large one. `twice` belongs to `lips`,
    and a number there is the widest gap of a slit in millimetres."""
    whole, old = unglue(s.v, s.f)
    v, v0, f, w = s.v[old], s.v0[old], whole, s.w[old]
    for l in layout.loops(whole):
        rim = layout.rim_of(whole)
        rim = rim[np.isin(rim[:, 0], l)]
        long = np.linalg.norm(v[rim[:, 0]] - v[rim[:, 1]], axis=1).sum()
        m = v[l].mean(0)
        limit = armpit if abs(m[0]) < 0.35 and m[1] > 1.2 else most
        if long > limit or abs(m[0]) > 0.45 or m[1] < 0.5 or m[1] > top:
            continue
        same = lips(v, rim, 0.012 if isinstance(twice, bool) else twice / 1000, bool(twice)) if slits else None
        if same is not None:
            # The hole is only a slit. Its two lips are sewn together, point by point.
            _, who = cg.connected_components(sp.coo_matrix((np.ones(len(same)), same.T), (len(v), len(v))), directed=False)
            for a in (v, v0, w):
                a[:] = (sp.csr_matrix((1 / np.bincount(who)[who], (who, np.arange(len(who)))), (who.max() + 1, len(who))) @ a)[who]
            first = np.unique(who, return_index=True)[1][who]
            f = first[f]
            f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]
            say(f"  sewed a slit of {50 * long:.0f} cm at {np.round(m, 2).tolist()}")
            continue
        # A fan from the middle, made finer, and then bent so that it goes on from the cloth around it.
        n0, new = len(v), len(v)
        v, v0, w = np.r_[v, m[None]], np.r_[v0, v0[l].mean(0)[None]], np.r_[w, w[l].mean(0)[None]]
        fan = np.c_[rim[:, 1], rim[:, 0], np.full(len(rim), new)]
        used, at = np.unique(fan, return_inverse=True)
        p, g, _, (p0, q), _ = fine.split(v[used], at.reshape(-1, 3), np.zeros((len(fan), 3, 2)), [v0[used], w[used]], 0.011)
        back = np.r_[used, len(v) + np.arange(len(p) - len(used))]
        v, v0, w = np.r_[v, p[len(used):]], np.r_[v0, p0[len(used):]], np.r_[w, q[len(used):]]
        f = np.r_[f, back[g]]
        # Splitting also halves the sides at the rim. Those triangles of the cloth around get the new points as well.
        f = join(v, f)
        free = np.zeros(len(v), bool)
        free[n0:] = True
        near = core.B.cKDTree(v[free]).query(v)[0] < 0.03
        k = np.nonzero(near[f].any(1))[0]
        ids, h = np.unique(f[k], return_inverse=True)
        h = h.reshape(-1, 3)
        hold = np.where(free[ids], 1e-5, 1.0)
        hold[np.unique(layout.rim_of(h))] = 1e3
        for a in (v, v0):
            a[ids] = np.where(free[ids, None], fine.fair(a[ids], h, 0.05, hold, v[ids]), a[ids])
        say(f"  closed a hole of {100 * long:.0f} cm at {np.round(m, 2).tolist()}")
    v, f, (v0, w), _ = tidy(v, f, [v0, w])
    return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)


def join(v, f):
    """Cuts triangles whose side has a new point in its middle, until all sides of neighbours fit."""
    for _ in range(12):
        rim = layout.rim_of(f)
        side = {(int(a), int(b)) for a, b in rim}
        nxt = {}
        for a, b in rim:
            nxt.setdefault(int(a), []).append(int(b))
        cut_at = {}
        for a, b in rim:
            a, b = int(a), int(b)
            mid = 0.5 * (v[a] + v[b])
            # The partner runs the other way round: from b over the middle to a.
            for c in nxt.get(b, []):
                if (c, a) in side and np.linalg.norm(v[c] - mid) < 1e-9:
                    cut_at[(a, b)] = c
        if not cut_at:
            return f
        out, done = [], False
        for t in f.tolist():
            for k in range(3):
                a, b, c = t[k], t[(k + 1) % 3], t[(k + 2) % 3]
                if (a, b) in cut_at:
                    m = cut_at[(a, b)]
                    out += [[a, m, c], [m, b, c]]
                    done = True
                    break
            else:
                out.append(t)
        f = np.array(out)
        if not done:
            return f
    return f


def mended(s, half: float, low: float, high: float, back: float = -0.04):
    """Replaces a window at the back of the original by one smooth sheet.

    A plate of the original can end in a pocket there, with the hem of the trousers hidden behind it. The surface then has three sheets on
    top of each other, and a strap that lies across them gets a dent. The window reaches `half` metres to both sides of the middle and from
    the height `low` to the height `high`. New cloth joins its lower edge with its upper edge, and it goes on from the cloth around it.
    Both edges have to lie where the original has only one sheet. `close_holes` closes the two sides afterwards."""
    v0, f, v, w = s.v0, s.f, s.v, s.w
    for side in (lambda x: x[:, 0] - half, lambda x: -half - x[:, 0], lambda x: x[:, 1] - high, lambda x: low - x[:, 1]):
        v0, f, (v, w), _ = cut(v0, f, [v, w], np.where(v[:, 2] < back + 0.02, side(v), 9.0), 1e-4)
    m = v[f].mean(1)
    gone = (np.abs(m[:, 0]) < half) & (m[:, 1] > low) & (m[:, 1] < high) & (m[:, 2] < back)
    on, f = np.unique(f[gone]), f[~gone]
    rim = layout.rim_of(f)
    rim = rim[np.isin(rim, on).all(1)]
    a, b = (np.unique(rim[(np.abs(v[rim][:, :, 1] - y) < 1e-3).all(1) & (np.abs(v[rim][:, :, 0]) < half + 1e-3).all(1)]) for y in (high, low))
    a, b = a[np.argsort(v[a, 0])], b[np.argsort(v[b, 0])]
    if min(len(a), len(b)) < 2 or max(np.abs(np.abs(v[q[[0, -1]], 0]) - half).max() for q in (a, b)) > 2e-3:
        raise SystemExit(f"The window from {100 * low:.1f} to {100 * high:.1f} cm does not end on one whole sheet of the original.")
    new, i, j = [], 0, 0
    while i < len(a) - 1 or j < len(b) - 1:
        if j == len(b) - 1 or i < len(a) - 1 and v[a[i + 1], 0] <= v[b[j + 1], 0]:
            new.append([a[i], b[j], a[i + 1]])
            i += 1
        else:
            new.append([a[i], b[j], b[j + 1]])
            j += 1
    new = np.array(new)
    if np.median(np.cross(v[new[:, 1]] - v[new[:, 0]], v[new[:, 2]] - v[new[:, 0]])[:, 2]) > 0:
        new = new[:, ::-1]
    n0 = len(v)
    used, at = np.unique(new, return_inverse=True)
    p, g, _, (p0, q), _ = fine.split(v[used], at.reshape(-1, 3), np.zeros((len(new), 3, 2)), [v0[used], w[used]], 0.006)
    g = np.r_[used, n0 + np.arange(len(p) - len(used))][g]
    v, v0, w = np.r_[v, p[len(used):]], np.r_[v0, p0[len(used):]], np.r_[w, q[len(used):]]
    f = join(v, np.r_[f, g])
    fresh = np.arange(len(v)) >= n0
    k = np.nonzero((core.B.cKDTree(v[fresh]).query(v)[0] < 0.03)[f].any(1))[0]
    ids, h = np.unique(f[k], return_inverse=True)
    h = h.reshape(-1, 3)
    hold = np.where(fresh[ids], 1e-5, 1.0)
    hold[np.unique(layout.rim_of(h))] = 1e3
    hold[np.isin(ids, np.intersect1d(g, layout.rim_of(f)))] = 1e-5          # the two sides of the new sheet are free
    for x in (v, v0):
        x[ids] = np.where(fresh[ids, None], fine.fair(x[ids], h, 0.05, hold, v[ids]), x[ids])
    v, f, (v0, w), _ = tidy(v, f, [v0, w])
    say(f"  new cloth took the place of a window from {100 * low:.1f} to {100 * high:.1f} cm at the back")
    return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)


def without_flaps(s):
    """Leaves out small sheets that are glued to the inside or the outside of the original along a line, such as the rim of a cuff.

    Three triangles meet at such a line. A plate on this place followed both sheets, and its edge was ragged there. The surface stays
    closed without the flap, because the other two triangles go on."""
    f = s.f
    side = np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1)
    t = np.tile(np.arange(len(f)), 3)
    _, back, many = np.unique(side, axis=0, return_inverse=True, return_counts=True)
    if many.max() < 3:
        return s
    back = back.ravel()
    order, start = np.argsort(back, kind="stable"), np.r_[0, np.cumsum(many)]
    two = np.nonzero(many == 2)[0]
    a, b = t[order[start[two]]], t[order[start[two] + 1]]
    _, sheet = cg.connected_components(sp.coo_matrix((np.ones(len(a)), (a, b)), (len(f), len(f))), directed=False)
    size, gone = np.bincount(sheet), []
    for k in np.argsort(size):
        if size[k] > 0.02 * len(f):
            break
        # How many triangles stay at each side of the sheet. One alone would be a new hole.
        mine = np.bincount(back[sheet[t] == k], minlength=len(many))
        left = many[mine > 0] - mine[mine > 0]
        if (many[mine > 0] > 2).any() and not (left == 1).any():
            gone.append(k)
            many = many - mine
    if not gone:
        return s
    f = f[~np.isin(sheet, gone)]
    v, f, (v0, w), _ = tidy(s.v, f, [s.v0, s.w])
    say(f"  left out {len(gone)} small sheets of {', '.join(str(size[k]) for k in gone)} triangles that were glued to the original along a line")
    return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)


def surface(o: dict):
    """The original of an outfit, ready for its parts: without holes, and open at the neck and at the wrists."""
    s = fine.load(*o.get("surface", (o["game"], o["model"])), o["side"])
    if o.get("centre_legs"):
        s = fine.Surface(s.v0, onto_body.centre_legs(o["side"], s.v, s.f), s.f, s.uv, s.old, s.piece, s.w, s.bones)
    if not o.get("loose", True):
        size = np.bincount(s.piece[s.f[:, 0]])
        v, f, (v0, w), _ = tidy(s.v, s.f[s.piece[s.f[:, 0]] == size.argmax()], [s.v0, s.w])
        say(f"  left out {np.count_nonzero(size) - 1} loose pieces of the original")
        s = fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)
    for half, low, high in o.get("windows", []):
        s = mended(s, half / 100, low / 100, high / 100)
    s = without_flaps(close_holes(s, twice=o.get("sew_slits", False)))
    if "mirror" in o:
        s = same_halves(s, {"left": 1, "right": -1}[o["mirror"]])
    if "neck_fill" in o:
        # A hood or a wide collar stands far away from our neck. Its opening gets a smooth cover, which `open_neck` cuts beside the skin.
        s = close_holes(open_neck(s, {"neck": o["neck_fill"], "wrist": 400}, o["side"]), armpit=1.6, top=9, slits=False)
    return open_neck(s, o, o["side"])


def plain(o: dict, name: str = ""):
    """The surface without the steps of the original. The charts lie on it, and `v0` keeps the original form on our body.

    `build` writes it down, so with the `name` of an outfit that is built it only has to be read."""
    path = BUILD / name / "plain.npz"
    if name and path.is_file():
        with np.load(path) as z:
            return fine.Surface(**{k: [str(b) for b in z[k]] if k == "bones" else z[k] for k in z.files})
    s = surface(o)
    v = fine.fair(s.v, s.f, PLAIN)
    return fine.Surface(s.v, patch_folds(v, s.f) if o.get("patch_folds") else v, s.f, s.uv, s.old, s.piece, s.w, s.bones)


def same_halves(s, sign: int):
    """Uses one half of the original for both sides of the body. Some originals are torn or fold through themselves on one side only.

    `sign` is 1 for the left half of the body and -1 for the right half.
    """
    import bind

    v0, f, (v, w), k = cut(s.v0, s.f, [s.v, s.w], s.v[:, 0] * sign, 1.5e-3)
    v0, f, (v, w, k), _ = tidy(v0, f[(k[f] >= 0).all(1) & (k[f] > 0).any(1)], [v, w, k])
    mid = k == 0
    other = w[:, bind.mirrored(list(s.bones))]
    v[mid, 0] = v0[mid, 0] = 0
    w[mid] = 0.5 * (w[mid] + other[mid])
    twin = np.where(mid, np.arange(len(v)), len(v) + np.cumsum(~mid) - 1)
    flip = np.array([-1.0, 1, 1])
    v0, v, w = np.r_[v0, v0[~mid] * flip], np.r_[v, v[~mid] * flip], np.r_[w, other[~mid]]
    f = np.r_[f, twin[f][:, ::-1]]
    # The two halves meet at an angle. The strip along the middle becomes round again.
    hold = 1e-3 + STEP(0.012, 0.035, np.abs(v[:, 0])) * 1e2
    v, v0 = fine.fair(v, f, 0.025, hold), fine.fair(v0, f, 0.025, hold, v)
    say("  one half of the original was used for both sides")
    return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)


def open_neck(s, o, side):
    """Cuts the surface along a clean line at the neck and at the wrists. The lid inside the neck and the hands go away."""
    ch = charts.make(s, side)
    c = ch["trunk", 1]
    line = np.array(o["neck"], float)
    d = np.where(c.own, (np.interp(np.abs(c.u), line[:, 0], line[:, 1]) - c.t) / 100 * c.length, 1.0)
    if "neck_fill" in o:
        line = np.array(o["neck_fill"], float)
        i = np.nonzero(c.own & (c.t > line[:, 1].min() - 1))[0]
        skin = onto_body.skin(side)
        # Below the line the original itself may lie near the skin. There only the cover inside the neck goes away.
        above = c.t[i] > np.interp(np.abs(c.u[i]), line[:, 0], line[:, 1]) - 1
        gap = np.where(above, o.get("neck_gap", 4), 1) / 1000
        d[i] = np.minimum(d[i], core.B.Surface(skin.v, skin.f, 16).closest(s.v[i])[3] - gap)
    part = charts.parts_of(s, side)
    for sign in (1, -1):
        a = ch["forearm", sign]
        arm = (a.own | (part < 0)) & (s.v[:, 0] * sign > 0)
        d = np.where(arm, np.minimum(d, (o.get("wrist", 101) - a.t) / 100 * a.length), d)
    v0, f, (v, w), k = cut(s.v0, s.f, [s.v, s.w], d, 5e-4)
    f = f[(k[f] >= 0).all(1) & (k[f] > 0).any(1)]
    used, new = np.unique(f, return_inverse=True)
    f = new.reshape(-1, 3)
    who = core.pieces(f, len(used))
    size = np.bincount(who[f[:, 0]])
    f = f[size[who[f[:, 0]]] > 200]
    again, new = np.unique(f, return_inverse=True)
    used = used[again]
    f = new.reshape(-1, 3)
    none = np.zeros((len(f), 3, 2), np.float32)
    return fine.Surface(v0[used], v[used], f, none, np.zeros(len(f), int), core.pieces(f, len(used)), w[used], s.bones)


COLOURS = {"plate": ((0.72, 0.73, 0.72), 0.36, 0.0), "paint": ((0.42, 0.55, 0.57), 0.4, 0.0), "steel": ((0.45, 0.44, 0.42), 0.35, 1.0), "leather": ((0.12, 0.1, 0.09), 0.55, 0.0), "webbing": ((0.16, 0.14, 0.13), 0.8, 0.0),
           "glove": ((0.34, 0.05, 0.04), 0.55, 0.0), "scarf": ((0.5, 0.06, 0.04), 0.85, 0.0), "cloth": ((0.3, 0.26, 0.2), 0.85, 0.0), "suit": ((0.3, 0.26, 0.2), 0.8, 0.0), "rubber": ((0.06, 0.06, 0.07), 0.6, 0.0), "ribbed": ((0.35, 0.3, 0.29), 0.7, 0.0),
           "robe": ((0.36, 0.17, 0.11), 0.85, 0.0), "lapel": ((0.62, 0.3, 0.1), 0.8, 0.0), "shirt": ((0.3, 0.27, 0.17), 0.85, 0.0), "trousers": ((0.55, 0.44, 0.27), 0.85, 0.0), "boot": ((0.22, 0.12, 0.09), 0.5, 0.0),
           "sole": ((0.07, 0.06, 0.055), 0.7, 0.0), "neckcloth": ((0.76, 0.775, 0.785), 0.85, 0.0), "belt": ((0.09, 0.075, 0.07), 0.55, 0.0), "cord": ((0.42, 0.28, 0.28), 0.8, 0.0), "iron": ((0.25, 0.25, 0.26), 0.45, 1.0), "tin": ((0.5, 0.45, 0.33), 0.5, 0.0),
           "vest": ((0.62, 0.32, 0.12), 0.7, 0.0), "legs": ((0.68, 0.42, 0.16), 0.75, 0.0), "pocket": ((0.5, 0.24, 0.09), 0.6, 0.0), "pouch": ((0.36, 0.16, 0.11), 0.45, 0.0), "cuff": ((0.55, 0.27, 0.1), 0.6, 0.0), "yoke": ((0.33, 0.12, 0.1), 0.5, 0.0), "yoke_edge": ((0.09, 0.07, 0.07), 0.55, 0.0), "wrap": ((0.42, 0.36, 0.2), 0.85, 0.0), "strap": ((0.1, 0.075, 0.06), 0.55, 0.0)}


def look(m: dict, side: str, path, views=None) -> None:
    from render import Mesh, renderer, sheet

    r = renderer()
    draw = []
    names = list(m["material"])
    for k in np.unique(m["part"]):
        f = m["f"][m["part"] == k]
        colour, rough, metal = COLOURS.get(names[k] if k >= 0 else "suit", COLOURS["cloth"])
        c = np.tile(np.array(colour, "f4"), (len(m["v"]), 1))
        if k < 0:
            for z in np.unique(m["zone"][m["zone"] >= 0]):
                c[m["zone"] == z] = COLOURS.get(names[z], COLOURS["cloth"])[0]
        used, new = np.unique(f, return_inverse=True)
        draw.append(Mesh(m["v"][used], new.reshape(-1, 3), colour=c[used], rough=rough, metal=metal))
    skin = onto_body.skin(side)
    top = skin.v[:, 1] > 1.45
    hands = np.abs(skin.v[:, 0]) > (0.60 if "glove_l" not in names else 9)
    draw.append(Mesh(skin.v, skin.f[(top | hands)[skin.f].all(1)], colour=(0.62, 0.45, 0.36), rough=0.55))
    views = views or [[(0, 0, (0, 0.92, 0), 1.9), (40, 8, (0, 0.92, 0), 1.9), (180, 0, (0, 0.92, 0), 1.9)], [(20, 8, (0, 1.3, 0), 0.8), (75, 10, (0, 1.25, 0), 0.8), (200, 8, (0, 1.3, 0), 0.8)],
                      [(20, 5, (0, 0.45, 0), 0.9), (75, 5, (0, 0.45, 0), 0.9), (200, 5, (0, 0.45, 0), 0.9)]]
    sheet([[r.look(draw, *v, size=(860, 860)) for v in row] for row in views], path)


if __name__ == "__main__":
    name = sys.argv[1]
    o = pt.load(name)
    m = build(name)
    save(BUILD / name / "parts.npz", **m)
    look(m, o["side"], sys.argv[2] if len(sys.argv) > 2 else BUILD / name / "parts.png")
