"""Builds garments of cloth in layers: sheets that a cloth simulation lays in folds, and parts with thickness on top of them.

    python build.py i_m [picture.png]

`build.py` calls this module for an outfit file that has a list `layers`. The result has the same form as for armor, so all
later steps are the same. This file holds what all such garments share.
"""
from __future__ import annotations

import functools
import time

import numpy as np
import scipy.sparse as sp
from scipy import ndimage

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


def evened(s: fine.Surface, boxes) -> fine.Surface:
    """The original without the things that stand out from it, such as its own pouch, which the outfit makes anew.

    Each box has its lowest and its highest corner in centimetres: to the character's left, above the floor, and to the front."""
    share = np.zeros(len(s.v))
    for low, high in boxes:
        inside = np.minimum(100 * s.v - low, np.array(high) - 100 * s.v).min(1) / 100
        share = np.maximum(share, STEP(0, 0.012, inside))
    v = fine.fair(s.v, s.f, 0.10, 0.002 + 1e6 * (1 - share) ** 3)
    say(f"  {np.count_nonzero(share)} points of the original were made even, by up to {1000 * np.linalg.norm(v - s.v, axis=1).max():.0f} mm")
    return fine.Surface(s.v0 + v - s.v, v, s.f, s.uv, s.old, s.piece, s.w, s.bones)


class Work:
    """What the layers of one outfit share: the original on our body, its charts, the skin, and the layers made so far."""

    def __init__(self, o: dict) -> None:
        self.o, self.side = o, o["side"]
        s = fine.load(o["game"], o["model"], self.side)
        s = build.close_holes(s)
        v, f, (v0, share) = sh.mended(s.v, s.f, [s.v0, s.w])
        v, f, (v0, share), _ = build.tidy(v, f, [v0, share])
        s = fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), np.float32), np.zeros(len(f), int), core.pieces(f, len(v)), share, s.bones)
        if "even" in o:
            s = evened(s, o["even"])
        if "mirror" in o:
            s = build.same_halves(s, {"left": 1, "right": -1}[o["mirror"]])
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

    def turned(self) -> "Work":
        """The same body and the same original in the mirror. A tunic whose left front lies on top is made there."""
        import copy

        w, s = copy.copy(self), self.s
        flip = [-1, 1, 1]
        other = {"l": "r", "r": "l", "L": "R", "R": "L"}
        bones = [other.get(b[:1], b[:1]) + b[1:] if any(k in b.lower() for k in ("bicep", "forearm", "thigh", "shin", "foot", "hand", "fngr", "thumb", "collar", "toe")) else b for b in s.bones]
        w.s = fine.Surface(s.v0 * flip, s.v * flip, s.f[:, ::-1], s.uv[:, ::-1], s.old, s.piece, s.w, bones)
        w.ch = charts.every(w.s, self.side)
        w.skin = copy.copy(self.skin)
        w.skin.v, w.skin.f = self.skin.v * flip, self.skin.f[:, ::-1]
        w.surf = core.B.Surface(w.skin.v, w.skin.f, 16)
        for k in ("part", "tree"):
            w.__dict__.pop(k, None)
        return w

    def out(self, v, f, want, reach: float = 0.03):
        return build.out_of_skin(v, f, self.skin, np.broadcast_to(np.asarray(want, float), (len(v),)), reach)


def line(points, u):
    """A line over the angle on a chart, read at the angles `u`."""
    q = np.array(points, float)
    return np.interp(u, q[:, 0], q[:, 1])


def level(number, u):
    """A height on a chart: one number, or a line over the angle that is the same on both sides of the body."""
    return line(number, np.abs(u)) if isinstance(number, (list, tuple)) else number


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
    double  the width and the height in millimetres of a hem of double cloth along the edges
    inner   how many millimetres of the inner side are made at the neck and at the sleeves, 45 without a number
    hem_inner   the same at the hem below the belt, 0 without a number. The trousers may then end just above the hem, and a camera that
            looks up between the belt and the belly sees the inside of the tunic. Two numbers make only the strip between these two
            heights above the belt. The belt closes the tunic, so nobody sees its inside right above the belt. That cloth folds over in a
            twist, and its inner side would then lie on top
    lining  with true, a sheet behind the belt joins the hem to the trousers. A camera near the floor then does not look up into the tunic
    flip    with true, the left front lies on top. The whole tunic is then made in the mirror, so all lines and folds are drawn there too:
            the character's right counts as the left
    hem     the height at which the cloth ends below the belt, a number or a line over the angle
    belt    the height of the upper edge of the belt, in the same way
    sleeve  the end of the sleeves over the angle
    taut    places on the front where the cloth is stretched, so that it has no folds: centimetres to the side, centimetres above the floor and
            the size in millimetres. Each one counts on both sides. The highest places of a chest are such places. The heights of folds that
            meet there add up, and made a knob
    bend_wide   over how many millimetres above the belt the cloth changes from the movement of the belt to that of the back, about 100 for a
            belt in the waist. Without the number it is 35 (`bind.py`)
    calm    two numbers in millimetres: how far above the belt the cloth is smoothed, and the size of the folds that disappear there
    worth   how much error the light meshes of the tunic may have beside other parts. A smaller number keeps more triangles, such as 0.35.
            `SOFT` has the usual numbers. Any other layer takes this field too. The outfit then often needs more triangles in all (`"largest"`)
    lapel_worth   the same for the bands along the front edges. They lie only 0.2 mm above the tunic, so a rough tunic comes through them
    """

    def __init__(self, w: Work, p: dict, size: float = 0.0075) -> None:
        self.w, self.p = w, p
        trunk = self.trunk = w.ch["trunk", 1]
        low = trunk.length * np.min(level(p["hem"], np.arange(181.0))) / 100 + onto_body.skin(w.side).crotch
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
            return (1 - STEP(0.09, 0.17, np.abs(q[..., 0]))) * np.maximum(1 - STEP(neck[1] - 0.10, neck[1] - 0.05, q[..., 1]), STEP(0.10, 0.14, aside))

        x, f = w.form([[-0.62, low - 0.03, -0.30], [0.62, 1.60, 0.32]], give, span=(p.get("span", 70) / 1000, share))
        x, f = sh.evenly(x, f, size, 4)
        # The trunk is drawn smoother than the sleeves, because the cloth spans the hollows between the muscles.
        y, z = (fine.fair(x, f, r / 1000) for r in p.get("fair", (22, 55)))
        x = y + STEP(0.0, 0.05, 0.19 - np.abs(x[:, 0]))[:, None] * (z - y)
        arm = np.isin(w.limbs(x), (1, 2, 6))
        # Everything above the neckline, below the belt and beyond the sleeves goes away.
        u, t = trunk.place(x)
        d = np.where(arm, 1.0, np.minimum((line(p["neck"], np.abs(u)) - t) / 100 * trunk.length, (t - level(p["hem"], u)) / 100 * trunk.length))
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
        if "hang" in p:
            x = fine.fair(self.hung(x), f, 0.012)
        x, f = sh.evenly(x, f, size, 4)
        self.v, self.f = self.crossed(x, f, size)

    def hung(self, x):
        """Cloth hangs in a straight line from the highest places of the body to the belt, and spans the hollows between them.

        `hang` holds the share of that line in front and behind, its share at the sides, and the height in centimetres where it begins."""
        front, aside, top = self.p["hang"][:3]
        arm = arm_place(self.w.side, x)
        u, t = self.trunk.place(x)
        low = float(onto_body.skin(self.w.side).crotch + self.trunk.length * np.max(level(self.p["belt"], np.arange(181.0))) / 100)
        on = (np.abs(x[:, 0]) < 0.25) & (arm < 0.12)
        belt = x[on & (np.abs(x[:, 1] - low) < 0.01)]
        axis = np.array([0, 0, 0.5 * (belt[:, 2].min() + belt[:, 2].max())])
        q = x - axis
        a, r = np.arctan2(q[:, 0], q[:, 2]), np.hypot(q[:, 0], q[:, 2])
        way, rows = np.radians(np.arange(-180, 180, 4.0)), np.arange(low, top / 100 + 0.001, 0.01)
        near = on & (x[:, 1] > low - 0.02) & (x[:, 1] < rows[-1] + 0.02)
        g, h = np.meshgrid(way, rows, indexing="ij")
        place = lambda a_, y_: np.c_[np.sin(a_) * 0.15, np.cos(a_) * 0.15, y_]  # noqa: E731
        d, i = core.B.cKDTree(place(a[near], x[near, 1])).query(place(g.ravel(), h.ravel()), k=6)
        k = 1 / (d + 0.002) ** 2
        got = ((r[near][i] * k).sum(1) / k.sum(1)).reshape(g.shape)
        line_ = got.copy()
        for _ in range(3):
            # Around the body: the smallest shape without hollows, as far as `front` asks for it.
            for j in range(len(rows)):
                c = np.stack([np.sin(way), np.cos(way)], 1)
                far = (line_[:, j, None] * c) @ c.T
                hull = np.min(far.max(0)[None] / np.maximum(c @ c.T, 1e-3) + 1e3 * (c @ c.T < 0.2), 1)
                line_[:, j] = np.maximum(line_[:, j], hull)
            # From the belt upward: no place lies behind the straight line between two others.
            for j in range(len(way)):
                y, z = rows, line_[j]
                keep = [0]
                for m in range(1, len(y)):
                    while len(keep) > 1 and (z[keep[-1]] - z[keep[-2]]) * (y[m] - y[keep[-2]]) <= (z[m] - z[keep[-2]]) * (y[keep[-1]] - y[keep[-2]]):
                        keep.pop()
                    keep.append(m)
                line_[j] = np.interp(y, y[keep], z[keep])
        # The first centimetres above the belt stay where the belt holds them.
        side = np.abs(np.sin(way))[:, None] ** 3
        if len(self.p["hang"]) > 3:
            # A fourth number is the share at the back, for a tunic below a coat.
            front = np.where(np.cos(way) < 0, self.p["hang"][3], front)[:, None]
        more = (line_ - got) * (front + (aside - front) * side) * STEP(rows[-1], rows[-1] - 0.06, rows)[None]
        more = ndimage.gaussian_filter(more, (1.5, 1.0), mode=("wrap", "nearest"))
        wide = np.concatenate([more[-6:], more, more[:6]])
        add = ndimage.map_coordinates(wide, [(np.degrees(a) + 180) / 4 % len(way) + 6, np.clip((x[:, 1] - low) / 0.01, 0, len(rows) - 1)], order=1, mode="nearest")
        add = add * (x[:, 1] > low) * (np.abs(x[:, 0]) < 0.25) * (1 - STEP(0.02, 0.12, arm))
        return x + core.unit(q * [1, 0, 1]) * add[:, None]

    def pressed(self, plain, x, f):
        """The arm presses the folds flat between the sleeve and the side of the trunk. `press` holds how many millimetres the cloth may stand
        outside of its smooth form there: on the inner side of the sleeve, and at the side of the trunk. A third number begins the place
        at the trunk further back: 0.7 is as usual, and a smaller number is wider."""
        sleeve, trunk = np.array(self.p["press"][:2], float) / 1000
        begin = self.p["press"][2] if len(self.p["press"]) > 2 else 0.7
        arm = self.cloth(plain)[3]
        u, _ = self.trunk.place(plain)
        n = core.normals(plain, f)
        d = ((x - plain) * n).sum(1)
        flat = lambda most: -0.002 * np.logaddexp(-d / 0.002, -most / 0.002)  # noqa: E731
        j, share, most = joints(self.w.side), np.zeros(len(x)), np.full(len(x), trunk)
        for sign in (1, -1):
            on = np.nonzero((plain[:, 0] * sign > 0) & (arm > 0.5))[0]
            at, _, way = limb(self.w.side, "arm", plain[on], sign)
            q, w = plain[on] * [sign, 1, 1], way * [sign, 1, 1]
            r = q - np.where((at < 1)[:, None], j["upperarm_l"], j["forearm_l"])
            r = core.unit(r - (r * w).sum(1)[:, None] * w)
            inn = np.array([-1.0, -0.3, 0])
            inn = core.unit(inn - (w @ inn)[:, None] * w)
            share[on] = STEP(-0.1, 0.5, (r * inn).sum(1)) * STEP(0.45, 0.65, at) * (1 - STEP(1.20, 1.32, at))
            most[on] = sleeve
        side = (arm <= 0.5) & (np.abs(plain[:, 0]) > 0.05)
        up = plain[:, 1] - onto_body.skin(self.w.side).crotch - self.trunk.length * level(self.p["belt"], u) / 100
        share[side] = (STEP(np.where(np.abs(u) > 90, begin, 0.7), np.where(np.abs(u) > 90, begin + 0.23, 0.93), np.abs(np.sin(np.radians(u)))) * STEP(0.0, 0.01, up) * (1 - STEP(0.17, 0.22, up)))[side]
        y = x + (share * (flat(most) - d))[:, None] * n
        return self.w.out(y, f, 0.003, 0.02)

    def calm_band(self, plain, x, f):
        """Takes small bends out of the double bands along the front edges, so that their long edges run calmly. `band_calm` is the size of
        these bends in millimetres."""
        u, t = self.trunk.place(plain)
        up = (t - level(self.p["belt"], u)) / 100 * self.trunk.length
        share = self.beside_front(plain) * STEP(0.0, 0.02, up)
        y = x + share[:, None] * (fine.fair(x, f, self.p["band_calm"] / 1000) - x)
        return self.w.out(y, f, 0.003, 0.02)

    def beside_front(self, x):
        """1 on the bands along the two front edges, and 0 elsewhere."""
        wide = max(self.p["lapel"]) / 1000
        near = np.where(x[:, 2] > 0, np.minimum(self.band(x, -1), self.band(x, 1)), 1.0)
        return 1 - STEP(wide - 0.004, wide + 0.006, near)

    def sewn(self, x):
        """The seams of the cut: how far each place lies from the nearest one in metres, and the number of its panel. `seams` holds how far
        the armhole lies outside of the shoulder joint in millimetres, and how far it leans in degrees.

        0 is the right front, 1 the left front, 2 the left and 3 the right half of the back, 4 the left and 5 the right sleeve."""
        panel, *lines = self.lines(x)
        return np.min(np.abs(lines), 0), panel

    @functools.cached_property
    def middle(self):
        """The middle of the side of the trunk between front and back over the height, without small turns."""
        v = self.v[(arm_place(self.w.side, self.v) < 0.05) & (np.abs(self.v[:, 0]) < 0.25)]
        high = np.arange(v[:, 1].min(), v[:, 1].max(), 0.01)
        mid = np.zeros(len(high))
        for k, y in enumerate(high):
            row = v[np.abs(v[:, 1] - y) < 0.012]
            far = np.abs(row[:, 0])
            row = row[far > 0.93 * far.max()]
            mid[k] = 0.5 * (row[:, 2].min() + row[:, 2].max())
        return high, ndimage.gaussian_filter1d(mid, 6, mode="nearest")

    def lines(self, x):
        """The panel of each place, and the distance to the line of the armholes, the sides, the middle of the back and the undersides of
        the sleeves. A distance has a sign, so that a sheet can be cut along the line. Far from its line it is 1."""
        out, lean = self.p["seams"]
        side = self.w.side
        u, _ = self.trunk.place(x)
        r = np.hypot(x[:, 0], x[:, 2])
        panel = np.where(np.abs(u) < 90, np.where(u < 0, 0, 1), np.where(u > 0, 2, 3))
        turn = lambda a: (a + 180) % 360 - 180  # noqa: E731
        edges = np.where(u > 0, turn(u - 90), turn(-u - 90)) * np.pi / 180 * r
        if "side_seam" in self.p:
            # The seam runs down the middle of the side, so many millimetres further back.
            high, mid = self.middle
            deep = np.interp(x[:, 1], high, mid) - self.p["side_seam"] / 1000
            edges = np.where(np.abs(u) < 150, deep - x[:, 2], 1.0)
            edges = np.where(np.abs(x[:, 0]) > 0.04, edges, np.where(x[:, 2] > 0, -1.0, 1.0))
            panel = np.where(edges < 0, np.where(u < 0, 0, 1), np.where(u > 0, 2, 3))
        back = np.where(np.abs(u) > 90, turn(u - 180), 180) * np.pi / 180 * r
        hole, under = np.full(len(x), -1.0), np.full(len(x), 1.0)
        way = np.array([np.cos(np.radians(lean)), -np.sin(np.radians(lean)), 0])
        for sign in (1, -1):
            on = x[:, 0] * sign > 0.05
            q = x * [sign, 1, 1] - joints(side)["upperarm_l"]
            # The armhole closes a little below the armpit.
            d = np.where(on, np.where(q[:, 0] < 0.08, np.minimum(q @ way - out / 1000, 0.2 + q[:, 1]), q @ way - out / 1000), -1)
            hole = np.where(on, d, hole)
            panel = np.where(d > 0, 4 if sign > 0 else 5, panel)
            m = limb_map(side, "arm", x, sign)[0][:, 0] / ROUND["arm"]
            m = ((m - 0.5 * np.pi) + np.pi) % (2 * np.pi) - np.pi
            under = np.where(d > 0, m * np.minimum(limb(side, "arm", x, sign)[1], 0.07), under)
        body = hole <= 0
        if self.p.get("back_seam", True) is False:
            back, panel = np.ones(len(x)), np.where(panel == 3, 2, panel)
        return panel, hole, np.where(body, edges, 1.0), np.where(body, back, 1.0), under

    def calm(self, x, f):
        """Smooths the cloth right above the belt, where it would otherwise lie on the belt as a thick roll."""
        high, wide = (a / 1000 for a in self.p["calm"])
        u, t = self.trunk.place(x)
        up = (t - level(self.p["belt"], u)) / 100 * self.trunk.length
        share = STEP(0.0, 0.012, up) * (1 - STEP(0.5 * high, high, up)) * (np.abs(x[:, 0]) < 0.25)
        n = core.normals(x, f)
        return self.w.out(x + (share * ((fine.fair(x, f, wide) - x) * n).sum(1))[:, None] * n, f, 0.003, 0.02)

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
        """The distance to the front edge of one side: -1 is the upper front, and 1 the lower one.

        It is measured as it looks from the front, so a lapel has parallel edges there. Where the body turns away, the distance in space counts."""
        q = self.space[sign]
        # Below the shoulder pads, the edge goes on in its own direction.
        end = 0 if sign < 0 else -1
        way = core.unit((q[end] - q[8 if sign < 0 else -9])[None])[0]
        more = q[end] + way * np.arange(1, 21)[:, None] * 0.005
        q = sh.dense_line(np.r_[more[::-1], q] if sign < 0 else np.r_[q, more])
        return np.maximum(core.B.cKDTree(q[:, :2]).query(x[:, :2])[0], 0.8 * core.B.cKDTree(q).query(x)[0])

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
            # Near the armpit, only places close to the bone belong to the sleeve. The side of the chest lies a little further away.
            most = p.get("arm", 75) / 1000 + 0.04 * STEP(0.45, 0.75, at)
            share = STEP(0.05, 0.45, at) * (1 - STEP(most, most + 0.025, far))
            way[on] = core.unit((1 - share)[:, None] * way[on] + share[:, None] * d)
            arm[on] = share
            along = np.interp(at, *np.array(p["sleeve_long"]).T)
            around = np.interp(at, *np.array(p["sleeve_wide"]).T)
            long[on, 0], long[on, 1] = share * along, share * around
            end = (line(p["sleeve"], a) - b) / 100 * c.length
            held[on] = np.maximum(held[on], (share > 0.9) * (1 - STEP(0.008, 0.02, end)))
        top = level(p["belt"], u)
        trunk = 1 - arm
        up = (t - top) / 100 * self.trunk.length
        long[:, 0] += trunk * p.get("long", 0.04) * (1 - STEP(0.10, 0.25, up))
        long[:, 1] += trunk * (p.get("wide", 0.01) + p.get("gather", 0.06) * (1 - STEP(0.0, 0.14, up)))
        if "back" in p:
            # The share of the width that the back keeps between the shoulder blades, and the share right above the belt.
            high_, low_ = p["back"]
            long[:, 1] *= 1 - trunk * STEP(95.0, 125.0, np.abs(u)) * (1 - (low_ + (high_ - low_) * STEP(0.04, 0.12, up)))
        if "blouse" in p:
            # So much cloth more hangs over the belt: the length in millimetres, and the height above the belt in which it lies.
            more, high = np.array(p["blouse"][:2], float) / 1000
            more = more * slack(u, p) * (1 - 0.5 * self.beside_front(x) * ("roll" in p))
            vary = 1 if "roll" in p else 1 + 0.35 * np.sin(np.radians(3 * u + 40)) + 0.25 * np.sin(np.radians(7 * u))
            long[:, 0] += trunk * more / high * vary * STEP(0.0, 0.012, up) * (1 - STEP(0.75 * high, 1.25 * high, up))
        if "seams" in p:
            far = self.sewn(x)[0]
            long -= (p.get("pucker", 0.05) * (1 - STEP(0.003, 0.012, far)) * (up > 0.03))[:, None]
        held = np.maximum(held, (1 - STEP(min(p.get("grip", 12), 0) / 1000 - 0.004 * ("grip" in p), max(p.get("grip", 12), 0) / 1000, up)) * (trunk > 0.5))
        # The yokes lie on the shoulders and hold the cloth there. The lapels are stiff and stay nearly where they are.
        yoke = np.array(p.get("yoke", []), float)
        for sign in (1, -1) if len(yoke) else ():
            c = w.ch["shoulder", sign]
            q = np.stack(c.place(x), 1)
            deep = outlines.distance(q, yoke) * c.length
            held = np.maximum(held, STEP(0.0, 0.02, deep) * (x[:, 0] * sign > 0.03) * (np.linalg.norm(x * [sign, 1, 1] - joints(w.side)["upperarm_l"], axis=1) < 0.2))
        q = self.flat(x)
        edge = np.minimum((line(p["neck"], np.abs(u)) - t) / 100 * self.trunk.length, 1)
        near = np.where(x[:, 2] > 0, np.minimum(np.minimum(self.band(x, -1), self.band(x, 1)), np.maximum(edge, 0)), np.maximum(edge, 0))
        held = np.maximum(held, p.get("lapel_hold", 0.35) * (1 - STEP(0.045, 0.06, near)) * (arm < 0.5))
        # All of the cloth is held a little, so that it does not sink to the belt as a whole.
        held = np.maximum(held, p.get("hold", 0))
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


def slack(u, p):
    """The share of the cloth over the belt at each angle around the trunk.

    `blouse` may name the share at the sides as a third number, below the arms. `roll` holds the smallest share between the sides, the
    angles where the cloth goes flat into the belt, and the width of such a flat tuck in degrees."""
    out = np.ones(np.shape(u))
    if "roll" in p:
        least, flat, wide = p["roll"]
        at = lambda a, b: np.sin(np.radians(a * u + b))  # noqa: E731
        out = least + (1 - least) * np.clip(0.55 + 0.35 * at(2, 50) + 0.35 * at(5, 10) + 0.2 * at(9, 200), 0, 1)
        for a in flat:
            out = out * (1 - np.exp(-((((u - a + 180) % 360 - 180) / wide) ** 2)))
    if len(p["blouse"]) > 2:
        aside = STEP(0.5, 0.95, np.abs(np.sin(np.radians(u))))
        out = np.minimum(out, 1 - (1 - p["blouse"][2]) * aside)
    if len(p["blouse"]) > 3:
        # A fourth number is the share at the back, for a tunic below a coat.
        out = np.minimum(out, 1 - (1 - p["blouse"][3]) * STEP(80.0, 105.0, np.abs((u + 180) % 360 - 180)))
    return out


def tunic_folds(t: Tunic, x, seed: int = 5):
    """How far the folds of a tunic lift its cloth at each point."""
    w, p, side = t.w, t.p, t.w.side
    rng = np.random.default_rng(seed)
    trunk = t.trunk
    r, half = trunk.radius, np.pi * trunk.radius
    waist = lambda m: np.broadcast_to(level(p["belt"], np.degrees(m / r)), np.shape(m)) / 100 * trunk.length  # noqa: E731
    q = t.flat(x)
    top = waist(q[:, 0])
    arm = t.cloth(x)[3]
    k = p.get("fold", 1.0)
    base = onto_body.skin(side).crotch
    half_wide = p.get("half", 19.0)

    def drawn(points, behind=False):
        """A line that is drawn as it looks from the front or from behind, on the map of the trunk."""
        a = np.array(points, float)
        # A place beyond half of the width lies on the side of the body.
        u = np.degrees(np.arcsin(np.clip(a[:, 0] / half_wide, -1, 1)) + np.sign(a[:, 0]) * np.maximum(np.abs(a[:, 0]) / half_wide - 1, 0))
        u = np.where(behind, np.where(u >= 0, 180 - u, -180 - u), u)
        return fo.curved(np.stack([np.radians(u) * r, a[:, 1] / 100 - base], 1))

    pulls, back = [], []
    def beside(folds):
        """Smaller folds next to the long ones. Cloth that is pulled never makes a single fold."""
        more = []
        for a in folds:
            for turn in (1, -1):
                if rng.uniform() < 0.5:
                    continue
                n, (i, k) = len(a.points), np.sort(rng.uniform(0, 1, 2))
                i, k = int(i * 0.35 * n), int((0.65 + 0.35 * k) * n)
                way = core.unit(np.gradient(a.points, axis=0))
                far = a.wide * np.linspace(rng.uniform(1.5, 2.0), rng.uniform(1.9, 2.7), n)[:, None] * turn
                q_ = (a.points + np.c_[-way[:, 1], way[:, 0]] * far)[i:k]
                if len(q_) > 3:
                    more.append(fo.Fold(q_, a.wide * rng.uniform(0.55, 0.75), a.high * rng.uniform(0.4, 0.65), start=0.03, end=0.05, grow=0.3))
        return [*folds, *more]

    for w_, h_, *line_ in p.get("pulls", []):
        pulls.append(fo.Fold(drawn(line_), w_ / 1000, h_ / 1000, start=0.03, end=0.06, grow=0.35))
    for w_, h_, *line_ in p.get("back_pulls", []):
        back.append(fo.Fold(drawn(line_, True), w_ / 1000, h_ / 1000, start=0.04, end=0.08, grow=0.4))
    # Small gathers stand on the belt between the long folds.
    lean = lambda u: np.interp(u, [-half, -0.6 * half, -0.1 * half, 0.4 * half, 0.75 * half, half], [0, 0.15, -0.5, -0.9, -0.2, 0])  # noqa: E731
    front = fo.gathers(rng, (-half, half), waist, lean, space=(0.030, 0.060), long=(0.015, 0.06), high=(0.002, 0.0038))
    lift = fo.lifted(q, [*front, *beside(pulls), *beside(back)]) * (1 - arm) * (0.12 + 0.88 * STEP(-0.004, 0.010, q[:, 1] - top))
    for aside, high, size in p.get("taut", []):
        for sign in (1, -1):
            d = np.linalg.norm(x[:, :2] - np.array([sign * aside, high]) / 100, axis=1)
            lift = lift * np.where((x[:, 2] > 0) & (arm < 0.5), STEP(0.3 * size / 1000, size / 1000, d), 1)
    # The lapels are stiff bands, so the folds end beside them.
    near = np.where(x[:, 2] > 0, np.minimum(t.band(x, -1), t.band(x, 1)), 1.0)
    wide = p.get("lapel", [0, p.get("hemmed", 10)])[1] / 1000
    lift = lift * (0.10 + 0.90 * STEP(wide - 0.008, wide + 0.012, near))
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
            out.append(fo.Fold(fo.bent([-turn * rng.uniform(0.02, 0.05), long + 0.45 * c], [turn * a, long + 1.35 * c + rng.normal(0, 0.01)], turn * rng.normal(0.08, 0.04)), rng.uniform(0.010, 0.014), rng.uniform(0.7, 1.1) * p.get("elbow", 7.2) / 1000, start=0.03, end=0.07, grow=0.5))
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
        if "seams" in p:
            # The cloth is a little longer than the armhole, so it puckers on both sides of that seam.
            u, reach = -0.19, long * 0.02
            m0, c0 = m[np.abs(t.sewn(x[on])[0]) < 0.006], None
            while u < 0.19:
                near_ = m0[(np.abs(m0[:, 0] - u) < 0.012) & (m0[:, 1] < 0.6 * long)]
                if len(near_):
                    c0 = float(np.median(near_[:, 1]))
                    h = g.uniform(0.018, 0.055)
                    out.append(fo.Fold(fo.bent([u, c0 - 0.010], [u + g.normal(0, 0.012), c0 + h], g.normal(0, 0.08)), g.uniform(0.0045, 0.007), g.uniform(0.0012, 0.0030), start=0.006, end=0.6 * h, grow=0.8))
                u += g.uniform(0.013, 0.030)
        # The hem of the sleeve itself stays a clean line.
        c = w.ch["forearm", sign]
        a, b = c.place(x[on])
        lift[on] += around(m, out, "arm") * arm[on] * (0.25 + 0.75 * STEP(0.0, 0.018, (line(p["sleeve"], a) - b) / 100 * c.length))
    lift = k * lift
    if "blouse" in p:
        # The spare cloth above the belt starts outside of it, so that it falls outward.
        up = q[:, 1] - top
        lift = lift + 0.45 * p["blouse"][0] / 1000 * np.exp(-(((up - 0.35 * p["blouse"][1] / 1000) / (0.3 * p["blouse"][1] / 1000)) ** 2)) * STEP(0.0, 0.008, up) * (1 - arm) * slack(np.degrees(q[:, 0] / r), p) * (1 - 0.5 * t.beside_front(x) * ("roll" in p))
    return lift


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


# ------------------------------------------------ the belt


class Hoop:
    """The stiff form of a belt: a wall around the waist that goes straight down, close to the cloth below it.

    Both edges of the belt may run up and down. The outline of the part `belt` tells their heights over the angle, the same on both sides.
    It touches the trousers and the skirt at its lower edge and the tunic at its upper edge. `lean` is how many millimetres closer the
    upper edge may lie. Everything on the belt lies on this wall, so its parts are flat and do not follow the folds of the cloth."""

    def __init__(self, w: Work, o: dict, trousers, tunic) -> None:
        trunk, layers = w.ch["trunk", 1], o["layers"]
        belt = next(p for p in o["parts"] if p["name"] == "belt")
        base = self.base = onto_body.skin(w.side).crotch
        self.low, self.high = (base + trunk.length / 100 * f(a[1] for a in belt["outline"]) for f in (min, max))
        # The outline runs along one edge to the back and along the other edge to the front again. Both sides of the body are the same.
        far = max(range(len(belt["outline"])), key=lambda i: belt["outline"][i][0])
        edges = sorted((belt["outline"][: far + 1], belt["outline"][far + 1 :]), key=lambda e: np.mean([a[1] for a in e]))
        self.edges = [np.array(sorted((max(a[0], 0), base + trunk.length / 100 * a[1]) for a in e)) for e in edges]
        top = max([a[1] for p in o["parts"] if p.get("ring") for a in p["outline"]])
        self.top = base + trunk.length / 100 * top
        self.above = self.top - self.high
        near = trousers[np.abs(trousers[:, 1] - self.low) < 0.02]
        self.axis = np.array([0, 0, 0.5 * (near[:, 2].min() + near[:, 2].max())])
        self.u = np.arange(0, 360, 2.0)
        lows, highs = self.lower(self.u), self.upper(self.u)
        q = layers["skirt"]
        self.thick = q["thick"] / 1000
        # Below the lower edge lie the trousers and two panels of the skirt.
        low = self.around(trousers, lows - 0.004, lows + 0.016) + layers["trousers"]["thick"] / 2000 + 2 * self.thick + self.GAP + 0.0009
        high = self.around(tunic, highs - 0.012, highs + self.above) + layers["tunic"]["thick"] / 2000 + 0.0006
        low = np.maximum(low, high)
        self.r_low = self.tight(low)
        self.r_high = self.tight(np.maximum(high, self.r_low - belt.get("lean", 6) / 1000))

    def lower(self, u):
        """The height of the lower edge at angles in degrees around the axis of the belt."""
        u = np.asarray(u, float) % 360
        return np.interp(np.minimum(u, 360 - u), *self.edges[0].T)

    def upper(self, u):
        """The same for the upper edge."""
        u = np.asarray(u, float) % 360
        return np.interp(np.minimum(u, 360 - u), *self.edges[1].T)

    GAP = 0.0006          # The room between the two panels of the skirt below the belt.

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[:, 0], q[:, 2])) % 360, np.hypot(q[:, 0], q[:, 2])

    def around(self, x, low, high):
        """The largest radius of points between two heights, over the angle. A height is one number or one for each angle."""
        x = x[np.abs(x[:, 0]) < 0.25]
        u, r = self.polar(x)
        at = lambda h: np.interp(u, self.u, h, period=360) if np.ndim(h) else h  # noqa: E731
        on = (x[:, 1] > at(low)) & (x[:, 1] < at(high))
        u, r = u[on], r[on]
        out = np.array([r[np.abs((u - a + 180) % 360 - 180) < 4].max(initial=0) for a in self.u])
        ok = out > 0
        return np.interp(self.u, self.u[ok], out[ok], period=360)

    def tight(self, r):
        """A smooth line around the waist that lies nowhere inside `r`. Leather bridges the hollows."""
        out = r.copy()
        for _ in range(60):
            out = np.maximum(ndimage.gaussian_filter1d(out, 3.0, mode="wrap"), r)
        return ndimage.gaussian_filter1d(ndimage.maximum_filter1d(out, 3, mode="wrap"), 2.0, mode="wrap")

    def radius(self, u, y):
        """The inner side of the belt."""
        a, b = (np.interp(u, self.u, r, period=360) for r in (self.r_low, self.r_high))
        low = self.lower(u)
        t = np.clip((y - low) / (self.upper(u) - low), 0, 1)
        return a + t * (b - a)

    def lining(self, trousers) -> tuple[np.ndarray, np.ndarray]:
        """A sheet that joins the hem of the tunic to the trousers behind the belt. Its outer side looks down.

        The tunic hangs several centimetres in front of the trousers at the small of the back. Without the sheet, a camera near the floor
        looks through this gap up into the tunic."""
        u, rows = np.arange(0, 360, 3.0), 7
        top = self.upper(self.u) - 0.014
        far = self.radius(self.u, top) - 0.0042
        near = np.minimum(self.around(trousers, top - 0.018, top - 0.006) - 0.002, far - 0.003)
        top, far, near = (np.interp(u, self.u, q, period=360) for q in (top, ndimage.gaussian_filter1d(far, 1.5, mode="wrap"), ndimage.gaussian_filter1d(near, 1.5, mode="wrap")))
        t = np.linspace(0, 1, rows)[:, None]
        r, y, a = far + (near - far) * t, top - 0.012 * t, np.radians(np.tile(u, (rows, 1)))
        v = self.axis + np.stack([np.sin(a) * r, y, np.cos(a) * r], 2).reshape(-1, 3)
        i = np.arange(rows * len(u)).reshape(rows, -1)
        a, b, c, d = i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]
        f = np.concatenate([np.stack([a, c, b], 2).reshape(-1, 3), np.stack([a, d, c], 2).reshape(-1, 3)])
        return v, (f if core.normals(v, f)[:, 1].mean() < 0 else f[:, ::-1])

    def band(self, part: pt.Part, ch, s: fine.Surface) -> dict:
        """A belt or its piping. Its section goes once around the wall, so every edge is a clean line. The form is the same as in `crisp`."""
        from scipy.interpolate import LinearNDInterpolator

        p = part.p
        r, thick, lift = p["round"] / 1000, p["thick"] / 1000, p["lift"] / 1000
        y0, y1 = (self.base + f(part.line[:, 1]) for f in (np.min, np.max))
        # Where the edges of the belt run up or down, its rows of points come along, and its round edges stay the same. Other rings, such as
        # a cord, follow the upper edge.
        up = lambda q: self.upper(q) - self.high  # noqa: E731
        down = (lambda q: self.lower(q) - self.low) if p["name"] == "belt" else up
        bow = 1 - np.cos(np.linspace(0, np.pi / 2, 7))
        inner = np.linspace(y0 + r, y1 - r, max(int((y1 - y0 - 2 * r) / 0.0035), 1) + 1)
        y = np.r_[y0 + r * bow[:-1], inner, (y1 - r * bow[:-1])[::-1]]
        deep = np.minimum(y - y0, y1 - y)
        t = np.clip(deep / r, 0, 1)
        tall = lift + thick * (0.35 + 0.65 * np.sqrt(np.maximum(1 - (1 - t) ** 2, 0)))
        # The wall at both edges goes in below the belt.
        y, tall, deep = np.r_[y0, y, y1], np.r_[-0.003, tall, -0.003], np.r_[-1e-3, deep, -1e-3]
        u = np.arange(0, 360, 1.0)
        rows, around = len(y), len(u)
        uu, yy = np.tile(u, rows), np.repeat(y, around)
        share = np.clip((yy - y0 - r) / (y1 - y0 - 2 * r), 0, 1)
        yy = yy + down(uu) * (1 - share) + up(uu) * share
        far = self.radius(uu, yy) + np.repeat(tall, around)
        v = self.axis + np.c_[np.sin(np.radians(uu)) * far, yy, np.cos(np.radians(uu)) * far]
        i = np.arange(rows * around).reshape(rows, around)
        a, b, c, d = i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]
        f = np.stack([np.stack([a, b, c], 2), np.stack([a, c, d], 2)], 2).reshape(-1, 3)
        face = np.repeat(np.r_[1, np.zeros(rows - 3, int), 1], 2 * around)
        q, _ = self.polar(s.v)
        near = (s.v[:, 1] > y0 - 0.03) & (s.v[:, 1] < y1 + 0.03) & (np.abs(s.v[:, 0]) < 0.25)
        m = np.c_[np.radians(np.r_[q[near] - 360, q[near], q[near] + 360]) * 0.15, np.tile(s.v[near, 1], 3)]
        source = LinearNDInterpolator(m, np.tile(s.v[near], (3, 1)))(np.radians(uu) * 0.15, yy)
        return {"v": v, "f": f, "source": source, "deep": np.repeat(deep, around), "face": face, "face_points": np.arange(len(v))}

    def disc(self, more: float):
        """The belt with everything inside of it as a closed form, `more` metres outside of its inner wall. Cloth above the belt lies on it."""
        u = np.arange(0, 360, 3.0)
        rows = np.linspace(0, 1, 7)[:, None]
        low, high = self.lower(u), self.upper(u) + self.above
        y = low + (high - low) * rows
        r = np.stack([self.radius(u, q) for q in y]) + more
        x = self.axis + np.stack([np.sin(np.radians(u)) * r, y, np.cos(np.radians(u)) * r], 2)
        n = len(u)
        i = np.arange(7 * n).reshape(7, n)
        a, b, c, d = i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]
        f = [np.stack([a, b, c], 2).reshape(-1, 3), np.stack([a, c, d], 2).reshape(-1, 3)]
        v = np.r_[x.reshape(-1, 3), self.axis[None] + [0, low.mean(), 0], self.axis[None] + [0, high.mean(), 0]]
        f += [np.stack([np.roll(i[0], -1), i[0], np.full(n, 7 * n)], 1), np.stack([i[-1], np.roll(i[-1], -1), np.full(n, 7 * n + 1)], 1)]
        return v, np.concatenate(f)

    def meet(self, x, thick: float, plain=None):
        """Lets the tunic hang out to the upper edge of the belt, so that no gap shows behind the edge where the back is hollow.
        Behind the belt, cloth of this thickness stays inside of the wall."""
        u, r = self.polar(x)
        edge = self.upper(self.u)
        there = self.around(x, edge - 0.005, edge + 0.012)
        high = self.upper(u)
        top = high + self.above
        want = np.interp(u, self.u, np.maximum(ndimage.gaussian_filter1d(np.interp(self.u, self.u, self.r_high, period=360) - there, 3, mode="wrap") - 0.0022, 0), period=360)
        share = 1 - STEP(high, high + 0.10, x[:, 1])
        out = core.unit((x - self.axis) * [1, 0, 1])
        want = want * share
        inside = self.radius(u, x[:, 1]) - thick / 2 - 0.0005 + 0.03 * STEP(top, top + 0.03, x[:, 1])
        if plain is None:
            want = np.where(x[:, 1] < top + 0.03, np.minimum(want, inside - r), want)
        else:
            # Cloth that starts above the belt may hang over its edge. Only the cloth behind the belt stays inside.
            want = np.where(plain[:, 1] < high + 0.001, np.minimum(np.maximum(want, 0), self.radius(u, np.minimum(x[:, 1], high)) - thick / 2 - 0.0005 - r), 0)
        return x + out * (want * (np.abs(x[:, 0]) < 0.25))[:, None]

    def shape(self, s: fine.Surface, n):
        """The surface below the parts with the wall of the belt in it, and the directions outward there."""
        u, r = self.polar(s.v)
        on = (1 - STEP(0.004, 0.022, np.maximum(self.lower(u) - s.v[:, 1], s.v[:, 1] - self.upper(u) - self.above))) * (np.abs(s.v[:, 0]) < 0.25)
        flat = core.unit((s.v - self.axis) * [1, 0, 1])
        n = core.unit(n + STEP(0.0, 0.5, on)[:, None] * (flat - n))
        high = ((s.v0 - s.v) * n).sum(1)
        wall = (self.radius(u, s.v[:, 1]) - r) / np.maximum((n * flat).sum(1), 0.5)
        return high + STEP(0.3, 0.95, on) * (wall - high), n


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


def panels(p: dict) -> tuple:
    """The panels of a skirt from the inner to the outer one."""
    return ("whole",) if "whole" in p else ("right", "left")


class Skirt:
    """A skirt of two panels that hang from the belt. They cross over in front and behind, and end behind as two long tails.

    The panels are drawn on a map around the hips: the angle in degrees, 0 in front, 90 at the character's left and 180 behind,
    and the height in centimetres above the floor. The radius comes from the original.

    left, right   the outlines of the panels, see `curve`; the angles go up to 360 degrees and beyond; the left one lies on top
    whole         instead of both: the outline of one panel that goes around the hips and overlaps itself
    over          for a whole panel, how far its layer lies outside over the angle, from 0 (the inner layer) to 1 (the outer one)
    top           the height of the upper edge, below the belt
    """

    def __init__(self, w: Work, p: dict, below, hoop: Hoop, size: float = 0.004) -> None:
        self.w, self.p, self.size, self.hoop = w, p, size, hoop
        self.axis = np.array([0.0, 0.0, p.get("middle", -8) / 1000])
        self.mean = p.get("radius", 170) / 1000
        self.radius = self.measure(below)
        self.v, self.f, self.map, self.side = [], [], [], []
        at = 0
        for k, name in enumerate(panels(p)):
            q = curve([[np.radians(a[0]) * self.mean, a[1] / 100, *a[2:]] for a in p[name]])
            m, f = sh.piece(q, size)
            # Below the belt the panels lie close together.
            down = STEP(0.0, 0.05, hoop.lower(np.degrees(m[:, 0] / self.mean)) - m[:, 1])
            layer = line(p["over"], np.degrees(m[:, 0] / self.mean)) if name == "whole" else k
            folds_ = self.hang(m)
            if "even" in p:
                # Two folds that meet leave small steps, which disappear over this many millimetres.
                folds_ = fine.fair(folds_[:, None], f, p["even"] / 1000, None, np.c_[m, 0 * m[:, 0]])[:, 0]
            tuck = 0.0
            if "tuck" in p and k == 0:
                # How many millimetres the hidden edge lies deeper, and over how many millimetres from the edge.
                deep, far = np.array(p["tuck"], float) / 1000
                over = curve([[np.radians(a[0]) * self.mean, a[1] / 100, *a[2:]] for a in p["left"]])
                own = outlines.distance(m, q)
                under = np.maximum(outlines.distance(m, over), outlines.distance(m - [2 * np.pi * self.mean, 0], over))
                tuck = deep * (1 - STEP(0.25 * far, far, own)) * STEP(0.004, 0.018, under) * STEP(0.0, 0.03, down)
            x = self.lift(m, layer * (hoop.thick + hoop.GAP + down * (p.get("gap", 4.5) / 1000 - hoop.thick - hoop.GAP)) + folds_ - tuck)
            n = np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]])
            if ((x[f].mean(1) - self.axis) * n)[:, [0, 2]].sum() < 0:
                f = f[:, ::-1]
            self.v.append(x), self.f.append(f + at), self.map.append(m), self.side.append(np.full(len(m), k))
            at += len(x)
        self.v, self.f, self.map, self.side = (np.concatenate(k) for k in (self.v, self.f, self.map, self.side))

    def hang(self, m):
        """Folds that start below the belt and get deeper toward the hem. Both panels have the same folds, because one lies on the other
        where they cross.

        `fold` is the depth in millimetres and `space` the usual way between two folds. `slant` tells for angles below the belt how far
        a fold runs around the body for each metre downward. The slant fades out over the first 16 cm, and then the folds hang straight."""
        rng = np.random.default_rng(self.p.get("seed", 20))
        full = 2 * np.pi * self.mean
        step = rng.uniform(0.8, 1.2, int(round(full / (self.p.get("space", 62) / 1000))))
        at = np.cumsum(step) / step.sum() * full
        slant = np.array(self.p.get("slant", [[0, 0], [360, 0]]), float)
        k = np.interp(np.degrees(at / self.mean) % 360, *slant.T, period=360)
        deep, first = self.p.get("fold", 14) / 1000 * rng.uniform(0.7, 1.0, len(at)), rng.uniform(-0.012, 0.018, len(at))
        wander = rng.uniform(9, 14, len(at))
        down = np.maximum(self.hoop.lower(np.degrees(m[:, 0] / self.mean)) - m[:, 1], 0)
        out = np.zeros(len(m))
        for i in range(0, len(m), 20000):
            d, u = down[i : i + 20000, None], m[i : i + 20000, 0]
            ridge = at + k * 0.16 * (1 - np.exp(-d / 0.16)) + 0.008 * (np.sin(d * wander + at * 40) - np.sin(at * 40))
            off = (u[:, None] - ridge + full / 2) % full - full / 2
            left, right = np.where(off >= 0, off, np.inf).argmin(1), np.where(off < 0, -off, np.inf).argmin(1)
            row = np.arange(len(u))
            a, b = off[row, left], -off[row, right]
            t = a / np.maximum(a + b, 1e-6)
            tall = [deep[j] * (1 - np.exp(-np.maximum(d[:, 0] - first[j], 0) / 0.055)) for j in (left, right)]
            # Round backs and narrower valleys. Where two folds come close together, the valley between them is less deep.
            wave = 1 - (0.5 - 0.5 * np.cos(2 * np.pi * t)) ** 1.5 * np.minimum((a + b) / 0.052, 1)
            out[i : i + 20000] = (tall[0] + (tall[1] - tall[0]) * STEP(0.2, 0.8, t)) * wave
        if "gathers" in self.p:
            # Short gathers that the belt makes. They begin right at the belt: the height in millimetres, the usual way between two of them,
            # and how far they run down.
            high, space, long = np.array(self.p["gathers"][:3], float) / 1000
            rng = np.random.default_rng(self.p.get("seed", 20) + 7)
            # A fourth number tells how much the gathers differ in width and in their ways: 1 is as usual, and 2 is twice as much.
            odd = self.p["gathers"][3] if len(self.p["gathers"]) > 3 else 0
            at = np.cumsum(np.exp(rng.normal(0, 0.35 * odd, int(full / space))) if odd else rng.uniform(0.6, 1.5, int(full / space)))
            size = np.exp(rng.normal(0, 0.28 * odd, len(at))) if odd else np.ones(len(at))
            at = at / at[-1] * full
            tall, run, turn = high * rng.uniform(0.35, 1.0, len(at)), long * rng.uniform(0.4, 1.5, len(at)), rng.normal(0, 0.12, len(at))
            for a, h, l, k_, b in zip(at, tall, run, turn, size):
                off = (m[:, 0] - a - k_ * down + full / 2) % full - full / 2
                wide = 0.0055 * b * (1 + 0.8 * down / l)
                out += h * min(b, 1.4) * np.exp(-np.abs(off / wide) ** 1.6) * STEP(0.0, 0.006, down) * np.exp(-((down / l) ** 2))
        return out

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
        # The skirt leaves the belt at its lower edge and flares from there. It never gets wider than `flare` metres for each metre downward.
        hoop = self.hoop
        gu, gy = np.meshgrid(self.grid_u, self.grid_y, indexing="ij")
        start = self.wall(gu.ravel(), gy.ravel()).reshape(gu.shape)
        low = hoop.lower(self.grid_u)[:, None]
        down = np.maximum(low - self.grid_y[None], 0)
        most = start + p.get("flare", 0.42) * down
        # The numbers of the trousers come from single points, so they are drawn smoothly before the skirt keeps its room to them.
        inner = np.where(self.grid_y[None] > low + 0.01, 0, maximum_filter(inner, (5, 5), mode=("wrap", "nearest")))
        inner = np.where(inner > 0, inner, np.minimum(start, inner.max(1, keepdims=True)))
        least = np.where(down > 0, gaussian_filter(inner, (1.5, 1.8), mode=("wrap", "nearest")) + room * STEP(0, 0.06, down) + 0.0022, 0)
        # The folds stand outside of this form, so it lies a little closer than the original.
        got = np.where(down > 0, np.maximum(np.clip(got - 0.4 * p.get("fold", 14) / 1000, start, most), least), start)
        # Cloth hangs: going down, the radius does not shrink.
        for k in range(len(self.grid_y) - 2, -1, -1):
            got[:, k] = np.maximum(got[:, k], got[:, k + 1] - 0.0004)
        soft = gaussian_filter(got, (2, 2.0), mode=("wrap", "nearest"))
        far = STEP(0.0, 0.03, down)
        return got * (1 - far) + np.maximum(soft, least) * far

    def wall(self, u, y):
        """The radius right behind the belt. The belt leans inward at its upper edge."""
        hoop = self.hoop
        out = []
        for far in (hoop.r_low, hoop.r_high):
            ru, rr = self.polar(hoop.axis + np.c_[np.sin(np.radians(hoop.u)) * far, 0 * hoop.u, np.cos(np.radians(hoop.u)) * far])
            order = np.argsort(ru)
            out.append(np.interp(u, ru[order], rr[order], period=360))
        low = hoop.lower(u)
        t = np.clip((y - low) / (hoop.upper(u) - low), 0, 1)
        return out[0] + t * (out[1] - out[0]) - 1.5 * hoop.thick - hoop.GAP - 0.0006

    def reach(self, u, y):
        a, b = (u % 360) / 3, np.clip((y - self.grid_y[0]) / 0.01, 0, len(self.grid_y) - 1.001)
        wide = np.pad(self.radius, ((6, 6), (0, 0)), mode="wrap")
        r = ndimage.map_coordinates(wide, [a + 6, b], order=3, mode="nearest")
        # The skirt stays behind the belt up to its lower edge and comes out only below it.
        return np.minimum(r, self.wall(u % 360, y) + 1.5 * np.maximum(self.hoop.lower(u) - y, 0))

    def lift(self, m, more=0.0):
        """Places on the map in space, `more` metres outside of the form."""
        u = m[:, 0] / self.mean
        r = self.reach(np.degrees(u), m[:, 1]) + more
        return self.axis + np.c_[np.sin(u) * r, m[:, 1], np.cos(u) * r]


# ------------------------------------------------ the undershirt and the boots


def shirt(w: Work, p: dict, size: float = 0.006):
    """The undershirt that shows in the neck opening. `neck` is its upper edge over the angle, and `low` where it ends below the tunic.

    `wide` is how many millimetres it reaches to each side of the middle, 165 without the entry. It may also be a line of such widths over the
    height on the chart of the trunk, so that no part of the shirt lies below the tunic where nobody sees it."""
    trunk = w.ch["trunk", 1]
    base, k = onto_body.skin(w.side).crotch, trunk.length / 100
    # The shirt lies closer to the skin behind, where the tunic covers it.
    less = lambda q: p.get("room", 4) / 1000 - 0.0025 * STEP(0.0, -0.04, q[:, 2] - joints(w.side)["neck"][2] - 0.02)  # noqa: E731
    x, f = w.form([[-0.24, base + k * p["low"] - 0.02, -0.22], [0.24, base + k * 120, 0.24]], less, soft=0.006, own=True)
    x, f = sh.evenly(x, f, size, 4)
    x = fine.fair(x, f, 0.02)
    u, t = trunk.place(x)
    wide = p.get("wide", 165)
    wide = line(wide, t) if isinstance(wide, list) else wide
    d = np.minimum.reduce([(line(p["neck"], np.abs(u)) - t) * k, (t - p["low"]) * k, wide / 1000 - np.abs(x[:, 0])])
    x, f, _, _ = sh.cut(x, f, [], np.clip(d, -0.05, 0.05), size, 1)
    x, f, _ = sh.biggest(x, f, [], 0.5)
    x = fine.fair(build.along(layout.rim_of(f), x, x, 0.02), f, 0.015)
    x = w.out(x, f, np.minimum(0.0035, less(x)), 0.02)
    return fine.fair(x, f, 0.008), f


def neck_cloth(w: Work, p: dict, tunic: dict, shirt: tuple, jacket: tuple | None = None) -> dict:
    """A cloth that is wrapped around the neck. It lies on the shirt and goes below the tunic. A collar that names the tunic in `over`
    lies on the tunic instead, whose sheet is `jacket`.

    Its `outline` on the chart of the trunk gives the lower edge from the front to the back, and then the upper edge back to the front.
    The cloth is a grid of angles and heights, so both edges are smooth lines. `soft` tells how far their
    corners are rounded. `folds` is the height of the folds in millimetres."""
    import trimesh
    from scipy.ndimage import gaussian_filter, gaussian_filter1d

    skin, k = onto_body.skin(w.side), w.ch["trunk", 1].length / 100
    raw = np.array(p["outline"], float)
    turn = int(raw[:, 0].argmax())
    around, rows = 300, 24
    a = np.arange(around) * 2 * np.pi / around - np.pi
    lines = [gaussian_filter1d(np.interp(np.abs(np.degrees(a)), *q[np.argsort(q[:, 0], kind="stable")].T), p.get("soft", 4.0), mode="wrap") for q in (raw[: turn + 1], raw[turn + 1 :])]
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
    far = gaussian_filter(np.where(np.isfinite(far), far, np.nanmedian(far[np.isfinite(far)])).reshape(rows, around), (2.0, 3.0), mode=("nearest", "wrap"))
    x = start + ways * far.reshape(-1, 1)
    i = np.arange(rows * around).reshape(rows, around)
    q = [i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]]
    f = np.concatenate([np.stack([q[0], q[1], q[2]], 2).reshape(-1, 3), np.stack([q[0], q[2], q[3]], 2).reshape(-1, 3)])
    if (core.normals(x, f) * ways).sum() < 0:
        f = f[:, ::-1]
    x = w.out(above(x, f, *shirt, thick / 2 + 0.0022, 0.012), f, room, 0.012)
    if "tunic" in p.get("over", []):
        # The same rays find the tunic. Between its neckline and the upper edge of the collar the leather runs in a straight line to the neck.
        sheet = trimesh.Trimesh(*jacket, process=False)
        hit, ray, tri = sheet.ray.intersects_location(start, ways, multiple_hits=True)
        long = np.linalg.norm(hit - start[ray], axis=1)
        first, wide = np.full(len(start), np.inf), np.zeros(len(start))
        np.minimum.at(first, ray, long)
        gap = (tunic["thick"] / 2 + tunic.get("double", (0, 0))[1]) / 1000 + thick / 2 + 0.0006
        near = long < first[ray] + 0.025                                        # both fronts, where they lie on each other
        np.maximum.at(wide, ray[near], (long + gap / np.maximum(np.abs((sheet.face_normals[tri] * ways[ray]).sum(1)), 0.4))[near])
        wide, now = wide.reshape(rows, around), np.linalg.norm((x - start)[:, [0, 2]], axis=1).reshape(rows, around)
        neck, close = now.copy(), STEP(0.72, 1.0, share)
        for c in range(around):
            on = np.nonzero(wide[:, c])[0]
            if len(on):
                k = on.max()
                now[on, c] = np.maximum(now[on, c], wide[on, c])
                now[k:, c] = np.maximum(now[k:, c], np.interp(y[k:, c], [y[k, c], y[-1, c]], [now[k, c], now[-1, c]]))
        now = np.maximum(now, gaussian_filter(now, (1.5, 3.0), mode=("nearest", "wrap")))
        x = start + ways * (gaussian_filter(now, (1.0, 2.0), mode=("nearest", "wrap")) * (1 - close) + neck * close).reshape(-1, 1)
    x = ndimage.gaussian_filter1d(x.reshape(rows, around, 3), 3.0, axis=1, mode="wrap").reshape(-1, 3)
    # The folds run around the neck between the two edges. They end where the tunic lies on the cloth.
    turns = np.r_[a, np.pi]
    size = 0.065 * a, (y - y.min(0)).mean(1).max()
    folds = [fo.Fold(np.c_[turns * 0.065, size[1] * (s + 0.05 * np.sin(n * turns + s * 9))], wide, high * p.get("folds", 2) / 1000, start=0, end=0, grow=0)
             for s, n, wide, high in ((0.16, 1, 0.0050, 0.8), (0.38, 2, 0.0056, 1.0), (0.60, 1, 0.0050, 0.9), (0.80, 2, 0.0044, 0.7))]
    m = np.stack([np.broadcast_to(size[0], y.shape), np.broadcast_to(share * size[1], y.shape)], 2).reshape(-1, 2)
    free = STEP(-0.002, 0.010, k * (t - np.interp(np.abs(np.degrees(a)), *np.array(tunic["neck"], float).T))).ravel()
    # The upper edge stays a clean line.
    lift = np.maximum(fo.lifted(m, folds), -0.0006) * free * (1 - STEP(0.80, 0.95, np.broadcast_to(share, y.shape))).ravel()
    # The end of the cloth is wrapped over the front. Its edge runs down from the character's left to the right.
    if "wrap" in p:
        (a0, s0), (a1, s1) = p["wrap"]["edge"]
        place = np.degrees(a)[None] - (a0 + (share - s0) / (s1 - s0) * (a1 - a0))
        lift += (p["wrap"]["high"] / 1000 * STEP(-0.9, 0.9, place) * (1 - STEP(60, 150, place))).ravel()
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
        x, f, _, _ = sh.cut(x, f, [], np.clip(np.minimum((at - p["top"]) * long, x[:, 1] - 0.0035), -0.05, 0.05), size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        x = build.along(layout.rim_of(f), x, x, 0.006)
        x, f = sh.evenly(w.out(x, f, 0.0025, 0.015), f, size, 3)
        self.v, self.f, _ = sh.finer(x, f, [])

    def creases(self, x, seed: int = 4):
        """Soft creases in the leather at the front of the ankle and a few along the shaft."""
        side = self.w.side
        rng = np.random.default_rng(seed)
        j = joints(side)
        m, at = limb_map(side, "leg", x, 1)
        knee, shin = np.linalg.norm(j["shin_l"] - j["thigh_l"]), np.linalg.norm(j["foot_l"] - j["shin_l"])
        r = np.pi * ROUND["leg"]
        out = []
        for c, h in ((0.60, 0.0016), (0.665, 0.0024), (0.725, 0.0026)):
            a = rng.uniform(0.09, 0.13, 2)
            out.append(fo.Fold(fo.bent([r - a[0], knee + shin * (c + rng.uniform(-0.02, 0.03))], [r + a[1], knee + shin * (c + rng.uniform(-0.02, 0.03))], rng.uniform(-0.06, 0.06)), 0.009, h, start=0.07, end=0.07))
        for c, h in ((0.57, 0.0016), (0.63, 0.0024), (0.69, 0.0028), (0.74, 0.0024)):
            a = rng.uniform(0.06, 0.12, 2)
            out.append(fo.Fold(fo.bent([-a[0], knee + shin * c], [a[1], knee + shin * (c + rng.uniform(-0.03, 0.03))], rng.uniform(-0.08, 0.08)), 0.010, h, start=0.06, end=0.06))
        # The leather breaks across the ball of the foot, where the toes bend.
        c = self.w.ch["foot", 1]
        toe = [fo.Fold(fo.curved(c.metres(*np.array(q, float).T)), wide / 1000, high / 1000, start=0.022, end=0.022, grow=0.0) for wide, high, *q in self.p.get("toe", [])]
        return self.p.get("crease", 1.0) * around(m, out, "leg") * STEP(0.05, 0.08, x[:, 1]) + (fo.lifted(c.metres(*c.place(x)), toe) * STEP(0.008, 0.022, x[:, 1]) if toe else 0)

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
        # The footprint has the small corners of the triangles. The outline of the sole is a smooth line through them.
        count = int(foot.exterior.length / 0.001)
        line = np.array([foot.exterior.interpolate(k / count, normalized=True).coords[0] for k in range(count)])
        line = ndimage.gaussian_filter1d(line, 5, axis=0, mode="wrap")
        m, f = sh.piece(line, size)
        bottom = -p.get("sole", 9) / 1000
        # The triangles look down, because the underside is the outside of a sole.
        a, b, c = m[f[:, 0]], m[f[:, 1]], m[f[:, 2]]
        if ((b - a)[:, 1] * (c - a)[:, 0] - (b - a)[:, 0] * (c - a)[:, 1]).sum() > 0:
            f = f[:, ::-1]
        side = layout.rim_of(f)
        rim, at = np.unique(side, return_inverse=True)
        at = at.reshape(-1, 2)
        # The direction away from the foot at each point of the outline.
        t = m[side[:, 1]] - m[side[:, 0]]
        away = np.stack([-t[:, 1], t[:, 0]], 1)
        away = core.unit(np.stack([np.bincount(at.ravel(), np.repeat(away[:, k], 2), len(rim)) for k in (0, 1)], 1))
        away *= np.sign(((m[rim] - m.mean(0)) * away).sum())
        # A heel stands below the back of the shoe. Between the heel and the ball the sole does not touch the ground.
        along = m[:, 1] - m[:, 1].min()
        heel, long = p.get("heel", 75) / 1000, np.ptp(m[:, 1])
        high = lambda z: 0.006 + (p.get("heel_high", 24) / 1000 + bottom - 0.006) * (1 - STEP(0.6 * heel, 0.5 * long, z))  # noqa: E731
        top = high(along)
        low = bottom + (0.0020 - bottom) * STEP(heel, heel + 0.006, along) * (1 - STEP(heel + 0.008, 0.62 * long, along))
        flat = lambda q, y: np.stack([q[:, 0], np.broadcast_to(y, len(q)), q[:, 1]], 1)  # noqa: E731
        # The wall stands in even rows below the edge of the welt, so the light runs evenly over it.
        t, l, back, welt = top[rim], low[rim], 0.0016, 0.0036
        inset = m.copy()
        inset[rim] -= (back + 0.0012) * away
        bow = np.linspace(0, np.pi / 2, 4)[1:]
        rows = [(back + 0.0012 * (1 - np.sin(k)), l + 0.0012 * (1 - np.cos(k))) for k in bow]
        rows += [(back, l + 0.0012 + k * (t - welt - 0.0004 - l - 0.0012)) for k in (0.25, 0.5, 0.75, 1.0)]
        rows += [(0.0003, t - welt), (0.0, t - welt + 0.0004), (0.0, t - 0.0010)]
        rows += [(0.0010 * (1 - np.cos(k)), t - 0.0010 * (1 - np.sin(k))) for k in bow]
        outer = np.concatenate([flat(inset, low)] + [flat(m[rim] - d * away, y) for d, y in rows])
        count = len(rim)
        number = np.concatenate([rim[None], len(m) + np.arange(len(rows) * count).reshape(len(rows), count)])
        wall = []
        for k, g in zip(number[:-1], number[1:]):
            q, r = at[:, 0], at[:, 1]
            wall += [np.stack([k[r], k[q], g[q]], 1), np.stack([k[r], g[q], g[r]], 1)]
        # The upper side ends at the last row of the wall.
        free = np.setdiff1d(np.arange(len(m)), rim)
        new = np.empty(len(m), int)
        new[rim], new[free] = number[-1], len(outer) + np.arange(len(free))
        ff = np.concatenate([f, *wall, new[f][:, ::-1]])
        v = np.concatenate([outer, flat(m[free], top[free])])
        deep = np.concatenate([np.full(len(m), 0.01), np.repeat(np.linspace(0.008, 0, len(rows)), count), np.full(len(free), -2e-3)])
        face = np.repeat([0, 2], [len(f) + 2 * len(side) * len(rows), len(f)])
        return {"v": v, "f": ff, "source": v.copy(), "deep": deep, "face": face, "face_points": np.arange(len(outer))}


# ------------------------------------------------ everything together

WORTH = 0.4               # Belts, buckles and trims may lose this share of the form that cloth may lose in the light meshes.
SOFT = {"skirt": 0.35, "shirt": 0.25, "tunic": 0.7, "trousers": 0.7, "lapel": 0.5, "boot": 0.8, "neckcloth": 0.4}         # Layers that lie close together may lose less.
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
        # Triangles over the outer side of a part that the largest light mesh takes as they are.
        grid = [m["grid"] + a for m, a in zip(r, at) if "grid" in m]
        return {**({"grid": np.concatenate(grid)} if grid else {}), "v": each("v", 0), "f": np.concatenate([m["f"] + a for m, a in zip(r, at)]), "source": each("source", 0), "deep": each("deep", 1.0),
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
    i = np.nonzero(on & (m["deep"] >= min(round_ * 0.98, 0.7 * m["deep"].max())))[0]
    way = n[core.B.cKDTree(s.v).query(m["source"][i])[1]]
    out = ((m["v"][i] - m["source"][i]) * way).sum(1) - top
    d, k = core.B.cKDTree(m["source"][i]).query(s.v, k=min(6, len(i)))
    w = 1 / (d + 0.001) ** 2
    far = STEP(0.004, 0.014, d[:, 0])
    return high * far + (out[k] * w).sum(1) / w.sum(1) * (1 - far)


def holed(p: pt.Part) -> None:
    """Cuts a hole into a part, such as the opening of a buckle. `hole` is its outline on the same chart."""
    if "hole" not in p.p:
        return
    whole = p.inside

    def inside(ch, u=None, t=None):
        q = p.places(ch) if u is None else p.metres(ch, u, t)
        a = np.array(p.p["hole"], float)
        return np.minimum(whole(ch, u, t), -outlines.distance(q, outlines.rounded(ch.metres(a[:, 0], a[:, 1]), p.p.get("hole_corner", 1.5) / 1000)))

    p.inside = inside


def straight(q, x, n):
    """Lays the points of a small metal part on one flat plane, because metal does not follow the bends of the belt below it.

    `q` are the places on the flat drawing in metres, `x` the places on the form, and `n` the directions outward. The plane touches the
    highest place below the part. Gives the new places and the direction outward."""
    a, b = q - q.mean(0), x - x.mean(0)
    u, _, w = np.linalg.svd(a.T @ b, full_matrices=False)
    r = u @ w
    up = np.cross(r[0], r[1])
    up = up * np.sign((n @ up).sum())
    flat = x.mean(0) + a @ r
    return flat + up * ((x - flat) @ up).max(), np.tile(up, (len(x), 1))


def crisp(part: pt.Part, ch, s: fine.Surface, high, way, height: float) -> dict:
    """A small part with clean edges, such as a buckle: `build.plate` with triangles that follow the outline.

    The outline is drawn flat on the chart, with even rows of points along its edge. Then every point goes to its place on the form.
    A hard part has the same flat slope at its edge as a plate, unless its `edge` is "round". With `"straight": true` its face is flat and
    its edges are as straight as they are drawn, such as those of a metal clip."""
    import shapely
    from scipy.interpolate import LinearNDInterpolator
    from scipy.spatial import Delaunay
    from shapely.geometry import Point, Polygon

    p = part.p
    flat = build.crisp(p)
    r, thick, lift = build.width(p) if flat else p["round"] / 1000, p["thick"] / 1000, height + p["lift"] / 1000
    whole = Polygon(part.line).buffer(0)
    if "hole" in p:
        a = np.array(p["hole"], float)
        whole = whole.difference(Polygon(outlines.rounded(ch.metres(a[:, 0], a[:, 1]), p.get("hole_corner", 1.5) / 1000)))
    if part.joined:
        # Only one half was drawn. The other half is the same in the mirror.
        axis = 0.0 if part.line[:, 0].min() < 0 else np.pi * ch.radius
        box = shapely.box(axis, -9, 9, 9) if axis == 0 else shapely.box(-9, -9, axis, 9)
        half = whole.intersection(box).buffer(1e-5)
        whole = shapely.union(half, shapely.transform(half, lambda q: np.c_[2 * axis - q[:, 0], q[:, 1]])).buffer(0)
    whole = max(getattr(whole, "geoms", [whole]), key=lambda g: g.area)
    # Rows of points along the edge, and a grid inside. The points of each row lie opposite the points of the outline, so the triangles
    # between two rows never jump from one row to another.
    step, rows, out = 0.0009, build.slope(r)[0] if flat else np.array([0, 0.12, 0.35, 0.65, 1.0]) * r, []
    for d in rows:
        g = whole.buffer(-d, join_style="mitre") if d else whole
        for one in getattr(g, "geoms", [g]):
            for line_ in [one.exterior, *one.interiors] if not one.is_empty else []:
                if d:
                    first = shapely.points(np.concatenate(outline))
                    first = first[shapely.distance(first, line_) < 1.6 * d]
                    q = shapely.get_coordinates(shapely.line_interpolate_point(line_, shapely.line_locate_point(line_, first)))
                else:
                    n = max(int(line_.length / step), 6)
                    q = np.array([line_.interpolate(k / n, normalized=True).coords[0] for k in range(n)])
                # The corners of the outline stay corners.
                turn = np.array(line_.coords)[:-1]
                e, f_ = turn - np.roll(turn, 1, 0), np.roll(turn, -1, 0) - turn
                angle = np.abs(np.arctan2(e[:, 0] * f_[:, 1] - e[:, 1] * f_[:, 0], (e * f_).sum(1)))
                sharp = turn[angle > 0.25]
                if len(sharp):
                    q = np.r_[q[core.B.cKDTree(sharp).query(q)[0] > 0.45 * step], sharp]
                out.append(q)
        if not d:
            outline = list(out)
    inner = whole.buffer(-r - 0.0008)
    if not inner.is_empty and not p.get("straight"):
        a, b, c, d = inner.bounds
        gx, gy = np.meshgrid(np.arange(a, c + 0.002, 0.002), np.arange(b, d + 0.002, 0.00173))
        gx[1::2] += 0.001
        g = np.c_[gx.ravel(), gy.ravel()]
        out.append(g[shapely.contains_xy(inner, g)])
    q = np.concatenate(out)
    _, i = np.unique(np.round(q / 2e-5).astype(int), axis=0, return_index=True)
    q = q[np.sort(i)]
    f = Delaunay(q).simplices
    e1, e2 = q[f[:, 1]] - q[f[:, 0]], q[f[:, 2]] - q[f[:, 0]]
    area = e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0]
    f = np.where((area < 0)[:, None], f[:, ::-1], f)
    f = f[(np.abs(area) > 1e-11) & shapely.contains_xy(whole.buffer(1e-6), q[f].mean(1))]
    deep = shapely.distance(shapely.points(q), whole.boundary)
    # The places on the form. The chart is read around the middle of the part, so that a part on the back is in one piece.
    around = part.limb not in pt.FLAT or part.limb == "trunk"
    c = whole.centroid.coords[0][0]
    m = ch.metres(ch.u, ch.t)
    if around:
        turn = 2 * np.pi * ch.radius
        # The chart of a mirrored half counts its angles in the other direction.
        m = np.c_[(m[:, 0] * (part.sign if part.limb == "trunk" and not part.joined else 1) - c + turn / 2) % turn - turn / 2 + c, m[:, 1]]
    a, b, x1, y1 = whole.bounds
    near = ch.on & (m > np.array([a, b]) - 0.03).all(1) & (m < np.array([x1, y1]) + 0.03).all(1)
    values = np.c_[s.v + high[:, None] * way, way, s.v][near]
    got = LinearNDInterpolator(m[near], values)(q)
    if not np.isfinite(got).all():
        raise SystemExit(f"{part.name}: a part of it lies outside of the chart")
    x, n, src = got[:, :3], core.unit(got[:, 3:6]), got[:, 6:]
    if (np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]]) * n[f[:, 0]]).sum() < 0:
        f = f[:, ::-1]
    below = x + n * (height - 0.003)
    if p.get("straight"):
        flat_x, up = straight(q, x, n)
        # The wall goes straight down into the part below.
        below, x, n = flat_x + up * (((x - flat_x) * up).sum(1) + height - 0.003)[:, None], flat_x, up
    t = np.clip(deep / r, 0, 1)
    outer = x + n * (lift + (thick - np.interp(deep, *build.slope(r)) if flat else thick * (0.35 + 0.65 * np.sqrt(np.maximum(1 - (1 - t) ** 2, 0)))))[:, None]
    rim = layout.rim_of(f)
    ids, place = np.unique(rim, return_inverse=True)
    place = place.reshape(-1, 2) + len(q)
    low = below[ids]
    wall = np.concatenate([np.stack([rim[:, 1], rim[:, 0], place[:, 0]], 1), np.stack([rim[:, 1], place[:, 0], place[:, 1]], 1)])
    return {"v": np.concatenate([outer, low]), "f": np.concatenate([f, wall]), "source": np.concatenate([src, src[ids]]), "deep": np.r_[deep, np.full(len(ids), -1e-3)],
            "face": np.repeat([0, 1], [len(f), len(wall)]), "face_points": np.arange(len(q))}


def hard_ware(o: dict, s: fine.Surface, side: str, pile: Pile, hoop: Hoop) -> None:
    """The parts that the outfit file draws on the charts, made in the same way as the plates of armor."""
    ch = charts.every(s, side)
    ps = [p for p in pt.make(o, ch) if "form" not in p.p]          # the others have a form of their own
    plain = core.normals(s.v, s.f)
    charts_of = [seen_from(pt.chart_of(p, ch), s, plain, p.p["face"]) if "face" in p.p else pt.chart_of(p, ch) for p in ps]
    n = core.unit(build.even(s.v, s.f, core.normals(s.v, s.f), 0.02))
    plain_n, plain_high = n, ((s.v0 - s.v) * n).sum(1)
    belt_high, belt_n = hoop.shape(s, n)
    inside = np.full((len(ps), len(s.v)), -1.0)
    for k, p in enumerate(ps):
        holed(p)
        c = charts_of[k]
        i = np.nonzero(c.on)[0]
        inside[k, i] = p.inside(c, c.u[i], c.t[i])
    tops, forms, bones = {}, {}, build.main_bones(ps, s, inside)
    for k, p in enumerate(ps):
        tag = p.name[len(p.p["name"]):]
        below = p.p.get("on_top_of")
        # Belts and all that lies on them follow the wall of the belt.
        first = p
        while first.p.get("on_top_of"):
            first = next(q for q in ps if q.p["name"] == first.p["on_top_of"])
        high, n = (belt_high, belt_n) if first.p.get("ring") else (plain_high, plain_n)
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
        small = p.p["kind"] == "box" or p.p.get("crisp")
        m = hoop.band(p, charts_of[k], s) if p.p.get("ring") else crisp(p, charts_of[k], s, over, n, height) if small else build.plate(p, charts_of[k], s, over, n, height)
        forms[p.name] = form_of(m, s, over, n, tops[p.name], build.slope(build.width(p.p))[0][-1] if build.crisp(p.p) else p.p["round"] / 1000)
        m.pop("face_points")
        # A part may ask for a more exact form in the light meshes with `worth`, like the layers below it.
        own = {"worth": p.p["worth"]} if "worth" in p.p else {}
        pile.add(p.name, p.p["material"], m, bones[k], bool(p.p["hard"]), (below + tag if below and below + tag in tops else below) if below else "", **own)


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
    flip = p.get("flip")
    there = once("mirror", (o["model"],), w.turned) if flip else w
    solid = once("body in the mirror", (o["model"],), lambda: drape.Solid(there.skin.v, there.skin.f, 0.006, 0.005)) if flip else body
    tun = once("tunic", p, lambda: Tunic(there, p))
    belted = None
    if "blouse" in p:
        # The belt comes first, around the tunic without its folds. Then the cloth hangs over it.
        belted = once("belt", (p, layers["skirt"], [b for b in o["parts"] if b.get("ring")], layers["trousers"]), lambda: Hoop(w, o, leg[1], tun.v * ([-1, 1, 1] if flip else 1)))
        ring = belted.disc(p.get("belt_out", 5) / 1000)
        ring = (ring[0] * [-1, 1, 1], ring[1][:, ::-1]) if flip else ring
        solid = [solid, drape.Solid(*ring, 0.0016, 0.004, rub=0.6)]
    top = once("folds of the tunic", p, lambda: lay(tun.v, tun.f, tun.cloth, solid if belted else [solid], [(tun.upper, tun.lower, 0.005)], folds=lambda x: tunic_folds(tun, x), **{**p["sim"], **({"bend": lambda x: p["sim"]["bend"] * (1 + p["stiff"] * tun.beside_front(x))} if "stiff" in p else {})}))
    turn = (lambda q: (q[0] * [-1, 1, 1], q[1] * [-1, 1, 1], q[2][:, ::-1])) if flip else tuple
    if "press" in p:
        top = (top[0], tun.pressed(*top), top[2])
    if "band_calm" in p:
        top = (top[0], tun.calm_band(*top), top[2])
    top = turn(top)
    # ---- skirt
    p = layers["skirt"]
    hoop = belted or once("belt", (p, [b for b in o["parts"] if b.get("ring")], layers["trousers"], layers["tunic"]), lambda: Hoop(w, o, leg[1], top[1]))
    top = (top[0], hoop.meet(top[1], layers["tunic"]["thick"] / 1000, *([top[0]] if belted else [])), top[2])
    if layers["tunic"].get("calm"):
        top = turn((lambda q: (q[0], tun.calm(q[1], q[2]), q[2]))(turn(top)))
    ski = once("skirt", (p, layers["trousers"], [b for b in o["parts"] if b.get("ring")]), lambda: Skirt(w, p, leg[1], hoop))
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
            pile.add(q.name, q.p["material"], neck_cloth(w, {**q.p, **d}, layers["tunic"], build.tidy(m["v"], m["f"][m["face"] == 0], [])[:2], top[1:]))
    sewn = Pile()
    tunic_parts(there, tun, turn(top), layers["tunic"], sewn)
    other = {"lapel_l": "lapel_r", "lapel_r": "lapel_l"} if flip else {}
    for m in sewn.rows:
        pile.rows.append({**(mirrored(m) if flip else m), "name": other.get(m["name"], m["name"])})
    q = layers["skirt"]
    for k, tag in enumerate(("",) if "whole" in q else ("_r", "_l")):
        on = (ski.side[ski.f] == k).all(1)
        x, f, _, _ = build.tidy(ski.v, ski.f[on], [])
        relief, on_points = None, np.unique(ski.f[on])
        if "hem" in q:
            # The lower edge is folded back once. The fold gets lower toward the belt, because it has no room there.
            wide, high = np.array(q["hem"], float) / 1000
            flat = ski.map[on_points]
            rim = layout.rim_of(f)
            away = lambda q_: core.B.cKDTree(np.concatenate([flat[rim[:, 0]] * (1 - t_) + flat[rim[:, 1]] * t_ for t_ in np.linspace(0, 1, 12)])).query(q_)[0]  # noqa: E731
            near = np.minimum(away(flat), wide + 0.012)
            x, f, _, far, _ = marked(x, f, [], near, (wide - 0.0012, wide + 0.0012))
            free = hoop.lower(ski.polar(x)[0]) - x[:, 1]
            relief = high * (1 - STEP(wide - 0.0012, wide + 0.0012, far)) * STEP(0.012, 0.06, free)
        m = sh.thicken(x, f, q["thick"] / 1000, q["thick"] / 2200, relief=relief)
        m["pair"] = m["sheet"].copy()
        m["thighs"] = thigh_share(side, m["v"], q.get("legs", 0.7), q["top"] / 100, 0.75 * q["top"] / 100)
        pile.add(f"skirt{tag}", "robe", m)
    if layers["tunic"].get("lining"):
        x, f = hoop.lining(leg[1])
        pile.add("lining", "robe", sh.thicken(x, f, 0.0016, 0.0008, inside=np.zeros(len(x), bool)))
    x = shoe = boot.v + core.normals(boot.v, boot.f) * boot.creases(boot.v)[:, None]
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
        # A part or a layer of the outfit file may ask for a more exact shape of its own with `worth`. The lapels ask in the layer `tunic`
        # with `lapel_worth`.
        own = next((p["worth"] for p in o["parts"] if p["name"] == m["name"] and "worth" in p), None)
        own = own or (o["layers"].get("tunic") or {}).get("lapel_worth") if kind == "lapel" else own or (o["layers"].get(kind) or {}).get("worth")
        m["worth"], m["sink"] = own or SOFT.get(kind, 1.0), SINK.get(kind, 0.0)
    # ---- the parts on top
    plain, x, f = top
    at = arm_place(side, x)
    trunk = f[(at[f] < 0.5).all(1)]
    b, g, _, _ = build.tidy(x, trunk, [])
    # The skirt from its top down to some centimetres below the belt. Where the edge of the belt runs down, this place does too.
    start = layers["skirt"]["top"] / 100 - 0.08 - (hoop.edges[0][:, 1].max() - hoop.lower(hoop.polar(ski.v)[0]))
    lower = [build.tidy(ski.v, ski.f[(ski.v[:, 1] > start)[ski.f].all(1) & (ski.side[ski.f] == k).all(1)], [])[:2] for k in range(len(panels(layers["skirt"])))]
    both = (np.r_[shoe, shoe * [-1, 1, 1]], np.r_[boot.f, boot.f[:, ::-1] + len(boot.v)])
    lapels = []
    for m in pile.rows:
        if m["name"].startswith("lapel"):
            q, r, _, _ = build.tidy(m["v"], m["f"][m["face"] == 0], [])
            lapels.append((q, r, 0.0004))
    s = once("the surface below the parts", (layers,), lambda: base(w, [(b, g, 0.0016), *[(*q, 0.0034) for q in lower], (*both, 0.0014), *lapels]))
    hard_ware(o, s, side, pile, hoop)
    for q in pt.make(o, charts.every(s, side)):
        if q.kind == "solid":
            # A stiff thing with a form of its own, such as a pouch that hangs from the belt.
            import solids

            form = solids.make(q.p, q.sign)
            form.pop("face_points")
            pile.add(q.name, q.p["material"], form, q.p.get("bone", ""), True, q.p.get("on_top_of", ""))
    if o.get("gloves"):
        import gloves

        g = gloves.make(side, o["gloves"].get("start", 0.88))
        g = {"v": g["v"], "f": g["f"], "source": g["v"], "deep": g["deep"], "face": np.zeros(len(g["f"]), int)}
        for tag, go in (("l", dict), ("r", mirrored)):
            pile.add(f"glove_{tag}", o["gloves"].get("material", "glove"), go(g), worth=0.3)          # A finger that gets too thin shows the skin.
    lift(pile, o)
    hide(pile, o)
    m = pile.out()
    if "seams" in layers["tunic"]:
        # Each panel of the cut has its own direction of the weave. 0 to 3 are the fronts and the back, see `Tunic.sewn`, 4 and 5 the sleeves,
        # 10 to 15 the right and 16 to 21 the left panel of the skirt. Each of these goes around the hips and cannot be laid flat, so it has six
        # upright strips of 60 degrees, with the first one in front. All other parts have -1. There is one number for each triangle.
        kind = np.array([str(n).split("_")[0] for n in m["names"]])[m["part"]]
        mid = m["source"] * ([-1, 1, 1] if flip else 1)
        if "seam_calm" in layers["tunic"]:
            on = np.isin(m["point_part"], np.nonzero(m["names"] == "tunic")[0])
            mid[on] = tun.places[1][core.B.cKDTree(tun.places[0]).query(mid[on])[1]]
        mid = mid[m["f"]].mean(1)
        cut = np.full(len(mid), -1)
        cut[kind == "tunic"] = tun.lines(mid[kind == "tunic"])[0]
        hips = np.median(mid[kind == "skirt", 2]) if (kind == "skirt").any() else 0.0
        strip = np.floor(np.degrees(np.arctan2(mid[:, 0], mid[:, 2] - hips)) / 60 + 0.5).astype(int) % 6
        for tag, k in (("skirt_r", 10), ("skirt_l", 16)):
            on = np.isin(m["part"], np.nonzero(m["names"] == tag)[0])
            cut[on] = k + strip[on]
        m["panel"] = cut.astype(np.int8)
    say(f"{name}: {len(pile.rows)} parts, {len(m['f'])} triangles, {time.time() - t0:.0f} s")
    return m


def marked(x, f, more, d, levels):
    """Cuts a sheet along lines where `d` has these values, so that steps there are clean edges. Also gives the triangle that each new one
    comes from."""
    old = np.arange(len(f))
    for a in levels:
        off = np.where(np.abs(d - a) < 2e-4, 0.0, d - a)
        s = np.sign(off)[f]
        n = (s * np.roll(s, -1, 1) < 0).sum(1)
        if n.any():
            old = old[np.concatenate([np.nonzero(n == k)[0] for k in (0, 1, 1, 2, 2, 2)])]
        x, f, (d, *more), _ = build.cut(x, f, [d, *more], off, 1e-9)
    return x, f, more, d, old


def seam(far, wide: float = 0.007, high: float = 0.0009, deep: float = 0.0010):
    """The height of a sewn seam: the cloth is folded back below it, so it stands higher beside a narrow groove."""
    return high * (1 - STEP(wide - 0.0015, wide + 0.0015, far)) - (high + deep) * (1 - STEP(0.0, 0.0014, far))


def tunic_parts(w: Work, t: Tunic, top, p: dict, pile: Pile) -> None:
    """The tunic with thickness, and the two lapels that are sewn on its front edges."""
    plain, x, f = top
    region = np.tile(t.region, 4)
    d = side_of(t.flat(plain), t.cross)
    # Of the hidden lower front only a strip stays.
    f, region = (k[~((region == 2) & (d[f].min(1) > p.get("strip", 35) / 1000))] for k in (f, region))
    x, f, (plain, keep), _ = build.tidy(x, f, [plain, np.arange(len(x))])
    sewn = 0.0
    if "seams" in p:
        # The seams are found on the smooth form, so they lie in the same place of the cloth whatever its folds do.
        # With `seam_calm` they are found on the finished cloth without bends of that many millimetres, so that they do not zigzag.
        sew = fine.fair(x, f, p["seam_calm"] / 1000) if "seam_calm" in p else plain
        for k in range(4):
            d = np.clip(t.lines(sew)[1 + k], -0.02, 0.02)
            x, f, (plain, sew), _, old = marked(x, f, [plain, sew], d, (0.0, -0.0014, 0.0014, -0.0055, 0.0055, -0.0085, 0.0085))
            region = region[old]
        t.places = plain, sew
        far = t.sewn(sew)[0]
        sewn = seam(far) * p.get("seam_high", 1.0)
    q = t.flat(plain)
    d = side_of(q, t.cross)
    n = core.normals(x, f)
    u, tt = t.trunk.place(plain)
    side = w.side
    low = onto_body.skin(side).crotch + t.trunk.length * level(p["belt"], u) / 100
    at = arm_place(side, plain)
    see = p.get("inner", 45) / 1000
    start, hem = np.array(p["hem_inner"] if isinstance(p.get("hem_inner"), list) else [0, p.get("hem_inner", 0)]) / 1000
    rim = sh.from_edge(x, f, max(see, hem) + 0.015)
    # The inner side is made only where one can look below the edge: at the neck and at the sleeves.
    inner = (rim < see) & ((plain[:, 1] > t.meet - 0.03) | (at > 0.8))
    inner |= (rim < hem) & (plain[:, 1] < low + hem) & (plain[:, 1] >= low + start) & (at < 0.5)
    thick = p["thick"] / 1000
    # A hem of double cloth stands higher than the rest: its width and its height in millimetres.
    wide, high = np.array(p.get("double", (1, 0)), float) / 1000
    m = sh.thicken(x, f, thick, thick / 2.2, inside=inner, source=plain, relief=high * (1 - STEP(wide - 0.0018, wide + 0.0018, rim)) + sewn if high or "seams" in p else None)
    m["pair"] = m["sheet"].copy()
    pile.add("tunic", "robe", m)
    if "lapel" not in p:
        return
    # ---- the lapels
    # `lapel_room` is the way between the tunic and a band in millimetres.
    gap = p.get("lapel_room", 0.2) / 1000
    upper = np.zeros(len(x), bool)
    upper[np.unique(f[region == 0])] = True
    wide = (p["lapel"][0] + np.clip((plain[:, 1] - low) / 0.07, 0, 1) * (p["lapel"][1] - p["lapel"][0])) / 1000
    front = (plain[:, 2] > -0.02) & (at < 0.3) & (np.abs(u) < 125)
    cloth = p["lapel_thick"] / 1000
    # They end a little inside the yokes that cover them.
    deep = np.full(len(x), -1.0)
    for sign in (1, -1):
        c = w.ch["shoulder", sign]
        near = np.linalg.norm(plain * [sign, 1, 1] - joints(side)["upperarm_l"], axis=1) < 0.22
        if "yoke" in p:
            deep[near] = np.maximum(deep[near], outlines.distance(np.stack(c.place(plain[near]), 1), np.array(p["yoke"], float)) * c.length)
    # The lower lapel ends a little below the upper front, where nobody sees it.
    # With `band_straight` their outer edges are found on the finished cloth without bends of that many millimetres.
    calm = fine.fair(x, f, p["band_straight"] / 1000) if "band_straight" in p else plain
    for name, own, dist in (("lapel_l", region > 0, np.where(d > 0.012, 1.0, t.band(calm, 1))), ("lapel_r", region == 0, t.band(calm, -1))):
        i = f[own & front[f].all(1)]
        ids = np.unique(i)
        g, h, (nn, pp, dd), _ = build.tidy(x, i, [n, plain, np.clip(np.minimum(wide - dist, 0.022 - deep), -0.05, 0.05)])
        g, h, (nn, pp), _ = sh.cut(g, h, [nn, pp], dd, 0.004, 1)
        g, h, (nn, pp) = sh.biggest(g, h, [nn, pp], 0.3)
        nn = core.unit(nn)
        m = sh.thicken(g + nn * (0.5 * thick + gap)[..., None] if np.ndim(thick) else g + nn * (0.5 * thick + gap), h, cloth, cloth / 2, inside=np.zeros(len(g), bool), source=pp, n=nn, body=0.0)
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
    cover the tunic. They are narrow, so the tunic ends closer to their edges. A part that lifts off a joint, such as a shoulder pad, can
    name with `hide` how many millimetres of the cloth stay below its edge. `lapel_hide` of the tunic is the same number for the lapels."""
    wide = {p["name"]: p["hide"] / 1000 for p in [{"name": k, **q} for k, q in o["layers"].items()] + o["parts"] if "hide" in p}
    want = {p["name"]: p["covers"] for p in [{"name": k, **q} for k, q in o["layers"].items()] + o["parts"] if p.get("covers")}
    if any(m["name"].startswith("lapel_") for m in pile.rows):
        want["lapel"] = ["tunic"]
    for cover, below in want.items():
        far = o["layers"]["tunic"].get("lapel_hide", 10) / 1000 if cover == "lapel" else wide.get(cover, HIDE)
        tops = [m for m in pile.rows if m["name"] in (cover, cover + "_l", cover + "_r")]
        x = np.concatenate([m["v"][: len(m["deep"])][m["deep"] >= 0] for m in tops])
        n = np.concatenate([core.normals(m["v"], m["f"])[m["deep"] >= 0] for m in tops])
        deep = np.concatenate([m["deep"][m["deep"] >= 0] for m in tops])
        # The distance to the edge is measured to the points at the edge.
        rim = x[deep <= 1e-6]
        edge = core.B.cKDTree(rim)
        tree = core.B.cKDTree(x)
        for k, m in enumerate(pile.rows):
            if m["name"] not in below and m["name"].rsplit("_", 1)[0] not in below:
                continue
            d, i = tree.query(m["v"], distance_upper_bound=0.035)
            ok = np.isfinite(d)
            i = np.where(ok, i, 0)
            up = ((x[i] - m["v"]) * n[i]).sum(1)
            # Only the way along the cover counts. Cloth that lies deep below the cover would else end right at its edge.
            way = m["v"] - rim[edge.query(m["v"])[1]]
            inside = np.linalg.norm(way - (way * n[i]).sum(1)[:, None] * n[i], axis=1)
            gone = ok & (up > 0) & (d < 1.6 * up + 0.004) & (inside > far)
            # The strip that stays is pressed down a little, so that it does not come through the cover at a bent joint.
            press = PRESS * STEP(0.002, 0.008, inside) * (ok & (up > 0) & (d < 1.6 * up + 0.004))
            m = {**m, "v": m["v"] - n[i] * press[:, None]}
            pile.rows[k] = {**m, **without({a: b for a, b in m.items() if isinstance(b, np.ndarray)}, gone)}
    for k, m in enumerate(pile.rows):
        arrays, f = {a: b for a, b in m.items() if isinstance(b, np.ndarray)}, m["f"]
        who = core.pieces(f, len(m["v"]))
        size = np.bincount(who[f[:, 0]], minlength=who.max() + 1)
        pile.rows[k] = {**m, **without(arrays, size[who] < 0.15 * size.max())}


def lay(form, f, cloth, solids, pairs=(), bend=4e-5, flat=0.7, stages=((1.4, 900), (0.7, 700)), seed: int = 3, press: float = 0.0, shake: float = 0.0025, weight=(1, 1), folds=None, fine_=None):
    """Lays a sheet in folds, first with its own triangles and then with finer ones. Gives the smooth form, the folds and the triangles.

    `cloth(x)` tells for places of the form what is held, the direction of the limb, and how much longer the cloth is.
    `pairs` are lists of points of an upper and a lower sheet, and the room between them.
    `bend` is one number, or a function of the places that gives it for each point.
    `fine_` holds a share of `bend` for each stage. The cloth then starts with its folds and is laid twice, the second time with small folds.
    `folds(x)` gives the height of the folds that the cloth starts with. Then the cloth has the length of the folded form."""
    x = form
    if fine_ is not None:
        # First the large folds on the triangles of the form, then the small ones on a quarter of their size.
        start = form + core.normals(form, f) * folds(form)[:, None]
        for k, (seconds, steps) in enumerate(stages):
            if k:
                ups = [np.isin(np.arange(len(form)), p[i]).astype(float) for p in pairs for i in (0, 1)]
                form, g, more = sh.finer(form, f, [x, *ups])
                x, f = more[0], g
                pairs = [(np.nonzero(more[1 + 2 * i] > 0.4)[0], np.nonzero(more[2 + 2 * i] > 0.4)[0], p[2]) for i, p in enumerate(pairs)]
                start = form + core.normals(form, f) * folds(form)[:, None]
            held, way, long = cloth(form)[:3]
            soft = (bend(form) if callable(bend) else bend) * fine_[k]
            c = drape.Cloth(start, f, held, way, long, bend=soft, flat=flat)
            if k:
                c.x = c.real(np.where((held > 0.999)[:, None], start, x))
            for up, low, room in pairs:
                c.over(up, low, room)
            got = c.settle(solids, seconds=seconds, steps=steps, seed=seed, press=press, shake=0 if k else shake, gravity=(0, -drape.GRAVITY * weight[k], 0))
            say(f"    {len(f)} triangles: " + ", ".join(f"{k} {v:.3f}" for k, v in got.items()))
            x = c.points()
        return form, x, f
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
