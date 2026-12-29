"""Unrolls the trunk, the arms, the legs and the feet of an outfit into flat pictures with a measuring grid.

    python charts.py k1 pmbhm m pmbh01

Every plate, strap and seam of an outfit is drawn as an outline on these charts. A place on a chart has two numbers.
The first one is the angle around the limb in degrees: 0 is the front, 90 the side away from the body, 180 the back and
-90 the side toward the body. The second one goes along the limb from 0 to 100. Both numbers mean nearly the same place on
the man and on the woman.

    trunk     0 is the crotch and 100 the base of the neck; the angle 90 is the left side of the character
    upperarm  0 is the shoulder joint and 100 the elbow
    forearm   0 is the elbow and 100 the wrist
    thigh     0 is the hip joint and 100 the knee
    shin      0 is the knee and 100 the ankle
    foot      0 is the heel and 100 the tip of the toes; the angle 0 is the top and 180 the sole

    boot      the foot around an upright line; 0 is the toes, 90 the outer side, 180 the heel; the second number is the height in centimetres

Three charts are plain views without perspective, because an unrolled limb is hard to read there. Their numbers are
centimetres on a body with an upper arm of 25 cm.

    shoulder  seen from the side and 35 degrees above. The first number goes to the front and the second one up. 0, 0 is the shoulder joint.
    top       seen from above. The first number goes to the character's left and the second one to the front. 0, 0 is the neck.
    hand      the back of the hand. The first number goes to the thumb and the second one to the finger tips. 0, 0 is the wrist.
"""
from __future__ import annotations

import sys

import numpy as np

import fine
import onto_body
import originals
from common import BUILD, core, say

LIMBS = ("trunk", "upperarm", "forearm", "thigh", "shin", "foot")
# The bones that carry each part. A chart reaches a little over its ends, so that a plate can cover a joint. The names with `hlp_` are helper
# bones of the newer bodies, which carry most of the skin of an arm. The originals have none, so only an outfit without an original needs them.
BONES = {"trunk": ("pelvis", "torso", "torsoupr", "collar", "neck", "head", "breast", "rootdummy", "cutscenedummy"),
         "upperarm": ("bicep", "hlp_shoulder", "hlp_upper", "hlp_meshu"), "forearm": ("forearm", "hlp_elbow", "hlp_fore", "hlp_meshf"),
         "thigh": ("thigh", "hlp_hip"), "shin": ("shin", "hlp_knee"), "foot": ("foot",)}
HAND = "hand", "fngr", "thumb", "hlp_wrist", "hlp_finger", "hlp_meshh"
REACH = {"boot": (-1, 14), "trunk": (-12, 165), "upperarm": (-55, 118), "forearm": (-22, 116), "thigh": (-35, 115), "shin": (-22, 112), "foot": (-12, 108)}


ROUND = 1.75         # A point further from the middle of a limb than this many times its radius belongs to another limb.
VIEW = {"shoulder": 19, "top": 26, "hand": 24}          # the plain views, and how far they reach


class Chart:
    """One unrolled part. `u` and `t` are the places of all points of the surface, `on` tells which points belong to it."""

    def __init__(self, limb: str, sign: int, u, t, on, radius: float, length: float, own=None, depth=None, place=None) -> None:
        self.own, self.depth, self.place = own, depth, place         # `place` finds the chart numbers of any points
        self.limb, self.sign, self.u, self.t, self.on, self.radius, self.length = limb, sign, u, t, on, radius, length

    def metres(self, u, t):
        """Chart places in metres, good enough for distances of some centimetres."""
        if self.limb in VIEW:
            return np.stack([np.asarray(u) * self.length, np.asarray(t) * self.length], -1)
        return np.stack([np.radians(u) * self.radius, np.asarray(t) / 100 * self.length], -1)

    @property
    def low(self):
        """The lowest and the highest numbers of the chart."""
        r = VIEW.get(self.limb)
        if r:
            return (0 if self.limb == "top" else -r, -r if self.limb != "hand" else -8), (r, r)
        return (0 if self.limb == "trunk" else -180, REACH[self.limb][0]), (180, REACH[self.limb][1])


def parts_of(s: fine.Surface, side: str) -> np.ndarray:
    """The limb that carries each point: an index into LIMBS, with 10 more for the right side, or -1 for the hands."""
    share = np.zeros((len(s.v), len(LIMBS) * 2))
    hand = np.zeros(len(s.v))
    for k, name in enumerate(s.bones):
        b = name.lower()
        if any(x in b for x in HAND):
            hand += s.w[:, k]
            continue
        for i, limb in enumerate(LIMBS):
            if any(x in b for x in BONES[limb]) and not (limb == "trunk" and ("forearm" in b)):
                share[:, i + (len(LIMBS) if i and b.startswith("r") else 0)] += s.w[:, k]
                break
    best = share.argmax(1)
    return np.where(hand > share.max(1), -1, best)


def frame(limb: str, joints: dict, side: str) -> tuple:
    """The start and the end of a limb of the left side, and the direction that counts as its front."""
    j = {k: np.asarray(v, float) for k, v in joints.items()}
    if limb == "trunk":
        low = onto_body.skin(side).crotch
        neck = j["neck"]
        return np.array([0, low, 0.0]), np.array([0, neck[1], 0.0]), np.array([0, 0, 1.0])
    ends = {"upperarm": ("upperarm_l", "forearm_l"), "forearm": ("forearm_l", "hand_l"), "thigh": ("thigh_l", "shin_l"), "shin": ("shin_l", "foot_l")}
    if limb in ends:
        a, b = (j[k] for k in ends[limb])
        return a, b, np.array([0, 0, 1.0])
    a, b = j["foot_l"], j["toe_l"]
    way = core.unit((b - a) * [1, 0, 1])
    v = onto_body.skin(side).v
    foot = v[(v[:, 0] > 0) & (v[:, 1] < 0.09)]
    along = foot @ way
    middle = np.array([a[0], 0.045, a[2]]) - way * (a @ way)
    return middle + way * along.min(), middle + way * along.max(), np.array([0, 1.0, 0])


def make(s: fine.Surface, side: str) -> dict:
    """All charts of a surface: (limb, 1 for left or -1 for right) -> Chart. The trunk has only one."""
    from register import our_joints

    from common import GENDER

    joints = our_joints(GENDER[side])
    part = parts_of(s, side)
    out = {}
    for i, limb in enumerate(LIMBS):
        a, b, front = frame(limb, joints, side)
        for sign in (1,) if limb == "trunk" else (1, -1):
            v = s.v * [sign, 1, 1]
            way = core.unit(b - a)
            long = np.linalg.norm(b - a)
            t = (v - a) @ way / long * 100
            own = part == i + (len(LIMBS) if sign < 0 else 0)
            lo, hi = REACH[limb]
            on = (t > lo) & (t < hi)
            if limb != "trunk":
                on &= v[:, 0] > 0
            # Points of the next limb belong to the chart too where they lie close, so that a plate can reach over a joint.
            next_to = {"trunk": (1, 3), "upperarm": (0, 2), "forearm": (1, -1), "thigh": (0, 4), "shin": (3, 5), "foot": (4,)}[limb]
            near = np.isin(part % len(LIMBS), [k for k in next_to if k >= 0]) & (part >= 0) | (part < 0) & (-1 in next_to)
            on &= own | near
            f = core.unit(front - way * (front @ way))
            out_side = np.cross(way, f)
            if out_side[0] < 0 or limb in ("upperarm", "forearm") and out_side @ np.array([1, 1.2, 0]) < 0:
                out_side = -out_side
            if limb in ("upperarm", "forearm"):
                # The arms point away from the body, so their outer side looks up and away.
                out_side = out_side if out_side[1] > 0 else -out_side
            # The middle of the limb wanders from section to section. The angle is measured around that middle.
            mid = np.zeros((0, 2))
            grid = np.linspace(lo, hi, 60)
            x, y = (v - a) @ out_side, (v - a) @ f
            rows = []
            for g in grid:
                k = own & (np.abs(t - np.clip(g, 2, 98)) < 5)
                if k.sum() < 12:
                    rows.append([np.nan, np.nan]); continue
                rows.append([(x[k].min() + x[k].max()) / 2, (y[k].min() + y[k].max()) / 2])
            mid = np.array(rows)
            ok = np.isfinite(mid[:, 0])
            mid = np.stack([np.interp(grid, grid[ok], mid[ok, q]) for q in (0, 1)], 1)
            for _ in range(6):
                mid[1:-1] = 0.25 * mid[:-2] + 0.5 * mid[1:-1] + 0.25 * mid[2:]
            if limb == "trunk":
                mid[:, 0] = 0
            dx, dy = x - np.interp(t, grid, mid[:, 0]), y - np.interp(t, grid, mid[:, 1])
            u = np.degrees(np.arctan2(dx, dy))
            r = float(np.median(np.hypot(dx, dy)[own & (t > 10) & (t < 90)]))
            # Points of the next limb only count where they lie close to this one.
            other = np.nonzero(on & ~own)[0]
            if len(other):
                gap = core.B.cKDTree(v[own]).query(v[other])[0]
                on[other] = (gap < (0.012 if limb == "trunk" else 0.09)) & (np.hypot(dx, dy)[other] < ROUND * r)

            def place(p, a=a, way=way, long=long, out_side=out_side, f=f, grid=grid, mid=mid, sign=sign):
                q = p * [sign, 1, 1] - a
                h = q @ way / long * 100
                return np.degrees(np.arctan2(q @ out_side - np.interp(h, grid, mid[:, 0]), q @ f - np.interp(h, grid, mid[:, 1]))), h

            out[limb, sign] = Chart(limb, sign, u, t, on, r, long, own, place=place)
    return out


def boots(s: fine.Surface, side: str) -> dict:
    """The feet, unrolled around an upright line through the middle of the foot. The second number is the height in centimetres."""
    part = parts_of(s, side)
    skin = onto_body.skin(side)
    foot = skin.v[(skin.v[:, 0] > 0) & (skin.v[:, 1] < 0.05)]
    out = {}
    lo, hi = foot.min(0), foot.max(0)
    a = np.array([(lo[0] + hi[0]) / 2, 0, (lo[2] + hi[2]) / 2])
    for sign in (1, -1):
        v = s.v * [sign, 1, 1]
        place = lambda p, sign=sign: (np.degrees(np.arctan2(p[:, 0] * sign - a[0], p[:, 2] - a[2])), p[:, 1] * 100)  # noqa: E731
        u, t = place(s.v)
        own = np.isin(part % len(LIMBS), (4, 5)) & (part >= 0) & (v[:, 0] > 0)
        out["boot", sign] = Chart("boot", sign, u, t, own & (t < 16), 0.085, 1.0, own, place=place)
    return out


def views(s: fine.Surface, side: str, n=None) -> dict:
    """The charts that are plain views."""
    from register import our_joints

    from common import GENDER

    j = our_joints(GENDER[side])
    n = core.normals(s.v, s.f) if n is None else n
    size = np.linalg.norm(j["forearm_l"] - j["upperarm_l"]) / 0.25 / 100
    arm = core.unit(j["forearm_l"] - j["upperarm_l"])
    part = parts_of(s, side)
    out = {}
    for limb in VIEW:
        for sign in (1,) if limb == "top" else (1, -1):
            v, m = s.v * [sign, 1, 1], n * [sign, 1, 1]
            if limb == "shoulder":
                eye = np.array([np.cos(np.radians(35)), np.sin(np.radians(35)), 0])
                a, x, y = j["upperarm_l"], np.array([0, 0, 1.0]), np.array([-eye[1], eye[0], 0])
                # The view goes through the whole body, and only the part around the shoulder joint belongs to the chart.
                more = (v[:, 0] > 0.05) & (np.linalg.norm(v - a, axis=1) < 0.19)
            elif limb == "top":
                eye, a, x, y = np.array([0, 1.0, 0]), j["neck"], np.array([1.0, 0, 0]), np.array([0, 0, 1.0])
                more = v[:, 1] > a[1] - 0.16
            else:
                y = core.unit(j["middle1_l"] - j["hand_l"])
                x = j["index1_l"] - j["pinky1_l"]
                x = core.unit(x - y * (x @ y))
                eye = np.cross(y, x)
                eye = eye if eye[1] > 0 else -eye
                a, more = j["hand_l"], part < 0
            q = v - a
            u, t = q @ x / size, q @ y / size
            r = VIEW[limb]
            own = (part >= 0) if limb == "top" else (v[:, 0] > 0)
            out[limb, sign] = Chart(limb, sign, u, t, own & more & (np.abs(u) < r + 2) & (np.abs(t) < r + 2) & (m @ eye > (-0.35 if limb == "shoulder" else 0.02)), size, size, own, q @ eye,
                                     lambda p, a=a, x=x, y=y, sign=sign: ((p * [sign, 1, 1] - a) @ x / size, (p * [sign, 1, 1] - a) @ y / size))
    return out


def every(s: fine.Surface, side: str) -> dict:
    return {**make(s, side), **boots(s, side), **views(s, side)}


def picture(s: fine.Surface, colour: np.ndarray, ch: Chart, height: int = 1100, draw=None) -> np.ndarray:
    """The chart as a picture with its grid. `draw` gets a function that turns chart places into pixels, and the drawing tool."""
    from PIL import Image, ImageDraw, ImageFont

    from render import Mesh, renderer

    (left, lo), (right, hi) = ch.low
    hi = 126 if ch.limb == "trunk" else hi
    plain = ch.limb in VIEW
    f = s.f[(ch.on & (ch.own if ch.limb == "trunk" else True))[s.f].all(1)]
    f = f if plain else f[np.ptp(ch.u[f], axis=1) < 90]
    p = np.c_[ch.metres(ch.u, ch.t), 0 * ch.t if not plain else ch.depth]
    flip = 1 if ch.limb == "trunk" or plain else -1
    p[:, 1] *= flip
    edge = 1 if plain else 4
    (x0, y0), (x1, y1) = ch.metres(left - edge, lo), ch.metres(right + edge, hi)
    if flip < 0:
        y0, y1 = -y1, -y0
    wide, high = x1 - x0, y1 - y0
    k = height / high
    size = (int(wide * k), height)
    a = renderer().look([Mesh(p, f, colour=colour[:, :3], plain=True)], 0, 0, ((x0 + x1) / 2, (y0 + y1) / 2, 0), wide, size)
    im = Image.fromarray(a)
    d = ImageDraw.Draw(im, "RGBA")

    def at(u, t):
        q = ch.metres(np.asarray(u, float), np.asarray(t, float))
        return (q[..., 0] - x0) * k, height - (flip * q[..., 1] - y0) * k

    font = ImageFont.truetype("arialbd.ttf", 15)
    step = 2 if plain else 10
    for u in range(int(np.ceil(left / step) * step), right + 1, step):
        (x, ya), (_, yb) = at(u, lo), at(u, hi)
        d.line([(x, ya), (x, yb)], fill=(255, 255, 0, 150 if u % (5 * step if plain else 30) == 0 else 60), width=1)
        for y in (min(ya, yb) + 9, max(ya, yb) - 9):
            d.text((x, y), str(u), fill=(255, 255, 0), font=font, anchor="mm", stroke_width=2, stroke_fill=(0, 0, 0))
    step = 2 if plain else 5
    for t in range(int(np.ceil(lo / step) * step), hi + 1, step):
        (xa, y), (xb, _) = at(left, t), at(right, t)
        d.line([(xa, y), (xb, y)], fill=(0, 255, 255, 150 if t % 10 == 0 else 60), width=1)
        for x in (xa + 14, xb - 14, (xa + xb) / 2):
            d.text((x, y), str(t), fill=(0, 255, 255), font=font, anchor="mm", stroke_width=2, stroke_fill=(0, 0, 0))
    if draw:
        draw(at, d)
    return np.asarray(im)


def main() -> None:
    from PIL import Image

    game, name, side, tex = sys.argv[1:5]
    s = fine.load(game, name, side)
    colour = fine.at_points(s, originals.picture(game, tex))
    folder = BUILD / f"{game}_{name}" / "charts"
    folder.mkdir(parents=True, exist_ok=True)
    for (limb, sign), ch in every(s, side).items():
        if sign > 0:
            a = picture(s, colour, ch, 1700 if limb == "trunk" else 1100)
            Image.fromarray(a).save(folder / f"{limb}.png")
            say(limb, a.shape, f"middle radius {100 * ch.radius:.1f} cm, length {100 * ch.length:.1f} cm")


if __name__ == "__main__":
    main()
