"""Lays the suit of an armor in folds with the cloth simulation of `drape.py`.

    python suit_folds.py h_m [picture.png]

A suit is cut for a body that moves. So there is more cloth than the standing body needs at the elbows, the armpits, the waist, the
crotch and the knees. Belts, straps and plates hold the cloth. Gravity and the stiffness of the cloth decide where the folds lie, so
every fold starts at a place that pulls or presses.

The result is build/<name>/folds.npz: places on the plain form of `build.py`, and how far the cloth stands out from the smooth suit
there. `materials.py` puts it into the height of the suit. The outfit file can change the amount with "suit_folds": {"loose": 1.7,
"shake": 6.0, "bend": 6e-5, "off": false}. `loose` multiplies the additional length of the table MORE, and `shake` is the height of the soft
bumps in millimetres that the cloth has at the start.
With "inside": 4, cloth that lies 4 millimetres or more inside the skin of our body stays where it is.
With "soft": 22, places where the cloth folds over itself are evened out over 22 millimetres. A height cannot show such a fold. Without the
entry it becomes a hard edge, such as above the elbow of a wide sleeve.
With "tilt": 20, no fold stands steeper than about 20 degrees on the smooth suit. A steep side of a fold turns away from the light, so on
cloth that sits close it looks like a dark stripe. Steep folds become lower, and flat folds stay as they are. The angle counts for the usual
amount of folds in `materials.py`, which is 1.35.
`loose` and `tilt` can also have a number for each limb, such as "tilt": {"trunk": 12, "thigh": 20}. The names are those of the table MORE.
A limb without a number has the usual `loose` and no limit for the tilt.
"""
from __future__ import annotations

import sys
import time

import numpy as np
from scipy import sparse
from scipy.sparse.linalg import splu

import build
import charts
import drape
import fine
import layout
import onto_body
import parts as pt
from common import BUILD, core, save, say

STEP = core.smoothstep
SIZE = 0.0034            # the longest side of a triangle of the cloth, in metres
DEEP = 1.35              # the usual amount of the folds in `materials.cloth`
CALM = 0.045             # changes that are wider than this belong to the form of the suit and not to its folds, in metres

# How much longer the cloth is than the smooth suit: at each place (0 to 100) of a limb, along the limb and around it.
MORE = {
    "trunk": ((-10, .05, .02), (6, .07, .03), (16, .05, .02), (28, .035, .02), (37, .02, .02), (43, .10, .035), (55, .065, .03), (72, .045, .025), (84, .06, .035), (96, .05, .03), (110, .03, .01)),
    "upperarm": ((-30, .06, .03), (0, .075, .04), (18, .06, .035), (45, .045, .03), (72, .07, .03), (90, .11, .035), (110, .12, .035)),
    "forearm": ((-15, .12, .035), (0, .12, .035), (15, .09, .03), (40, .05, .02), (75, .05, .02), (100, .06, .02)),
    "thigh": ((-25, .05, .025), (0, .07, .03), (20, .05, .025), (55, .035, .02), (80, .07, .03), (100, .10, .035)),
    "shin": ((-15, .10, .035), (5, .09, .03), (25, .05, .025), (60, .035, .02), (90, .07, .03), (110, .08, .03)),
    "foot": ((0, 0, 0), (100, 0, 0)),
}


def limbs(s, side: str, x):
    """For places on the plain form: the direction of the limb there, how much longer the cloth is along it and around it, and the number of the limb."""
    ch, own = charts.every(s, side), charts.parts_of(s, side)
    near = core.B.cKDTree(s.v).query(x, workers=8)[1]
    way, more = np.tile([0.0, 1.0, 0.0], (len(x), 1)), np.full((len(x), 2), 0.02)
    count = len(charts.LIMBS)
    for k, limb in enumerate(charts.LIMBS):
        for sign in (1,) if limb == "trunk" else (1, -1):
            i = np.nonzero(own[near] == k + (count if sign < 0 else 0))[0]
            if not len(i):
                continue
            t = np.asarray(ch[limb, sign].place(x[i])[1], float)
            table = np.array(MORE[limb], float)
            more[i] = np.c_[np.interp(t, table[:, 0], table[:, 1]), np.interp(t, table[:, 0], table[:, 2])]
            d = x[i] - x[i].mean(0)
            way[i] = core.unit((d * (t - t.mean())[:, None]).sum(0)[None])[0]
    return way, more, np.where(own[near] < 0, -1, own[near] % count)


def by_limb(given, usual: float, limb) -> np.ndarray:
    """A number of the outfit file for each point: one number for the whole suit, or one for each limb by its name."""
    if not isinstance(given, dict):
        return np.full(len(limb), float(given))
    table = np.array([given.get(k, usual) for k in charts.LIMBS] + [usual], float)
    return table[limb]


def unfold(x, y, f, high, far: float):
    """The heights `high` of the folds, evened out over `far` metres where the cloth `y` stands steeply on the plain form `x` or turns over."""
    a, b = (np.cross(q[f[:, 1]] - q[f[:, 0]], q[f[:, 2]] - q[f[:, 0]]) for q in (x, y))
    steep = (a * b).sum(1) < 0.35 * np.linalg.norm(a, axis=1) * np.linalg.norm(b, axis=1)
    near = np.zeros(len(x))
    near[f[steep].ravel()] = 1.0
    near = core.smoothstep(0, 1, np.clip(4 * build.even(x, f, near, 0.65 * far), 0, 1))
    soft = high + near * (build.even(x, f, high, far) - high)
    return soft + near * (build.even(x, f, soft, 0.25 * far) - soft)


def flatter(x, f, high, most, wide: float = 0.05):
    """The heights `high` of the folds with no slope above `most` (one number for each point, metres for each metre).

    Every triangle gets a slope of at most this size, and then the heights are found that fit these slopes best. A few rounds are needed,
    because the slopes around a point must fit together. The heights stay near the old ones over more than `wide` metres."""
    p, q, r = (x[f[:, k]] for k in range(3))
    n = np.cross(q - p, r - p)
    two = np.maximum(np.linalg.norm(n, axis=1), 1e-12)
    slope = [np.cross(n / two[:, None], e) / two[:, None] for e in (r - q, p - r, q - p)]
    row = np.tile(np.arange(3 * len(f)), 3)
    g = sparse.csr_matrix((np.concatenate([a.ravel() for a in slope]), (row, np.concatenate([np.repeat(f[:, k], 3) for k in range(3)]))), shape=(3 * len(f), len(x)))
    area = sparse.diags(np.repeat(0.5 * two, 3))
    stay = (np.bincount(f.ravel(), np.repeat(two / 6, 3), len(x)) + 1e-12) / wide**2
    solve = splu((g.T @ area @ g + sparse.diags(stay)).tocsc())
    top = 0.9 * most[f].min(1)
    for _ in range(4):
        now = (g @ high).reshape(-1, 3)
        now *= np.minimum(1, top / np.maximum(np.linalg.norm(now, axis=1), 1e-9))[:, None]
        high = solve.solve(g.T @ (area @ now.ravel()) + stay * high)
    return high


def make(name: str) -> dict:
    t0 = time.time()
    o = pt.load(name)
    p = o.get("suit_folds", {})
    out = BUILD / name / "folds.npz"
    if o.get("layers") or p.get("off"):
        out.unlink(missing_ok=True)
        return {}
    side = o["side"]
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("v", "f", "part", "source", "cover", "zone", "names", "material")}
    s, skin = build.plain(o, name), onto_body.skin(side)
    kinds = [str(k) for k in m["material"]]
    # Zones of another material, such as ribbed elbows, are stretchy, so they stay smooth. `upper_suit` and `pants` are cloth like the suit.
    tight = np.array([m["zone"][i] >= 0 and kinds[m["zone"][i]] not in ("suit", "upper_suit", "pants", "cloth") for i in range(len(m["v"]))], float)
    v, f, (src, cover, tight), _ = build.tidy(m["v"], m["f"][m["part"] == -1], [m["source"], m["cover"], tight])
    v, f, _, (src, cover, tight), _ = fine.split(v, f, np.zeros((len(f), 3, 2)), [src, cover, tight], SIZE)
    x = fine.fair(v, f, 0.012)
    way, more, limb = limbs(s, side, src)
    loose = p.get("loose", 1.7)
    if isinstance(loose, dict):
        more, loose = more * by_limb(loose, 1.7, limb)[:, None], 1.0
    more = np.maximum(build.even(x, f, more, 0.03), 0) * loose * (1 - tight)[:, None]
    # A plate, a belt or a strap presses on the cloth from its edge on. Near the edge the cloth can still move a little.
    held = np.maximum(STEP(0.001, 0.008, cover), 0.25 * tight)
    held[np.unique(layout.rim_of(f))] = 1.0
    if "inside" in p:
        # The lid of a hole in the original can lie deep inside our body. The body would push it out through the cloth that one sees.
        held = np.maximum(held, STEP(0.0, p["inside"] / 1000, -core.B.Surface(skin.v, skin.f, 16).closest(x)[3]))
    body = drape.Solid(skin.v, skin.f, wall=0.0026, grid=0.005)
    c = drape.Cloth(x, f, held, way, more, bend=p.get("bend", 6e-5), flat=0.75, mass=0.32)
    got = c.settle([body], seconds=p.get("seconds", 1.3), steps=1300, damp=4.0, pull=45.0, shake=p.get("shake", 6.0) / 1000, seed=p.get("seed", 5), gravity=(0, -0.45 * drape.GRAVITY, 0))
    y = c.points()
    n = core.unit(build.even(x, f, core.normals(x, f), 0.01))
    high = ((y - x) * n).sum(1)
    # What is wide belongs to the form of the suit. The folds keep their crests.
    high = high - build.even(x, f, high, CALM)
    if "soft" in p:
        high = unfold(x, y, f, high, p["soft"] / 1000)
    if "tilt" in p:
        most = build.even(x, f, by_limb(p["tilt"], 60, limb), 0.02)
        high = flatter(x, f, high, np.tan(np.radians(most)) / DEEP)
    # At such a lid, the plain form is pressed together, so there the paint finds the folds by their place on our body.
    place = {"place": x.astype(np.float32)} if "inside" in p else {}
    save(out, at=src.astype(np.float32), n=n.astype(np.float32), high=high.astype(np.float32), **place)
    save(BUILD / name / "folds_mesh.npz", x=x, y=y, f=f, held=held)
    say(f"{name}: folds with {len(f)} triangles, " + ", ".join(f"{k} {q:.3f}" for k, q in got.items()) + f", folds from {1000 * np.quantile(high, 0.02):.1f} to {1000 * np.quantile(high, 0.98):.1f} mm, {time.time() - t0:.0f} s")
    return got


def show(name: str, path) -> None:
    """A picture of the folded suit with light from the side."""
    from render import Mesh, renderer, sheet

    with np.load(BUILD / name / "folds_mesh.npz") as z:
        x, y, f = z["x"], z["y"], z["f"]
    r = renderer()
    a = Mesh(y, f, core.normals(y, f), None, (0.42, 0.34, 0.24), rough=0.85)
    up = 0.06 if name[-1] == "m" else 0
    views = [(25, 5, 0, 1.15 + up, 0, 0.75), (180, 5, 0, 1.15 + up, 0, 0.75), (80, 5, 0, 1.15 + up, 0, 0.75), (25, 0, 0, 0.55, 0, 1.1), (200, 0, 0, 0.55, 0, 1.1)]
    sheet([[r.look([a], q[0], q[1], tuple(q[2:5]), q[5], (900, 900)) for q in views]], path)


if __name__ == "__main__":
    make(sys.argv[1])
    if len(sys.argv) > 2:
        show(sys.argv[1], sys.argv[2])
