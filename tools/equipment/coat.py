"""Builds a long coat that hangs open over the other layers of a garment, with wide sleeves, turned cuffs, a collar band and a hood.

    python coat.py build i2_m                 makes all parts of the garment, as `build.py` does
    python coat.py bind i2_m                  ties them to the body, as `bind.py` does
    python coat.py guide i2_m                 writes the guides of the skirt and of the coat, as `guides.py` does for a robe
    python coat.py game <mod> i2_m            writes the files of the game, as `to_game.py` does

`rebuild.py` starts this program for an outfit file that has the layer `coat`. Several designs share it.
"""
from __future__ import annotations

import copy
import re
import sys
import time
from pathlib import Path

import numpy as np
from scipy import ndimage
from scipy import sparse as sp

import build
import charts
import cloth_layers as cl
import drape
import fine
import guides
import layout
import parts as pt
import sheets as sh
from common import BUILD, GENDER, core, save, say

HERE = Path(__file__).resolve().parent
STEP = core.smoothstep


def sleeve_place(side: str, x) -> np.ndarray:
    """The place along the arm as `cl.arm_place` gives it. The lowest part of a wide sleeve also belongs to the arm, although it hangs
    farther away from the arm than any tight sleeve."""
    out = cl.arm_place(side, x)
    for sign in (1, -1):
        on = (x[:, 0] * sign > 0.32) & (x[:, 1] > 0.85) & (out == 0)
        at, far, _ = cl.limb(side, "arm", x[on], sign)
        out[on] = np.where(far < 0.24, at, 0)
    return out


class Coat:
    """The coat as one piece of cloth: a closed form around the body whose front is cut open.

    Heights are in centimetres above the floor, and angles in degrees around the body, 0 in front and 180 behind.
    edge      the front edge: the angle over the height, the same on both sides
    hem       the height of the hem over the angle
    neck      the height of the neckline over the angle
    sleeve    the end of the sleeves, as the place along the arm that `cloth_layers.limb` gives
    room      millimetres between the coat and the skin of the trunk
    arm_room  the same for the sleeves
    below     points of the clothes below the coat. The coat hangs around them with `clear` millimetres of room
    above     millimetres between the coat and the outside of the tunic, the belt and the skirt below it (default 3)
    full      makes the tunic fuller where the coat hides it: the millimetres that stay free below the coat, and the two heights between
              which it does so. Through a wide gap one looks past the tunic and sees the bare arm in the sleeve
    tunic_to  the height where the tunic ends below the coat (default 5 above the top of the guide). When it is too low, one looks
              through the open front past the side of the tunic and sees the bare arm in the sleeve
    beside    how far the sleeve reaches toward the trunk, over the place along the arm: millimetres from the plane in which the elbow bends.
              An arm that hangs down lies with this side beside the trunk. Without the field the sleeve has the shape of the original
    turn      turns the wide sleeve around the arm, over the place along the arm: degrees from the trunk toward the back
    lining    closes the sleeves inside with gathered cloth, see `lining`
    join      two heights. Below the first one the coat hangs free, and above the second one it lies on the shoulders
    """

    def __init__(self, w, p: dict, below=None, size: float = 0.0075) -> None:
        self.w, self.p, self.size, self.below = w, p, size, below
        self.axis = np.array([0.0, 0.0, p.get("middle", -15) / 1000])
        self.measure()
        x, f = self.closed()
        x, f = sh.evenly(x, f, size, 4)
        # The trunk is drawn smoother than the sleeves.
        y, z = (fine.fair(x, f, r / 1000) for r in p.get("fair", (35, 75)))
        x = y + STEP(0.0, 0.06, 0.20 - np.abs(x[:, 0]))[:, None] * (z - y)
        self.whole = x, f
        self.v, self.f = self.open(x, f)

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[..., 0], q[..., 2])), np.hypot(q[..., 0], q[..., 2])

    def edge(self, y):
        return np.interp(y, *(np.array(sorted(self.p["edge"]), float) * [0.01, 1]).T)

    def measure(self):
        """The radius of the original coat over the angle and the height. Across the open front it goes on as a smooth curve."""
        p, s = self.p, self.w.s
        n = core.normals(s.v, s.f)
        u, r = self.polar(s.v)
        out = ((s.v - self.axis) * n)[:, [0, 2]].sum(1) / np.maximum(r, 1e-6) > 0.3
        a = np.abs(u)
        # The sleeves do not count. They stand off from the body beside the chest.

        arm = (cl.arm_place(self.w.side, s.v) > 0.10) & (np.abs(s.v[:, 0]) > 0.17)
        on = out & ~arm & (a > self.edge(s.v[:, 1]) + 4) & (s.v[:, 1] < p["join"][1] / 100) & (np.abs(s.v[:, 0]) < 0.36)
        self.grid_u, self.grid_y = np.arange(0, 181, 3.0), np.arange(0.0, 1.5, 0.01)
        flat = lambda u, y: np.c_[np.radians(np.ravel(u)) * 0.2, np.ravel(y)]  # noqa: E731
        gu, gy = np.meshgrid(self.grid_u, self.grid_y, indexing="ij")
        # The places right at the front edge give the front.
        d, i = core.B.cKDTree(flat(a[on], s.v[on, 1])).query(flat(np.maximum(gu, self.edge(gy) + 5), gy), k=16)
        w = 1 / (d + 0.004) ** 2
        got = ((r[on][i] * w).sum(1) / w.sum(1)).reshape(gu.shape)
        got = ndimage.gaussian_filter(got, (3, 4), mode="nearest")
        # The cloth also hangs outside of the body, whose largest radius counts here.
        k = self.w.skin.v
        for x, room, low in [(k, p["room"], p["join"][0] / 100 - 0.32)] + ([(self.below, p.get("clear", 7), 0.0)] if self.below is not None else []):
            u, r = self.polar(x)
            body, a = np.zeros_like(got), np.abs(u)
            on = (np.abs(x[:, 0]) < 0.30) & (cl.arm_place(self.w.side, x) < 0.10) & (a > self.edge(x[:, 1]) - 12)
            np.maximum.at(body, (np.clip(np.round(a[on] / 3).astype(int), 0, 60), np.clip(np.round(x[on, 1] / 0.01).astype(int), 0, len(self.grid_y) - 1)), r[on])
            got = np.maximum(got, np.where((self.grid_y > low) & (body > 0), ndimage.maximum_filter(body, (5, 5)) + room / 1000, 0))
        # Cloth hangs, so the radius does not shrink on the way down.
        for k in range(len(self.grid_y) - 2, -1, -1):
            if self.grid_y[k] < p.get("waist", 115) / 100:
                got[:, k] = np.maximum(got[:, k], got[:, k + 1])
        self.radius = ndimage.gaussian_filter(got, (3, 5), mode="nearest")

    def filled(self, x, coat, room, low, high):
        """The points `x` of the tunic, moved out until they lie `room` millimetres below the points `coat`, but only where the coat hides them."""
        u, r = self.polar(x)
        a, y = np.abs(u), x[:, 1]
        share = STEP(2, 14, a - self.edge(y)) * (1 - STEP(100, 125, a)) * STEP(low - 6, low, 100 * y) * (1 - STEP(high, high + 6, 100 * y))
        coat = coat[(cl.arm_place(self.w.side, coat) < 0.02) & (np.abs(coat[:, 0]) < 0.24)]
        v, wide = self.polar(coat)
        d, i = core.B.cKDTree(np.c_[np.radians(v) * 0.2, coat[:, 1]]).query(np.c_[np.radians(u) * 0.2, y], k=12)
        more = np.clip(wide[i].min(1) - room / 1000 - r, 0, 0.012) * share * (d[:, 0] < 0.01)
        return x + (x - self.axis) * [1, 0, 1] / np.maximum(r, 1e-6)[:, None] * more[:, None]

    def reach(self, u, y):
        at = [np.abs(u) / 3, np.clip((y - self.grid_y[0]) / 0.01, 0, len(self.grid_y) - 1.001)]
        return ndimage.map_coordinates(self.radius, at, order=1, mode="nearest")

    def closed(self):
        """The closed form: the original with room to the skin above, and the hanging body of the coat below."""
        from skimage.measure import marching_cubes

        w, p = self.w, self.p
        grid = p.get("grid", 6) / 1000

        box = np.array([[-0.62, p["low"] / 100 - 0.05, -0.42], [0.62, 1.60, 0.34]])
        near = drape.Solid(w.skin.v, w.skin.f, grid=grid, box=box, whole_box=True).field
        old = drape.Solid(w.s.v, w.s.f, grid=grid, box=box, whole_box=True).field
        at = np.stack(np.meshgrid(*[box[0][k] + grid * np.arange(near.shape[k]) for k in range(3)], indexing="ij"), -1)
        if "turn" in p:
            old = self.turned(old, at, box[0], grid)
        y = at[..., 1]
        some = np.abs(near) < 0.10
        give = np.zeros(near.shape, np.float32)
        arm = STEP(0.05, 0.35, sleeve_place(w.side, at[some]))
        give[some] = (p["room"] + (p["arm_room"] - p["room"]) * arm) / 1000
        near = near - give
        # The cloth spans the hollows between the shoulder blades, below the chest and beside the neck.
        span = p.get("span", 110) / 1000
        far = span - (ndimage.distance_transform_edt(near < span) - 0.5) * grid
        near += (1 - STEP(0.15, 0.21, np.abs(at[..., 0]))) * np.minimum(far - near, 0)
        u, r = self.polar(at)
        hang = (r - self.reach(u.ravel(), y.ravel()).reshape(u.shape)).astype(np.float32)
        low, high = np.array(p["join"]) / 100
        hang += 0.5 * STEP(low, high, y) ** 2
        # The original only gives the shape of the sleeves. Its hood stands up behind the neck, and ours lies on the back.
        trunk = (1 - STEP(0.0, 0.05, np.abs(at[..., 0]) - np.interp(y, [0.8, low, high], [0.30, 0.27, 0.20])))
        legs = 1 - STEP(low - 0.32, low - 0.27, y)
        field = np.minimum(near + 0.5 * legs, old + 0.5 * np.maximum(trunk, legs))
        if "beside" in p:
            field = self.flattened(field, at)
        field = np.minimum(field, hang)
        x, f, _, _ = marching_cubes(ndimage.gaussian_filter(field, 0.007 / grid), 0.0)
        x = x * grid + box[0]
        n = np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]])
        f = f[:, :: 1 if ((x[f].mean(1) - x.mean(0)) * n).sum() > 0 else -1].astype(int)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        return x, f

    def aside(self, x):
        """The place along the arm, the way from the elbow toward the trunk in metres, upright on the plane in which the elbow bends, and that
        direction. The places are given for the left arm, and points of the right arm are taken in the mirror. Far from the arms the place is 0."""
        j, q = cl.joints(self.w.side), np.abs(x[..., :1]) * [1, 0, 0] + x * [0, 1, 1]
        way = core.unit(np.cross(j["forearm_l"] - j["upperarm_l"], j["hand_l"] - j["forearm_l"]))
        way = -way * np.sign(way[0])
        at, far, _ = cl.limb(self.w.side, "arm", q, 1)
        return np.where((far < 0.27) & (q[:, 0] > 0.2), at, 0), (q - j["forearm_l"]) @ way, way

    def flattened(self, field, at):
        """Cuts the side of the sleeves that lies beside the trunk along a plane, with a round corner."""
        some = np.nonzero((field.ravel() < 0.05) & (np.abs(at[..., 0]).ravel() > 0.2))[0]
        s, far, _ = self.aside(at.reshape(-1, 3)[some])
        line = np.array(self.p["beside"], float)
        # The plane goes away from the arm above the first place, so the armpit keeps its shape.
        cut = far - np.interp(s, line[:, 0], line[:, 1] / 1000) - np.maximum(line[0, 0] - s, 0) * 0.4
        old, k = field.ravel()[some], 0.012
        soft = np.maximum(old, cut) + k / 4 * np.maximum(1 - np.abs(old - cut) / k, 0) ** 2
        out = field.copy().ravel()
        out[some] = np.where(s > 0, soft, old)
        return out.reshape(field.shape)

    def turned(self, field, at, low, grid: float):
        """The form of the original with its wide sleeves turned around the forearm."""
        j, x = cl.joints(self.w.side), at.reshape(-1, 3)
        some = np.nonzero(np.abs(x[:, 0]) > 0.2)[0]
        s, _, _ = self.aside(x[some])
        line = np.array(self.p["turn"], float)
        angle = np.radians(np.interp(s, line[:, 0], line[:, 1]))
        some, angle = some[angle > 0], angle[angle > 0]
        sign = np.where(x[some, 0] > 0, 1.0, -1.0)[:, None] * [1, 0, 0] + [0, 1, 1]
        q, axis = x[some] * sign - j["forearm_l"], core.unit(j["hand_l"] - j["forearm_l"])
        # The cloth comes from the side of the trunk, so the way back goes toward it.
        c, d = np.cos(angle)[:, None], np.sin(angle)[:, None]
        q = q * c + np.cross(q, axis) * d + np.outer(q @ axis, axis) * (1 - c)
        q = (q + j["forearm_l"]) * sign
        out = field.copy().ravel()
        out[some] = ndimage.map_coordinates(field, ((q - low) / grid).T, order=1, mode="nearest")
        return out.reshape(field.shape)

    def inside(self, x):
        """How far inside the cloth a place of the closed form lies, in metres. Below 0 it is cut away."""
        p = self.p
        a, y = np.abs(self.polar(x)[0]), x[:, 1]
        arm, end = self.end(x)
        trunk = np.minimum.reduce([np.where(arm, 1, self.front(x)), y - np.interp(a, *np.array(p["hem"], float).T) / 100, np.interp(a, *np.array(p["neck"], float).T) / 100 - y])
        return np.where(arm, end, trunk)

    def front(self, x):
        """The distance to the front edge, in metres around the body."""
        u, r = self.polar(x)
        return np.radians(np.abs(u) - self.edge(x[:, 1])) * np.minimum(r, 0.30)

    def end(self, x):
        """Which points belong to a sleeve, and how far they lie from its end, in metres along the arm."""

        at, j = sleeve_place(self.w.side, x), cl.joints(self.w.side)
        return (at > 0.12) & (np.abs(x[:, 0]) > 0.19), (self.p["sleeve"] - at) * np.linalg.norm(j["hand_l"] - j["forearm_l"])

    def open(self, x, f):
        d = np.clip(self.inside(x), -0.05, 0.05)
        x, f, _, _ = sh.cut(x, f, [], d, self.size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x = build.along(layout.rim_of(f), x, x, 0.02)
        return sh.evenly(x, f, self.size, 3)

    # ---- folds

    def hang(self, x):
        """Long folds that start below the shoulder blades and get deeper down to the hem."""
        from types import SimpleNamespace

        p, mean = self.p, 0.24
        q = p.get("hang", {})
        u, _ = self.polar(x)
        top = q.get("top", 128) / 100
        like = SimpleNamespace(p={"seed": q.get("seed", 5), "space": q.get("space", 88), "fold": 1000}, mean=mean, hoop=SimpleNamespace(lower=lambda u: top))
        wave = cl.Skirt.hang(like, np.c_[np.radians(u) * mean, x[:, 1]])
        deep = q.get("deep", 20) / 1000 * (0.12 + 0.88 * STEP(0.05, 0.85, top - x[:, 1])) * STEP(0.0, 0.10, top - x[:, 1])
        # The front edge carries a second layer of cloth, which is stiffer.
        return (wave - 0.45) * deep * (0.35 + 0.65 * STEP(0.03, 0.12, self.front(x))) * ~self.end(x)[0]

    def calm(self, x):
        """How deep the folds of the sleeves are. On the flat side beside the trunk they only have a quarter of their depth."""
        if "beside" not in self.p:
            return 1.0
        s, far, _ = self.aside(x)
        return 1 - 0.75 * STEP(0.03, 0.01, np.interp(s, *np.array(self.p["beside"], float).T) / 1000 - far)

    def sleeves(self, x, seed: int = 7):
        """Folds of the wide sleeves: soft ones around the elbow, and long slanting ones down from the shoulder."""
        import folds as fo

        w, lift = self.w, np.zeros(len(x))
        side, j = w.side, cl.joints(w.side)
        long = np.linalg.norm(j["forearm_l"] - j["upperarm_l"])
        high = self.p.get("arm_fold", 8) / 1000
        arm, end = self.end(x)
        for sign in (1, -1):
            rng = np.random.default_rng(seed + (sign > 0))
            on = np.nonzero(arm & (x[:, 0] * sign > 0))[0]
            m, at = cl.limb_map(side, "arm", x[on], sign)
            out = []
            for c in np.linspace(-0.10, 0.10, 6) + rng.normal(0, 0.008, 6):
                turn, a = rng.choice([-1, 1]), rng.uniform(0.09, 0.14)
                out.append(fo.Fold(fo.bent([-turn * rng.uniform(0.02, 0.06), long + 0.5 * c], [turn * a, long + 1.4 * c + rng.normal(0, 0.012)], turn * rng.normal(0.09, 0.04)), rng.uniform(0.013, 0.018), rng.uniform(0.7, 1.1) * high, start=0.03, end=0.08, grow=0.5))
            c, turn = 0.24 * long, rng.choice([-1, 1])
            while c < 0.85 * long:
                a, wide, slant = rng.uniform(-0.2, 0.2), rng.uniform(0.10, 0.17), rng.uniform(0.03, 0.07) * turn
                out.append(fo.Fold(fo.bent([a - wide, c - slant], [a + wide, c + slant], rng.normal(0, 0.07)), rng.uniform(0.013, 0.019), rng.uniform(0.55, 0.9) * high, start=0.05, end=0.09, grow=0.3))
                c += rng.uniform(0.03, 0.05)
                turn = turn if rng.uniform() < 0.35 else -turn
            # Between the elbow and the cuff the cloth sinks down along the arm.
            for c in np.arange(long + 0.10, long + 0.18, 0.030):
                a = rng.uniform(-0.2, 0.2)
                out.append(fo.Fold(fo.bent([a - 0.09, c + 0.012 * turn], [a + 0.09, c - 0.012 * turn], rng.normal(0.05, 0.05)), 0.016, rng.uniform(0.5, 0.8) * high, start=0.05, end=0.08, grow=0.4))
                turn = -turn
            lift[on] = cl.around(m, out, "arm") * self.calm(x[on]) * STEP(0.15, 0.35, at) * STEP(0.055, 0.095, end[on]) * (1 - STEP(-0.03, 0.0, self.shawl_inside(x[on])[0]))
        # The folds fade out before the cloth of the body begins. Otherwise they end in a jagged step in the armpit.
        body = self.whole[0][~self.end(self.whole[0])[0]]
        return lift * STEP(0.0, 0.035, core.B.cKDTree(body).query(x, distance_upper_bound=0.04)[0].clip(max=0.04))

    # ---- the parts

    def hood(self, x):
        """The place on the hood as it looks from behind: 0 at its upper middle, and 1 at its rounded lower edge."""
        wide, deep, middle = (k / 1000 for k in self.p["shawl"]["hood"])
        # The middle is rounded over 1 cm. Otherwise the folds and the point get a sharp crease there.
        a = (np.sqrt(x[:, 0] ** 2 + 0.01**2) - 0.01) / wide
        b = np.maximum(middle - x[:, 1], 0) / deep
        k = self.p["shawl"].get("round", 2.4)
        return (a**k + b**k) ** (1 / k)

    def shawl_inside(self, x):
        """How far inside the outline of the collar with the hood a place lies, in metres, and how much it belongs to the back."""

        q, neck = self.p["shawl"], cl.joints(self.w.side)["neck"]
        y = x[:, 1]
        front = np.interp(y, *(np.array(q["wide"], float) * [0.01, 0.001]).T) - self.front(x)
        ring = q["ring"] / 1000 - np.linalg.norm((x - neck)[:, [0, 2]], axis=1)
        back = (1 - self.hood(x)) * 0.5 * (q["hood"][0] + q["hood"][1]) / 1000
        behind = STEP(0.02, -0.02, x[:, 2] - neck[2])
        ring, back = ring - 0.3 * (1 - STEP(neck[1] - 0.16, neck[1] - 0.10, y)), back - 0.3 * (1 - behind)
        # A soft union, so that the outline has no corners where the three shapes meet.
        k = 0.012
        got = k * np.log(sum(np.exp(np.clip(a, -0.3, 0.3) / k) for a in (front, ring, back)))
        return got, behind * STEP(neck[1] - 0.45, neck[1] - 0.30, y)

    def shawl(self, size: float = 0.004):
        """The collar: one sheet along both front edges and around the neck, which widens to the hood on the back."""
        q, (x, f) = self.p["shawl"], self.whole
        high = np.array([[0, q["neck"][0]], [180, q["neck"][1]]], float)
        def edge(x):
            a = np.abs(self.polar(x)[0])
            arm = self.end(x)[0] & (self.shawl_inside(x)[0] < 0)
            low = x[:, 1] - np.interp(a, *np.array(self.p["hem"], float).T) / 100 - 0.002
            return np.minimum.reduce([self.shawl_inside(x)[0], self.front(x) + 0.002, low, np.interp(a, *high.T) / 100 - x[:, 1], np.where(arm, -0.05, 1)])
        near = (edge(x) > -0.04)[f].any(1)
        x, f, _, _ = build.tidy(x, f[near], [])
        x, f, _ = sh.finer(x, f, [])
        x, f, _, _ = sh.cut(x, f, [], np.clip(edge(x), -0.05, 0.05), size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.4)
        x = build.along(layout.rim_of(f), x, x, 0.012)
        return sh.evenly(x, f, size, 3)

    def shawl_lift(self, x):
        """How far the collar and the hood stand off from the coat. The hood lies in folds that sag from both shoulders."""
        q = self.p["shawl"]
        back = self.shawl_inside(x)[1]
        # The folds wander a little, because no hood lies exactly even.
        rho = self.hood(x) + 0.018 * np.sin(x[:, 0] * 23 + 1.1) + 0.012 * np.sin(x[:, 0] * 41 + x[:, 1] * 17)
        out = np.zeros(len(x))
        for at, wide, high in q["folds"]:
            t = (rho - at) / wide
            # Each fold is steep on its lower side and flat on its upper side.
            out += high / 1000 * np.where(t > 0, np.exp(-((t / 0.5) ** 2)), np.exp(-((t / 1.3) ** 2)))
        # The collar is folded over and lies on the top of the hood.
        low, high = q["fold_over"]
        # Its edge hangs lowest in the middle. It is a soft roll and not a cut edge.
        up = x[:, 1] - low / 100 + 0.022 * np.cos(x[:, 0] * 13) + 0.004 * np.sin(x[:, 0] * 37 + 0.6)
        return (out * (1 - 0.85 * STEP(-0.03, 0.012, up)) + high / 1000 * STEP(-0.010, 0.009, up)) * back

    def cuffs(self, size: float = 0.004):
        """The ends of both sleeves, turned up: sheets that lie on the coat."""
        x, f = self.whole
        wide = self.p.get("cuff", 85) / 1000
        out = []
        if not wide:
            return out
        for sign in (1, -1):
            def inside(x):
                arm, end = self.end(x)
                return np.where(arm & (x[:, 0] * sign > 0), np.minimum(end + 0.0015, wide - end), -0.05)
            near = (inside(x) > -0.03)[f].any(1)
            v, g, _, _ = build.tidy(x, f[near], [])
            v, g, _ = sh.finer(v, g, [])
            v, g, _, _ = sh.cut(v, g, [], np.clip(inside(v), -0.05, 0.05), size, 1)
            v, g, _ = sh.biggest(v, g, [], 0.4)
            out.append(sh.evenly(build.along(layout.rim_of(g), v, v, 0.012), g, size, 3))
        return out


# ------------------------------------------------ the layers below the coat


def inner(w):
    """The figure that the layers below the coat are built on. The original shows them only through the open front, so the skin gives the
    form of the trunk and the arms, and the original only the lower legs with the boots."""

    s, side = w.s, w.side
    robe = np.array(["robe" in b.lower() and not b.lower().startswith("f") for b in s.bones])
    left = s.v[:, 0] > 0
    far = np.where(left, cl.limb(side, "leg", s.v, 1)[1], cl.limb(side, "leg", s.v, -1)[1])
    knee = cl.joints(side)["shin_l"][1]
    keep = (s.w[:, robe].sum(1) < 0.05) & (s.v[:, 1] < knee + 0.03) & ((far < 0.13) | (s.v[:, 1] < 0.12))
    v, f, _, _ = build.tidy(s.v, s.f[keep[s.f].all(1)], [])
    # The boots of the original get wide below the knee. Ours close around the leg there, so that no gap opens to the trousers.
    v = v.copy()
    for sign in (1, -1):
        on = np.nonzero(v[:, 0] * sign > 0)[0]
        at, far, way = cl.limb(side, "leg", v[on], sign)
        j = cl.joints(side)
        away = v[on] - (j["shin_l"] + np.clip(at - 1, 0, 1)[:, None] * (j["foot_l"] - j["shin_l"])) * [sign, 1, 1]
        v[on] -= core.unit(away - (away * way).sum(1)[:, None] * way) * (0.014 * STEP(1.38, 1.12, at) * (at < 1.6))[:, None]
    out = copy.copy(w)
    for k in ("part", "tree"):
        out.__dict__.pop(k, None)
    none = np.zeros((len(f), 3, 2), np.float32)
    out.s = fine.Surface(v, v, f, none, np.zeros(len(f), int), core.pieces(f, len(v)), np.zeros((len(v), len(s.bones))), s.bones)
    k = w.skin.v
    neck = cl.joints(side)["neck"]
    lo, hi = k.min(0) - 0.03, np.r_[k[:, 0].max() + 0.03, neck[1] + 0.12, k[:, 2].max() + 0.03]
    x, f = out.form([lo, hi], 0.004, grid=0.006, soft=0.005)
    x, f = sh.evenly(x, f, 0.0075, 3)
    x, f, _ = sh.biggest(x, f, [], 0.5)
    # The bones of the nearest place of the original, without the hanging parts.
    some = np.nonzero(s.w[:, robe].sum(1) < 0.05)[0]
    share = s.w[some[core.B.cKDTree(s.v[some]).query(x)[1]]]
    out.s = fine.Surface(x, x, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(x)), share, s.bones)
    out.ch = charts.every(out.s, side)
    return out


def quilted(t, x, p: dict):
    """The bands across the knees of trousers. `places` are their ends along the leg, `space` is the way between two seams."""

    at, m = t.place(x)
    side, r = t.w.side, np.pi * cl.ROUND["leg"]
    j = cl.joints(side)
    long = np.linalg.norm(j["shin_l"] - j["thigh_l"])
    a, b = (k * long for k in p["places"])
    along = m[:, 1]
    # 0 around is the back of the knee, so the front lies half a turn away.
    around = r - np.abs(m[:, 0])
    inside = np.minimum(np.minimum(along - a, b - along), p["wide"] / 1000 - around)
    count = max(int(round((b - a) / (p["space"] / 1000))), 1)
    wave = np.abs(np.sin(np.pi * np.clip((along - a) / (b - a), 0, 1) * count)) ** 0.6
    return p["high"] / 1000 * wave * STEP(0.0, 0.006, inside), STEP(-0.012, 0.004, inside)


class Under(cl.Skirt):
    """The skirt of the tunic. It never hangs closer to the legs than `least` metres of width for each metre downward."""

    def measure(self, below):
        got = super().measure(below)
        down = np.maximum(self.hoop.low - self.grid_y, 0)
        gu, gy = np.meshgrid(self.grid_u, self.grid_y, indexing="ij")
        start = self.wall(gu.ravel(), gy.ravel()).reshape(gu.shape)
        got = np.maximum(got, start + self.p.get("least", 0) * down)
        return ndimage.gaussian_filter(got, (1.5, 0), mode=("wrap", "nearest"))


def make(name: str, o: dict, keep: dict | None = None) -> dict:
    """The whole garment: the layers of `cloth_layers.py` without its sleeves, and the coat over them."""

    t0, keep, side, layers = time.time(), {} if keep is None else keep, o["side"], o["layers"]

    def once(key, settings, go):
        code = repr(settings)
        if keep.get(key, (None,))[0] != code:
            keep[key] = (code, go())
            say(f"  {key}: {time.time() - t0:.0f} s")
        return keep[key][1]

    def extra(what):
        """The belt or the binding from `coat_extra.py`, for the garments that ask for it."""
        if what == "Hoop" and not any("tilt" in b or np.ndim(b.get("lean", 6)) for b in o["parts"]):
            return cl.Hoop
        import coat_extra

        return {"Hoop": coat_extra.straps, "binding": coat_extra.binding, "behind": coat_extra.behind}[what]

    whole = once("original", (o["model"],), lambda: cl.Work(o))
    w = once("the figure below the coat", (o["model"],), lambda: inner(whole))
    (BUILD / name).mkdir(parents=True, exist_ok=True)
    w.s.write(BUILD / name / "plain.npz")
    body = once("body", (o["model"],), lambda: drape.Solid(w.skin.v, w.skin.f, 0.006, 0.005))
    pile = cl.Pile()
    # ---- trousers, with quilted bands at the knees
    p, knee = layers["trousers"], layers.get("knee")
    tro = once("trousers", p, lambda: cl.Trousers(w, p))

    def folds(x):
        lift = tro.folds(x)
        if knee:
            band, on = quilted(tro, x, knee)
            lift = lift * (1 - 0.85 * on) + band
        return lift

    leg = once("folds of the trousers", (p, knee), lambda: cl.lay(tro.v, tro.f, tro.cloth, [body], (), folds=folds, **p["sim"]))
    # ---- tunic and skirt
    p = layers["tunic"]
    tun = once("tunic", p, lambda: cl.Tunic(w, p))
    rings = [b for b in o["parts"] if b.get("ring")]
    solid, sim, first = [body], p["sim"], None
    if "blouse" in p:
        # The sash comes first, around the tunic without its folds. Then the cloth hangs over it, see `cloth_layers.make`.
        first = once("sash before the folds", (p, rings, layers["trousers"]), lambda: extra("Hoop")(w, o, leg[1], tun.v))
        solid = [body, drape.Solid(*first.disc(p.get("belt_out", 5) / 1000), 0.0016, 0.004, rub=0.6)]
    if "stiff" in p:
        sim = {**sim, "bend": lambda x: p["sim"]["bend"] * (1 + p["stiff"] * tun.beside_front(x))}
    top = once("folds of the tunic", (p, rings), lambda: cl.lay(tun.v, tun.f, tun.cloth, solid, [(tun.upper, tun.lower, 0.005)], folds=lambda x: cl.tunic_folds(tun, x), **sim))
    if "press" in p:
        top = (top[0], tun.pressed(*top), top[2])
    if "band_calm" in p:
        top = (top[0], tun.calm_band(*top), top[2])
    p = layers["skirt"]
    hoop = once("sash", (p, rings, layers["trousers"], layers["tunic"]), lambda: first or extra("Hoop")(w, o, leg[1], top[1]))
    top = (top[0], hoop.meet(top[1], layers["tunic"]["thick"] / 1000, top[0] if first else None), top[2])
    if layers["tunic"].get("calm"):
        # `meet` pushes the tunic out to the edge of the sash. Without this a sharp lip stays there, which throws short dark shadows.
        top = (top[0], tun.calm(top[1], top[2]), top[2])
    ski = once("skirt", (p, layers["trousers"], rings), lambda: Under(w, p, leg[1], hoop))
    boot = once("boots", layers["boots"], lambda: cl.Boots(w, layers["boots"]))
    vest = once("undershirt", layers["shirt"], lambda: cl.shirt(w, layers["shirt"]))
    # ---- the coat
    p = layers["coat"]
    beside = [ski.v, top[1][cl.arm_place(side, top[1]) < 0.02], *[hoop.axis + np.c_[np.sin(np.radians(hoop.u)) * (r + 0.007), 0 * r + y, np.cos(np.radians(hoop.u)) * (r + 0.007)]
              for r, y in ((hoop.r_low, hoop.low), (0.5 * (hoop.r_low + hoop.r_high), 0.5 * (hoop.low + hoop.high)), (hoop.r_high, hoop.top))]]
    c = once("coat", ({k: v for k, v in p.items() if k not in ("hang", "guide", "legs", "cuff_thick", "arm_fold", "lining", "above", "tunic_to", "full")}, layers["skirt"], layers["tunic"], rings), lambda: Coat(whole, p, np.concatenate(beside)))
    c.p = p

    # ---- thickness
    none = lambda x: np.zeros(len(x), bool)  # noqa: E731
    x, f = vest
    pile.add("shirt", "shirt", sh.thicken(x, f, layers["shirt"]["thick"] / 1000, 0.0014, inside=none(x), body=0.3, n=core.unit(build.even(x, f, core.normals(x, f), 0.012))))
    plain, x, f = leg
    pile.add("trousers", "trousers", sh.thicken(x, f, layers["trousers"]["thick"] / 1000, 0.001, inside=none(x), source=plain))
    for q in pt.make(o, w.ch):
        if q.p.get("form") == "neck":
            m = pile.rows[0]
            d = next(d for d in o["parts"] if d["name"] == q.name)
            pile.add(q.name, q.p["material"], cl.neck_cloth(w, {**q.p, **d}, layers["tunic"], build.tidy(m["v"], m["f"][m["face"] == 0], [])[:2]))
    cl.tunic_parts(w, tun, top, layers["tunic"], pile)
    # The sleeves of the coat hide the arms, so the tunic ends at the shoulders. Below the upper part of the coat, which never lifts off
    # the body, the layers are left out as well. A strip at the neck stays, because one can look down behind the collar.
    held, collar = p.get("tunic_to", p["guide"]["top"] + 5) / 100, cl.joints(side)["neck"][1] - 0.06
    for k, m in enumerate(pile.rows):
        if m["name"] in ("tunic", "shirt"):
            q = m["v"]
            under = (q[:, 1] > held) & (q[:, 1] < collar) & (np.minimum(c.front(q), 0.4) > 0.09)
            pile.rows[k] = {**m, **cl.without({a: b for a, b in m.items() if isinstance(b, np.ndarray)}, under | (cl.arm_place(side, q) > 0.01) | (np.abs(q[:, 0]) > 0.19) & (q[:, 1] > 1.2))}
    for m in pile.rows:
        # The tunic and its lapels are of the same cloth.
        m["material"] = {"robe": "tunic", "lapel": layers["tunic"].get("lapel_material", "tunic")}.get(m["material"], m["material"])
    q = layers["skirt"]
    for k, tag in enumerate(("r", "l")):
        x, f, _, _ = build.tidy(ski.v, ski.f[(ski.side[ski.f] == k).all(1)], [])
        if "behind" in q:
            x, f = extra("behind")(ski, q, x, f)
        m = sh.thicken(x, f, q["thick"] / 1000, q["thick"] / 2200)
        m["pair"] = m["sheet"].copy()
        m["thighs"] = cl.thigh_share(side, m["v"], q.get("legs", 0.7), q["top"] / 100, 0.75 * q["top"] / 100)
        pile.add(f"skirt_{tag}", "tunic", m)
    if "binding" in q:
        extra("binding")(ski, q, pile)
    q = layers["boots"]
    shoe = boot.v + core.normals(boot.v, boot.f) * boot.creases(boot.v)[:, None]
    m, sole = sh.thicken(shoe, boot.f, q["thick"] / 1000, 0.0012, inside=cl.limb(side, "leg", shoe, 1)[0] < q["top"] + 0.12, source=boot.v), boot.sole()
    for tag, go in (("l", dict), ("r", cl.mirrored)):
        pile.add(f"boot_{tag}", "boot", go(m))
        pile.add(f"sole_{tag}", "sole", go(sole))
    # ---- the sash and the other parts that lie on the layers below the coat
    plain, x, f = top
    b, g, _, _ = build.tidy(x, f[(cl.arm_place(side, x)[f] < 0.5).all(1)], [])
    lower = [build.tidy(ski.v, ski.f[(ski.v[ski.f][:, :, 1] > layers["skirt"]["top"] / 100 - 0.08).all(1) & (ski.side[ski.f] == k).all(1)], [])[:2] for k in (0, 1)]
    both = (np.r_[shoe, shoe * [-1, 1, 1]], np.r_[boot.f, boot.f[:, ::-1] + len(boot.v)])
    lapels = [(*build.tidy(m["v"], m["f"][m["face"] == 0], [])[:2], 0.0004) for m in pile.rows if m["name"].startswith("lapel")]
    s = once("the surface below the parts", (layers,), lambda: cl.base(w, [(b, g, 0.0016), *[(*q, 0.0034) for q in lower], (*both, 0.0014), *lapels]))
    count = len(pile.rows)
    cl.hard_ware(o, s, side, pile, hoop)
    # ---- the coat lies over everything else
    over = []
    for m in pile.rows:
        if m["name"].startswith(("tunic", "lapel", "belt", "sash", "skirt")):
            f = m["f"][m["face"] == 0]
            f = f[(cl.arm_place(side, m["v"])[f] < 0.02).all(1)]
            over.append((*build.tidy(m["v"], f, [])[:2], p.get("above", 3) / 1000 + p["thick"] / 2000))
    coat_parts(c, p, over, pile)
    if "full" in p:
        x = next(m["v"] for m in pile.rows if m["name"] == "coat")
        for m in pile.rows:
            if m["name"].startswith(("tunic", "lapel")):
                m["v"] = c.filled(m["v"], x, *p["full"])
    for k, m in enumerate(pile.rows):
        m.pop("face_points", None)
        m.pop("sheet", None)
        own = next((q["worth"] for q in o["parts"] if q["name"] in (m["name"], re.sub("_[lr]$", "", m["name"])) and "worth" in q), None)
        if k < count or m["name"].startswith(("coat", "shawl", "cuff", "lining")):
            m["cloth"] = True
            kind = m["name"].rsplit("_", 1)[0]
            # A layer may ask for a more exact shape of its own as well. The shawl, the cuffs and the lining belong to the coat.
            ask = {"lapel": {"worth": layers["tunic"].get("lapel_worth")}, "boot": layers["boots"], "shawl": p["shawl"], "lining": p.get("lining")}.get(kind, layers.get(kind))
            own = own or (ask or {}).get("worth")
            # The shawl lies a little higher in the smallest mesh. The coat below it has triangles of up to 17 cm there, and came through it at the shoulder blade.
            m["worth"], m["sink"] = own or {**cl.SOFT, "coat": 0.7, "shawl": 0.5, "cuff": 0.5, "lining": 0.5, "collar": 0.4}.get(kind, 1.0), {**cl.SINK, "collar": 0.003, "shawl": -0.004}.get(kind, 0.0)
        elif own:
            m["worth"] = own
    if o.get("gloves"):
        import gloves

        g = gloves.make(side, o["gloves"].get("start", 0.88))
        g = {"v": g["v"], "f": g["f"], "source": g["v"], "deep": g["deep"], "face": np.zeros(len(g["f"]), int)}
        for tag, go in (("l", dict), ("r", cl.mirrored)):
            pile.add(f"glove_{tag}", o["gloves"].get("material", "glove"), go(g), worth=0.3)
    cl.hide(pile, o)
    m = pile.out()
    say(f"{name}: {len(pile.rows)} parts, {len(m['f'])} triangles, {time.time() - t0:.0f} s")
    return m


def first_hit(at, way, v, f, last: bool = False):
    """How far rays from the points `at` along the directions `way` go to the surface v, f. With `last` it is the last surface that they meet."""
    a, b, c = (v[f[:, k]] for k in range(3))
    side = np.cross(way[:, None], (c - a)[None])
    flat = (side * (b - a)).sum(2)
    flat = np.where(np.abs(flat) < 1e-14, np.nan, flat)
    to = at[:, None] - a
    s = (to * side).sum(2) / flat
    turned = np.cross(to, (b - a)[None])
    t, far = (way[:, None] * turned).sum(2) / flat, ((c - a) * turned).sum(2) / flat
    far = np.where((s >= 0) & (t >= 0) & (s + t <= 1) & (far > 0), far, -np.inf if last else np.inf)
    return far.max(1) if last else far.min(1)


def lining(c: Coat, x, f, thick: float, p: dict, around: int = 72, rows: int = 9) -> dict:
    """The lining of the left sleeve: cloth that is gathered around the glove and widens up to the sleeve, so that nobody looks up a wide sleeve
    at the bare elbow. The skin above it can then be left out, and it no longer comes through the sleeve when the arm bends.

    glove     the place along the arm where the lining lies on the glove, 1 is the elbow and 2 the wrist
    sleeve    the place where it meets the sleeve
    inside    how many millimetres it stays inside the cloth of the sleeve, 3 without the field. In a bent arm its edge may come through the cloth
    """
    deep = p.get("inside", 3) / 1000
    j, skin = cl.joints(c.w.side), c.w.skin
    start, way = j["forearm_l"], core.unit(j["hand_l"] - j["forearm_l"])
    long = np.linalg.norm(j["hand_l"] - j["forearm_l"])
    one = core.unit(np.cross(way, [0.0, 0.0, 1.0]))
    a = np.linspace(0, 2 * np.pi, around, endpoint=False)
    out = np.cos(a)[:, None] * one + np.sin(a)[:, None] * np.cross(way, one)
    near = lambda v, f: f[(np.linalg.norm(v[f].mean(1) - start, axis=1) < 0.35) & (v[f][:, :, 0] > 0.05).all(1)]  # noqa: E731
    place = lambda k: np.tile(start + way * long * (k - 1), (around, 1))  # noqa: E731
    even = lambda r, k: ndimage.gaussian_filter1d(r, k, mode="wrap")  # noqa: E731
    body, coat = near(skin.v, skin.f), near(x, f)
    # At the glove it starts just above the skin, so its edge lies in the glove. At the sleeve it ends 3 mm inside the cloth.
    low = first_hit(place(p["glove"]), out, skin.v, body, True) + 0.0008
    high = first_hit(place(p["sleeve"]), out, x, coat) - thick / 2 - deep
    if not (np.isfinite(low) & np.isfinite(high)).all() or low.max() > 0.09 or high.max() > 0.25:
        raise SystemExit("The lining does not find the glove or the sleeve all around the arm")
    high = np.minimum(high, even(high, 1.0))
    s = np.linspace(0, 1, rows)[:, None]
    k = p["glove"] + (p["sleeve"] - p["glove"]) * s ** 0.8
    skin_at = np.stack([even(first_hit(place(q), out, skin.v, body, True), 1.0) for q in k[:, 0]])
    r = np.maximum(low + (high - low) * s, np.minimum(skin_at + 0.0025, high))
    r[0] = low
    # Small gathers that run from the glove to the sleeve.
    fold = p.get("fold", 2.5) / 1000 * np.sin(17 * a + 0.6 * np.sin(3 * a)) * np.sin(np.pi * s)
    v = (start + way * (long * (k - 1) + fold)[..., None] + out * r[..., None]).reshape(-1, 3)
    i, e = np.arange(around), np.roll(np.arange(around), -1)
    g = np.concatenate([np.r_[np.c_[i + q, e + q, e + q + around], np.c_[i + q, e + q + around, i + q + around]] for q in range(0, (rows - 1) * around, around)])
    n = np.cross(v[g[:, 1]] - v[g[:, 0]], v[g[:, 2]] - v[g[:, 0]])
    g = g if (n @ way).sum() > 0 else g[:, ::-1]          # It is seen from the hand.
    v, g, _ = sh.finer(v, g, [])
    # The folds of the sleeve reach in between the rays. So each point stays 3 mm inside the nearest cloth of the sleeve.
    two = np.cross(way, one)

    def around_arm(x):
        s = (x - start) @ way
        off = x - start - s[:, None] * way
        r = np.linalg.norm(off, axis=1)
        flat = off / np.maximum(r, 1e-9)[:, None]
        return s, flat, r, np.c_[s, 0.08 * (flat @ one), 0.08 * (flat @ two)]

    _, _, wide, at = around_arm(x[np.unique(coat)])
    s, flat, r, mine = around_arm(v)
    d, i = core.B.cKDTree(at).query(mine, k=12)
    r = np.where(d[:, 0] < 0.01, np.minimum(r, wide[i].min(1) - thick / 2 - deep), r)
    v = start + s[:, None] * way + flat * r[:, None]
    return sh.thicken(v, g, 0.0016, 0.0008, inside=np.zeros(len(v), bool), source=v, body=0.5)


def even_rim(x, f, reach: float, far: float = 0.015):
    """Takes the small steps out of the edge of a sheet. The cloth beside the edge moves along, up to about `far` metres away, so it does not crumple."""
    rim = layout.rim_of(f)
    move = build.along(rim, x, x, reach) - x
    long = float(np.median(np.linalg.norm(x[f[:, 0]] - x[f[:, 1]], axis=1)))
    held = np.ones(len(x))
    held[rim.ravel()] = 1e4
    return x + cl.solver(sp.diags(held) + (far / long) ** 2 / 6 * core.edge_laplacian(x, f)).solve(held[:, None] * move)


def spread(x, f, n, lift, flat: float = 0.015, end: float = 0.06):
    """Turns the places where the coat was lifted over a layer below it into wide, soft swells.

    Where only the hem of the skirt touches a fold of the coat, `cl.above` leaves a sharp peak. Each point gets the highest lift around it, in full
    up to `flat` metres away and fading out until `end` metres. Points that look another way, such as the sleeve beside the body, do not count."""
    high = np.nonzero(lift > 2e-4)[0]
    out = np.maximum(lift, 0)
    if not len(high):
        return out
    tree = core.B.cKDTree(x[high])
    for some in np.array_split(np.arange(len(x)), len(x) // 2000 + 1):
        near = tree.sparse_distance_matrix(core.B.cKDTree(x[some]), end, output_type="coo_matrix")
        i, k = high[near.row], some[near.col]
        ok = (n[i] * n[k]).sum(1) > 0.5
        np.maximum.at(out, k[ok], (lift[i] * (1 - STEP(flat, end, near.data)))[ok])
    return build.even(x, f, out, 0.012)


def usual(x, lift, reach: float = 0.025, more: float = 0.002):
    """The lift of each point, but at most `more` metres above the lift that most points up to `reach` metres away have. At the edge of a
    sheet `cl.above` lifts single points much too far."""
    tree, out, ends = core.B.cKDTree(x), lift.copy(), np.r_[lift, np.nan]
    for some in np.array_split(np.arange(len(x)), len(x) // 2000 + 1):
        near = ends[tree.query(x[some], k=300, distance_upper_bound=reach)[1]]
        out[some] = np.minimum(lift[some], np.nanquantile(near, 0.75, axis=1) + more)
    return out


def coat_parts(c: Coat, p: dict, over: list, pile) -> None:
    """The coat with thickness, its turned cuffs, and the collar with the hood on top of it."""

    plain, f, _ = sh.finer(c.v, c.f, [])
    lift, at = c.sleeves(plain), sleeve_place(c.w.side, plain)
    # The map of the arm has a corner at the elbow, where the folds would get a step.
    corner = (1 - STEP(0.12, 0.28, np.abs(at - 1))) * (at > 0)
    lift = lift * (1 - corner) + build.even(plain, f, lift, 0.014) * corner
    x = plain + core.normals(plain, f) * (c.hang(plain) + lift)[:, None]
    low, n = x, core.normals(x, f)
    for g, h, room in over:
        x = cl.above(x, f, g, h, room)
    x = even_rim(low + n * spread(low, f, n, ((x - low) * n).sum(1))[:, None], f, 0.007)
    thick = p["thick"] / 1000
    # The inner side is made only where one can look at it: at the edges and in the hanging part. Below the arms it would come through the
    # outer side when an arm is raised.
    arm, end = c.end(plain)
    see = np.where(arm, end < 0.22, (plain[:, 1] < p["guide"]["top"] / 100 + 0.03) | (c.inside(plain) < 0.06))
    m = sh.thicken(x, f, thick, thick / 2.2, inside=see, source=plain)
    m["pair"] = m["sheet"].copy()
    pile.add("coat", "coat", m)
    if "lining" in p:
        # The folds of the two sleeves differ. So the lining of the right arm is made in the mirrored coat, and then mirrored back.
        pile.add("lining_l", "coat", lining(c, x, f, thick, p["lining"]))
        pile.add("lining_r", "coat", cl.mirrored(lining(c, x * [-1, 1, 1], f[:, ::-1], thick, p["lining"])))
    outer = x + core.normals(x, f) * thick / 2
    q = p["shawl"]
    for name, (v, g), lift, own in [("shawl", c.shawl(), c.shawl_lift, q["thick"] / 1000)] + [(f"cuff_{t}", a, None, p.get("cuff_thick", 4) / 1000) for t, a in zip("lr", c.cuffs())]:
        # They follow the folds of the coat, and stay 1.5 mm above its outer side, or `above` mm for the collar. With less room the coat comes through them in the light meshes.
        room = (q.get("above", 1.5) if name == "shawl" else 1.5) / 1000
        n = core.unit(build.even(v, g, core.normals(v, g), 0.012))
        low = v + n * (thick / 2 + own / 2 + room + 0.0005)
        # Steep peaks would turn the cloth over at its edge and leave knobs there.
        y = low + n * spread(low, g, n, usual(low, ((cl.above(low, g, outer, f, room + own / 2, 0.02) - low) * n).sum(1)))[:, None]
        n = core.unit(build.even(y, g, core.normals(y, g), 0.012))
        y = y + n * (lift(v) if lift else np.zeros(len(v)))[:, None]
        y = even_rim(y, g, 0.007)
        m = sh.thicken(y, g, own, own / 2.2, source=v)
        m["pair"] = m["sheet"].copy()
        # The hood may have a material of its own, such as a lighter cloth.
        pile.add(name, q.get("material", "coat") if name == "shawl" else "coat", m)


# ------------------------------------------------ the bones


def bind_all(name: str) -> None:
    """`bind.py`, with other weights for the part of the coat that hangs. It follows the pelvis and a little of both thighs. The nearest
    skin would tear it between the legs."""
    import bind
    import motion as mo

    o = pt.load(name)
    side, p = o["side"], o["layers"]["coat"]
    with np.load(BUILD / name / "parts.npz") as z:
        names, part, v = [str(n) for n in z["names"]], z["point_part"], z["v"]
    mine = np.isin(part, [k for k, n in enumerate(names) if n in ("coat", "shawl")])
    tree = core.B.cKDTree(v[mine])
    bones, plain = mo.motion(GENDER[side]).names, bind.body_weights
    top = p["guide"]["top"] / 100

    def weights(side, x, n):
        w, sure = plain(side, x, n)
        # The sleeves stay with the arms.
        on = (tree.query(x, distance_upper_bound=1e-6)[0] < 1e-6) & (sleeve_place(side, x) < 0.12)
        t = STEP(top + 0.02, top - 0.16, x[on, 1])[:, None]
        legs = cl.thigh_share(side, x[on], p.get("legs", 0.35), 0.95, 0.35)
        hang = np.zeros((on.sum(), w.shape[1]))
        for k, b in enumerate(("lthigh_g", "rthigh_g")):
            hang[:, bones.index(b)] = legs[:, k]
        hang[:, bones.index("pelvis_g")] = 1 - legs.sum(1)
        w[on], sure[on] = w[on] * (1 - t) + hang * t, np.maximum(sure[on], t[:, 0])
        return w, sure

    bind.body_weights = weights
    try:
        bind.make(name)
    finally:
        bind.body_weights = plain


# ------------------------------------------------ the guides


class Loop(guides.Ring):
    """The guide of a skirt that is closed all around: columns of points from the belt to the hem. The first column stands behind."""

    def __init__(self, p: dict, top: float) -> None:
        g = p.get("guide", {})
        n, rows = g.get("columns", 13), g.get("rows", 4)
        # `at` names the angles of the columns on one side, from 0 in front to 180 behind. The other side is its mirror image.
        at = np.array(g["at"], float) if "at" in g else None
        n = n if at is None else len(np.unique(np.r_[-at, at])) - 1
        self.p, self.top, self.axis, self.mean = p, top, np.array([0, 0, p.get("middle", -8) / 1000]), p.get("radius", 170) / 1000
        u = np.linspace(-180, 180, 4001)
        h = np.minimum(guides.lower_edge(p, u), guides.lower_edge(p, -u))
        # The hem jumps at the sides of the front flap. The guide goes over from one height to the other within a few centimetres.
        h = ndimage.gaussian_filter1d(ndimage.minimum_filter1d(h, 41), 60, mode="wrap")
        self.slit = -9.0
        self.u = np.linspace(-180, 180, n + 1) if at is None else np.unique(np.r_[-at, at])
        self.h = np.interp(self.u, u, h)
        gap = np.r_[g.get("first", 1), np.ones(rows - 2)]
        self.s = np.r_[0, np.cumsum(gap) / gap.sum()]
        y = top - self.s[None] * (top - self.h[:-1, None])
        self.id = np.arange(n * rows).reshape(n, rows)
        self.flat = np.stack([np.repeat(self.u[:-1, None], rows, 1).ravel(), y.ravel()], 1)
        self.held = np.zeros(n * rows, np.float32)
        self.held[self.id[:, 0]] = 1
        if "slip" in g:
            near, far, much = g["slip"]
            self.held[self.id[(np.abs(self.u[:-1]) >= near) & (np.abs(self.u[:-1]) <= far), 0]] = much
        self.id = np.r_[self.id, self.id[:1]]
        self.f = faces(self.id, self.u[:-1] + self.u[1:] > 0)


class Open(guides.Ring):
    """The guide of the hanging part of the coat: columns from one front edge around the back to the other one."""

    def __init__(self, c: Coat, g: dict, axis) -> None:
        n, rows = g.get("columns", 13), g.get("rows", 11)
        self.c, self.top, self.axis = c, g["top"] / 100, axis
        self.a, self.s = np.linspace(-1, 1, n), np.linspace(0, 1, rows)
        a, s = np.meshgrid(self.a, self.s, indexing="ij")
        self.id = np.arange(n * rows).reshape(n, rows)
        y = self.height(a, s)
        self.flat = np.stack([self.angle(a, y).ravel(), y.ravel()], 1)
        self.held = np.zeros(n * rows, np.float32)
        self.held[self.id[:, 0]] = 1
        self.f = faces(self.id, self.a[:-1] + self.a[1:] > 0)

    def angle(self, a, y):
        """The angle of a column: -1 is the front edge on the character's right side, 0 the middle of the back."""
        return np.where(a < 0, -1, 1) * (180 - np.abs(a) * (180 - self.c.edge(y)))

    def low(self, a):
        """The hem in the column `a`. Its angle and its height depend on each other a little."""
        y = np.full(np.shape(a), 0.12)
        for _ in range(3):
            y = np.interp(np.abs(self.angle(a, y)), *np.array(self.c.p["hem"], float).T) / 100
        return y

    def height(self, a, s):
        return self.top - s * (self.top - self.low(a))

    def links(self, x, side):
        u, _, y = self.polar(x)
        a = np.clip(np.where(u < 0, -1, 1) * (180 - np.abs(u)) / (180 - self.c.edge(y)), -1, 1)
        s = np.clip((self.top - y) / (self.top - self.low(a)), 0, 1)
        k, r = (np.clip(np.searchsorted(q, w, side="right") - 1, 0, len(q) - 2) for q, w in ((self.a, a), (self.s, s)))
        t, q = (a - self.a[k]) / (self.a[k + 1] - self.a[k]), (s - self.s[r]) / (self.s[r + 1] - self.s[r])
        return np.stack([self.id[k, r], self.id[k + 1, r], self.id[k, r + 1], self.id[k + 1, r + 1]], 1), np.stack([(1 - t) * (1 - q), t * (1 - q), (1 - t) * q, t * q], 1)


class Shared(Open):
    """One guide for the coat and the skirt below it. The columns of the coat go on across its open front, but only down to the hem of the skirt.

    So the coat and the skirt move together, and the skirt can hardly come through the coat. The guide of the coat asks for it with `front`:

    front     the angles of the columns in the open front on one side, 0 in the middle. The other side is their mirror image
    levels    the heights in centimetres of the rows below the belt that all columns have. The columns in front end at the last one. The other
              rows of the coat lie evenly between it and the hem. The first two rows lie at `top` and at the lower edge of the belt
    slit      for a skirt that is open in front: the height in centimetres from which the guide is open too, one of `levels`. The opening
              lies between the two innermost columns of `front`, so there is no column 0. Without it, cloth that nobody sees spans the opening"""

    def __init__(self, c: Coat, g: dict, axis, belt: float) -> None:
        super().__init__(c, g, axis)
        n, rows = g.get("columns", 13), g.get("rows", 11)
        self.level = np.r_[self.top, belt, np.array(g["levels"], float) / 100]
        self.below = np.linspace(0, 1, rows - len(self.level) + 1)[1:]
        a = np.repeat(self.a[:, None], rows, 1)
        y = np.repeat(self.level[None], n, 0)
        low = self.low(self.a)[:, None]
        y = np.c_[y, self.level[-1] - self.below * (self.level[-1] - low)]
        coat = np.stack([self.angle(a, y).ravel(), y.ravel()], 1)
        # ---- the columns in front, from the character's left to the right
        self.front = np.unique(np.r_[g["front"], -np.array(g["front"])])[::-1].astype(float)
        deep = len(self.level) - 1
        more = np.stack(np.broadcast_arrays(self.front[:, None], self.level[None, 1:]), -1).reshape(-1, 2)
        ids = n * rows + np.arange(len(more)).reshape(len(self.front), deep)
        self.bib = np.r_[self.id[-1:, 1 : deep + 1], ids, self.id[:1, 1 : deep + 1]]
        self.flat, self.count = np.r_[coat, more], len(coat)
        self.held = np.zeros(len(self.flat), np.float32)
        self.held[self.id[:, 0]] = self.held[ids[:, 0]] = 1
        if "slip" in g:
            near, far, much = g["slip"]
            self.held[ids[(np.abs(self.front) >= near) & (np.abs(self.front) <= far), 0]] = much
        u = np.r_[1, self.front, -1]
        self.slit, self.gap = g.get("slit", -9) / 100, len(self.front) // 2
        whole = np.ones((len(self.bib) - 1, deep - 1, 2), bool)
        whole[self.gap, self.level[1:-1] < self.slit + 1e-6] = False
        self.f = np.r_[self.f, faces(self.bib, u[:-1] + u[1:] > 0)[whole.ravel()]]

    def links(self, x, side):
        u, _, y = self.polar(x)
        edge = self.c.edge(y)
        a = np.clip(np.where(u < 0, -1, 1) * (180 - np.abs(u)) / (180 - edge), -1, 1)
        k = np.clip(np.searchsorted(self.a, a, side="right") - 1, 0, len(self.a) - 2)
        t = (a - self.a[k]) / (self.a[k + 1] - self.a[k])
        # Each column has rows of its own below the last common one, so the rows are looked up at the place of the point.
        rows = np.c_[np.repeat(self.level[None], len(x), 0), self.level[-1] - self.below * (self.level[-1] - self.low(a))[:, None]]
        cell = lambda rows: np.clip((rows > y[:, None]).sum(1) - 1, 0, rows.shape[1] - 2)  # noqa: E731
        i = np.arange(len(x))
        r = cell(rows)
        q = np.clip((rows[i, r] - y) / (rows[i, r] - rows[i, r + 1]), 0, 1)
        ids = np.stack([self.id[k, r], self.id[k + 1, r], self.id[k, r + 1], self.id[k + 1, r + 1]], 1)
        # ---- the skirt in front of the edges of the coat
        on = np.nonzero((side > 0) & (np.abs(u) < edge))[0]
        at = np.c_[edge[on], np.repeat(self.front[None], len(on), 0), -edge[on]]
        j = np.clip((at >= u[on, None]).sum(1) - 1, 0, at.shape[1] - 2)
        i = np.arange(len(on))
        t[on] = np.clip((at[i, j] - u[on]) / np.maximum(at[i, j] - at[i, j + 1], 1e-6), 0, 1)
        # Below its upper end each side of the opening hangs on its own column.
        t[on] = np.where((j == self.gap) & (y[on] < self.slit), u[on] < 0, t[on])
        rows = np.repeat(self.level[None, 1:], len(on), 0)
        r = np.clip((rows > y[on, None]).sum(1) - 1, 0, rows.shape[1] - 2)
        q[on] = np.clip((rows[i, r] - y[on]) / (rows[i, r] - rows[i, r + 1]), 0, 1)
        ids[on] = np.stack([self.bib[j, r], self.bib[j + 1, r], self.bib[j, r + 1], self.bib[j + 1, r + 1]], 1)
        return ids, np.stack([(1 - t) * (1 - q), t * (1 - q), (1 - t) * q, t * q], 1)


def faces(ids, left):
    """The triangles of a grid of points. The two halves have mirrored diagonals, so that the cloth moves in the same way on both sides."""
    a, b, c, d = ids[:-1, :-1], ids[1:, :-1], ids[:-1, 1:], ids[1:, 1:]
    left = np.broadcast_to(left[:, None], a.shape)[..., None, None]
    one = np.where(left, np.stack([np.stack([a, c, d], -1), np.stack([a, d, b], -1)], 2), np.stack([np.stack([a, c, b], -1), np.stack([b, c, d], -1)], 2))
    return one.reshape(-1, 3)


def guide(name: str) -> list:
    """Writes cloth.npz and cloth_coat.npz, one simple sheet for the skirt and one for the coat over it. A coat whose guide has `front` shares
    it with the skirt (`Shared`), and then there is only cloth.npz."""
    o = pt.load(name)
    layers = o["layers"]
    p, q = layers["skirt"], layers["coat"]
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("source", "point_part", "names")}
    with np.load(BUILD / name / "bind.npz") as z:
        b = {k: z[k] for k in z.files}
    with np.load(BUILD / name / "light.npz") as z:
        x, part = z["source"].astype(float), z["point_part"]
    names = [str(n) for n in m["names"]]
    kind = lambda *some: np.array([n.startswith(some) for n in names] + [False])  # noqa: E731
    top = guides.belt_low({**o, "game": o["game"]}) + 0.004
    form = object.__new__(Coat)
    form.p, form.axis = q, np.array([0.0, 0.0, q.get("middle", -15) / 1000])
    loop = Loop
    if "slit" in p.get("guide", {}):
        from coat_extra import Split as loop
    made = [("skirt", "skirt", loop(p, top), kind("skirt"), p.get("guide", {}), p["thick"]), ("coat", "cape", Open(form, q["guide"], form.axis), kind("coat", "shawl"), q["guide"], q["thick"])]
    if shared := "front" in q["guide"]:
        made = [("coat", q["guide"].get("kind", "cape"), Shared(form, q["guide"], form.axis, top), kind("coat", "shawl", "skirt"), q["guide"], q["thick"])]
        (BUILD / name / "cloth_coat.npz").unlink(missing_ok=True)
    say(f"{name}: {sum(len(r.flat) for _, _, r, *_ in made)} points in the guides, and the game allows {guides.MOST}")
    if sum(len(r.flat) for _, _, r, *_ in made) > guides.MOST:
        raise SystemExit("The guides have too many points.")
    arm = sleeve_place(o["side"], x) > 0.12
    out = []
    for file, sort, ring, mine, g, thick in made:
        ids = np.nonzero(mine[m["point_part"]] & (sleeve_place(o["side"], m["source"]) < 0.12))[0]
        u, r, y = ring.polar(m["source"][ids])
        flat = lambda u, y: np.c_[np.sin(np.radians(u)) * 0.2, np.cos(np.radians(u)) * 0.2, y]  # noqa: E731
        if shared:
            # Each column takes its shape from its own cloth: from the coat, or in front from the skirt.
            own, far = kind("skirt")[m["point_part"]][ids], np.arange(len(ring.flat)) >= ring.count
            near = [core.B.cKDTree(flat(u, y) + [0, 0, 9] * (own != k)[:, None]).query(flat(*ring.flat.T), k=24) for k in (False, True)]
            d, i = (np.where(far[:, None], near[1][k], near[0][k]) for k in (0, 1))
        else:
            d, i = core.B.cKDTree(flat(u, y)).query(flat(*ring.flat.T), k=24)
        w = 1 / (d + 0.003) ** 2
        w /= w.sum(1, keepdims=True)
        down = STEP(0, 0.1, ring.top - ring.flat[:, 1])
        behind = STEP(90, 140, np.abs(ring.flat[:, 0]))
        rr, a = (r[i] * w).sum(1), np.radians(ring.flat[:, 0])
        rr = rr + (g.get("ease", 0) * (1 - behind) + g.get("seat", g.get("ease", 0)) * behind) / 1000 * down
        v = ring.axis * [1, 0, 1] + np.c_[np.sin(a) * rr, ring.flat[:, 1], np.cos(a) * rr]
        f = ring.f
        if ((v - ring.axis) * core.normals(v, f))[:, [0, 2]].sum() < 0:
            f = f[:, ::-1]
        # ---- the points of the light meshes that follow the guide
        on = mine[part] & ~arm
        links, much = ring.links(x, kind("skirt")[part].astype(float) if shared else np.zeros(len(x)))
        share = np.where(on, STEP(0.0, g.get("soft", 40) / 1000, ring.top - x[:, 1]), 0)
        if shared:
            low = kind("skirt")[part]
            share[low] = STEP(0.0, p["guide"].get("soft", 40) / 1000, top - x[low, 1])
        # The coat above its held row and its sleeves lie on top of the cloth, and not below it (see `guides.make`).
        above = kind("coat", "shawl", "cuff", "skirt")[part]
        if sort == "skirt" or shared:
            # The belt and all that is worn on it lie on the skirt. The coat hangs over them, so for the coat they count as things below.
            above |= kind("belt", "sash", "clip", "strap")[part]
            above |= (x[:, 1] > top) & (x[:, 1] < top + 0.15) & (np.hypot(x[:, 0], x[:, 2]) < 0.25)
        if shared:
            # Only the front of the belt and of the tunic lies on the skirt. Behind the edges of the coat they lie below the cloth, and so does the top of the skirt.
            u, _, y = ring.polar(x)
            above &= kind("coat", "shawl", "cuff")[part] | (np.abs(u) < form.edge(y))
        share[above & (share <= 0) & ~((sort == "cape") & (not shared) & kind("skirt")[part])] = guides.ABOVE
        got = {"name": np.array(file), "kind": np.array(sort), "points": v.astype("f4"), "triangles": f.astype("u4"), "held": ring.held, "bones": b["bones"], "weight": np.einsum("pk,pkb->pb", w, b["weight"][ids[i]]).astype("f4"),
               "channels": b["channels"], "moves": np.einsum("pk,cpki->cpi", w, b["move"][:, ids[i]]).astype("f4"), "thickness": np.array(g["apart"] / 1000 if "apart" in g else thick / 2000), "links": links.astype("u4"), "link_weights": much.astype("f4"), "share": share.astype("f4")}
        got.update(guides.wool(g))
        save(BUILD / name / ("cloth.npz" if sort == "skirt" or shared else f"cloth_{file}.npz"), **got)
        e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
        long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1) * 100
        say(f"  {file}: {len(v)} points, {long.min():.1f} to {long.max():.1f} cm between them, and {int((share > 0).sum())} points of the light meshes follow it")
        out.append(got)
    return out


# ------------------------------------------------ the steps of `rebuild.py`


def build_all(name: str) -> dict:
    out = make(name, pt.load(name))
    save(BUILD / name / "parts.npz", **out)
    build.look(out, pt.load(name)["side"], BUILD / name / "parts.png")
    return out


def game(mod: str, name: str) -> None:
    """`to_game.py`, which asks `guides.py` for the guide of a robe. Here it gets both guides."""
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
