"""Things that only some of the garments of `coat.py` have: belts that cross, a binding along the edge of a skirt, a skirt without its back, and a skirt that is open in front.

`coat.py` loads this file only for a garment that asks for one of them, so a change here leaves the other garments up to date.
"""
from __future__ import annotations

import numpy as np

import build
import cloth_layers as cl
import coat
import sheets as sh
from common import core

STEP = core.smoothstep


class Straps(cl.Hoop):
    """A stiff wall around the waist whose straps may run up and down.

    A strap with `tilt` [millimetres, degrees] lies on the height of its outline at that angle, and rises from there toward the character's
    left. On the other side of the body it falls again. `crosses` names the strap below it. Where both come close together, the upper
    one lies on the lower one."""

    straps: dict = {}

    def __init__(self, w, o: dict, trousers, tunic) -> None:
        belt = next(p for p in o["parts"] if p["name"] == "belt")
        lean = belt.get("lean", 6)
        if not np.ndim(lean):
            super().__init__(w, o, trousers, tunic)
            return
        # `lean` as a line over the angle, 0 in front and 180 behind. So a belt can follow the waist at the sides and stay upright in front.
        line = np.array(lean, float)
        super().__init__(w, {**o, "parts": [{**p, "lean": line[:, 1].max()} if p is belt else p for p in o["parts"]]}, trousers, tunic)
        wall = self.r_low - np.interp(np.minimum(self.u, 360 - self.u), *line.T) / 1000
        self.r_high = np.maximum(self.r_high, self.tight(wall))

    def way(self, name: str, u):
        high, at = self.straps[name].get("tilt", (0, 0))
        return high / 1000 * np.sin(np.radians(u - at))

    def band(self, part, ch, s):
        from scipy.interpolate import LinearNDInterpolator

        m, name = super().band(part, ch, s), part.p["name"]
        if name not in self.straps or "tilt" not in part.p:
            return m
        u, r = self.polar(m["v"])
        y = m["v"][:, 1] + self.way(name, u)
        far = r - self.radius(u, m["v"][:, 1]) + self.radius(u, y)
        other = part.p.get("crosses")
        if other:
            q, middle = self.straps[other], lambda d: np.mean([a[1] for a in d["outline"]]) * ch.length / 100  # noqa: E731
            apart = np.abs(middle(self.straps[name]) - middle(q) + self.way(name, u) - self.way(other, u))
            wide = np.ptp([a[1] for a in q["outline"]]) * ch.length / 100
            far = far + q["thick"] / 1000 * (1 - STEP(wide + 0.001, wide + 0.016, apart)) * (m["deep"] > -5e-4)
        m["v"] = self.axis + np.c_[np.sin(np.radians(u)) * far, y, np.cos(np.radians(u)) * far]
        a, _ = self.polar(s.v)
        near = (np.abs(s.v[:, 1] - y.mean()) < 0.5 * np.ptp(y) + 0.03) & (np.abs(s.v[:, 0]) < 0.25)
        at = np.c_[np.radians(np.r_[a[near] - 360, a[near], a[near] + 360]) * 0.15, np.tile(s.v[near, 1], 3)]
        m["source"] = LinearNDInterpolator(at, np.tile(s.v[near], (3, 1)))(np.radians(u) * 0.15, y)
        return m


def straps(w, o: dict, trousers, tunic) -> Straps:
    out = Straps(w, o, trousers, tunic)
    out.straps = {p["name"]: {"lift": 0.0, **p} for p in o["parts"] if p.get("ring")}
    return out


def binding(ski, p: dict, pile) -> None:
    """A folded strip that holds the edge of the outer panel of a skirt: along the hem and the opening in front, but not behind and not below the belt."""
    q = p["binding"]
    wide, thick = q["wide"] / 1000, (p["thick"] + 2 * q["thick"]) / 1000
    line = cl.curve([[np.radians(a[0]) * ski.mean, a[1] / 100, *a[2:]] for a in p["left"]], 0.0015)
    ends = np.radians([a[0] for a in p["left"]]) * ski.mean
    line = line[(line[:, 0] > ends.min() + 0.012) & (line[:, 0] < ends.max() - 0.012) & (line[:, 1] < p["top"] / 100 - 0.01)]
    x, f, (at, n), _ = build.tidy(ski.v, ski.f[(ski.side[ski.f] == 1).all(1)], [np.c_[ski.map, 0 * ski.map[:, 0]], core.normals(ski.v, ski.f)])
    # The map is drawn for one radius all around, so the way to the edge is measured in space.
    near = core.B.cKDTree(line)
    edge = x[np.unique(near_rim(x, f, at[:, :2], near))]
    d = wide - core.B.cKDTree(edge).query(x)[0]
    x, f, (n, d), _ = build.tidy(x, f[(d > -0.012)[f].any(1)], [n, d])
    x, f, (n, d) = sh.finer(x, f, [n, d])
    x, f, (n,), _ = sh.cut(x, f, [n], np.clip(d, -0.05, 0.05), 0.002, 1)
    if "behind" in p:
        x, f = behind(ski, p, x, f)
        n = core.normals(x, f)
    m = sh.thicken(x, f, thick, 0.0016, n=core.unit(n))
    m["pair"] = m["sheet"].copy()
    m["thighs"] = cl.thigh_share(ski.w.side, m["v"], p.get("legs", 0.7), p["top"] / 100, 0.75 * p["top"] / 100)
    pile.add("skirt_edge", "binding", m)


def behind(ski, p: dict, x, f) -> tuple:
    """Leaves out the back of a skirt, which the coat always hides. So it cannot come through the coat, and the game does not have to move it.

    `behind` holds the angle where the skirt ends on both sides, 0 in front and 180 behind, and the length in centimetres below its upper
    edge that stays whole all around and that the belt holds."""
    end, high = p["behind"]
    u = np.degrees(np.arctan2(x[:, 0], x[:, 2] - p.get("middle", -8) / 1000))
    # The way to the cut in metres: around the body, or up to the strip at the belt.
    way = np.minimum(np.radians(np.abs(u) - end) * p.get("radius", 170) / 1000, p["top"] / 100 - high / 100 - x[:, 1])
    return sh.cut(x, f, [], np.clip(way, -0.05, 0.05), 0.003, -1)[:2]


def seen(m: dict, p: dict) -> dict:
    """The light meshes without the back of the skirt that the coat always hides. The files of the game then have no cloth there that could come
    through the coat, and the pictures of the garment stay as they are. `m` is the light.npz, and `p` is the skirt with the field `unseen`.

    `unseen` holds the same two numbers as `behind`: the angle where the skirt ends on both sides, and the length below its upper edge that
    stays whole. `behind` cuts the fine parts, so the garment needs new pictures after a change of it."""
    end, high = p["unseen"]
    x, part = m["source"], np.array([str(n).startswith("skirt") for n in m["names"]] + [False])[m["point_part"]]
    u = np.degrees(np.arctan2(x[:, 0], x[:, 2] - p.get("middle", -8) / 1000))
    gone, m = part & (np.abs(u) > end) & (x[:, 1] < (p["top"] - high) / 100), dict(m)
    for level in range(3):
        f = m[f"f{level}"]
        m[f"f{level}"] = f[~gone[m[f"k{level}"][f]].all(1)]
    return m


def near_rim(x, f, at, line):
    """The points of the open edge that lie on a part of the outline."""
    import layout

    rim = np.unique(layout.rim_of(f))
    return rim[line.query(at[rim])[0] < 0.004]


class Split(coat.Loop):
    """The guide of a skirt with an opening in front. `slit` holds half of its width in degrees and the height of its upper end in centimetres."""

    def __init__(self, p: dict, top: float) -> None:
        half, high = p["guide"]["slit"]
        # The hem beside the opening goes on across it, and a row of points lies at the upper end of the opening.
        plain = lambda q: [a for a in q if abs(a[0] - 360) > half + 1.5]  # noqa: E731
        super().__init__({**p, "left": plain(p["left"])}, top)
        n, rows = self.id.shape[0] - 1, self.id.shape[1]
        end = (top - high / 100) / (top - self.h.min())
        self.s = np.r_[0, np.linspace(end, 1, rows - 1)]
        self.flat[:, 1] = (top - self.s[None] * (top - self.h[:-1, None])).ravel()
        self.high = high / 100
        self.gap = int(np.searchsorted(self.u, 0)) - 1
        whole = np.ones((n, rows - 1, 2), bool)
        whole[self.gap, 1:] = False
        self.f = self.f[whole.ravel()]

    def links(self, x, side):
        ids, much = super().links(x, side)
        u, _, y = self.polar(x)
        # Below its upper end each side of the opening hangs on its own column.
        for on, mine in (((u < 0), (0, 2)), ((u >= 0), (1, 3))):
            k = np.nonzero(on & (y < self.high) & (u > self.u[self.gap]) & (u < self.u[self.gap + 1]))[0]
            whole = np.stack([much[k][:, [0, 1]].sum(1), much[k][:, [2, 3]].sum(1)], 1)
            much[k] = 0
            much[k[:, None], mine] = whole
        return ids, much
