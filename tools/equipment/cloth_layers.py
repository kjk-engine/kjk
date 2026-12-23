"""Builds garments of cloth in layers: sheets that a cloth simulation lays in folds, and parts with thickness on top of them.

    python build.py i_m [picture.png]

`build.py` calls this module for an outfit file that has a list `layers`. The result has the same form as for armor, so all
later steps are the same. This file holds what all such garments share.
"""
from __future__ import annotations

import time

import numpy as np
import scipy.sparse as sp

import build
import charts
import drape
import fine
import folds as fo
import layout
import onto_body
import outlines
import parts as pt
import sheets as sh
from common import BUILD, GENDER, core, say, solver

STEP = core.smoothstep
LINES = {"arm": (("upperarm_l", "forearm_l"), ("forearm_l", "hand_l")), "leg": (("thigh_l", "shin_l"), ("shin_l", "foot_l"))}


def joints(side: str) -> dict:
    from register import our_joints

    return {k: np.asarray(v, float) for k, v in our_joints(GENDER[side]).items()}


def limb(side: str, kind: str, p: np.ndarray, sign: int):
    """Places along a whole arm or leg: 0 is the shoulder or the hip, 1 the elbow or the knee, and 2 the wrist or the ankle.

    Gives the number, the distance from the line between the joints, and the direction of the limb there."""
    j = joints(side)
    q = p * [sign, 1, 1]
    best, at, way = np.full(len(p), np.inf), np.zeros(len(p)), np.zeros((len(p), 3))
    for k, (a, b) in enumerate(LINES[kind]):
        d = j[b] - j[a]
        t = (q - j[a]) @ d / (d @ d)
        c = np.clip(t, -0.5 if k == 0 else 0, 1.6 if k == 1 else 1)
        far = np.linalg.norm(q - j[a] - c[:, None] * d, axis=1)
        on = far < best
        best[on], at[on], way[on] = far[on], (k + c)[on], (core.unit(d) * [sign, 1, 1])
    return at, best, way


def arm_place(side: str, x) -> np.ndarray:
    """The place along the arm as `limb` gives it, and 0 for points of the trunk."""
    out = np.zeros(len(x))
    for sign in (1, -1):
        on = x[:, 0] * sign > 0
        at, far, _ = limb(side, "arm", x[on], sign)
        out[on] = np.where(far < 0.13, at, 0)
    return out


def centred(s: fine.Surface, side: str, least: float = 0.004) -> fine.Surface:
    """Moves the arms and the legs of the original sideways where our limb is not in the middle of them.

    A section only moves as far as is needed to give the limb `least` metres of room on both sides, so a form that stands off
    on purpose, such as cloth that puffs out behind the knee, stays as it is.
    """
    skin = onto_body.skin(side)
    part = charts.parts_of(s, side)
    v, v0 = s.v.copy(), s.v0.copy()
    for kind, first in (("arm", 1), ("leg", 3)):
        for sign in (1, -1):
            many = len(charts.LIMBS)
            own = np.isin(part, [first + (many if sign < 0 else 0), first + 1 + (many if sign < 0 else 0)])
            if kind == "leg":
                own |= part == 5 + (many if sign < 0 else 0)
            else:
                own |= (part < 0) & (s.v[:, 0] * sign > 0)
            i = np.nonzero(own)[0]
            at, far, way = limb(side, kind, s.v[i], sign)
            bt, bfar, _ = limb(side, kind, skin.v, sign)
            near = (bfar < 0.13) & (skin.v[:, 0] * sign > (0.02 if kind == "leg" else 0.2))
            grid = np.arange(0.35, 1.96, 0.1)
            move = np.zeros((len(grid), 3))
            for k, g in enumerate(grid):
                a, b = np.abs(at - g) < 0.05, near & (np.abs(bt - g) < 0.05)
                if a.sum() < 20 or b.sum() < 20:
                    move[k] = np.nan
                    continue
                w = core.unit(way[a].mean(0))
                x = core.unit(np.cross(w, [0, 0, 1.0]))
                for d in (x, np.cross(w, x)):
                    p, q = s.v[i][a] @ d, skin.v[b] @ d
                    hi, lo = np.quantile(p, 0.98) - q.max(), q.min() - np.quantile(p, 0.02)
                    if min(hi, lo) < least < max(hi, lo):
                        move[k] += d * np.sign(lo - hi) * min(least - min(hi, lo), abs(hi - lo) / 2)
            ok = np.isfinite(move[:, 0])
            move = np.stack([np.interp(grid, grid[ok], move[ok, c]) for c in range(3)], 1)
            for _ in range(4):
                move = np.r_[move[:1], 0.25 * move[:-2] + 0.5 * move[1:-1] + 0.25 * move[2:], move[-1:]]
            d = np.stack([np.interp(at, grid, move[:, c]) for c in range(3)], 1) * STEP(0.1, 0.45, at)[:, None]
            v[i] += d
            v0[i] += d
            if np.abs(move).max() > 0.002:
                say(f"  the original's {kind} moved by up to {1000 * np.linalg.norm(move, axis=1).max():.0f} mm to lie around ours")
    return fine.Surface(v0, v, s.f, s.uv, s.old, s.piece, s.w, s.bones)


class Work:
    """What the layers of one outfit share: the original on our body, its charts, the skin, and the layers made so far."""

    def __init__(self, o: dict) -> None:
        self.o, self.side = o, o["side"]
        s = fine.load(o["game"], o["model"], self.side)
        s = build.close_holes(s)
        v, f, (v0, share) = sh.mended(s.v, s.f, [s.v0, s.w])
        v, f, (v0, share), _ = build.tidy(v, f, [v0, share])
        s = fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), share, s.bones)
        self.s = centred(s, self.side)
        self.ch = charts.every(self.s, self.side)
        self.skin = onto_body.skin(self.side)
        self.surf = core.B.Surface(self.skin.v, self.skin.f, 16)
        self.sheets, self.made = {}, []

    def chart(self, limb: str, p: np.ndarray, sign: int = 1):
        """The place of points on a chart: the angle and the number along the limb."""
        return self.ch[limb, sign].place(p)

    def form(self, box, room, grid: float = 0.005, soft: float = 0.003, own: bool = False, span=None):
        """The original as one clean closed surface that lies at least `room` metres outside our skin, inside a box.

        The original has open slits and folded steps, and some of them only close when the skin below fills them.
        `room` is a number, or a function that gives it for places in space. With `own` the form does not use the original at all.
        `span` is a radius in metres and a function that gives a share from 0 to 1. Cloth lies over hollows that are narrower than this
        radius, such as the groove of the spine, and does not go down into them."""
        from scipy.ndimage import distance_transform_edt, gaussian_filter
        from skimage.measure import marching_cubes

        box = np.array(box, float)
        b = drape.Solid(self.skin.v, self.skin.f, grid=grid, box=box, whole_box=True)
        far = b.field
        if callable(room):
            at = np.stack(np.meshgrid(*[box[0][k] + grid * np.arange(far.shape[k]) for k in range(3)], indexing="ij"), -1)
            near = np.abs(far) < 0.08
            give = np.zeros(far.shape, np.float32)
            give[near] = room(at[near])
            far = far - give
        else:
            far = far - room
        far = far if own else np.minimum(drape.Solid(self.s.v, self.s.f, grid=grid, box=box, whole_box=True).field, far)
        if span:
            wide, share = span
            closed = wide - (distance_transform_edt(far < wide) - 0.5) * grid
            at = np.stack(np.meshgrid(*[box[0][k] + grid * np.arange(far.shape[k]) for k in range(3)], indexing="ij"), -1)
            far = far + share(at) * np.minimum(closed - far, 0)
        x, f, _, _ = marching_cubes(gaussian_filter(far, soft / grid), 0.0)
        x = x * grid + box[0]
        n = np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]])
        m = x[f].mean(1)
        return x, f[:, :: 1 if ((m - x.mean(0)) * n).sum() > 0 else -1].astype(int)

    def limbs(self, x):
        """The limb that carries each point, read from the original: an index into `charts.LIMBS`, or 6 for a hand, and its side."""
        if not hasattr(self, "part"):
            self.part = charts.parts_of(self.s, self.side)
            self.tree = core.B.cKDTree(self.s.v)
        p = self.part[self.tree.query(x, k=1)[1]]
        return np.where(p < 0, 6, p % len(charts.LIMBS))

    def out(self, v, f, want, reach: float = 0.03):
        return build.out_of_skin(v, f, self.skin, np.broadcast_to(np.asarray(want, float), (len(v),)), reach)


def line(points, u):
    """A line over the angle on a chart, read at the angles `u`."""
    q = np.array(points, float)
    return np.interp(u, q[:, 0], q[:, 1])


# ------------------------------------------------ the tunic


def side_of(p, points):
    """The distance to an open line. It is positive on the right hand of somebody who walks along the line on the chart."""
    q = np.asarray(points, float)
    best, sign = np.full(len(p), np.inf), np.ones(len(p))
    for k in range(len(q) - 1):
        a, b = q[k], q[k + 1]
        ab = b - a
        t = ((p - a) @ ab) / (ab @ ab)
        c = np.clip(t, -1e9 if k == 0 else 0, 1e9 if k == len(q) - 2 else 1)
        r = np.linalg.norm(p - a - c[:, None] * ab, axis=1)
        z = ab[1] * (p[:, 0] - a[0]) - ab[0] * (p[:, 1] - a[1])
        on = r < best - 1e-9
        best[on], sign[on] = r[on], np.sign(z[on])
    return best * np.where(sign == 0, 1, sign)


def on_line(p, points):
    """For places near a line: how far along it they lie, from 0 to 1, and the distance."""
    q = np.asarray(points, float)
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
    best, at = np.full(len(p), np.inf), np.zeros(len(p))
    for k in range(len(q) - 1):
        ab = q[k + 1] - q[k]
        t = np.clip(((p - q[k]) @ ab) / (ab @ ab), 0, 1)
        r = np.linalg.norm(p - q[k] - t[:, None] * ab, axis=1)
        on = r < best
        best[on], at[on] = r[on], (long[k] + t[on] * (long[k + 1] - long[k])) / long[-1]
    return at, best


class Tunic:
    """The upper part: one piece of cloth with sleeves, whose right front lies over the left front.

    It takes these lines from the outfit file, all on the chart of the trunk or of the forearm:
    neck    the height of the neckline over the angle at the sides and behind, the same on both sides
    upper   the front edge of the character's right side, which lies on top: a line from the shoulder down to the belt, as places in
            centimetres to the character's left and above the floor. Seen from the front it is as straight as it is drawn
    lower   the front edge of the left side in the same way, from below the upper front up to the shoulder
    hem     the height at which the cloth ends below the belt
    sleeve  the end of the sleeves over the angle
    """

    def __init__(self, w: Work, p: dict, size: float = 0.0075) -> None:
        self.w, self.p = w, p
        trunk = self.trunk = w.ch["trunk", 1]
        low = trunk.length * p["hem"] / 100 + onto_body.skin(w.side).crotch
        room, neck = p.get("room", 6) / 1000, joints(w.side)["neck"]

        # The bands of the forearm go on below the ends of the sleeves and need room there.
        def bands(q):
            at = arm_place(w.side, q)
            return p.get("bands", 5) / 1000 * STEP(1.2, 1.36, at) + p.get("sleeve_room", 0) / 1000 * STEP(0.15, 0.35, at) * (1 - STEP(1.0, 1.2, at))

        def give(q):
            # At the neck only the collar of the original counts, and not the neck inside it.
            r = np.linalg.norm((q - neck)[:, [0, 2]], axis=1)
            return room + bands(q) - 0.05 * STEP(neck[1] - 0.01, neck[1] + 0.03, q[:, 1]) * (1 - STEP(0.10, 0.13, r))

        def share(q):
            aside = np.linalg.norm((q - neck)[..., [0, 2]], axis=-1)
            return (1 - STEP(0.14, 0.20, np.abs(q[..., 0]))) * np.maximum(1 - STEP(neck[1] - 0.10, neck[1] - 0.05, q[..., 1]), STEP(0.10, 0.14, aside))

        x, f = w.form([[-0.62, low - 0.03, -0.30], [0.62, 1.60, 0.32]], give, span=(p.get("span", 70) / 1000, share))
        x, f = sh.evenly(x, f, size, 4)
        # The trunk is drawn smoother than the sleeves, because the cloth spans the hollows between the muscles.
        y, z = (fine.fair(x, f, r / 1000) for r in p.get("fair", (22, 55)))
        x = y + STEP(0.0, 0.05, 0.19 - np.abs(x[:, 0]))[:, None] * (z - y)
        arm = np.isin(w.limbs(x), (1, 2, 6))
        # Everything above the neckline, below the belt and beyond the sleeves goes away.
        u, t = trunk.place(x)
        d = np.where(arm, 1.0, np.minimum((line(p["neck"], np.abs(u)) - t) / 100 * trunk.length, (t - p["hem"]) / 100 * trunk.length))
        for sign in (1, -1):
            c = w.ch["forearm", sign]
            a, b = c.place(x)
            on = arm & (x[:, 0] * sign > 0)
            d = np.where(on, np.minimum(d, (line(p["sleeve"], a) - b) / 100 * c.length), d)
        d = np.clip(d, -0.05, 0.05)
        x, f, _, _ = sh.cut(x, f, [], d, size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x, f, _ = sh.mended(x, f, [])
        # The cut follows the small steps of the grid, so the open edges are drawn as clean lines.
        x = build.along(layout.rim_of(f), x, x, 0.012)
        # Skin bulges between the neck and a raised shoulder, and a neck cloth lies below the tunic. So the cloth can get more room there.
        aside = np.linalg.norm((x - neck)[:, [0, 2]], axis=1)
        bulge = p.get("neck_room", 0) / 1000 * (1 - STEP(0.09, 0.15, aside)) * STEP(neck[1] - 0.10, neck[1] - 0.04, x[:, 1])
        x = w.out(x, f, room + bands(x) + bulge, 0.02)
        x, f = sh.evenly(x, f, size, 4)
        self.v, self.f = self.crossed(x, f, size)

    def flat(self, x):
        u, t = self.trunk.place(x)
        return self.trunk.metres(u, t)

    def crossed(self, x, f, size):
        """Cuts the front along the crossing line and lets the lower front go on below the upper one."""
        p, trunk = self.p, self.trunk
        self.cross, self.under = self.front_line(x, f, p["upper"], -1), self.front_line(x, f, p["lower"], 1)
        # The height at which the two edges cross.
        way = self.space[-1]
        self.meet = way[np.argmax(side_of(self.flat(way), self.under) > 0), 1]
        q = self.flat(x)
        near = (np.abs(q[:, 0]) < np.radians(125) * trunk.radius) & (np.abs(x[:, 0]) < 0.2) & (x[:, 2] > -0.02)
        # Walking down the line, the character's right side lies on the right hand of the chart's reader when seen from outside.
        d = np.where(near, side_of(q, self.cross), 1.0)
        d = np.clip(d, -0.05, 0.3)
        d = np.where(near, d, np.sign(q[:, 0]) * -0.05)
        v, f, _, k = sh.cut(x, f, [], np.where(near, d, 0.05), size)
        q = self.flat(v)
        near = (np.abs(q[:, 0]) < np.radians(125) * trunk.radius) & (np.abs(v[:, 0]) < 0.2) & (v[:, 2] > -0.02)
        mid = v[f].mean(1)
        fd = side_of(self.flat(mid), self.cross)
        front = near[f].all(1)
        left = front & (k[f] <= 0).all(1)
        on_line_ = np.abs(k) < 1e-12
        on_line_ &= near
        wide = p.get("under", 90) / 1000
        flap = front & ~left & (fd < wide)
        # The upper front and the rest of the garment get their own points on the line, and the lower front keeps the old ones.
        new = np.full(len(v), -1)
        ids = np.nonzero(on_line_)[0]
        new[ids] = len(v) + np.arange(len(ids))
        right = front & ~left
        g = f.copy()
        g[right] = np.where(new[f[right]] >= 0, new[f[right]], f[right])
        own = np.unique(f[flap])
        own = own[~on_line_[own]]
        more = np.full(len(v), -1)
        more[own] = len(v) + len(ids) + np.arange(len(own))
        h = f[flap]
        h = np.where(on_line_[h], h, more[h])
        x = np.r_[v, v[ids], v[own]]
        n = core.normals(v, f)
        dd = np.r_[side_of(self.flat(v), self.cross), np.zeros(len(ids)), side_of(self.flat(v[own]), self.cross)]
        lay = np.zeros(len(x))
        lift = np.r_[np.where((k > 0) & near, 1.0, 0), np.ones(len(ids)), np.zeros(len(own))]
        # The upper front starts a little outside, so that the two fronts never begin inside each other.
        far = np.clip(dd / wide, 0, 1.6)
        up = lift * self.p.get("gap", 4) / 1000 * (1 - STEP(0.9, 1.5, far))
        x = x + up[:, None] * np.r_[n, n[ids], n[own]]
        self.lower = np.r_[own * 0 + len(v) + len(ids) + np.arange(len(own)), np.nonzero(on_line_)[0], np.nonzero((k < 0) & near & (dd[: len(v)] > -0.05))[0]]
        self.upper = np.r_[np.nonzero(lift[: len(v)] * (dd[: len(v)] < wide * 1.05))[0], len(v) + np.arange(len(ids))]
        out = np.r_[g, h]
        self.region = np.r_[np.where(left, 1, 0), np.full(len(h), 2)]           # 1 is the lower front that is seen, and 2 its hidden part
        # The lower front and its hidden part end at their own edge. Above it, the undershirt shows between the two fronts.
        kind = np.zeros(len(x))
        kind[np.unique(g[left])] = 1.0
        kind[len(v) + len(ids):] = 2.0
        kind[np.nonzero(on_line_)[0]] = 1.5
        lift = np.r_[lift[: len(v)] * (dd[: len(v)] < wide * 1.05), np.ones(len(ids)), np.zeros(len(own))]
        low = np.zeros(len(x))
        low[self.lower] = 1
        edge = np.where(kind > 0, side_of(self.flat(x), self.under), 0.05)
        x, out, (kind, lift, low), _ = sh.cut(x, out, [kind, lift, low], np.clip(edge, -0.05, 0.05), size, 1)
        x, out, (kind, lift, low) = sh.biggest(x, out, [kind, lift, low], 0.3)
        self.upper, self.lower = np.nonzero(lift > 0.5)[0], np.nonzero(low > 0.5)[0]
        mean = kind[out].mean(1)
        self.region = np.where((mean > 1.501) | (kind[out] > 1.6).any(1), 2, np.where((kind[out] > 0.5).any(1), 1, 0))
        return x, out

    def front_line(self, x, f, points, sign: int):
        """The place on the chart of a line that is drawn as it looks from the front. At its upper end it goes on to the side of the neck."""
        from scipy.interpolate import LinearNDInterpolator

        n = core.normals(x, f)
        on = (n[:, 2] > 0.15) & (x[:, 2] > -0.03) & (np.abs(x[:, 0]) < 0.24)
        deep = LinearNDInterpolator(x[on][:, :2], x[on][:, 2])
        q = np.array(points, float) / 100
        long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
        s = np.arange(0, long[-1], 0.006)
        q = np.stack([np.interp(s, long, q[:, k]) for k in (0, 1)], 1)
        z = deep(q)
        q, z = q[np.isfinite(z)], z[np.isfinite(z)]
        z = fo.smooth(z, 4)
        self.space = getattr(self, "space", {})
        self.space[sign] = np.c_[q, z]
        m = self.flat(np.c_[q, z])
        top = self.trunk.metres(sign * 95, line(self.p["neck"], 95) + 3)[None]
        return np.r_[top, m] if sign < 0 else np.r_[m, top]

    def band(self, x, sign: int):
        """The distance in space to the front edge of one side: -1 is the upper front, and 1 the lower one."""
        q = self.space[sign]
        # Below the shoulder pads, the edge goes on in its own direction.
        end = 0 if sign < 0 else -1
        way = core.unit((q[end] - q[8 if sign < 0 else -9])[None])[0]
        more = q[end] + way * np.arange(1, 21)[:, None] * 0.005
        return core.B.cKDTree(sh.dense_line(np.r_[more[::-1], q] if sign < 0 else np.r_[q, more])).query(x)[0]

    def cloth(self, x):
        """What holds the cloth and how much longer than its form it is."""
        w, p = self.w, self.p
        u, t = self.trunk.place(x)
        long = np.zeros((len(x), 2))
        way = np.tile([0, 1.0, 0], (len(x), 1))
        held = np.zeros(len(x))
        arm = np.zeros(len(x))
        for sign in (1, -1):
            on = x[:, 0] * sign > 0
            at, far, d = limb(w.side, "arm", x[on], sign)
            c = w.ch["forearm", sign]
            a, b = c.place(x[on])
            share = STEP(0.05, 0.45, at) * (far < 0.16)
            way[on] = core.unit((1 - share)[:, None] * way[on] + share[:, None] * d)
            arm[on] = share
            along = np.interp(at, *np.array(p["sleeve_long"]).T)
            around = np.interp(at, *np.array(p["sleeve_wide"]).T)
            long[on, 0], long[on, 1] = share * along, share * around
            end = (line(p["sleeve"], a) - b) / 100 * c.length
            held[on] = np.maximum(held[on], (share > 0.9) * (1 - STEP(0.008, 0.02, end)))
        top = p["belt"]
        trunk = 1 - arm
        up = (t - top) / 100 * self.trunk.length
        long[:, 0] += trunk * p.get("long", 0.04) * (1 - STEP(0.10, 0.25, up))
        long[:, 1] += trunk * (p.get("wide", 0.01) + p.get("gather", 0.06) * (1 - STEP(0.0, 0.14, up)))
        held = np.maximum(held, (1 - STEP(0.0, 0.012, up)) * (trunk > 0.5))
        # The yokes lie on the shoulders and hold the cloth there. The lapels are stiff and stay nearly where they are.
        yoke = np.array(p["yoke"], float)
        for sign in (1, -1):
            c = w.ch["shoulder", sign]
            q = np.stack(c.place(x), 1)
            deep = outlines.distance(q, yoke) * c.length
            held = np.maximum(held, STEP(0.0, 0.02, deep) * (x[:, 0] * sign > 0.03) * (np.linalg.norm(x * [sign, 1, 1] - joints(w.side)["upperarm_l"], axis=1) < 0.2))
        q = self.flat(x)
        edge = np.minimum((line(p["neck"], np.abs(u)) - t) / 100 * self.trunk.length, 1)
        near = np.where(x[:, 2] > 0, np.minimum(np.minimum(self.band(x, -1), self.band(x, 1)), np.maximum(edge, 0)), np.maximum(edge, 0))
        held = np.maximum(held, p.get("lapel_hold", 0.35) * (1 - STEP(0.045, 0.06, near)) * (arm < 0.5))
        return held, way, long, arm


ROUND = {"arm": 0.065, "leg": 0.085}          # A usual radius, which turns angles around a limb into metres.


def limb_map(side: str, kind: str, x, sign: int):
    """A flat map of an arm or a leg in metres: how far around it a point lies, and how far along. 0 around is the inner side of
    the elbow or the back of the knee, and more goes up on an arm and to the outer side on a leg."""
    j = joints(side)
    at, far, way = limb(side, kind, x, sign)
    long = [np.linalg.norm(j[b] - j[a]) for a, b in LINES[kind]]
    s = np.where(at < 1, at * long[0], long[0] + (at - 1) * long[1])
    base = np.stack([j[a] for a, _ in LINES[kind]])[np.clip(at.astype(int), 0, 1)]
    w = way * [sign, 1, 1]
    q = x * [sign, 1, 1] - base
    q = q - (q * w).sum(1)[:, None] * w
    want = np.array([0, 0.25, 1.0] if kind == "arm" else [0, 0, -1.0])
    front = core.unit(want - (w @ want)[:, None] * w)
    up = np.cross(w, front)
    up *= 1 if kind == "arm" else np.where(up[:, :1] < 0, -1, 1)
    return np.stack([np.arctan2((q * up).sum(1), (q * front).sum(1)) * ROUND[kind], s], 1), at


def around(m, folds, kind: str):
    """The height of folds on the map of a limb, where the two edges of the map are the same line."""
    return sum(fo.lifted(m + np.array([turn * 2 * np.pi * ROUND[kind], 0]), folds) for turn in (-1, 0, 1))


def tunic_folds(t: Tunic, x, seed: int = 5):
    """How far the folds of a tunic lift its cloth at each point."""
    w, p, side = t.w, t.p, t.w.side
    rng = np.random.default_rng(seed)
    trunk = t.trunk
    r, half = trunk.radius, np.pi * trunk.radius
    top = trunk.metres(0, p["belt"])[1]
    q = t.flat(x)
    arm = t.cloth(x)[3]
    k = p.get("fold", 1.0)
    base = onto_body.skin(side).crotch
    half_wide = p.get("half", 19.0)

    def drawn(points, behind=False, flip=1):
        """A line that is drawn as it looks from the front or from behind, on the map of the trunk."""
        a = np.array(points, float) * [flip, 1]
        u = np.degrees(np.arcsin(np.clip(a[:, 0] / half_wide, -1, 1)))
        u = np.where(behind, np.where(u >= 0, 180 - u, -180 - u), u)
        return fo.curved(np.stack([np.radians(u) * r, a[:, 1] / 100 - base], 1))

    pulls, back = [], []
    for w_, h_, *line_ in p.get("pulls", []):
        pulls.append(fo.Fold(drawn(line_), w_ / 1000, h_ / 1000, start=0.03, end=0.06, grow=0.35))
    for w_, h_, *line_ in p.get("back_pulls", []):
        # Both sides of the back get the same folds, but no two folds are alike.
        for sign in (1, -1):
            shift = rng.normal(0, 0.7, (len(line_), 2)) * [1, 0.8]
            back.append(fo.Fold(drawn(np.array(line_, float) + shift, True, sign), w_ / 1000 * rng.uniform(0.9, 1.15), h_ / 1000 * rng.uniform(0.75, 1.15), start=0.03, end=0.05, grow=0.3))
    # Small gathers stand on the belt between the long folds.
    lean = lambda u: np.interp(u, [-half, -0.6 * half, -0.1 * half, 0.4 * half, 0.75 * half, half], [0, 0.15, -0.5, -0.9, -0.2, 0])  # noqa: E731
    front = fo.gathers(rng, (-half, half), lambda u: top, lean, space=(0.026, 0.050), long=(0.02, 0.07), high=(0.003, 0.0055))
    lift = fo.lifted(q, [*front, *pulls, *back]) * (1 - arm) * (0.12 + 0.88 * STEP(-0.004, 0.010, q[:, 1] - top))
    # The lapels are stiff bands, so the folds end beside them.
    near = np.where(x[:, 2] > 0, np.minimum(t.band(x, -1), t.band(x, 1)), 1.0)
    lift = lift * (0.10 + 0.90 * STEP(p["lapel"][1] / 1000 - 0.008, p["lapel"][1] / 1000 + 0.012, near))
    # The sleeves: folds that run around the inner side of the elbow, some below the armpit, and gathers at the cuff.
    for sign in (1, -1):
        on = np.nonzero((x[:, 0] * sign > 0) & (arm > 0.02))[0]
        m, at = limb_map(side, "arm", x[on], sign)
        long = np.linalg.norm(joints(side)["forearm_l"] - joints(side)["upperarm_l"])
        cuff = long + (line(p["sleeve"], np.array([0.0]))[0] / 100) * w.ch["forearm", sign].length
        out = []
        # Around the elbow: the folds start close together on the inner side and spread to the outer side.
        for c in np.linspace(-0.085, 0.075, 6) + rng.normal(0, 0.006, 6):
            turn = rng.choice([-1, 1])
            a = rng.uniform(0.08, 0.125)
            out.append(fo.Fold(fo.bent([-turn * rng.uniform(0.02, 0.05), long + 0.45 * c], [turn * a, long + 1.35 * c + rng.normal(0, 0.01)], turn * rng.normal(0.08, 0.04)), rng.uniform(0.010, 0.014), rng.uniform(0.005, 0.008), start=0.03, end=0.07, grow=0.5))
        # Rings of folds go around the upper arm at a slant. Each one covers a part of the way around, and the next one starts elsewhere.
        c, turn = 0.20 * long, rng.choice([-1, 1])
        while c < 0.92 * long:
            a = rng.uniform(-0.20, 0.20)
            wide = rng.uniform(0.09, 0.16)
            slant = rng.uniform(0.015, 0.045) * turn
            out.append(fo.Fold(fo.bent([a - wide, c - slant], [a + wide, c + slant], rng.normal(0, 0.07)), rng.uniform(0.010, 0.014), rng.uniform(0.7, 1.1) * p.get("rings", 6.5) / 1000, start=0.05, end=0.08, grow=0.3))
            c += rng.uniform(0.018, 0.032)
            turn = turn if rng.uniform() < 0.35 else -turn
        # The cuff pulls the sleeve together.
        g = np.random.default_rng(seed + (sign > 0))
        u = -0.2
        while u < 0.2:
            h = g.uniform(0.03, 0.085)
            end_at = long + line(p["sleeve"], np.degrees(np.array([u / 0.065])))[0] / 100 * w.ch["forearm", sign].length
            out.append(fo.Fold(fo.bent([u, end_at + 0.004], [u + g.normal(0, 0.012), end_at - h], g.normal(0, 0.06)), g.uniform(0.006, 0.009), g.uniform(0.003, 0.0055), start=0, end=0.6 * h, grow=0.7))
            u += g.uniform(0.018, 0.034)
        # The hem of the sleeve itself stays a clean line.
        c = w.ch["forearm", sign]
        a, b = c.place(x[on])
        lift[on] += around(m, out, "arm") * arm[on] * (0.25 + 0.75 * STEP(0.0, 0.018, (line(p["sleeve"], a) - b) / 100 * c.length))
    return k * lift


# ------------------------------------------------ the trousers


class Trousers:
    """Trousers that end in the boots. The original shows them only between the skirt and the boots.

    wide    millimetres between the skin and the cloth over the place along the leg: at the front and at the back
    top     the height of the waist on the chart of the trunk
    end     the place along the leg where they end inside the boot, 1 is the knee and 2 the ankle
    puff    the place along the leg from which the cloth is gathered in the boot
    """

    def __init__(self, w: Work, p: dict, size: float = 0.0075) -> None:
        self.w, self.p = w, p
        side, trunk, j = w.side, w.ch["trunk", 1], joints(w.side)
        self.top = trunk.length * p["top"] / 100 + onto_body.skin(side).crotch
        low = j["shin_l"][1] + (j["foot_l"][1] - j["shin_l"][1]) * (p["end"] - 1)
        self.front, self.back = np.array(p["front"], float), np.array(p["back"], float)

        def give(q):
            out = np.zeros(len(q))
            for sign in (1, -1):
                on = q[:, 0] * sign >= 0
                m, at = limb_map(side, "leg", q[on], sign)
                back = 0.5 + 0.5 * np.cos(m[:, 0] / ROUND["leg"])
                out[on] = (1 - back) * np.interp(at, *self.front.T) + back * np.interp(at, *self.back.T)
            return out / 1000

        x, f = w.form([[-0.34, low - 0.03, -0.24], [0.34, self.top + 0.03, 0.24]], give, soft=0.007, own=True)
        x, f = sh.evenly(x, f, size, 4)
        x = fine.fair(x, f, p.get("fair", 45) / 1000)
        at = np.where(x[:, 0] > 0, limb(side, "leg", x, 1)[0], limb(side, "leg", x, -1)[0])
        long = np.linalg.norm(j["foot_l"] - j["shin_l"])
        d = np.minimum(self.top - x[:, 1], (p["end"] - at) * long)
        x, f, _, _ = sh.cut(x, f, [], np.clip(d, -0.05, 0.05), size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x = build.along(layout.rim_of(f), x, x, 0.012)
        self.v, self.f = sh.evenly(w.out(x, f, 0.004, 0.02), f, size, 4)

    def place(self, x):
        """The place along the leg, and the flat map of it."""
        at, m = np.zeros(len(x)), np.zeros((len(x), 2))
        for sign in (1, -1):
            on = x[:, 0] * sign >= 0
            m[on], at[on] = limb_map(self.w.side, "leg", x[on], sign)
        return at, m

    def cloth(self, x):
        p = self.p
        at, _ = self.place(x)
        way = np.zeros((len(x), 3))
        for sign in (1, -1):
            on = x[:, 0] * sign >= 0
            way[on] = limb(self.w.side, "leg", x[on], sign)[2]
        long = np.stack([np.interp(at, *np.array(p["long"]).T), 0 * at], 1)
        held = np.maximum(STEP(p["end"] - 0.06, p["end"] - 0.02, at), 0.4 * (1 - STEP(0.05, 0.35, at)))
        held = np.maximum(np.maximum(held, p.get("hold", 0.3)), self.top - x[:, 1] < 0.02)
        return held, way, long

    def folds(self, x, seed: int = 11):
        side, p = self.w.side, self.p
        rng = np.random.default_rng(seed)
        at, m = self.place(x)
        j = joints(side)
        knee = np.linalg.norm(j["shin_l"] - j["thigh_l"])
        end = knee + (p["puff"] - 1) * np.linalg.norm(j["foot_l"] - j["shin_l"])
        r = np.pi * ROUND["leg"]
        lift = np.zeros(len(x))
        for sign in (1, -1):
            out = []
            # Short gathers where the boot holds the cloth.
            u = -r
            while u < r:
                h = rng.uniform(0.03, 0.10)
                out.append(fo.Fold(fo.bent([u, end + 0.012], [u + rng.normal(0, 0.012), end - h], rng.normal(0, 0.06)), rng.uniform(0.008, 0.012), rng.uniform(0.0035, 0.0065), start=0, end=0.6 * h, grow=0.8))
                u += rng.uniform(0.022, 0.044)
            # Folds around the back of the knee that run out toward the front.
            for c in (-0.115, -0.080, -0.045, -0.010, 0.022):
                turn = rng.choice([-1, 1])
                out.append(fo.Fold(fo.bent([-turn * rng.uniform(0.04, 0.09), knee + c + rng.normal(0, 0.006)], [turn * rng.uniform(0.12, 0.19), knee + 1.25 * c - rng.uniform(-0.01, 0.035)], turn * rng.normal(0.07, 0.04)), rng.uniform(0.012, 0.017), rng.uniform(0.005, 0.0085), start=0.04, end=0.09, grow=0.5))
            # Folds above the kneecap, where the cloth sags on the boot.
            for c in (0.018, -0.026):
                turn = rng.choice([-1, 1])
                a, b = rng.uniform(0.07, 0.13, 2)
                out.append(fo.Fold(fo.bent([r - turn * a, knee + c + rng.uniform(0.0, 0.02)], [r + turn * b, knee + c - rng.uniform(0.0, 0.03)], rng.uniform(-0.12, 0.12)), rng.uniform(0.012, 0.016), rng.uniform(0.004, 0.006), start=0.08, end=0.10))
            # Long soft lines from the hip and from the crotch down to the knee.
            for a, b, h0, h1 in ((0.55, 0.42, 0.10, 0.34), (-0.62, -0.30, 0.09, 0.30), (0.95, 0.80, 0.14, 0.36), (-0.25, -0.08, 0.12, 0.33), (0.12, 0.25, 0.08, 0.30)):
                out.append(fo.Fold(fo.bent([a * r, h0], [b * r, h1 * rng.uniform(0.9, 1.1)], rng.normal(0, 0.05)), rng.uniform(0.015, 0.020), rng.uniform(0.004, 0.006), start=0.05, end=0.10))
            on = np.nonzero(x[:, 0] * sign >= 0)[0]
            lift[on] = around(m[on], out, "leg") * STEP(0.012, 0.05, np.abs(x[on, 0]))
        return lift * p.get("fold", 1.0) * (1 - 0.85 * STEP(p["puff"] - 0.012, p["puff"] + 0.012, at))


# ------------------------------------------------ the skirt


def curve(points, step: float = 0.006):
    """A closed outline through points. A point with a third number 1 is a corner, and the line runs smoothly through all others."""
    q = [list(a) for a in points]
    first = next(i for i, a in enumerate(q) if len(a) > 2)
    q = q[first:] + q[:first] + [q[first]]
    stops = [i for i, a in enumerate(q) if len(a) > 2]
    out = []
    for a, b in zip(stops[:-1], stops[1:]):
        p = np.array([k[:2] for k in q[a : b + 1]], float)
        t = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
        n = max(int(np.ceil(t[-1] / step)), 1)
        s = np.linspace(0, t[-1], n + 1)[:-1]
        if len(p) > 2:
            # The bends of the line are spread over some centimetres.
            line_ = np.stack([np.interp(np.linspace(0, t[-1], 8 * n + 1), t, p[:, k]) for k in (0, 1)], 1)
            for _ in range(int((0.03 / (t[-1] / (8 * n))) ** 2 / 2)):
                line_[1:-1] = 0.5 * line_[1:-1] + 0.25 * (line_[:-2] + line_[2:])
            out.append(np.stack([np.interp(s, np.linspace(0, t[-1], 8 * n + 1), line_[:, k]) for k in (0, 1)], 1))
        else:
            out.append(p[0] + (s / t[-1])[:, None] * (p[1] - p[0]))
    return np.concatenate(out)


class Skirt:
    """A skirt of two panels that hang from the belt. They cross over in front and behind, and end behind as two long tails.

    The panels are drawn on a map around the hips: the angle in degrees, 0 in front, 90 at the character's left and 180 behind,
    and the height in centimetres above the floor. The radius comes from the original.

    left, right   the outlines of the panels, see `curve`; the angles go up to 360 degrees and beyond; the left one lies on top
    top           the height of the upper edge, below the belt
    """

    def __init__(self, w: Work, p: dict, below, size: float = 0.007) -> None:
        self.w, self.p, self.size = w, p, size
        self.axis = np.array([0.0, 0.0, p.get("middle", -8) / 1000])
        self.mean = p.get("radius", 170) / 1000
        self.radius = self.measure(below)
        self.v, self.f, self.map, self.side = [], [], [], []
        at = 0
        for k, name in enumerate(("right", "left")):
            q = curve([[np.radians(a[0]) * self.mean, a[1] / 100, *a[2:]] for a in p[name]])
            m, f = sh.piece(q, size)
            x = self.lift(m, k * p.get("gap", 4.5) / 1000)
            x = x + self.hang(m, k)[:, None] * core.unit((x - self.axis) * [1, 0, 1])
            n = np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]])
            if ((x[f].mean(1) - self.axis) * n)[:, [0, 2]].sum() < 0:
                f = f[:, ::-1]
            self.v.append(x), self.f.append(f + at), self.map.append(m), self.side.append(np.full(len(m), k))
            at += len(x)
        self.v, self.f, self.map, self.side = (np.concatenate(k) for k in (self.v, self.f, self.map, self.side))

    def hang(self, m, k: int):
        """Soft folds that start below the belt and get wider toward the hem. The movement in the game adds the others."""
        # Both panels have the same folds, because one lies on the other where they cross.
        rng = np.random.default_rng(20)
        top, out, full = self.p["top"] / 100, [], 2 * np.pi * self.mean
        u = 0.02
        while u < full - 0.03:
            low = np.interp(180 - abs(180 - np.degrees(u / self.mean)), *np.array(self.p["shown"], float).T) / 100
            h = top - low
            a, reach = top - rng.uniform(0.015, 0.05), h * rng.uniform(0.75, 1.1)
            high = rng.uniform(0.6, 1.1) * self.p.get("fold", 4) / 1000
            for turn in (-1, 0, 1):
                state = np.array([turn * full, 0])
                out.append((state, u, a, reach, high))
            u += rng.uniform(0.055, 0.105)
        folds = []
        for i, (state, u, a, reach, high) in enumerate(out):
            r = np.random.default_rng(100 + i // 3)
            folds.append(fo.Fold(fo.bent([u, a], [u + r.normal(0, 0.03), a - reach], r.normal(0, 0.04)) + state, r.uniform(0.016, 0.024), high, start=0.10, end=0.0 if reach > 0.95 * h else 0.08, grow=0.8))
        return np.maximum(fo.lifted(m, folds), -0.0025)

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[:, 0], q[:, 2])) % 360, np.hypot(q[:, 0], q[:, 2])

    def measure(self, below):
        """The radius of the original skirt over angle and height, made smooth, and nowhere inside the trousers `below`."""
        from scipy.ndimage import gaussian_filter
        from scipy.spatial import cKDTree

        p, s = self.p, self.w.s
        n = core.normals(s.v, s.f)
        u, r = self.polar(s.v)
        out = ((s.v - self.axis) * n)[:, [0, 2]].sum(1) / np.maximum(r, 1e-6) > 0.35
        # The lower edge of the original over the angle, the same on both sides.
        hem = np.interp(np.minimum(u, 360 - u), *np.array(p["shown"], float).T) / 100
        on = out & (s.v[:, 1] < p["top"] / 100 + 0.02) & (s.v[:, 1] > hem + 0.012) & (np.abs(s.v[:, 0]) < 0.32)
        self.grid_u, self.grid_y = np.arange(0, 360, 3.0), np.arange(0.40, p["top"] / 100 + 0.05, 0.01)
        gu, gy = np.meshgrid(self.grid_u, self.grid_y, indexing="ij")
        a = np.c_[np.sin(np.radians(u)) * 0.2, np.cos(np.radians(u)) * 0.2, s.v[:, 1]][on]
        g = np.c_[(np.sin(np.radians(gu)) * 0.2).ravel(), (np.cos(np.radians(gu)) * 0.2).ravel(), gy.ravel()]
        d, i = cKDTree(a).query(g, k=12)
        w = 1 / (d + 0.004) ** 2
        got = ((r[on][i] * w).sum(1) / w.sum(1)).reshape(gu.shape)
        # The largest radius of the trousers there.
        tu, tr = self.polar(below)
        inner = np.zeros_like(got)
        np.maximum.at(inner, (np.round(tu / 3).astype(int) % 120, np.clip(np.round((below[:, 1] - self.grid_y[0]) / 0.01).astype(int), 0, len(self.grid_y) - 1)), tr)
        from scipy.ndimage import maximum_filter

        room = p.get("room", 7) / 1000
        for _ in range(3):
            got = np.maximum(got, maximum_filter(inner, (3, 3), mode=("wrap", "nearest")) + room)
            got = gaussian_filter(got, (p.get("smooth", 12) / 3, 3), mode=("wrap", "nearest"))
        # Cloth hangs: going down, the radius does not shrink by more than a little.
        for k in range(len(self.grid_y) - 2, -1, -1):
            got[:, k] = np.maximum(got[:, k], got[:, k + 1] - 0.0012)
        got = gaussian_filter(got, (2, 2.5), mode=("wrap", "nearest"))
        return got

    def pulled(self, low: float):
        """The points where the belt, whose lower edge is at the height `low`, pulls the skirt in."""
        n = core.unit((self.v - self.axis) * [1, 0, 1])
        return self.v - n * (self.p.get("pull", 7) / 1000 * STEP(low - 0.018, low + 0.004, self.v[:, 1]))[:, None]

    def reach(self, u, y):
        a = (u % 360) / 3
        i, t = np.floor(a).astype(int) % 120, a % 1
        b = np.clip((y - self.grid_y[0]) / 0.01, 0, len(self.grid_y) - 1.001)
        k, s = np.floor(b).astype(int), b % 1
        g, j = self.radius, (i + 1) % 120
        return (1 - t) * ((1 - s) * g[i, k] + s * g[i, k + 1]) + t * ((1 - s) * g[j, k] + s * g[j, k + 1])

    def lift(self, m, more=0.0):
        """Places on the map in space, `more` metres outside of the form."""
        u = m[:, 0] / self.mean
        r = self.reach(np.degrees(u), m[:, 1]) + more
        return self.axis + np.c_[np.sin(u) * r, m[:, 1], np.cos(u) * r]


# ------------------------------------------------ the undershirt and the boots


def shirt(w: Work, p: dict, size: float = 0.006):
    """The undershirt that shows in the neck opening. `neck` is its upper edge over the angle, and `low` where it ends below the tunic."""
    trunk = w.ch["trunk", 1]
    base, k = onto_body.skin(w.side).crotch, trunk.length / 100
    # The shirt lies closer to the skin behind, where the tunic covers it.
    less = lambda q: p.get("room", 4) / 1000 - 0.0025 * STEP(0.0, -0.04, q[:, 2] - joints(w.side)["neck"][2] - 0.02)  # noqa: E731
    x, f = w.form([[-0.24, base + k * p["low"] - 0.02, -0.22], [0.24, base + k * 120, 0.24]], less, soft=0.006, own=True)
    x, f = sh.evenly(x, f, size, 4)
    x = fine.fair(x, f, 0.02)
    u, t = trunk.place(x)
    d = np.minimum.reduce([(line(p["neck"], np.abs(u)) - t) * k, (t - p["low"]) * k, p.get("wide", 165) / 1000 - np.abs(x[:, 0])])
    x, f, _, _ = sh.cut(x, f, [], np.clip(d, -0.05, 0.05), size, 1)
    x, f, _ = sh.biggest(x, f, [], 0.5)
    x = fine.fair(build.along(layout.rim_of(f), x, x, 0.02), f, 0.015)
    x = w.out(x, f, np.minimum(0.0035, less(x)), 0.02)
    return fine.fair(x, f, 0.008), f


def neck_cloth(w: Work, p: dict, tunic: dict, shirt: tuple) -> dict:
    """A cloth that is wrapped around the neck. It lies on the shirt and goes below the tunic.

    Its `outline` on the chart of the trunk gives the lower edge from the front to the back, and then the upper edge back to the front.
    The cloth is a grid of angles and heights, so both edges are smooth lines. `folds` is the height of the folds in millimetres."""
    import trimesh
    from scipy.ndimage import gaussian_filter, gaussian_filter1d

    skin, k = onto_body.skin(w.side), w.ch["trunk", 1].length / 100
    raw = np.array(p["outline"], float)
    turn = int(raw[:, 0].argmax())
    around, rows = 144, 24
    a = np.arange(around) * 2 * np.pi / around - np.pi
    lines = [gaussian_filter1d(np.interp(np.abs(np.degrees(a)), *q[np.argsort(q[:, 0], kind="stable")].T), 2.5, mode="wrap") for q in (raw[: turn + 1], raw[turn + 1 :])]
    share = np.linspace(0, 1, rows)[:, None]
    t = lines[0] * (1 - share) + lines[1] * share
    y = skin.crotch + k * t
    # Rays from the middle of the neck outward find the skin with some room above it.
    room, thick = (p["lift"] + p["thick"] / 2) / 1000, p["thick"] / 1000
    g, h = w.form([[-0.2, y.min() - 0.02, -0.2], [0.2, y.max() + 0.02, 0.2]], room, grid=0.004, soft=0.006, own=True)
    ring = lambda q: skin.v[(np.abs(skin.v[:, 1] - q) < 0.006) & (np.abs(skin.v[:, 0]) < 0.03), 2]  # noqa: E731
    at = np.linspace(y.min(), y.max(), 9)
    # The chin does not count as the front of the neck.
    front = np.minimum.accumulate([ring(q).max() for q in at])
    middle = np.interp(y, at, 0.5 * (front + [ring(q).min() for q in at]))
    way = np.stack([np.sin(a), np.zeros(around), np.cos(a)], 1)
    start = np.stack([np.zeros(y.shape), y, middle], 2).reshape(-1, 3)
    ways = np.broadcast_to(way, (rows, around, 3)).reshape(-1, 3)
    hit, ray, _ = trimesh.Trimesh(g, h, process=False).ray.intersects_location(start, ways, multiple_hits=True)
    far = np.full(len(start), np.inf)
    np.minimum.at(far, ray, np.linalg.norm(hit - start[ray], axis=1))
    far = gaussian_filter(np.where(np.isfinite(far), far, np.nanmedian(far[np.isfinite(far)])).reshape(rows, around), (1.0, 1.5), mode=("nearest", "wrap"))
    x = start + ways * far.reshape(-1, 1)
    i = np.arange(rows * around).reshape(rows, around)
    q = [i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]]
    f = np.concatenate([np.stack([q[0], q[1], q[2]], 2).reshape(-1, 3), np.stack([q[0], q[2], q[3]], 2).reshape(-1, 3)])
    if (core.normals(x, f) * ways).sum() < 0:
        f = f[:, ::-1]
    x = w.out(above(x, f, *shirt, thick / 2 + 0.0016, 0.012), f, room, 0.012)
    # The folds run around the neck between the two edges. They end where the tunic lies on the cloth.
    turns = np.r_[a, np.pi]
    size = 0.065 * a, (y - y.min(0)).mean(1).max()
    folds = [fo.Fold(np.c_[turns * 0.065, size[1] * (s + 0.05 * np.sin(n * turns + s * 9))], wide, high * p.get("folds", 2) / 1000, start=0, end=0, grow=0)
             for s, n, wide, high in ((0.16, 1, 0.0050, 0.8), (0.38, 2, 0.0056, 1.0), (0.60, 1, 0.0050, 0.9), (0.80, 2, 0.0044, 0.7))]
    m = np.stack([np.broadcast_to(size[0], y.shape), np.broadcast_to(share * size[1], y.shape)], 2).reshape(-1, 2)
    free = STEP(-0.002, 0.010, k * (t - np.interp(np.abs(np.degrees(a)), *np.array(tunic["neck"], float).T))).ravel()
    lift = np.maximum(fo.lifted(m, folds), -0.0006) * free
    # Only the upper rim has an inner side, because one can look in there and nowhere else.
    x, f, (lift, n, down) = sh.finer(x, f, [lift, core.normals(x, f), (k * (lines[1] - t)).ravel()])
    m = sh.thicken(x, f, thick, p["round"] / 1000, inside=down < 0.009, relief=lift, n=core.unit(n))
    return {**m, "pair": m["sheet"].copy()}


class Boots:
    """The left boot: a shell from below the knee to the sole, and the sole.

    room   millimetres between the skin and the leather over the place along the leg, 1 is the knee and 2 the ankle
    top    the place along the leg where the boot begins
    """

    def __init__(self, w: Work, p: dict, size: float = 0.005) -> None:
        self.w, self.p = w, p
        side, j = w.side, joints(w.side)
        room = np.array(p["room"], float)
        give = lambda q: np.interp(limb(side, "leg", q, 1)[0], *room.T) / 1000  # noqa: E731
        x, f = w.form([[0.03, 0.0008, -0.22], [0.36, j["shin_l"][1] + 0.05, 0.24]], give, grid=0.004, soft=0.004)
        x, f = sh.evenly(x, f, size, 4)
        at, far, _ = limb(side, "leg", x, 1)
        shaft = STEP(0.10, 0.18, x[:, 1])[:, None]
        x = (1 - shaft) * fine.fair(x, f, 0.013) + shaft * fine.fair(x, f, 0.035)
        long = np.linalg.norm(j["foot_l"] - j["shin_l"])
        x, f, _, _ = sh.cut(x, f, [], np.clip(np.minimum((at - p["top"]) * long, x[:, 1] - 0.0055), -0.05, 0.05), size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x = build.along(layout.rim_of(f), x, x, 0.006)
        self.v, self.f = sh.evenly(w.out(x, f, 0.0025, 0.015), f, size, 3)

    def creases(self, x, seed: int = 4):
        """Soft creases in the leather at the front of the ankle and a few along the shaft."""
        side = self.w.side
        rng = np.random.default_rng(seed)
        j = joints(side)
        m, at = limb_map(side, "leg", x, 1)
        knee, shin = np.linalg.norm(j["shin_l"] - j["thigh_l"]), np.linalg.norm(j["foot_l"] - j["shin_l"])
        r = np.pi * ROUND["leg"]
        out = []
        for c, h in ((0.80, 0.0022), (0.865, 0.003), (0.925, 0.0032)):
            a = rng.uniform(0.09, 0.13, 2)
            out.append(fo.Fold(fo.bent([r - a[0], knee + shin * (c + rng.uniform(-0.02, 0.03))], [r + a[1], knee + shin * (c + rng.uniform(-0.02, 0.03))], rng.uniform(-0.06, 0.06)), 0.009, h, start=0.07, end=0.07))
        for c, h in ((0.72, 0.002), (0.79, 0.0028), (0.86, 0.003)):
            a = rng.uniform(0.06, 0.12, 2)
            out.append(fo.Fold(fo.bent([-a[0], knee + shin * c], [a[1], knee + shin * (c + rng.uniform(-0.03, 0.03))], rng.uniform(-0.08, 0.08)), 0.010, h, start=0.06, end=0.06))
        return around(m, out, "leg") * STEP(0.05, 0.08, x[:, 1])

    def sole(self, size: float = 0.005) -> dict:
        """A sole with a heel. Its outline is the footprint of the boot and a little more."""
        from shapely import union_all
        from shapely.geometry import Polygon

        p = self.p
        q = self.v[:, [0, 2]]
        low = self.f[(self.v[self.f][:, :, 1] < 0.022).all(1)]
        tri = [Polygon(q[t]) for t in low]
        foot = union_all([t.buffer(1e-4) for t in tri if t.area > 1e-9])
        foot = foot if foot.geom_type == "Polygon" else max(foot.geoms, key=lambda g: g.area)
        foot = Polygon(foot.exterior).buffer(0.02).buffer(-0.04).buffer(0.02 + p.get("welt", 2.5) / 1000, quad_segs=16)
        m, f = sh.piece(np.array(foot.exterior.coords)[:-1], size)
        top, bottom = 0.0075, -p.get("sole", 9) / 1000
        v = np.c_[m[:, 0], np.full(len(m), top), m[:, 1]]
        n = np.tile([0, -1.0, 0], (len(m), 1))
        if ((v[f[:, 1]] - v[f[:, 0]])[:, 2] * (v[f[:, 2]] - v[f[:, 0]])[:, 0] - (v[f[:, 1]] - v[f[:, 0]])[:, 0] * (v[f[:, 2]] - v[f[:, 0]])[:, 2]).sum() > 0:
            f = f[:, ::-1]
        # Between the heel and the ball the sole is thinner.
        t = (v[:, 2] - v[:, 2].min()) / np.ptp(v[:, 2])
        heel = STEP(0.26, 0.285, t) * (1 - STEP(0.36, 0.52, t))
        thick = (top - bottom) * (1 - 0.36 * heel)
        return sh.thicken(v, f, thick, 0.0022, n=n, body=0.0)


# ------------------------------------------------ everything together

WORTH = 0.4               # Belts, buckles and trims may lose this share of the form that cloth may lose in the light meshes.
SOFT = {"skirt": 0.35, "shirt": 0.25, "tunic": 0.7, "lapel": 0.5, "boot": 0.8, "neckcloth": 0.25}         # Layers that lie close together may lose less.
SINK = {"shirt": 0.012, "trousers": 0.006, "neckcloth": 0.003, "tunic": 0.004, "boot": 0.002}
HIDE = 0.016              # Cloth is left out where it lies this far inside the edge of a part that covers it, in metres.
ROOM = 0.0016             # The room between a part and the cloth that lies over it, in metres.
PRESS = 0.0012            # How far a cover presses the rest of the cloth down, in metres.


class Pile:
    """Collects the finished forms in the format that `build.py` writes."""

    def __init__(self) -> None:
        self.rows = []

    def add(self, name: str, material: str, m: dict, bone: str = "", hard: bool = False, on: str = "", **more) -> None:
        self.rows.append({"name": name, "material": material, "bone": bone, "hard": hard, "on": on, **m, **more})

    def out(self) -> dict:
        r = self.rows
        at = np.cumsum([0] + [len(m["v"]) for m in r])
        n = at[-1]
        each = lambda k, default: np.concatenate([np.asarray(m.get(k, np.full((len(m["v"]), *np.shape(default)), default))) for m in r])  # noqa: E731
        return {"v": each("v", 0), "f": np.concatenate([m["f"] + a for m, a in zip(r, at)]), "source": each("source", 0), "deep": each("deep", 1.0),
                "face": np.concatenate([m["face"] for m in r]), "part": np.concatenate([np.full(len(m["f"]), k) for k, m in enumerate(r)]),
                "point_part": np.concatenate([np.full(len(m["v"]), k) for k, m in enumerate(r)]), "names": np.array([m["name"] for m in r]), "material": np.array([m["material"] for m in r]),
                "zone": np.full(n, -1), "cover": np.full(n, -1.0), "by": np.full(n, -1), "deep_by": np.full(n, -1.0), "bone": np.array([m["bone"] for m in r]),
                "hard": np.array([m["hard"] for m in r]), "cloth": np.array([bool(m.get("cloth")) for m in r]), "on": np.array([m["on"] for m in r]),
                # How much of its form each part may lose in the light meshes, and how much lower it lies far away, see `light.py`.
                "worth": np.array([m.get("worth", WORTH) for m in r]), "sink": np.array([m.get("sink", 0.0) for m in r]),
                # The share of each thigh in the weights of a skirt. Two points with the same number in `pair` are the outer and
                # the inner side of the same place.
                "thighs": each("thighs", [np.nan, np.nan]), "pair": each("pair", -1).astype(int)}


def without(m: dict, gone) -> dict:
    """Leaves out all triangles whose three points are `gone`."""
    keep = ~gone[m["f"]].all(1)
    used, new = np.unique(m["f"][keep], return_inverse=True)
    out = {k: (a[used] if isinstance(a, np.ndarray) and len(a) == len(m["v"]) and k not in ("f", "face") else a) for k, a in m.items()}
    out["f"], out["face"] = new.reshape(-1, 3), m["face"][keep]
    return out


def mirrored(m: dict) -> dict:
    return {**m, "v": m["v"] * [-1, 1, 1], "source": m["source"] * [-1, 1, 1], "f": m["f"][:, ::-1]}


def thigh_share(side: str, x, legs: float, top: float, low: float):
    """How much of each thigh carries a point of a skirt. The hem follows the legs more than the belt does, and the middle takes half of each."""
    left = STEP(-0.075, 0.075, x[:, 0])
    t = legs * STEP(0.0, 1.0, (top - x[:, 1]) / (top - low))
    return np.stack([t * left, t * (1 - left)], 1)


def above(x, f, g, h, room: float, reach: float = 0.02, rounds: int = 4):
    """Lifts a surface smoothly until it lies `room` metres above an open sheet `g, h`, where the sheet is near it."""
    surf = core.B.Surface(g, h, 16)
    rim = np.zeros(len(g), bool)
    rim[layout.rim_of(h).ravel()] = True
    open_ = rim[h].any(1)
    long = float(np.median(np.linalg.norm(x[f[:, 0]] - x[f[:, 1]], axis=1)))
    solve = solver(sp.eye(len(x)) + (reach / long) ** 2 / 6 * core.edge_laplacian(x, f)).solve
    x = x.copy()
    near = np.nonzero(core.B.cKDTree(g).query(x, distance_upper_bound=0.04)[0] < 0.04)[0]
    for _ in range(rounds):
        n = core.normals(x, f)
        _, tri, _, d = surf.closest(x[near], n[near], 0.1)
        on = ~open_[tri] & (np.abs(d) < 0.035) & ((surf.fn[tri] * n[near]).sum(1) > 0.3)
        need = np.zeros(len(x))
        need[near] = np.where(on, np.clip(room - d, 0, 0.03), 0)
        if need.max() < 3e-4:
            break
        up = need.copy()
        for _ in range(10):
            q = np.maximum(solve(up), 0)
            up += np.maximum(need - q, 0)
        x += np.minimum(q, 0.03)[:, None] * n
    return x


def base(w: Work, over: list) -> fine.Surface:
    """One smooth surface around the whole figure that belts, straps, cuffs and yokes lie on.

    `over` holds sheets that it must cover: points, triangles, and the room in metres above them."""
    s = w.s
    skin = onto_body.skin(w.side).v
    lo, hi = np.minimum(s.v.min(0), [skin[:, 0].min(), 0, -0.1]) - 0.03, np.maximum(s.v.max(0), [skin[:, 0].max(), 1, 0.1]) + 0.03
    neck = joints(w.side)["neck"]

    def give(q):
        r = np.linalg.norm((q - neck)[:, [0, 2]], axis=1)
        return 0.005 - 0.05 * STEP(neck[1] - 0.01, neck[1] + 0.03, q[:, 1]) * (1 - STEP(0.10, 0.13, r))

    v, f = w.form([lo, hi], give, grid=0.006, soft=0.005)
    v, f = sh.evenly(v, f, 0.0075, 3)
    v, f, _ = sh.biggest(v, f, [], 0.5)
    # The rim at the neck follows the steps of the grid, and the yokes end there.
    v = build.along(layout.rim_of(f), v, v, 0.03)
    x = fine.fair(v, f, 0.012)
    share = s.w[core.B.cKDTree(s.v).query(v)[1]]
    for g, h, room in over:
        x = above(x, f, g, h, room)
    return fine.Surface(x, fine.fair(v, f, build.PLAIN), f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), share, s.bones)


def seen_from(c, s: fine.Surface, n, least: float):
    """The shoulder chart without the places that turn away from its view, such as the back below the shoulder."""
    import copy

    c = copy.copy(c)
    eye = np.array([c.sign * np.cos(np.radians(35)), np.sin(np.radians(35)), 0])
    c.on = c.on & (build.even(s.v, s.f, n @ eye, 0.02) > least)
    c.edge = 0.03 * (build.even(s.v, s.f, np.where(c.on, 1.0, -1.0), 0.045) - 0.45)
    return c


def form_of(m: dict, s: fine.Surface, high, n, top: float, round_: float) -> np.ndarray:
    """How far the form below a finished part stands out from the plain form at the points of `s`. Away from the part it is `high`.

    `top` is the thickness of the part and of everything below it, and `round_` the width of its round edge."""
    on = np.zeros(len(m["v"]), bool)
    on[m["f"][m["face"] == 0]] = True
    i = np.nonzero(on & (m["deep"] >= round_ * 0.98))[0]
    way = n[core.B.cKDTree(s.v).query(m["source"][i])[1]]
    out = ((m["v"][i] - m["source"][i]) * way).sum(1) - top
    d, k = core.B.cKDTree(m["source"][i]).query(s.v, k=6)
    w = 1 / (d + 0.001) ** 2
    far = STEP(0.004, 0.014, d[:, 0])
    return high * far + (out[k] * w).sum(1) / w.sum(1) * (1 - far)


def hard_ware(o: dict, s: fine.Surface, side: str, pile: Pile) -> None:
    """The parts that the outfit file draws on the charts, made in the same way as the plates of armor."""
    ch = charts.every(s, side)
    ps = [p for p in pt.make(o, ch) if "form" not in p.p]          # the others have a form of their own
    plain = core.normals(s.v, s.f)
    charts_of = [seen_from(pt.chart_of(p, ch), s, plain, p.p["face"]) if "face" in p.p else pt.chart_of(p, ch) for p in ps]
    n = core.unit(build.even(s.v, s.f, core.normals(s.v, s.f), 0.02))
    high = ((s.v0 - s.v) * n).sum(1)
    inside = np.full((len(ps), len(s.v)), -1.0)
    for k, p in enumerate(ps):
        c = charts_of[k]
        i = np.nonzero(c.on)[0]
        inside[k, i] = p.inside(c, c.u[i], c.t[i])
    tops, forms, bones = {}, {}, build.main_bones(ps, s, inside)
    for k, p in enumerate(ps):
        tag = p.name[len(p.p["name"]):]
        below = p.p.get("on_top_of")
        below_it = next(q for q in (below + tag, below, below + "_l") if q in tops) if below else ""
        height = tops[below_it] if below else 0.0
        tops[p.name] = height + (p.p["lift"] + p.p["thick"]) / 1000
        over = forms.get(below_it, high)
        if below:
            # The part below is smooth already. This part follows it exactly, or the two would cut into each other.
            p.p["fair"] = 8
        for q in p.p.get("over", []):
            for i, b in enumerate(ps):
                if b.p["name"] == q and b.name[len(q):] in ("", tag):
                    over = over + (b.p["lift"] + b.p["thick"]) / 1000 * STEP(-0.010, 0.0, inside[i])
        m = build.plate(p, charts_of[k], s, over, n, height)
        forms[p.name] = form_of(m, s, over, n, tops[p.name], p.p["round"] / 1000)
        m.pop("face_points")
        pile.add(p.name, p.p["material"], m, bones[k], bool(p.p["hard"]), (below + tag if below and below + tag in tops else below) if below else "")


def make(name: str, o: dict, keep: dict | None = None) -> dict:
    """The whole garment from its outfit file. `keep` holds the results of earlier steps for tests."""
    t0 = time.time()
    keep = {} if keep is None else keep
    side = o["side"]

    def once(key, settings, go):
        code = repr(settings)
        if keep.get(key, (None,))[0] != code:
            keep[key] = (code, go())
            say(f"  {key}: {time.time() - t0:.0f} s")
        return keep[key][1]

    layers = o["layers"]
    w = once("original", (o["model"],), lambda: Work(o))
    # The painting finds the places of the parts on the same charts.
    w.s.write(BUILD / name / "plain.npz")
    body = once("body", (o["model"],), lambda: drape.Solid(w.skin.v, w.skin.f, 0.006, 0.005))
    pile = Pile()
    # ---- trousers
    p = layers["trousers"]
    tro = once("trousers", p, lambda: Trousers(w, p))
    leg = once("folds of the trousers", p, lambda: lay(tro.v, tro.f, tro.cloth, [body], (), folds=tro.folds, **p["sim"]))
    # ---- tunic
    p = layers["tunic"]
    tun = once("tunic", p, lambda: Tunic(w, p))
    top = once("folds of the tunic", p, lambda: lay(tun.v, tun.f, tun.cloth, [body], [(tun.upper, tun.lower, 0.005)], folds=lambda x: tunic_folds(tun, x), **p["sim"]))
    # ---- skirt
    p = layers["skirt"]
    ski = once("skirt", (p, layers["trousers"]), lambda: Skirt(w, p, leg[1]))
    boot = once("boots", layers["boots"], lambda: Boots(w, layers["boots"]))
    vest = once("undershirt", layers["shirt"], lambda: shirt(w, layers["shirt"]))

    # ---- thickness
    x, f = vest
    q = layers["shirt"]
    u, t = w.ch["trunk", 1].place(x)
    # The upper edge is a knitted band, which is thicker than the rest. Behind, the tunic covers it.
    band = (1 - STEP(75, 100, np.abs(u))) * (1 - STEP(0.012, 0.015, (line(q["neck"], np.abs(u)) - t) / 100 * w.ch["trunk", 1].length))
    pile.add("shirt", "shirt", sh.thicken(x, f, (q["thick"] + q.get("band", 1.6) * band) / 1000, 0.0014, inside=np.zeros(len(x), bool), body=0.3, n=core.unit(build.even(x, f, core.normals(x, f), 0.012))))
    plain, x, f = leg
    q = layers["trousers"]
    pile.add("trousers", "trousers", {**sh.thicken(x, f, q["thick"] / 1000, 0.001, inside=np.zeros(len(x), bool), source=plain)})
    for q in pt.make(o, w.ch):
        if q.p.get("form") == "neck":
            m = pile.rows[0]
            d = next(d for d in o["parts"] if d["name"] == q.name)
            pile.add(q.name, q.p["material"], neck_cloth(w, {**q.p, **d}, layers["tunic"], build.tidy(m["v"], m["f"][m["face"] == 0], [])[:2]))
    tunic_parts(w, tun, top, layers["tunic"], pile)
    q = layers["skirt"]
    # The belt pulls the skirt in. Its lower edge comes from the outfit file.
    trunk = w.ch["trunk", 1]
    low = onto_body.skin(side).crotch + trunk.length / 100 * min(a[1] for p in o["parts"] if p["name"] == "belt" for a in p["outline"])
    for k, tag in enumerate(("r", "l")):
        on = (ski.side[ski.f] == k).all(1)
        x, f, _, _ = build.tidy(ski.pulled(low), ski.f[on], [])
        x, f, _ = sh.finer(x, f, [])
        m = sh.thicken(x, f, q["thick"] / 1000, q["thick"] / 2200)
        m["pair"] = m["sheet"].copy()
        m["thighs"] = thigh_share(side, m["v"], q.get("legs", 0.7), q["top"] / 100, 0.75 * q["top"] / 100)
        pile.add(f"skirt_{tag}", "robe", m)
    x = boot.v + core.normals(boot.v, boot.f) * boot.creases(boot.v)[:, None]
    q = layers["boots"]
    m = sh.thicken(x, boot.f, q["thick"] / 1000, 0.0012, inside=limb(side, "leg", x, 1)[0] < q["top"] + 0.12, source=boot.v)
    sole = boot.sole()
    for tag, go in (("l", dict), ("r", mirrored)):
        pile.add(f"boot_{tag}", "boot", go(m))
        pile.add(f"sole_{tag}", "sole", go(sole))
    for m in pile.rows:
        m.pop("face_points", None)
        m.pop("sheet", None)
        # These parts follow the body alone, and no buckle that lies on them.
        m["cloth"] = True
        kind = m["name"].rsplit("_", 1)[0]
        m["worth"], m["sink"] = SOFT.get(kind, 1.0), SINK.get(kind, 0.0)
    # ---- the parts on top
    plain, x, f = top
    at = arm_place(side, x)
    trunk = f[(at[f] < 0.5).all(1)]
    b, g, _, _ = build.tidy(x, trunk, [])
    lower = [build.tidy(ski.v, ski.f[(ski.v[ski.f][:, :, 1] > layers["skirt"]["top"] / 100 - 0.08).all(1) & (ski.side[ski.f] == k).all(1)], [])[:2] for k in (0, 1)]
    both = (np.r_[boot.v, boot.v * [-1, 1, 1]], np.r_[boot.f, boot.f[:, ::-1] + len(boot.v)])
    lapels = []
    for m in pile.rows:
        if m["name"].startswith("lapel"):
            q, r, _, _ = build.tidy(m["v"], m["f"][m["face"] == 0], [])
            lapels.append((q, r, 0.0004))
    s = once("the surface below the parts", (layers,), lambda: base(w, [(b, g, 0.0016), *[(*q, 0.0034) for q in lower], (*both, 0.0014), *lapels]))
    hard_ware(o, s, side, pile)
    if o.get("gloves"):
        import gloves

        g = gloves.make(side, o["gloves"].get("start", 0.88))
        g = {"v": g["v"], "f": g["f"], "source": g["v"], "deep": g["deep"], "face": np.zeros(len(g["f"]), int)}
        for tag, go in (("l", dict), ("r", mirrored)):
            pile.add(f"glove_{tag}", o["gloves"].get("material", "glove"), go(g))
    lift(pile, o)
    hide(pile, o)
    m = pile.out()
    say(f"{name}: {len(pile.rows)} parts, {len(m['f'])} triangles, {time.time() - t0:.0f} s")
    return m


def tunic_parts(w: Work, t: Tunic, top, p: dict, pile: Pile) -> None:
    """The tunic with thickness, and the two lapels that are sewn on its front edges."""
    plain, x, f = top
    region = np.tile(t.region, 4)
    d = side_of(t.flat(plain), t.cross)
    # Of the hidden lower front only a strip stays.
    f, region = (k[~((region == 2) & (d[f].min(1) > p.get("strip", 35) / 1000))] for k in (f, region))
    x, f, (plain, keep), _ = build.tidy(x, f, [plain, np.arange(len(x))])
    q = t.flat(plain)
    d = side_of(q, t.cross)
    n = core.normals(x, f)
    u, tt = t.trunk.place(plain)
    side = w.side
    low = onto_body.skin(side).crotch + t.trunk.length * p["belt"] / 100
    at = arm_place(side, plain)
    rim = sh.from_edge(x, f, 0.06)
    # The inner side is made only where one can look below the edge: at the neck and at the sleeves.
    inner = (rim < 0.045) & ((plain[:, 1] > t.meet - 0.03) | (at > 0.8))
    thick = p["thick"] / 1000
    m = sh.thicken(x, f, thick, thick / 2.2, inside=inner, source=plain)
    m["pair"] = m["sheet"].copy()
    pile.add("tunic", "robe", m)
    # ---- the lapels
    upper = np.zeros(len(x), bool)
    upper[np.unique(f[region == 0])] = True
    wide = np.interp(plain[:, 1], [low, low + 0.07], p["lapel"]) / 1000
    front = (plain[:, 2] > -0.02) & (at < 0.3) & (np.abs(u) < 125)
    cloth = p["lapel_thick"] / 1000
    # They end a little inside the yokes that cover them.
    deep = np.full(len(x), -1.0)
    for sign in (1, -1):
        c = w.ch["shoulder", sign]
        near = np.linalg.norm(plain * [sign, 1, 1] - joints(side)["upperarm_l"], axis=1) < 0.22
        deep[near] = np.maximum(deep[near], outlines.distance(np.stack(c.place(plain[near]), 1), np.array(p["yoke"], float)) * c.length)
    # The lower lapel ends a little below the upper front, where nobody sees it.
    for name, own, dist in (("lapel_l", region > 0, np.where(d > 0.012, 1.0, t.band(plain, 1))), ("lapel_r", region == 0, t.band(plain, -1))):
        i = f[own & front[f].all(1)]
        ids = np.unique(i)
        g, h, (nn, pp, dd), _ = build.tidy(x, i, [n, plain, np.clip(np.minimum(wide - dist, 0.022 - deep), -0.05, 0.05)])
        g, h, (nn, pp), _ = sh.cut(g, h, [nn, pp], dd, 0.004, 1)
        g, h, (nn, pp) = sh.biggest(g, h, [nn, pp], 0.3)
        nn = core.unit(nn)
        m = sh.thicken(g + nn * (0.5 * thick + 0.0002)[..., None] if np.ndim(thick) else g + nn * (0.5 * thick + 0.0002), h, cloth, cloth / 2, inside=np.zeros(len(g), bool), source=pp, n=nn, body=0.0)
        pile.add(name, "lapel", m)


def lift(pile: Pile, o: dict, wide: float = 0.014) -> None:
    """Lifts cloth off the parts below it, where they would come through. The part must name the cloth in the outfit file with `under`,
    such as a band on the forearm that ends inside a loose sleeve. The cloth around each such place comes along over `wide` metres."""
    for p in o["parts"]:
        for m in [r for r in pile.rows if r["name"] in (p["name"], p["name"] + "_l", p["name"] + "_r") and p.get("under")]:
            top = m["deep"] >= 0
            x, n = m["v"][top], core.normals(m["v"], m["f"])[top]
            tree = core.B.cKDTree(x)
            for k, c in enumerate(pile.rows):
                if c["name"] not in p["under"]:
                    continue
                d, i = tree.query(c["v"], distance_upper_bound=0.02)
                near = np.nonzero(np.isfinite(d))[0]
                i, normal = i[near], core.normals(c["v"], c["f"])[near]
                off = c["v"][near] - x[i]
                up = (off * n[i]).sum(1)
                aside = np.linalg.norm(off - up[:, None] * n[i], axis=1)
                # The outer side also needs room for the thickness of the cloth.
                need = ROOM + (o["layers"].get(c["name"], {}).get("thick", 0) / 1000) * ((normal * n[i]).sum(1) > 0) - up
                bad = (need > 0) & (up > -0.008) & (aside < 0.004)
                if not bad.any():
                    continue
                at, much, way = c["v"][near][bad], need[bad], n[i][bad]
                v, low = c["v"].copy(), core.B.cKDTree(at)
                touched = np.nonzero(np.isfinite(low.query(v, distance_upper_bound=wide)[0]))[0]
                for t, js in zip(touched, low.query_ball_point(v[touched], wide)):
                    w = much[js] * (1 - STEP(0, wide, np.linalg.norm(at[js] - v[t], axis=1)))
                    v[t] += way[js][w.argmax()] * w.max()
                say(f"  {c['name']} lifted off {m['name']} by up to {1000 * much.max():.1f} mm at {bad.sum()} points")
                pile.rows[k] = {**c, "v": v}


def hide(pile: Pile, o: dict) -> None:
    """Leaves out cloth deep below parts that cover it. The cover must be named in the outfit file with `covers`. The lapels always
    cover the tunic. They are narrow, so the tunic ends closer to their edges."""
    want = {p["name"]: p["covers"] for p in [{"name": k, **q} for k, q in o["layers"].items()] + o["parts"] if p.get("covers")}
    if any(m["name"].startswith("lapel_") for m in pile.rows):
        want["lapel"] = ["tunic"]
    for cover, below in want.items():
        far = 0.010 if cover == "lapel" else HIDE
        tops = [m for m in pile.rows if m["name"] in (cover, cover + "_l", cover + "_r")]
        x = np.concatenate([m["v"][: len(m["deep"])][m["deep"] >= 0] for m in tops])
        n = np.concatenate([core.normals(m["v"], m["f"])[m["deep"] >= 0] for m in tops])
        deep = np.concatenate([m["deep"][m["deep"] >= 0] for m in tops])
        # The distance to the edge is measured to the points at the edge.
        edge = core.B.cKDTree(x[deep <= 1e-6])
        tree = core.B.cKDTree(x)
        for k, m in enumerate(pile.rows):
            if m["name"] not in below and m["name"].rsplit("_", 1)[0] not in below:
                continue
            d, i = tree.query(m["v"], distance_upper_bound=0.035)
            ok = np.isfinite(d)
            i = np.where(ok, i, 0)
            up = ((x[i] - m["v"]) * n[i]).sum(1)
            gone = ok & (up > 0) & (d < 1.6 * up + 0.004) & (edge.query(m["v"])[0] > far)
            # The strip that stays is pressed down a little, so that it does not come through the cover at a bent joint.
            press = PRESS * STEP(0.002, 0.008, edge.query(m["v"])[0]) * (ok & (up > 0) & (d < 1.6 * up + 0.004))
            m = {**m, "v": m["v"] - n[i] * press[:, None]}
            pile.rows[k] = {**m, **without({a: b for a, b in m.items() if isinstance(b, np.ndarray)}, gone)}
    for k, m in enumerate(pile.rows):
        arrays, f = {a: b for a, b in m.items() if isinstance(b, np.ndarray)}, m["f"]
        who = core.pieces(f, len(m["v"]))
        size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
        pile.rows[k] = {**m, **without(arrays, size[who] < 0.15 * size.max())}


def lay(form, f, cloth, solids, pairs=(), bend=4e-5, flat=0.7, stages=((1.4, 900), (0.7, 700)), seed: int = 3, press: float = 0.0, shake: float = 0.0025, weight=(1, 1), folds=None):
    """Lays a sheet in folds, first with its own triangles and then with finer ones. Gives the smooth form, the folds and the triangles.

    `cloth(x)` tells for places of the form what is held, the direction of the limb, and how much longer the cloth is.
    `pairs` are lists of points of an upper and a lower sheet, and the room between them.
    `bend` is one number, or a function of the places that gives it for each point.
    `folds(x)` gives the height of the folds that the cloth starts with. Then the cloth has the length of the folded form."""
    x = form
    if folds is not None:
        form, f, more = sh.finer(form, f, [np.isin(np.arange(len(form)), p[i]).astype(float) for p in pairs for i in (0, 1)])
        pairs = [(np.nonzero(more[2 * i] > 0.4)[0], np.nonzero(more[2 * i + 1] > 0.4)[0], p[2]) for i, p in enumerate(pairs)]
        plain, form = form, form + core.normals(form, f) * folds(form)[:, None]
        held, way, long = cloth(plain)[:3]
        c = drape.Cloth(form, f, held, way, long, bend=bend(plain) if callable(bend) else bend, flat=flat)
        for up, low, room in pairs:
            c.over(up, low, room)
        got = c.settle(solids, seconds=stages[0][0], steps=stages[0][1], seed=seed, press=press, shake=0, gravity=(0, -drape.GRAVITY * weight[0], 0))
        say(f"    {len(f)} triangles: " + ", ".join(f"{k} {v:.3f}" for k, v in got.items()))
        return plain, c.points(), f
    for k, (seconds, steps) in enumerate(stages):
        if k:
            ups = [np.isin(np.arange(len(form)), p[i]).astype(float) for p in pairs for i in (0, 1)]
            form, g, more = sh.finer(form, f, [x, *ups])
            x, f = more[0], g
            pairs = [(np.nonzero(more[1 + 2 * i] > 0.4)[0], np.nonzero(more[2 + 2 * i] > 0.4)[0], p[2]) for i, p in enumerate(pairs)]
        held, way, long = cloth(form)[:3]
        c = drape.Cloth(form, f, held, way, long, bend=(bend(form) if callable(bend) else bend) / (2.5 if k else 1), flat=flat)
        c.x = c.real(np.where((held > 0.999)[:, None], form, x))
        for up, low, room in pairs:
            c.over(up, low, room)
        got = c.settle(solids, seconds=seconds, steps=steps, seed=seed, press=press, shake=shake / (2.5 if k else 1), gravity=(0, -drape.GRAVITY * weight[k], 0))
        say(f"    {len(f)} triangles: " + ", ".join(f"{k} {v:.3f}" for k, v in got.items()))
        x = c.points()
    return form, x, f
