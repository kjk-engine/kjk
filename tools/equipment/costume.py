"""Makes a garment of separate pieces that are worn over the underwear, such as the dancer's outfit L of KOTOR 2.

    python costume.py build l_f               makes all parts of the garment, as `build.py` does
    python costume.py bind l_f                ties them to the body, as `bind.py` does
    python costume.py guide l_f               writes the guides of the hanging panels, as `guides.py` does for a robe
    python costume.py game <mod> l_f          writes the files of the game, as `to_game.py` does

`rebuild.py` starts this program for an outfit file with the field `costume`. Such a garment has no suit below its parts, and its original is a
painted body, so nothing of it can be taken over as a form. All pieces lie on one smooth surface around our own body with its underwear.
The body keeps its underwear, and `to_game.py` leaves out only the skin and the underwear that a piece always covers.

The outfit file names its hanging panels in `no_cover`, such as "no_cover": ["skirt"]. The skin behind them then stays in the game, because one looks
behind a narrow piece of cloth that swings (`check.py`). Never name a piece there that lies on the body, such as a top, a belt or a strap.

The field `costume` has these keys. Lengths are in millimetres, angles in degrees with 0 in front, and the other numbers are places on the charts.

    room       how far the smooth surface lies above the skin
    bridge     places on the trunk where the surface goes straight over a hollow, such as between the breasts: angle, height, and the radius
    boots      the boots, as in the layers of `cloth_layers.py`. Here `top` is the upper edge as a line over the angle on the chart of the
               shin, and `trim` is the width and the thickness of a band along this edge
    panels     pieces of cloth that hang down in front or behind: name (it begins with `skirt`), side ("front" or "back"), top and hem in centimetres
               above the floor, half (half of the width as rows of height in centimetres and millimetres), thick, room (the distance to the body),
               folds (their height at the hem), seam (the width and the height of a hem of double cloth), legs (how much the hem follows the
               thighs) and guide (columns, rows, top in centimetres, ease, soft)

Most parts are drawn on the charts as `parts.py` describes. A part with one of these words in `form` is made here:

    neck       a cloth around the neck (`cloth_layers.neck_cloth`)
    cord       a round cord or a flat band along a path on the surface. `path` holds places as chart, angle and number. `width` and `thick` are its size.
               With "loop": true the path is one half of a line around the body, and the other half is its mirror image. `cross` is a place on
               the path and a height in millimetres, for the right one of two cords that cross each other
    domes      studs and rivets. `at` holds an angle, a height, the width and the height of each one, and a fifth number for its length upward
    beads      strings of beads around the hip: `strings` holds the start and the end of each string as angle and centimetres above the floor, and how
               many centimetres it sags. `bead` is the size of a bead, `pitch` the distance between two, and `neck` the width between them
"""
from __future__ import annotations

import sys
import time
from pathlib import Path

import numpy as np
import scipy.sparse as sp
from scipy import interpolate, ndimage

import bind
import build
import charts
import cloth_layers as cl
import coat
import drape
import fine
import gown
import guides
import layout
import onto_body
import parts as pt
import sheets as sh
from common import BUILD, GENDER, core, save, say, solver

HERE = Path(__file__).resolve().parent
STEP = core.smoothstep


# ------------------------------------------------ the surface that everything lies on


def space(v, f, box, grid: float) -> np.ndarray:
    """The distance to a closed surface at each place of a grid, negative inside. `drape.Solid` gives the same with a graphics card."""
    lo, hi = np.array(box, float)
    size = np.ceil((hi - lo) / grid).astype(int) + 1
    q, n = drape.dense(v, f, 0.7 * grid)
    ok = ((q > lo - 0.03) & (q < hi + 0.03)).all(1)
    q, n = q[ok], n[ok]
    cell = np.round((q - lo) / grid).astype(int)
    cell = cell[((cell >= 0) & (cell < size)).all(1)]
    shell = np.zeros(size, bool)
    shell[tuple(cell.T)] = True
    near = ndimage.distance_transform_edt(~shell).astype(np.float32) * grid
    i = np.nonzero(near < 3 * grid)
    p = np.stack(i, 1) * grid + lo
    d, k = core.B.cKDTree(q).query(p, k=4, workers=4)
    w = 1 / (d + 0.15 * grid) ** 2
    s = (((p[:, None] - q[k]) * n[k]).sum(2) * w).sum(1) / w.sum(1)
    # Each piece of the empty space lies inside or outside, and the places beside the surface tell which.
    who, count = ndimage.label(~shell)
    inside = np.bincount(who[i], np.where(s < 0, 1.0, -1.0), count + 1) > 0
    inside[0] = False
    far = np.where(inside[who], -near, near)
    t = np.clip(d[:, 0] / grid - 1, 0, 1)
    far[i] = (1 - t) * s + t * np.where(s < 0, -1, 1) * d[:, 0]
    return far


def zero(far, box, grid: float, soft: float):
    """The surface where a grid of distances is zero."""
    from skimage.measure import marching_cubes

    x, f, _, _ = marching_cubes(ndimage.gaussian_filter(far, soft / grid), 0.0)
    x = x * grid + np.array(box[0], float)
    n = np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]])
    return x, f[:, :: 1 if ((x[f].mean(1) - x.mean(0)) * n).sum() > 0 else -1].astype(int)


class Body(cl.Work):
    """What the pieces share: our body with its underwear, and one smooth surface around both. The original has no part in it."""

    BOX = np.array([[-0.78, -0.02, -0.24], [0.78, 1.56, 0.26]])          # with the arms, because the charts want all limbs

    def __init__(self, o: dict) -> None:
        import motion as mo
        from underwear import underwear

        p = o["costume"]
        self.o, self.side, self.p = o, o["side"], p
        self.skin = onto_body.skin(self.side)
        self.surf = core.B.Surface(self.skin.v, self.skin.f, 16)
        self.bones = list(mo.motion(GENDER[self.side]).names)
        room, under = p.get("room", 2.5) / 1000, underwear(GENDER[self.side])
        x, f = self.form(self.BOX, room, soft=0.004, own=True)
        x, f, _ = sh.biggest(*sh.evenly(x, f, 0.0065, 3), [], 0.5)
        x = fine.fair(x, f, 0.006)
        x = self.out(x, f, 0.6 * room, 0.015)
        self.x, self.f = cl.above(x, f, under.v, under.f, 0.0012, 0.012), f
        for u, t, r in p.get("bridge", []):
            self.x = self.bridged(self.x, u, t, r / 1000)
        self.settle(self.x)

    def form(self, box, room, grid: float = 0.005, soft: float = 0.003, own: bool = False, span=None):
        """`cloth_layers.Work.form` for a surface that comes from our body alone."""
        return zero(space(self.skin.v, self.skin.f, box, grid) - room, box, grid, soft)

    def bridged(self, x, u: float, t: float, r: float):
        """The surface goes straight over a hollow around a place on the trunk."""
        c = charts.every(self.surface(x), self.side)["trunk", 1]
        far = np.linalg.norm(c.metres(c.u * np.sign(x[:, 0] + 1e-9), c.t) - c.metres(u, t), axis=1)
        share = (1 - STEP(0.6 * r, r, far)) * (c.on & (np.abs(x[:, 0]) < 0.2))
        for _ in range(3):
            n = core.normals(x, self.f)
            up = ((fine.fair(x, self.f, 0.8 * r) - x) * n).sum(1)
            x = x + (share * np.maximum(up, 0))[:, None] * n
        return x

    def surface(self, x) -> fine.Surface:
        """The surface in the form that the charts and `cloth_layers.hard_ware` want."""
        f = self.f
        if not hasattr(self, "share"):
            self.share = bind.body_weights(self.side, x, core.normals(x, f))[0]
        return fine.Surface(x, fine.fair(x, f, build.PLAIN), f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(x)), self.share, self.bones)

    def settle(self, x) -> None:
        """Takes `x` as the surface that the next pieces lie on."""
        self.x, self.s = x, self.surface(x)
        self.ch = charts.every(self.s, self.side)
        self.n = core.unit(build.even(x, self.f, core.normals(x, self.f), 0.006))
        self.top = core.B.Surface(x, self.f, 16)

    def place(self, limb: str, u: float, t: float, sign: int = 1):
        """The point of the surface at a place of a chart."""
        c = self.ch[limb, sign]
        turn = 2 * np.pi * c.radius
        i = np.nonzero(c.on)[0]
        q = c.metres(c.u[i] - u, c.t[i] - t)
        q[:, 0] = (q[:, 0] + turn / 2) % turn - turn / 2
        d = np.linalg.norm(q, axis=1)
        k = np.argpartition(d, 6)[:6]
        w = 1 / (d[k] + 5e-4) ** 2
        return (self.x[i[k]] * w[:, None]).sum(0) / w.sum()

    def down(self, x, way):
        """The nearest places of the surface, and the direction outward there. `way` is about that direction."""
        _, tri, share, _ = self.top.closest(x, way, 0.05)
        g = self.f[tri]
        return np.einsum("pk,pki->pi", share, self.x[g]), core.unit(np.einsum("pk,pki->pi", share, self.n[g]))

    def outer(self, angle, y):
        """The outermost places of the surface at angles around the body and at heights."""
        import trimesh

        way = np.stack([np.sin(np.radians(angle)), np.zeros(len(y)), np.cos(np.radians(angle))], 1)
        start = np.stack([np.zeros(len(y)), y, np.zeros(len(y))], 1) + 0.5 * way
        hit, ray, _ = trimesh.Trimesh(self.x, self.f, process=False).ray.intersects_location(start, -way, multiple_hits=True)
        far = np.full(len(y), np.inf)
        np.minimum.at(far, ray, np.linalg.norm(hit - start[ray], axis=1))
        if not np.isfinite(far).all():
            raise SystemExit("A string of beads leaves the body.")
        return self.down(start - far[:, None] * way, way)


# ------------------------------------------------ boots


class Shoe(cl.Boots):
    """`cloth_layers.Boots` with an upper edge that runs up and down. The form is the boot of the original around our foot."""

    def __init__(self, w: Body, p: dict, size: float = 0.005) -> None:
        self.w, self.p = w, p
        side, j, grid = w.side, cl.joints(w.side), 0.004
        room, chart = np.array(p["room"], float), w.ch["shin", 1]
        box = np.array([[0.03, 0.0008, -0.22], [0.36, j["shin_l"][1] - 0.06, 0.24]])
        give = lambda q: np.interp(cl.limb(side, "leg", q, 1)[0], *room.T) / 1000  # noqa: E731
        far = space(w.skin.v, w.skin.f, box, grid)
        at = np.stack(np.nonzero(np.abs(far) < 0.04), 1)
        far[tuple(at.T)] -= give(at * grid + box[0])
        s = cl.centred(fine.load(w.o["game"], w.o["model"], side), side)
        # Only the largest piece is the body with its boots. The panels hang far above.
        f = s.f[s.piece[s.f[:, 0]] == np.bincount(s.piece[s.f[:, 0]]).argmax()]
        x, f = zero(np.minimum(far, space(s.v, f, box, grid) + p.get("in", 0) / 1000), box, grid, 0.004)
        x, f = sh.evenly(x, f, size, 4)
        shaft = STEP(0.10, 0.18, x[:, 1])[:, None]
        x = (1 - shaft) * fine.fair(x, f, 0.013) + shaft * fine.fair(x, f, 0.030)
        self.edge = lambda q: self.below_edge(chart, q)
        x, f, _, _ = sh.cut(x, f, [], np.clip(np.minimum(self.edge(x), x[:, 1] - 0.0035), -0.05, 0.05), size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x = build.along(layout.rim_of(f), x, x, 0.006)
        x, f = sh.evenly(w.out(x, f, 0.0025, 0.015), f, size, 3)
        self.v, self.f, _ = sh.finer(x, f, [])

    def below_edge(self, chart, x):
        """How far places lie below the upper edge, in metres along the shin."""
        u, t = chart.place(x)
        return (t - cl.line(self.p["top"], u)) / 100 * chart.length

    def sole(self, size: float = 0.005) -> dict:
        """The sole of `cloth_layers.Boots`. Its arch lies 2 mm above the floor there, and our foot would come through it, so it lies lower."""
        m = super().sole(size)
        under = (core.normals(m["v"], m["f"])[:, 1] < -0.5) & (m["v"][:, 1] < 0.004)
        m["v"][under, 1] = np.minimum(m["v"][under, 1], -0.0008)
        return m

    def band(self, x):
        """The trim along the upper edge, cut from the leather below it."""
        wide, thick = (k / 1000 for k in self.p["trim"])
        d = self.edge(x)
        n = core.normals(x, self.f)
        v, f, (n,), _ = sh.cut(x, self.f, [n], np.clip(wide - d, -0.03, 0.03), 0.002, 1)
        v, f, (n,) = sh.biggest(v, f, [n], 0.3)
        v = build.along(layout.rim_of(f), v, v, 0.004)
        up = self.p["thick"] / 2000 + 0.0002
        m = sh.thicken(v + core.unit(n) * up, f, thick, 0.45 * thick, inside=np.zeros(len(v), bool), n=core.unit(n), body=0.0)
        return m


# ------------------------------------------------ hanging panels


class Panel:
    """A piece of cloth that hangs down from the belt in front of the body or behind it. It lies on the body down to the place that stands
    out farthest and hangs straight down from there."""

    def __init__(self, w: Body, p: dict, size: float = 0.0045) -> None:
        self.p = p
        self.sign = 1 if p["side"] == "front" else -1
        self.top, self.hem = p["top"] / 100, p["hem"] / 100
        half = np.array(sorted(p["half"]), float) / [100, 1000]
        self.half = lambda y: np.interp(y, *half.T)
        step = 0.005
        self.gx, self.gy = np.arange(-0.15, 0.1501, step), np.arange(self.top + 0.03, self.hem - 0.02, -step)
        x = w.x[(np.abs(w.x[:, 0]) < 0.17) & (w.x[:, 1] < self.top + 0.04) & (w.x[:, 1] > self.hem - 0.04)]
        far = np.full((len(self.gx), len(self.gy)), -9.0)
        i, k = np.round((x[:, 0] - self.gx[0]) / step).astype(int), np.round((self.gy[0] - x[:, 1]) / step).astype(int)
        ok = (i >= 0) & (i < len(self.gx)) & (k >= 0) & (k < len(self.gy))
        np.maximum.at(far, (i[ok], k[ok]), self.sign * x[ok, 2])
        far = ndimage.maximum_filter(far, 3)
        # The cloth spans the hollow between the legs, and it does not swing back below a place that stands out.
        far = np.stack([gown.hull(self.gx, r) for r in far.T], 1)
        far = np.maximum.accumulate(far, 1)
        smooth = ndimage.gaussian_filter(far, (3, 4), mode="nearest")
        smooth += np.maximum(ndimage.gaussian_filter(np.maximum(far - smooth, 0), 1.5, mode="nearest"), 0)
        self.far = np.maximum.accumulate(smooth, 1) + p.get("room", 3) / 1000 + p["thick"] / 2000

    def folds(self, x, y):
        """Soft folds that begin below the belt and get deeper toward the hem."""
        deep, down = self.p.get("folds", 4) / 1000, STEP(0.03, 1.0, (self.top - y) / (self.top - self.hem))
        rng = np.random.default_rng(self.p.get("seed", 2))
        a, b, c = rng.uniform(0, 6.28, 3)
        q = x / 0.1
        wave = 0.55 * np.sin(7.4 * q + a + 0.5 * np.sin(9 * y)) + 0.3 * np.sin(12.6 * q + b) + 0.25 * np.sin(3.1 * q + c)
        return deep * down * wave

    def depth(self, x, y):
        q = [(x - self.gx[0]) / 0.005, (self.gy[0] - y) / 0.005]
        return self.sign * (ndimage.map_coordinates(self.far, q, order=1, mode="nearest") + np.maximum(self.folds(x, y) + 0.3 * self.p.get("folds", 4) / 1000, -0.001))

    def under(self, x, low: float, room: float):
        """The surface `x` straight out to `room` metres in front of the cloth, from its upper end down to the height `low`, for the things that lie on it.

        The points keep their height. A lift along the directions outward pushed them together where the surface turns, and a buckle there got dents."""
        side, y = np.abs(x[:, 0]), x[:, 1]
        share = STEP(low - 0.03, low, y) * (1 - STEP(self.top, self.top + 0.03, y)) * (1 - STEP(0.01, 0.05, side - self.half(y))) * (side < 0.15) * (self.sign * x[:, 2] > 0)
        i = np.nonzero(share)[0]
        out = x.copy()
        out[i, 2] += self.sign * share[i] * np.maximum(self.sign * (self.depth(x[i, 0], y[i]) - x[i, 2]) + room, 0)
        return out

    def sheet(self, size: float = 0.0045, more: float = 0.0):
        """The middle of the cloth as rows of points. `more` lets it begin this much higher."""
        rows, columns = int((self.top - self.hem) / size) + 1, int(2 * self.half(self.hem) / size) + 1
        s, a = np.meshgrid(np.linspace(0, 1, rows), np.linspace(-1, 1, columns), indexing="ij")
        y = self.top + more - s * (self.top + more - self.hem)
        x = a * self.half(y)
        v = np.stack([x, y, self.depth(x, y)], -1).reshape(-1, 3)
        i = np.arange(rows * columns).reshape(rows, columns)
        p, q, r, t = i[:-1, :-1], i[:-1, 1:], i[1:, 1:], i[1:, :-1]
        f = np.concatenate([np.stack([p, q, r], -1).reshape(-1, 3), np.stack([p, r, t], -1).reshape(-1, 3)])
        return v, f if (core.normals(v, f)[:, 2] * self.sign).mean() > 0 else f[:, ::-1]


# ------------------------------------------------ cords, studs and beads


def along(q, step: float) -> np.ndarray:
    """Points with even distances on a line in space."""
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
    s = np.linspace(0, long[-1], max(int(round(long[-1] / step)), 2) + 1)
    return np.stack([np.interp(s, long, q[:, k]) for k in range(3)], 1)


def on_ground(w: Body, q, step: float, soft: float = 0.012) -> tuple:
    """A smooth line on the surface through places in space, and the direction outward along it."""
    x = along(q, step)
    ends = x[[0, -1]].copy()
    n = w.n[core.B.cKDTree(w.x).query(x)[1]]
    for _ in range(6):
        x = ndimage.gaussian_filter1d(x, soft / step, axis=0, mode="nearest")
        x[[0, -1]] = ends
        x, n = w.down(x, n)
        x = along(x, step)
        n = n[np.linspace(0, len(n) - 1, len(x)).round().astype(int)]
    x, n = w.down(x, n)
    return ndimage.gaussian_filter1d(x, 1.5, axis=0, mode="nearest"), core.unit(ndimage.gaussian_filter1d(n, 4, axis=0, mode="nearest"))


def rod(x, n, wide: float, thick: float, high, flat: bool = False, sides: int = 10) -> dict:
    """A cord, or a flat band with a round upper side, whose lower side lies `high` metres above the line `x`. Both sizes may change along it."""
    wide, thick = np.broadcast_to(wide, len(x)), np.broadcast_to(thick, len(x))
    way = core.unit(np.gradient(x, axis=0))
    side = core.unit(np.cross(way, n))
    n = np.cross(side, way)
    a = np.arange(sides) * 2 * np.pi / sides
    c, s = np.cos(a), np.sin(a)
    if flat:
        # The section is nearly a box, so that a band has an edge.
        c, s = np.sign(c) * np.abs(c) ** 0.55, np.sign(s) * np.abs(s) ** 0.75
    high = np.broadcast_to(high, len(x)) + thick.max() / 2
    v = x[:, None] + n[:, None] * (high[:, None] + s[None] * thick[:, None] / 2)[..., None] + side[:, None] * (c[None] * wide[:, None] / 2)[..., None]
    k = np.arange(len(x) * sides).reshape(len(x), sides)
    b = np.roll(k, -1, 1)
    f = np.concatenate([np.stack([k[:-1], b[:-1], b[1:]], -1).reshape(-1, 3), np.stack([k[:-1], b[1:], k[1:]], -1).reshape(-1, 3)])
    m = len(x) * sides
    f = np.r_[f, np.stack([b[0], k[0], np.full(sides, m)], 1), np.stack([k[-1], b[-1], np.full(sides, m + 1)], 1)]
    v = np.r_[v.reshape(-1, 3), v[0].mean(0)[None], v[-1].mean(0)[None]]
    src = np.r_[np.repeat(x, sides, 0), x[[0, -1]]]
    if (core.normals(v, f)[: m] * (v[:m] - np.repeat(v[:m].reshape(len(x), sides, 3).mean(1), sides, 0))).sum() < 0:
        f = f[:, ::-1]
    return {"v": v, "f": f, "source": src, "deep": np.full(len(v), 0.002), "face": np.zeros(len(f), int)}


def together(some: list) -> dict:
    """Several forms as one part."""
    at = np.cumsum([0] + [len(m["v"]) for m in some])
    out = {k: np.concatenate([m[k] for m in some]) for k in ("v", "source", "deep", "face")}
    return {**out, "f": np.concatenate([m["f"] + a for m, a in zip(some, at)])}


def tops(o: dict, name: str) -> float:
    """How high the outside of a part lies above the surface, in metres. The part is one of the outfit file."""
    p = next((q for q in o["parts"] if q["name"] == name), None)
    if p is None:
        return 0.0
    q = {**pt.KINDS[p.get("kind", "plate")], **p}
    return (q["lift"] + q["thick"]) / 1000 + (tops(o, p["on_top_of"]) if p.get("on_top_of") else 0)


def cord(w: Body, o: dict, p: dict, sign: int) -> dict:
    q = np.array([w.place(*a) for a in p["path"]])
    if p.get("loop"):
        q = np.r_[q, q[-2::-1] * [-1, 1, 1]]
    step = 0.0025
    x, n = on_ground(w, q, step, p.get("soft", 12) / 1000)
    wide, thick = p["width"] / 1000, p["thick"] / 1000
    high = np.full(len(x), p.get("lift", 0) / 1000 + (tops(o, p["on_top_of"]) if p.get("on_top_of") else 0))
    if "cross" in p and sign < 0:
        limb, u, t, more = p["cross"]
        far = np.linalg.norm(x - w.place(limb, u, t), axis=1)
        high += more / 1000 * (1 - STEP(0.6 * wide, 0.6 * wide + 0.02, far))
    m = rod(x, n, wide, thick, high, p.get("flat", False), 12 if p.get("flat") else 10)
    return m if sign > 0 else cl.mirrored(m)


def domes(w: Body, o: dict, p: dict) -> dict:
    base, out = tops(o, p["on_top_of"]) if p.get("on_top_of") else 0.0, []
    for u, t, wide, high, *long in p["at"]:
        v, f = gown.dome(1.0, 1.0, *((40, 8) if wide > 20 else (14, 4)))
        x, n = w.down(w.place("trunk", u, t)[None], w.n[core.B.cKDTree(w.x).query(w.place("trunk", u, t))[1]][None])
        up = core.unit(np.array([[0, 1.0, 0]]) - n[0, 1] * n)[0]
        side = np.cross(up, n[0])
        one = x + v[:, :1] * wide / 1000 * side + v[:, 1:2] * (long[0] if long else wide) / 1000 * up + (v[:, 2:] * high / 1000 + base - 0.0004) * n
        f = f if np.einsum("ij,ij->", one[f[:, 0]] - x, np.cross(one[f[:, 1]] - x, one[f[:, 2]] - x)) > 0 else f[:, ::-1]
        m = {"v": one, "f": f, "source": np.repeat(x, len(v), 0), "deep": np.full(len(v), 0.002), "face": np.zeros(len(f), int)}
        out += [m] if u % 180 == 0 else [m, cl.mirrored(m)]
    return together(out)


def beads(w: Body, p: dict) -> dict:
    """The strings of beads on the left hip. Each string is one form that gets narrow between two beads. So it stays whole in the light meshes,
    where it becomes a thin cord, and no single bead can get lost there."""
    size, pitch, neck = p["bead"] / 1000, p["pitch"] / 1000, p.get("neck", 2.2) / 1000
    out = []
    for (a0, y0), (a1, y1), sag in p["strings"]:
        s = np.linspace(0, 1, 60)
        way = s
        for _ in range(4):
            # The string hangs in an even bow over its length, not over the angle.
            x, n = w.outer(a0 + (a1 - a0) * s, (y0 + (y1 - y0) * way - sag * 4 * way * (1 - way)) / 100)
            way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(x[:, [0, 2]], axis=0), axis=1))]
            way /= way[-1]
        q, n = on_ground(w, ndimage.gaussian_filter1d(x, 2, axis=0, mode="nearest"), 0.001, 0.004)
        long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
        count = int(round(long[-1] / pitch))
        b = np.radians([-65, -32, 0, 32, 65])
        at = ((np.arange(count) + 0.5) * long[-1] / count)[:, None] + size / 2 * np.sin(b)
        wide = np.broadcast_to(np.maximum(size * np.cos(b), neck), at.shape).ravel()
        put = lambda a, at=at.ravel(), long=long: np.stack([np.interp(at, long, a[:, c]) for c in range(3)], 1)  # noqa: E731
        out.append(rod(put(q), core.unit(put(n)), wide, wide, 0.0002, sides=8))
    return together(out)


def with_back(m: dict, thick: float) -> dict:
    """Closes the inner side of a stiff part that spans a hollow, so that nobody looks through it from above."""
    g = m["f"][m["face"] == 0]
    ids, new = np.unique(g, return_inverse=True)
    n = core.normals(m["v"], g)[ids]
    more = {"v": m["v"][ids] - n * thick, "source": m["source"][ids], "deep": np.full(len(ids), -2e-3), "f": new.reshape(-1, 3)[:, ::-1], "face": np.full(len(g), 2)}
    return {**{k: a for k, a in m.items() if k not in more}, **together([m, more])}


def clear_line(w: Body, line, inside, most: float = 0.005, step: float = 0.001, calm: float = 0.2):
    """How far each point of a closed edge `line` moves along the skin, so that no small tip of a skin triangle sticks out beside the edge.

    The triangles of our skin are up to 2 cm wide. Where an edge cuts a corner off one of them, this corner shows on some bodies and not on
    others. So the edge runs either over the corner or clearly beside it. `inside` are places within the piece next to the points of the line.
    The way of all points together is the best one for the whole edge. `calm` says how much each bend of the edge costs."""
    skin = w.skin
    foot, tri, _, _ = w.surf.closest(line)
    count = max(int(np.linalg.norm(foot - np.roll(foot, 1, 0), axis=1).sum() / step), 8)
    loop = np.r_[foot, foot[:1]]
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(loop, axis=0), axis=1))]
    at = np.arange(count) * long[-1] / count
    p = np.stack([np.interp(at, long, loop[:, k]) for k in range(3)], 1)
    q = np.stack([np.interp(at, long, np.r_[a, a[:1]]) for a in w.surf.fn[tri].T], 1)
    n = core.unit(ndimage.gaussian_filter1d(q, 4, axis=0, mode="wrap"))
    t = core.unit(ndimage.gaussian_filter1d(np.roll(p, -1, 0) - np.roll(p, 1, 0), 3, axis=0, mode="wrap"))
    out = core.unit(np.cross(t, n))
    near = core.B.cKDTree(p).query(inside)[1]
    out = out * np.sign((out[near] * (p[near] - inside)).sum())
    # The corners of the skin beside the edge, and how high the triangles at them are.
    e = np.unique(np.sort(np.concatenate([skin.f[:, [0, 1]], skin.f[:, [1, 2]], skin.f[:, [2, 0]]]), 1), axis=0)
    size = np.linalg.norm(skin.v[e[:, 0]] - skin.v[e[:, 1]], axis=1)
    high = 0.87 * np.bincount(e.ravel(), np.repeat(size, 2), len(skin.v)) / np.maximum(np.bincount(e.ravel(), minlength=len(skin.v)), 1)
    d, k = core.B.cKDTree(p).query(skin.v, distance_upper_bound=0.012)
    i = np.nonzero(np.isfinite(d) & (high > 0))[0]
    k, r = k[i], skin.v[i] - p[k[i]]
    i, k, r = (a[np.abs((r * n[k]).sum(1)) < 0.005] for a in (i, k, r))
    side, high = (r * out[k]).sum(1), high[i]
    ways = np.arange(-most, most + 1e-9, 0.00025)
    cost = np.tile(4e-4 * (ways / 0.001) ** 2, (count, 1))
    left = side[:, None] - ways                                  # how far each corner lies outside of the moved edge
    band = 0.34 * high[:, None]                                  # From there on more than 5 % of a triangle shows, and it is no covered skin any more.
    # A corner less than 3 mm inside of the edge shows where the piece slides a little on another body.
    price = np.where(left > -0.0007, 0.4 + ((left + 0.0007) / (band + 0.0007)).clip(0, 1) ** 2, 0.4 * (1 + (left + 0.0007) / 0.003).clip(0, 1))
    np.add.at(cost, k, np.where(left < band, price, 0) * (high[:, None] / 0.012) ** 2)
    # The best way around in pieces of 8 mm, for twice the edge, so that its end fits its beginning. The price of a bend keeps the edge from waving.
    ways, cost = ways[::2], cost[:, ::2]
    knots = np.round(np.linspace(0, count, max(round(count * step / 0.008), 4) + 1)).astype(int)
    n, pieces = len(ways), []
    for a, b in zip(knots, knots[1:]):
        t = np.arange(b - a)[:, None, None] / (b - a)
        at_way = np.arange(n)[None, :, None] * (1 - t) + np.arange(n)[None, None, :] * t
        low = np.floor(at_way).astype(int).clip(0, n - 2)
        row = np.arange(a, b)[:, None, None]
        pieces.append((cost[row, low] * (low + 1 - at_way) + cost[row, low + 1] * (at_way - low)).sum(0))
    bend = np.arange(n)
    bend = calm * (bend[:, None, None] - 2 * bend[None, :, None] + bend[None, None, :]) ** 2 / 4
    best, back, m = pieces[0], [], len(pieces)
    for a in range(1, 2 * m):
        some = best[:, :, None] + bend
        back.append(some.argmin(0))
        best = some.min(0) + pieces[a % m]
    i, j = np.unravel_index(best.argmin(), best.shape)
    path = [j, i]
    for b in back[::-1]:
        i, j = b[i, j], i
        path.append(i)
    path = ways[np.array(path[::-1])[m // 2 : m // 2 + m]]
    knot = np.roll(path, m // 2)
    s = interpolate.CubicSpline(knots, np.r_[knot, knot[0]], bc_type="periodic")(np.arange(count))
    was, now = (int(((x > 0) & (x < 0.32 * high)).sum()) for x in (side, side - s[k]))
    say(f"    corners of the skin beside an edge of {100 * long[-1]:.0f} cm: {was} before, {now} after, the edge moves by {1000 * np.abs(s).max():.1f} mm at most")
    a = np.interp(long[:-1], np.r_[at, long[-1]], np.r_[s, s[0]])
    return a[:, None] * core.unit(np.stack([np.interp(long[:-1], np.r_[at, long[-1]], np.r_[o, o[0]]) for o in out.T], 1))


def cleared(w: Body, m: dict, reach: float = 0.012, least: float = -9.0, only: str = "", trims=(), calm: float = 0.2) -> None:
    """Moves the edges of a piece as `clear_line` says, and the `trims` on them too. The move runs out over `reach` metres. `only` "outer" leaves
    the edges of holes alone, because another piece lies below them."""
    f = m["f"][m["face"] == 0]
    lines = [q for q in build.lines_of(layout.rim_of(f)) if len(q) > 20 and m["v"][q][:, 1].min() > least]
    if only == "outer":
        lines = [max(lines, key=lambda q: np.linalg.norm(m["v"][q] - np.roll(m["v"][q], 1, 0), axis=1).sum())]
    mid, at, way = m["v"][f].mean(1), [], []
    for q in lines:
        near = np.unique(core.B.cKDTree(mid).query(m["v"][q], k=3)[1])
        at.append(m["v"][q])
        way.append(clear_line(w, m["v"][q], mid[near], calm=calm))
    tree, way = core.B.cKDTree(np.concatenate(at)), np.concatenate(way)
    for one in (m, *trims):
        d, k = tree.query(one["v"], k=3)
        c = 1 / (d + 3e-4) ** 2
        move = np.einsum("pk,pki->pi", c / c.sum(1, keepdims=True), way[k]) * (1 - STEP(0.15 * reach, reach, d[:, 0]))[:, None]
        one["v"], one["source"] = one["v"] + move, one["source"] + move


def seated(w: Body, m: dict, into: float = 0.013, least: float = -9.0, down: tuple | None = None) -> dict:
    """The outer side of a soft piece with a wall at its edges that ends `into` metres below the skin. Nobody can look below the edge then, also
    where the piece moves a little or loses points in the smaller models. So the piece needs no inner side. The game moves covered skin inward by
    8 mm below the smallest mesh, so the wall must go deeper than that.

    Edges below the height `least` stay open, such as the edge between a boot and its sole. `down` lays the edge itself on the skin: its height
    above the skin, and the distance from the edge over which the piece goes back to its own height."""
    ids, f = np.unique(m["f"][m["face"] == 0], return_inverse=True)
    v, source, deep, f = m["v"][ids], m["source"][ids], m["deep"][ids], f.reshape(-1, 3)
    rim = layout.rim_of(f)
    rim = rim[(v[rim][:, :, 1] > least).all(1)]
    ids, place = np.unique(rim, return_inverse=True)
    if down:
        _, _, _, high = w.surf.closest(v[ids])
        far, k = core.B.cKDTree(v[ids]).query(v)
        _, tri, _, _ = w.surf.closest(v)
        v = v - w.surf.fn[tri] * (np.maximum(np.abs(high[k]) - down[0], 0) * (1 - STEP(0, down[1], far)))[:, None]
        v = np.where((far < down[1])[:, None], build.even(v, f, v, 0.002), v)
    q, tri, _, _ = w.surf.closest(v[ids])
    low = np.empty_like(v)
    low[ids] = q - w.surf.fn[tri] * into
    low = build.along(rim, v, low, 0.004)[ids]
    place = place.reshape(-1, 2) + len(v)
    wall = np.concatenate([np.stack([rim[:, 1], rim[:, 0], place[:, 0]], 1), np.stack([rim[:, 1], place[:, 0], place[:, 1]], 1)])
    more = {"v": np.r_[v, low], "source": np.r_[source, source[ids]], "deep": np.r_[deep, np.full(len(ids), -1e-3)], "f": np.r_[f, wall], "face": np.repeat([0, 1], [len(f), len(wall)])}
    return {**{k: a for k, a in m.items() if k in ("name", "material", "bone", "hard", "on", "cloth", "worth", "sink")}, **more}


# ------------------------------------------------ the whole garment


class Plain:
    """`cloth_layers.hard_ware` asks a belt for the wall below its parts. Here the belt lies on the body like all other pieces."""

    @staticmethod
    def shape(s, n):
        return ((s.v0 - s.v) * n).sum(1), n


CLOTH = "scarf", "cup", "belt", "boot"          # These move with the skin. What lies on them moves with them.
CLEARED = {"scarf": {}, "cup_rim": {"only": "outer", "reach": 0.008}, "belt": {"calm": 0.5}, "boot": {"least": 0.1, "reach": 0.02}}          # Pieces whose edges lie on bare skin, see `cleared`.
SEATED = {"scarf": {"down": (0.0015, 0.010)}, "cup": {}, "cup_rim": {}, "belt": {}, "boot": {"least": 0.1}}         # Pieces whose edges are closed down to the skin, see `seated`.


def make(name: str, o: dict, keep: dict | None = None) -> dict:
    t0, keep, p = time.time(), {} if keep is None else keep, o["costume"]

    def once(key, settings, go):
        code = repr(settings)
        if keep.get(key, (None,))[0] != code:
            keep[key] = (code, go())
            say(f"  {key}: {time.time() - t0:.0f} s")
        return keep[key][1]

    first = {k: p.get(k) for k in ("room", "bridge")}
    w = once("body", first, lambda: Body(o))
    w.o, plain = o, w.x
    pile = cl.Pile()
    over = []
    # ---- the boots
    q = p["boots"]
    boot = once("boots", (first, q), lambda: Shoe(w, q))
    x = boot.v + core.normals(boot.v, boot.f) * boot.creases(boot.v)[:, None]
    m = sh.thicken(x, boot.f, q["thick"] / 1000, 0.0010, inside=boot.edge(boot.v) < 0.045, source=boot.v)
    some = [("boot", "boot", m), ("sole", "sole", boot.sole())] + ([("boot_trim", "gold", boot.band(x))] if "trim" in q else [])
    for kind, material, m in some:
        for tag, go in (("l", dict), ("r", cl.mirrored)):
            pile.add(f"{kind}_{tag}", material, go(m), on=f"boot_{tag}" if kind == "boot_trim" else "")
    over.append((np.r_[x, x * [-1, 1, 1]], np.r_[boot.f, boot.f[:, ::-1] + len(x)], 0.0014))
    # ---- the hanging panels
    hung = np.array([w.place("trunk", *a) for q in o["parts"] if q.get("on_top_of") == "belt" and q.get("kind") == "box" for a in q.get("outline", ())]).reshape(-1, 3)
    held = []
    for q in p.get("panels", []):
        cloth = Panel(w, q)
        v, f = cloth.sheet()
        seam = np.array(q.get("seam", (1, 0)), float) / 1000
        rim = sh.from_edge(v, f, 0.03)
        m = sh.thicken(v, f, q["thick"] / 1000, q["thick"] / 2200, relief=seam[1] * (1 - STEP(seam[0] - 0.0015, seam[0] + 0.0015, rim)))
        m["pair"] = m["sheet"].copy()
        m["thighs"] = cl.thigh_share(o["side"], m["v"], q.get("legs", 0.6), q["top"] / 100 - 0.03, q["hem"] / 100)
        pile.add(q["name"], q.get("material", "panel"), m)
        # Belts and buckles lie on the upper end of a panel, which hangs up to 3 cm in front of the belly. The surface comes out to it far beyond the
        # lowest buckle, because the parts are drawn on a form without bends below `build.PLAIN`, and a step there would bend them.
        low = min([q["guide"]["top"] / 100 - 0.03, *(hung[hung[:, 2] * cloth.sign > 0, 1] - 1.5 * build.PLAIN)])
        held.append((cloth, low, q["thick"] / 2000 + 0.0010))
    x = plain
    for cloth, low, room in held:
        x = cloth.under(x, low, room)
    for g, h, room in over:
        x = cl.above(x, w.f, g, h, room)
    w.settle(x)
    # The painting finds the places of the parts on the same charts.
    w.s.write(BUILD / name / "plain.npz")
    say(f"  the surface below the pieces: {time.time() - t0:.0f} s")
    # ---- the pieces that are drawn on the charts
    drawn = {**o, "parts": [{k: a for k, a in q.items() if k != "ring"} for q in o["parts"] if "form" not in q]}
    cl.hard_ware(drawn, w.s, o["side"], pile, Plain)
    for q in o["parts"]:
        both = [("", 1)] if q.get("side", "both" if q.get("form") == "cord" and not q.get("loop") or q.get("form") == "beads" else "") != "both" else [("_l", 1), ("_r", -1)]
        more = {"on": q.get("on_top_of", ""), "hard": bool(q.get("hard"))}
        if q.get("form") == "neck":
            near = (plain[:, 1] > 1.36) & (np.abs(plain[:, 0]) < 0.16)
            low = build.tidy(plain, w.f[near[w.f].all(1)], [])[:2]
            pile.add(q["name"], q["material"], cl.neck_cloth(w, {**pt.KINDS["cloth"], **q}, {"neck": [[0, 0], [180, 0]]}, low))
        elif q.get("form") == "cord":
            for tag, sign in both:
                pile.add(q["name"] + tag, q["material"], cord(w, o, q, sign), **{**more, "on": more["on"] + tag if more["on"] in CLOTH[1:] and tag and more["on"] != "belt" else more["on"]})
        elif q.get("form") == "domes":
            pile.add(q["name"], q["material"], domes(w, o, q), q.get("bone", ""), **more)
        elif q.get("form") == "beads":
            m = beads(w, q)
            for tag, sign in both:
                pile.add(q["name"] + tag, q["material"], m if sign > 0 else cl.mirrored(m), **more)
    # ---- the edges on bare skin
    rows = {m["name"]: m for m in pile.rows}
    for m in pile.rows:
        kind, tag = (m["name"][:-2], m["name"][-2:]) if m["name"].endswith(("_l", "_r")) else (m["name"], "")
        if kind in CLEARED:
            say(f"  {m['name']}")
            cleared(w, m, **CLEARED[kind], trims=[rows[kind + "_trim" + tag]] if kind + "_trim" + tag in rows else ())
    worth = {q["name"]: q["worth"] for q in [*o["parts"], *p.get("panels", []), {"name": "boot", **p["boots"]}] if "worth" in q}
    spans = {q["name"]: q["back"] / 1000 for q in o["parts"] if "back" in q}
    for k, m in enumerate(pile.rows):
        for key in ("face_points", "sheet", "merge", "foot", "flat"):
            m.pop(key, None)
        kind = m["name"][:-2] if m["name"].endswith(("_l", "_r")) else m["name"]
        if kind in spans:
            m = pile.rows[k] = with_back(m, spans[kind])
        if kind in SEATED:
            m = pile.rows[k] = seated(w, m, **SEATED[kind])
        m["cloth"] = kind in CLOTH or kind.startswith("skirt")
        m["worth"] = worth.get(kind, {"boot": 0.8, "sole": 0.8, "scarf": 0.5}.get(kind, 0.35 if kind.startswith("skirt") else cl.WORTH))
    out = pile.out()
    say(f"{name}: {len(pile.rows)} parts, {len(out['f'])} triangles, {time.time() - t0:.0f} s")
    return out


def build_all(name: str) -> dict:
    o = pt.load(name)
    out = make(name, o)
    save(BUILD / name / "parts.npz", **out)
    build.look(out, o["side"], BUILD / name / "parts.png")
    return out


# ------------------------------------------------ how the pieces move


def exact(ground) -> type:
    """A `bind.Field` that moves exactly as the skin does where a piece lies on it. The field alone is smooth, and on bodies with a large bust or
    wide hips it misses the skin by up to 14 mm. A robe hides that, but the skin came through the cups and the belt of this outfit.
    The missing part is measured on the sheet around the body. It fades out where the sheet bridges a hollow, and in the foot."""

    class Exact(bind.Field):
        def __init__(self, side: str, near) -> None:
            super().__init__(side, near)
            v, g = ground
            close = np.isfinite(core.B.cKDTree(near).query(v, distance_upper_bound=0.04)[0]) & (v[:, 1] > 0.08)
            y, h, _, _ = build.tidy(v, g[close[g].any(1)], [])
            skin = onto_body.skin(side)
            _, tri, share, d = onto_body.surface(side).closest(y, core.normals(y, h), 0.1)
            q = np.einsum("pk,pki->pi", share, skin.v[skin.f[tri]])
            miss = np.stack([np.einsum("pk,pki->pi", share, skin.moves()[n][skin.f[tri]]) for n in self.names]) - super().moves(q)
            stiff, area = bind.cotan(y, h)
            area = np.maximum(area, 1e-12)
            sure = area * np.maximum(1 - STEP(0.007, 0.016, np.abs(d)), 0.01)
            miss = solver(sp.diags(sure) + 0.004**2 * stiff).solve(sure[:, None] * miss.transpose(1, 0, 2).reshape(len(y), -1)).reshape(len(y), -1, 3)
            self.sheet, self.miss = core.B.cKDTree(y), miss * STEP(0.10, 0.15, y[:, 1])[:, None, None]

        def moves(self, x):
            d, i = self.sheet.query(x, k=6)
            c = 1 / (d + 0.002) ** 2
            more = np.einsum("pk,pkci->cpi", c / c.sum(1, keepdims=True), self.miss[i])
            return super().moves(x) + more * (1 - STEP(0.015, 0.045, d[:, 0]))[None, :, None]

    return Exact


def bind_all(name: str) -> dict:
    """`bind.py`, but everything that lies on the skin gets its weights from one sheet around the body. So a cup, its trim and a cord move
    together where they touch. A piece that is smaller than 3 cm, such as a stud or a bead, moves as a stiff thing. See also `exact`."""
    with np.load(BUILD / name / "plain.npz") as z:
        ground = z["v0"].astype(float), z["f"].astype(int)
    alone, field, cinch, near_plates = bind.ride, bind.Field, bind.cinch, bind.near_plates

    def hold(m, names, *a, **k):
        """In a robe, straps hold the cloth below them. Here only the upper ends of the panels are held. The cups and the belt lie on the skin
        and move as it does. Held by their own trim, they let the skin through on bodies with a large bust or wide hips."""
        cinch({**m, "cloth": np.array([n.startswith("skirt") for n in names])}, names, *a, **k)

    def ride(side, x, n, f, *a, **k):
        v, g = ground
        near = np.isfinite(core.B.cKDTree(x).query(v, distance_upper_bound=0.028)[0])
        y, h, _, _ = build.tidy(v, g[near[g].any(1)], [])
        w = alone(side, y, core.normals(y, h), h, 0.006, *a, **k)
        at, who = x, core.pieces(f, len(x))
        low, high = (np.full((who.max() + 1, 3), s) for s in (9.0, -9.0))
        np.minimum.at(low, who, x), np.maximum.at(high, who, x)
        small = np.linalg.norm(high - low, axis=1) < 0.03
        at = np.where(small[who, None], (0.5 * (low + high))[who], x)
        d, i = core.B.cKDTree(y).query(at, k=6)
        c = 1 / (d + 0.002) ** 2
        return np.einsum("pk,pkb->pb", c / c.sum(1, keepdims=True), w[i])

    # A cord or a trim also goes with the skin alone, and not with the ring or the buckle beside it.
    bind.ride, bind.Field, bind.cinch, bind.near_plates = ride, exact(ground), hold, lambda x, *a, **k: (np.ones(len(x)), np.full(len(x), -1))
    try:
        return bind.make(name)
    finally:
        bind.ride, bind.Field, bind.cinch, bind.near_plates = alone, field, cinch, near_plates


# ------------------------------------------------ the guides


class Flat:
    """The guide of a hanging panel: rows of points from one side to the other."""

    def __init__(self, p: dict) -> None:
        g = p["guide"]
        n, rows = g.get("columns", 5), g.get("rows", 8)
        self.p, self.g, self.top, self.hem = p, g, g["top"] / 100, p["hem"] / 100
        half = np.array(sorted(p["half"]), float) / [100, 1000]
        self.half = lambda y: np.interp(y, *half.T)
        self.a, self.s = np.linspace(-1, 1, n), np.linspace(0, 1, rows)
        self.id = np.arange(n * rows).reshape(n, rows)
        a, s = np.meshgrid(self.a, self.s, indexing="ij")
        y = self.top - s * (self.top - self.hem)
        self.flat = np.stack([a * self.half(y), y], -1).reshape(-1, 2)
        self.held = np.zeros(n * rows, np.float32)
        self.held[self.id[:, 0]] = 1
        self.f = coat.faces(self.id, self.a[:-1] + self.a[1:] > 0)

    def links(self, x):
        a, s = np.clip(x[:, 0] / self.half(x[:, 1]), -1, 1), np.clip((self.top - x[:, 1]) / (self.top - self.hem), 0, 1)
        k, r = (np.clip(np.searchsorted(q, b, side="right") - 1, 0, len(q) - 2) for q, b in ((self.a, a), (self.s, s)))
        t, q = (a - self.a[k]) / (self.a[k + 1] - self.a[k]), (s - self.s[r]) / (self.s[r + 1] - self.s[r])
        return np.stack([self.id[k, r], self.id[k + 1, r], self.id[k, r + 1], self.id[k + 1, r + 1]], 1), np.stack([(1 - t) * (1 - q), t * (1 - q), (1 - t) * q, t * q], 1)


def on_belt(o: dict) -> set:
    """The parts that lie on top of the panels: the belt, the strings of beads, and everything that is fixed on them, such as the rivets of
    a buckle."""
    below = {q["name"]: q.get("on_top_of") for q in o["parts"]}

    def lowest(name):
        while below.get(name):
            name = below[name]
        return name

    return {n for n in below if lowest(n).startswith(("belt", "bead"))}


def guide(name: str) -> list:
    """Writes cloth.npz for the first panel and cloth_<name>.npz for each other one."""
    o = pt.load(name)
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("source", "point_part", "names")}
    with np.load(BUILD / name / "bind.npz") as z:
        b = {k: z[k] for k in z.files}
    with np.load(BUILD / name / "light.npz") as z:
        x, part = z["source"].astype(float), z["point_part"]
    names, lying = [str(n) for n in m["names"]], on_belt(o)
    made = [Flat(p) for p in o["costume"]["panels"]]
    if sum(len(q.flat) for q in made) > guides.MOST:
        raise SystemExit(f"The guides have {sum(len(q.flat) for q in made)} points, and the game allows {guides.MOST}.")
    out = []
    for k, q in enumerate(made):
        p, sign = q.p, 1 if q.p["side"] == "front" else -1
        own = names.index(p["name"])
        ids = np.nonzero(m["point_part"] == own)[0]
        src = m["source"][ids]
        # The guide is the mean of the folds around each point.
        # The game keeps the guide 3.5 mm away from the body, and farther by half the thickness of the cloth. "keep" in "guide" gives this second
        # distance in millimetres. The cloth between two points of the guide then stays above a body that curves outward there.
        d, i = core.B.cKDTree(src[:, :2]).query(q.flat, k=40)
        c = 1 / (d + 0.006) ** 2
        c /= c.sum(1, keepdims=True)
        v = np.c_[q.flat, (src[i, 2] * c).sum(1) + sign * q.g.get("ease", 0) / 1000 * STEP(0, 0.1, q.top - q.flat[:, 1])]
        f = q.f if (core.normals(v, q.f)[:, 2] * sign).mean() > 0 else q.f[:, ::-1]
        links, much = q.links(x)
        share = np.where(part == own, STEP(0.0, q.g.get("soft", 40) / 1000, q.top - x[:, 1]), 0)
        # The belt, the buckle and all that is on them lie on top of the cloth. So does the upper end of the panel (see `guides.make`).
        above = (part == own) | np.array([n.removesuffix("_l").removesuffix("_r") in lying for n in names] + [False])[part]
        share[above & (share <= 0)] = guides.ABOVE
        got = {"name": np.array(p["name"]), "kind": np.array("skirt"), "points": v.astype("f4"), "triangles": f.astype("u4"), "held": q.held, "bones": b["bones"], "weight": np.einsum("pk,pkb->pb", c, b["weight"][ids[i]]).astype("f4"),
               "channels": b["channels"], "moves": np.einsum("pk,cpki->cpi", c, b["move"][:, ids[i]]).astype("f4"), "thickness": np.array(q.g.get("keep", p["thick"] / 2) / 1000), "links": links.astype("u4"), "link_weights": much.astype("f4"), "share": share.astype("f4")}
        got.update(guides.wool(q.g))
        save(BUILD / name / (f"cloth_{p['name']}.npz" if k else "cloth.npz"), **got)
        e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
        long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1) * 100
        say(f"{name}: the guide {p['name']} has {len(v)} points, {long.min():.1f} to {long.max():.1f} cm between them, and {int((share > 0).sum())} points of the light meshes follow it")
        out.append(got)
    return out


def game(mod: str, name: str) -> None:
    """`to_game.py`, which asks `guides.py` for the guide of a robe. Here it gets the guides of the panels."""
    import runpy

    robe, guides.make = guides.make, guide
    sys.argv = ["to_game.py", mod, name]
    try:
        runpy.run_path(str(HERE / "to_game.py"), run_name="__main__")
    finally:
        guides.make = robe


if __name__ == "__main__":
    what, *more = sys.argv[1:]
    {"build": build_all, "bind": bind_all, "guide": guide, "game": game}[what](*more)
