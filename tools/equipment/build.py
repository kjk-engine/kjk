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


def out_of_skin(v, f, skin, want, reach: float = 0.03, rounds: int = 4):
    """Lifts a surface smoothly until it lies at least `want` metres outside the skin."""
    surf = core.B.Surface(skin.v, skin.f, 16)
    n = core.normals(v, f)
    lap = core.edge_laplacian(v, f)
    long = float(np.median(np.linalg.norm(v[f[:, 0]] - v[f[:, 1]], axis=1)))
    solve = solver(sp.eye(len(v)) + (reach / long) ** 2 / 6 * lap).solve
    x = v.copy()
    for _ in range(rounds):
        now = core.normals(x, f)
        _, tri, _, d = surf.closest(x, now, 0.2)
        # Skin that faces another way belongs to another limb, for example the other thigh.
        need = np.where((surf.fn[tri] * now).sum(1) > 0.2, np.clip(want - d, 0, 0.04), 0)
        if need.max() < 3e-4:
            break
        # Smoothing lowers the peaks, so the lift is made larger until it reaches them again.
        up = need.copy()
        for _ in range(12):
            s = np.maximum(solve(up), 0)
            up += np.maximum(need - s, 0)
        x = x + np.minimum(s, 0.03)[:, None] * n
    return x


def unfold(v, f, skin, want: float, rounds: int = 8):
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
        x = np.where((near < 0.045)[:, None], out_of_skin(x, f, skin, np.full(len(x), want), 0.02, 3), x)
    if before > 0:
        say(f"  {before} folded triangles of the soft surface were smoothed, and {int(bad.sum())} are left")
    return x


def calm(v, f, high, reach: float, hold, most: float = 0.006):
    """Takes the bumps out of a zone. `hold` is large where the old values stay.

    A round form can swing far out where the surface is steep at the edge of the zone. So it stays within `most` metres of
    a skin that is stretched between the edges. Such a skin never rises above them.
    """
    long = float(np.median(np.linalg.norm(v[f[:, 0]] - v[f[:, 1]], axis=1)))
    tight = solver(sp.diags(hold) + (reach / long) ** 2 / 6 * core.edge_laplacian(v, f)).solve(hold * high)
    return tight + most * np.tanh((fine.fair(high[:, None], f, reach, hold, v)[:, 0] - tight) / most)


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


def lay_on_skin(x, f, skin, share, far):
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
        q, tri, part, _ = surf.closest(y[i])
        goal = q + far[i, None] * core.unit(np.einsum("pk,pki->pi", part, up[skin.f[tri]]))
        y[i] += share[i, None] * (goal - y[i])
    return y


def chart_edge(ch, s):
    """How far each point lies inside the area that a chart covers, in metres, with a smooth line at zero."""
    if getattr(ch, "edge", None) is None:
        ch.edge = 0.012 * (even(s.v, s.f, np.where(ch.on, 1.0, -1.0), 0.02) - 0.45)
    return ch.edge


def plate(part: pt.Part, ch, s, high, way, height, hidden=None):
    """One part as a mesh: its rounded outside and the wall at its edge.

    `s.v` is the plain form without any steps, `way` its direction outward, and `high` how far the original stands out from
    it at each point. `height` is where the inner side of the part begins. It is a number, or a function of places on `s.v`.
    `hidden` is 1 where a hard plate covers the part. A layer of clothing is drawn smoothly through there, so it does not bulge at
    the edge of the plate.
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
    v, f, (h, n, edge, free), _ = tidy(s.v, f, [high, way, chart_edge(ch, s), np.ones(len(s.v)) if hidden is None else 1 - 0.99 * hidden])
    long = 0.012 if part.p["hard"] else 0.009

    def most(q):
        d = np.abs(part.depth(ch, q))
        return np.clip(0.003 + 0.5 * np.maximum(d - 0.002, 0), 0.003, long)

    v, f, _, (h, n, edge, free), _ = fine.split(v, f, np.zeros((len(f), 3, 2)), [h, n, edge, free], most)
    n = core.unit(even(v, f, core.unit(n), 0.012))
    # The new points lie on flat triangles. This gives them the curve back.
    v = v + ((fine.fair(v, f, 0.022) - v) * n).sum(1)[:, None] * n
    d = part.depth(ch, v)
    edge = even(v, f, edge, 0.012)
    # Where the outline runs beyond the end of the chart, the part ends at a smooth line there.
    d = np.where(edge < 0.008, np.minimum(d, edge), d)
    # The form of a part comes only from the original inside its outline, so a step at its edge does not bend it.
    hold = np.where(d > 0, 0.05 + 0.95 * STEP(0.001, 0.008, d), 0.004 + 0.046 * STEP(-0.012, 0, d))
    x = v + fine.fair(h[:, None], f, max(p["fair"], 8) / 1000, hold * free, v) * n
    n = core.unit(even(v, f, core.normals(x, f), 0.012))
    v, f, (x, n), d = cut(v, f, [x, n], d)
    v, f, (x, n, d), _ = tidy(v, f[(d[f] >= 0).all(1) & (d[f] > 0).any(1)], [x, n, d])
    # Loose bits come from folds of the chart, or from another sheet below the part, such as the chest below an arm. A part that
    # lies on both sides of the body has two pieces of the same size.
    who = core.pieces(f, len(v))
    size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
    f = f[size[who[f[:, 0]]] > 0.6 * size.max()]
    v, f, (x, n, d), _ = tidy(v, f, [x, n, d])
    rim = layout.rim_of(f)
    # The cut has small steps from triangle to triangle. This makes the edge a clean line.
    x, v = along(rim, x, x, 0.0035), along(rim, x, v, 0.0035)
    n = core.unit(along(rim, x, n, 0.015))
    deep = to_line(x, x, rim)
    deep[rim.ravel()] = 0
    for level in (0.3 * r, r):
        if level > 4e-4 and deep.max() > level * 1.3:
            x, f, (v, n, deep), k = cut(x, f, [v, n, deep], deep - level, 1e-4)
            deep = k + level
    n = core.unit(n)
    t = np.clip(deep / max(r, 1e-5), 0, 1)
    up = lift + thick * (0.35 + 0.65 * np.sqrt(np.maximum(1 - (1 - t) ** 2, 0)))
    if bent:
        below = fine.fair(bent(v)[:, None], f, 0.004, None, x)
        up = up + below[:, 0]
    outer = x + n * up[:, None]
    # The wall goes down into the suit, so no gap shows between the two.
    foot = -0.003 if height == 0 else height - 0.003
    rim = layout.rim_of(f)
    ids, place = np.unique(rim, return_inverse=True)
    place = place.reshape(-1, 2) + len(outer)
    low = x[ids] + n[ids] * (foot if not bent else below[ids] + foot)
    wall = np.concatenate([np.stack([rim[:, 1], rim[:, 0], place[:, 0]], 1), np.stack([rim[:, 1], place[:, 0], place[:, 1]], 1)])
    vv, ff = [outer, low], [f, wall]
    face = np.r_[np.zeros(len(f), int), np.ones(len(wall), int)]
    src = [v, v[ids]]
    dd = [deep, np.full(len(ids), -1e-3)]
    if p.get("inside"):
        # The inner side of a part that stands away from the body, such as a shoulder plate seen from below.
        g = f[(deep[f] < p["inside"] / 1000).any(1)]
        k, new = np.unique(g, return_inverse=True)
        at = len(outer) + len(low)
        vv.append(x[k] + n[k] * lift)
        src.append(v[k])
        dd.append(np.full(len(k), -2e-3))
        ff.append(new.reshape(-1, 3)[:, ::-1] + at)
        face = np.r_[face, np.full(len(g), 2)]
    return {"v": np.concatenate(vv), "f": np.concatenate(ff), "source": np.concatenate(src), "deep": np.concatenate(dd), "face": face, "face_points": np.arange(len(outer))}


def build(name: str) -> dict:
    t0 = time.time()
    o = pt.load(name)
    if o.get("layers"):
        # Robes and other garments of cloth are made in layers. Their parts have the same form as the parts below.
        import cloth_layers

        return cloth_layers.make(name, o)
    side = o["side"]
    # The lid inside the neck and the hands are taken away. The hands get gloves of their own.
    s = plain(o)
    s.write(BUILD / name / "plain.npz")
    ch = charts.every(s, side)
    ps = pt.make(o, ch)
    skin = onto_body.skin(side)
    inside = np.full((len(ps), len(s.v)), -1.0)
    for k, p in enumerate(ps):
        c = pt.chart_of(p, ch)
        i = np.nonzero(c.on)[0]
        inside[k, i] = p.depth(c, s.v[i])
    solid = np.array([p.p["thick"] > 0 for p in ps])
    hard = np.array([p.p["hard"] for p in ps])
    cover = inside[solid].max(0)
    stiff = inside[hard].max(0) if hard.any() else np.full(len(s.v), -1.0)
    # Everything keeps a little room to the skin, and plates keep more, because the suit lies below them.
    want = 0.0035 + 0.0065 * STEP(-0.02, 0.0, stiff)
    x = out_of_skin(s.v0, s.f, skin, want)
    n = core.unit(even(s.v, s.f, core.normals(s.v, s.f), 0.02))
    high = ((x - s.v) * n).sum(1)
    for k, p in enumerate(ps):
        if p.p["thick"] <= 0 and p.p["fair"] > 0:
            w = STEP(0.0, 0.015, inside[k])
            high = calm(s.v, s.f, high, p.p["fair"] / 1000, 2e-3 + 1e2 * (1 - w))
    snug = lambda x, w, far: pull_to_skin(s.v, s.f, x, n, skin, w, far)  # noqa: E731
    for k, p in enumerate(ps):
        if "snug" in p.p and p.p["thick"] > 0:
            high = snug(high, STEP(-0.004, 0.02, inside[k]), p.p["snug"] / 1000)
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
        # A plate on the back of the hand lies on the glove, because the original hand is taken away.
        made.append((p, plate(p, *hands[p.sign], height) if p.limb == "hand" else plate(p, pt.chart_of(p, ch), s, over, n, height, STEP(-0.014, -0.004, stiff) if p.p.get("layer") else None)))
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
            cover, bare = (np.where(inside[k] > 0, np.minimum(c, 0.0), c) for c in (cover, bare))
    suit = s.v + fine.fair((high - SINK * STEP(-0.022, -0.004, cover))[:, None], s.f, 0.02, hold, s.v) * n
    suit = lay_on_skin(suit, s.f, skin, close, far)
    suit = unfold(out_of_skin(suit, s.f, skin, np.full(len(suit), 0.0025), 0.015, 3), s.f, skin, 0.0025)
    bones = main_bones(ps, s, inside)
    for k, (p, q) in enumerate(made):
        if p.p.get("layer"):
            made[k] = p, below_plates(q, made, ps, ch, side, hard, bones)
    # The hole below a plate is cut along a smooth line. Small holes stay closed, because they would only cost triangles.
    room = even(s.v, s.f, HIDE + np.minimum(slides(side, suit, n, inside, hard, bones), SLIDE) - bare, 0.006)
    # Inside a cuff the sleeve ends before the glove does, so that the two never lie on each other in sight.
    if o.get("sleeve"):
        for sign in (1, -1):
            c = ch["forearm", sign]
            arm = np.nonzero(c.own | (charts.parts_of(s, side) < 0) & (s.v[:, 0] * sign > 0))[0]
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
    out = {"v": np.concatenate([m["v"] for m in meshes]), "f": np.concatenate([m["f"] + a for m, a in zip(meshes, at)]), "source": np.concatenate([m["source"] for m in meshes]),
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


def top_of(p: pt.Part, ch: dict, tops: dict):
    """The outside of a part as a function of places on the plain form. It goes down at the rounded edge of the part."""
    c, thick, r = pt.chart_of(p, ch), (p.p["lift"] + p.p["thick"]) / 1000, max(p.p["round"] / 1000, 1e-4)
    low = tops[p.name] - thick

    def height(q):
        d = p.depth(c, q)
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
    room = HIDE + np.minimum(slides(side, q["v"], core.normals(q["v"], q["f"]), near.T, hard, bones), SLIDE) - near[:, [k for k in stiff if not ps[k].p.get("open")]].max(1)
    v, f, (src, deep, near), room = cut(q["v"], q["f"], [q["source"], q["deep"], near], even(q["v"], q["f"], room, 0.006), 4e-4)
    v, f, (src, deep, near), _ = tidy(v, f[~((room[f] <= 0).all(1) & (room[f] < 0).any(1))], [src, deep, near])
    # The wall at the edge is the part whose points lie below the outside.
    wall = (deep[f] < -1e-6).any(1)
    return {"v": v, "f": f, "source": src, "deep": deep, "face": wall.astype(int), "face_points": np.unique(f[~wall]), "by": stiff[near[:, stiff].argmax(1)], "deep_by": near[:, stiff].max(1)}


def main_bones(ps: list, s, inside) -> list:
    """The bone of each part. It is the one that carried the largest part of the original there. The two parts of a pair get
    the same bone, one on the left and one on the right."""
    import bind

    other = bind.mirrored(list(s.bones))
    share = {p.name: s.w[inside[k] > 0].sum(0) for k, p in enumerate(ps)}
    out = []
    for p in ps:
        w, twin = share[p.name], p.name[:-2] + {"_l": "_r", "_r": "_l"}.get(p.name[-2:], "")
        if twin != p.name and twin in share:
            w = w + share[twin][other]
        out.append(p.p.get("bone") or (f"{'l' if p.sign > 0 else 'r'}hand_g" if p.limb == "hand" else s.bones[int(w.argmax())]))
    return out


def slides(side: str, x, n, inside, hard, bones: list) -> np.ndarray:
    """How far the suit slides below the plate above it in the clips, in metres. `bind.py` uses the same rule for its weights."""
    import bind
    import clips

    out = np.zeros(len(x))
    if not hard.any():
        return out
    plates = np.nonzero(hard)[0]
    top = plates[inside[plates].argmax(0)]
    near = np.nonzero(inside[plates].max(0) > 0)[0]
    mot = clips.motion(side)
    own, move = list(mot.names), clips.moves(side, 3).astype(np.float32)                           # frames x bones x 3 x 4
    w = bind.body_weights(side, x[near], n[near])[0]
    main = np.array([own.index(b) if b in own else 0 for b in bones])[top[near]]
    one = np.zeros_like(w)
    one[np.arange(len(near)), main] = 1
    agree = STEP(*bind.AGREE, 1 - np.abs(w - one).sum(1) / 2)[:, None]
    w = agree * one + (1 - agree) * w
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
    return out


def lips(v, rim, most: float = 0.012):
    """The points of a hole that belong together when the hole is only a slit, as pairs. `most` is the widest gap of a slit."""
    nxt = {int(a): int(b) for a, b in rim}
    p = [int(rim[0, 0])]
    while nxt[p[-1]] != p[0] and len(p) <= len(rim):
        p.append(nxt[p[-1]])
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


def unglue(v, f):
    """Separates sheets that the original has glued together along a line, such as the arm and the chest in an armpit.

    Three triangles meet at such a line, and the rim of a hole then ends there instead of going around. The two triangles
    that go on most evenly stay together. The third one gets points of its own. Only lines at which the rim of a hole ends
    are changed. The result is the triangles and the old point of each new point.
    """
    old, rim = np.arange(len(v)), layout.rim_of(f)
    ends = np.bincount(rim[:, 0], minlength=len(v)) != np.bincount(rim[:, 1], minlength=len(v))
    ends &= (np.abs(v[:, 0]) < 0.45) & (v[:, 1] > 0.5) & (v[:, 1] < 1.48)
    if not ends.any():
        return f, old
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    t = np.tile(np.arange(len(f)), 3)
    side, back, many = np.unique(np.sort(e, 1), axis=0, return_inverse=True, return_counts=True)
    back = back.ravel()
    order, start = np.argsort(back, kind="stable"), np.r_[0, np.cumsum(many)]
    three = np.nonzero(many > 2)[0]
    _, line = cg.connected_components(sp.coo_matrix((np.ones(len(three)), side[three].T), (len(v), len(v))), directed=False)
    three = three[np.isin(line[side[three, 0]], line[ends])]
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
    say(f"  separated two sheets that were glued together along {len(three)} sides")
    return f, old


def close_holes(s, most: float = 0.55):
    """Closes the holes that the original has where nobody looked, such as in the armpits. The neck, the hands and the legs stay open."""
    whole, old = unglue(s.v, s.f)
    v, v0, f, w = s.v[old], s.v0[old], whole, s.w[old]
    for l in layout.loops(whole):
        rim = layout.rim_of(whole)
        rim = rim[np.isin(rim[:, 0], l)]
        long = np.linalg.norm(v[rim[:, 0]] - v[rim[:, 1]], axis=1).sum()
        m = v[l].mean(0)
        if long > most or abs(m[0]) > 0.45 or m[1] < 0.5 or m[1] > 1.48:
            continue
        same = lips(v, rim)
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


def surface(o: dict):
    """The original of an outfit, ready for its parts: without holes, and open at the neck and at the wrists."""
    s = fine.load(o["game"], o["model"], o["side"])
    if not o.get("loose", True):
        size = np.bincount(s.piece[s.f[:, 0]])
        v, f, (v0, w), _ = tidy(s.v, s.f[s.piece[s.f[:, 0]] == size.argmax()], [s.v0, s.w])
        say(f"  left out {np.count_nonzero(size) - 1} loose pieces of the original")
        s = fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), w, s.bones)
    s = close_holes(s)
    if "mirror" in o:
        s = same_halves(s, {"left": 1, "right": -1}[o["mirror"]])
    return open_neck(s, o, o["side"])


def plain(o: dict, name: str = ""):
    """The surface without the steps of the original. The charts lie on it, and `v0` keeps the original form on our body.

    `build` writes it down, so with the `name` of an outfit that is built it only has to be read."""
    path = BUILD / name / "plain.npz"
    if name and path.is_file():
        with np.load(path) as z:
            return fine.Surface(**{k: [str(b) for b in z[k]] if k == "bones" else z[k] for k in z.files})
    s = surface(o)
    return fine.Surface(s.v, fine.fair(s.v, s.f, PLAIN), s.f, s.uv, s.old, s.piece, s.w, s.bones)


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
           "sole": ((0.07, 0.06, 0.055), 0.7, 0.0), "belt": ((0.09, 0.075, 0.07), 0.55, 0.0), "cord": ((0.42, 0.28, 0.28), 0.8, 0.0), "iron": ((0.25, 0.25, 0.26), 0.45, 1.0), "tin": ((0.5, 0.45, 0.33), 0.5, 0.0),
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
