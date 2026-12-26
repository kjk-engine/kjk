"""Gives the knees of the female body a kneecap, and works out the fine relief for the skin's normal map.

The knee of the MHR mesh has one soft lump, about 95 mm high, where the kneecap belongs. This step keeps the place and
the overall form of the knee and draws the parts that anatomy plates show at the front of a straight knee:
the kneecap as a rounded shield with its tip down, the tendon from the tip down to the bump on the shin, the two pads
of fat beside the tendon, the hollows on both sides of the kneecap, and the lower ends of the two thigh muscles.

All of it is one height field around the leg. `u` is the way around the leg from the middle of the front, positive to the
outer side. `v` is the height above the knee joint. Both are in mm. The mesh that the game draws has points about 19 mm
apart here, so it can only carry the soft part of the field. The rest goes into the normal map.
"""
from __future__ import annotations

import numpy as np
from scipy.interpolate import CloughTocher2DInterpolator
from scipy.ndimage import gaussian_filter1d, map_coordinates

US, VS = np.arange(-120.0, 121.0), np.arange(-150.0, 201.0)
ROUND = 50.0  # mm around the leg for one radian
WHOLE, GONE = ((-55.0, 125.0), 62.0), ((-85.0, 160.0), 92.0)  # the step works fully inside the first (v, |u|) and not outside the second
STRONG = 1.25  # how strong the new parts are
KEEP = 0.75  # how much of the old soft relief stays under the new parts


def ss(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


def blur(a, v, u):
    return gaussian_filter1d(gaussian_filter1d(a, v, 0, mode="nearest"), u, 1, mode="nearest")


def _inside(points) -> np.ndarray:
    """1 inside a closed outline and 0 outside, on the grid. The outline runs smoothly through `points` (u, v)."""
    from PIL import Image, ImageDraw
    from scipy.interpolate import splev, splprep

    p = np.array([*points, points[0]], float)
    curve = np.stack(splev(np.linspace(0, 1, 200), splprep(p.T, s=0, per=True)[0]), 1)
    big = Image.new("L", (len(US) * 4, len(VS) * 4))
    ImageDraw.Draw(big).polygon([(4 * (u - US[0]) + 2, 4 * (v - VS[0]) + 2) for u, v in curve], fill=255)
    return np.asarray(big.resize((len(US), len(VS)), Image.BOX)) / 255.0


def drawing() -> np.ndarray:
    """The new parts, in mm of height."""
    U, W = np.meshgrid(US, VS)

    def spot(u, v, su, sv, lean=0.0):
        a, b = U - u, W - v
        c, s = np.cos(np.radians(lean)), np.sin(np.radians(lean))
        return np.exp(-0.5 * (((a * c + b * s) / su) ** 2 + ((b * c - a * s) / sv) ** 2))

    cap = _inside([(-11, 64), (0, 67), (11, 64), (22, 55), (25, 42), (20, 25), (9, 10), (0, 5), (-9, 10), (-20, 25), (-25, 42), (-22, 55)])
    low = ss((62 - W) / 26)  # the upper edge is soft, because the tendon of the thigh runs over it
    out = 3.0 * (low * blur(cap, 3.6, 3.6) + (1 - low) * blur(cap, 8, 5)) + 1.2 * spot(0, 38, 13, 16)
    out += 1.7 * np.exp(-0.5 * (U / 13.0) ** 2) * ss((W - 52) / 18) * ss((158 - W) / 80)  # the tendon above the kneecap
    out += 1.6 * np.exp(-0.5 * (U / 7.5) ** 2) * ss((18 - W) / 16) * ss((W + 62) / 30)  # the tendon below it
    out += 1.7 * spot(1, -45, 11, 13)  # the bump on the shin
    out += 1.7 * spot(-17, 1, 8.5, 9, -20) + 1.5 * spot(17, 3, 8.5, 9, 20)  # the pads of fat
    out -= 1.1 * spot(-34, 26, 8.5, 17, 10) + 1.8 * spot(34, 34, 7, 18, -10)  # the hollows beside the kneecap; a deeper inner one looks like a pit when the knee bends
    out -= 0.7 * spot(-22, -24, 12, 13) + 0.7 * spot(22, -22, 12, 13)
    inner = _inside([(-30, 68), (-20, 82), (-20, 105), (-30, 140), (-46, 140), (-56, 105), (-50, 80), (-40, 69)])
    outer = _inside([(32, 98), (22, 112), (22, 140), (36, 165), (54, 150), (56, 120), (46, 100)])
    return STRONG * (out + 2.4 * blur(inner, 12, 10) * ss((165 - W) / 60) + 1.5 * blur(outer, 11, 11))


class Knee:
    """The height field of one leg. `side` is 1 for the character's left leg and -1 for the right leg."""

    def __init__(s, V, joint, side):
        s.side, s.joint = side, np.asarray(joint, float) * 1000
        P = V * 1000
        P = P[(P[:, 0] * side > 5) & (np.abs(P[:, 1] - s.joint[1]) < 240)]
        ys = np.arange(-140, 161, 10)
        mid = []
        for y in ys:
            q = P[np.abs(P[:, 1] - s.joint[1] - y) < 8]
            mid.append([(q[:, k].min() + q[:, k].max()) / 2 for k in (0, 2)])
        s.x, s.z = (np.polyfit(ys, m, 1) for m in np.array(mid).T)
        u, v, r = s.place(P / 1000)
        turns = [(np.c_[u + k * 2 * np.pi * ROUND, v], r) for k in (-1, 0, 1)]
        U, W = np.meshgrid(US, VS)
        s.old = CloughTocher2DInterpolator(np.concatenate([t[0] for t in turns]), np.concatenate([t[1] for t in turns]))(U, W)
        soft = blur(s.old, 28, 28)
        (a, b), c = WHOLE
        (d, e), f = GONE
        s.much = ss((W - d) / (a - d)) * ss((e - W) / (e - b)) * ss((f - np.abs(U)) / (f - c))
        want = soft + KEEP * blur(s.old - soft, 6, 6) + drawing()
        s.step = s.much * (want - s.old)
        s.new = s.old + s.step
        s.coarse = blur(s.step, 5, 5)  # what a mesh with points 19 mm apart can follow

    def place(s, P):
        P = P * 1000
        v = P[:, 1] - s.joint[1]
        x, z = (P[:, 0] - np.polyval(s.x, v)) * s.side, P[:, 2] - np.polyval(s.z, v)
        return np.arctan2(x, z) * ROUND, v, np.hypot(x, z)

    def sample(s, field, u, v):
        return map_coordinates(field, [v - VS[0], u - US[0]], order=1, mode="nearest")

    def points(s, u, v, r):
        a = u / ROUND
        return np.stack([np.polyval(s.x, v) + s.side * r * np.sin(a), v + s.joint[1], np.polyval(s.z, v) + r * np.cos(a)], -1) / 1000

    def move(s, P, field):
        """P with the points of this leg moved away from the middle of the leg by `field`."""
        out = P.copy()
        at = np.nonzero((P[:, 0] * s.side > 0.005) & (P[:, 1] * 1000 > s.joint[1] + VS[0]) & (P[:, 1] * 1000 < s.joint[1] + VS[-1]))[0]
        u, v, r = s.place(P[at])
        d = s.sample(field, u, v) * (np.abs(u) < US[-1])
        go = np.abs(d) > 1e-6
        out[at[go]] = s.points(u[go], v[go], r[go] + d[go])
        return out

    def slopes(s, field):
        """The direction the surface looks in, at every place of the grid."""
        U, W = np.meshgrid(US, VS)
        P = s.points(U, W, field)
        n = np.cross(np.gradient(P, axis=1), np.gradient(P, axis=0)) * s.side
        return n / np.linalg.norm(n, axis=-1, keepdims=True)


def unit(a):
    return a / np.maximum(np.linalg.norm(a, axis=-1, keepdims=True), 1e-12)


class Skin:
    """The texels of the body picture near the knees, with their place and their three directions on the game's mesh."""

    def __init__(s, V, N, F, uv, uvf, size, use):
        """`use` says which points belong to the knees. The green channel grows toward the lower edge of the picture."""
        import cv2

        F, T = F[use[F].any(1)], uv[uvf[use[F].any(1)]].astype(float)
        e1, e2 = V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]]
        d1, d2 = T[:, 1] - T[:, 0], T[:, 2] - T[:, 0]
        det = d1[:, 0] * d2[:, 1] - d1[:, 1] * d2[:, 0]
        det = np.where(np.abs(det) < 1e-14, 1e-14, det)[:, None]
        t, b = np.zeros_like(V), np.zeros_like(V)
        for k in range(3):
            np.add.at(t, F[:, k], (e1 * d2[:, 1:] - e2 * d1[:, 1:]) / det * np.abs(det))
            np.add.at(b, F[:, k], (e2 * d1[:, :1] - e1 * d2[:, :1]) / det * np.abs(det))
        xy = T * size - 0.5
        tri = np.full((size, size), -1, np.int32)
        for k, poly in enumerate(np.int32(np.rint(xy * 16))):
            cv2.fillConvexPoly(tri, poly, k, shift=4)
        s.at = np.nonzero(tri >= 0)
        k = tri[s.at]
        a, c = xy[k, 1] - xy[k, 0], xy[k, 2] - xy[k, 0]
        d = np.stack([s.at[1], s.at[0]], 1) - xy[k, 0]
        area = a[:, 0] * c[:, 1] - a[:, 1] * c[:, 0]
        p, q = (d[:, 0] * c[:, 1] - d[:, 1] * c[:, 0]) / area, (d[:, 1] * a[:, 0] - d[:, 0] * a[:, 1]) / area
        mix = lambda X: X[F[k, 0]] * (1 - p - q)[:, None] + X[F[k, 1]] * p[:, None] + X[F[k, 2]] * q[:, None]
        s.p, s.n = mix(V), unit(mix(N))
        t, b = mix(unit(t)), mix(unit(b))
        s.t = unit(t - (t * s.n).sum(1, keepdims=True) * s.n)
        s.b = unit(b - (b * s.n).sum(1, keepdims=True) * s.n - (b * s.t).sum(1, keepdims=True) * s.t)

    def tilt(s, n):
        """A direction on the body as the red and green of the normal map, from -1 to 1."""
        up = np.maximum((n * s.n).sum(1), 0.2)
        x, y = (n * s.t).sum(1) / up, (n * s.b).sum(1) / up
        z = 1 / np.sqrt(1 + x * x + y * y)
        return np.stack([x * z, y * z], 1)


def paint(picture, knees, old, new, F, uv, uvf):
    """The normal map with the relief of the new knees. `old` and `new` are the places and directions of the game's mesh.

    The map holds the difference between the fine shape and the game's mesh, and the grain of the skin. This changes the
    first part and keeps the second.
    """
    out = picture.copy()
    for knee in knees:
        d = old[0] * 1000 - knee.joint
        use = (d[:, 0] * knee.side > -150) & (old[0][:, 0] * knee.side > 0.005) & (np.abs(d[:, 1]) < 190)
        tilts = []
        for (V, N), field in ((old, knee.old), (new, knee.new)):
            skin = Skin(V, N, F, uv, uvf, len(picture), use)
            u, v, _ = knee.place(skin.p)
            n = unit(np.stack([knee.sample(c, u, v) for c in np.moveaxis(knee.slopes(field), -1, 0)], 1))
            tilts.append(skin.tilt(n) * (np.hypot(knee.sample(knee.much, u, v), 0) > 1e-4)[:, None])
        n = np.clip(out[skin.at][:, :2] / 127.5 - 1 + tilts[1] - tilts[0], -0.95, 0.95)
        z = np.sqrt(np.maximum(1 - (n**2).sum(1), 0.05))
        go = np.abs(tilts[1] - tilts[0]).max(1) > 0.002
        flat = np.c_[n, z] * 127.5 + 127.5 + 0.5
        at = (skin.at[0][go], skin.at[1][go])
        out[at[0], at[1], :3] = np.clip(flat[go], 0, 255).astype(np.uint8)
    return out
