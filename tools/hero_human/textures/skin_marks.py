"""Wrinkles, freckles, age spots and the pattern of pigment, drawn in millimetres on the surface of the head.

`skin_structure.py` uses these for the relief and the colour of a skin, and for the masks behind the creator's wrinkle and freckle sliders.
All functions take a `Skin` and a `Noise` and return one number for each texel.
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import expressions as ex  # noqa: E402
from gpu import row, up, xp  # noqa: E402


def places(skin) -> dict:
    """The points of the face that wrinkles follow, in millimetres. All are on the side where x is positive."""
    g, v = skin.g, skin.v.astype(np.float32)
    ring = v[ex.lid_ring("l")]
    on = lambda n: v[g.group(n) & g.group("skin_exterior")]  # noqa: E731
    nose, lips = on("nose_region"), np.concatenate([on("upper_lip"), on("lower_lip")])
    low = nose[nose[:, 1] < nose[:, 1].min() + 22]
    brow = np.concatenate([on("left_brow_region")])
    return {"inner": ring[ring[:, 0].argmin()], "outer": ring[ring[:, 0].argmax()], "ring": ring, "wing": low[low[:, 0].argmax()],
            "mouth": lips[lips[:, 0].argmax()], "brow": float(brow[:, 1].mean()), "lip_top": float(on("upper_lip")[:, 1].max()),
            "lip_low": float(on("lower_lip")[:, 1].min()), "nose_low": float(nose[:, 1].min())}


def lines(phase: xp.ndarray, gap: xp.ndarray | float, width: float, rng, noise, p: xp.ndarray, rough: float = 0.9) -> xp.ndarray:
    """Lines where `phase` is a whole number. `gap` is how many millimetres one step of the phase is. Each line breaks off here and there."""
    k = np.round(phase)
    d = np.abs(phase - k) * gap
    each = up(rng.uniform(0.35, 1.15, 512))[k.astype("i4") % 512]
    along = np.clip(0.75 + rough * noise(p * row(1, 0.35, 1) + (k * 13.7)[:, None], 11.0, 5), 0, 1.4)
    # The skin between two lines swells a little, so a line has a sharp middle and soft sides.
    return each * along * (0.72 * np.exp(-((d / width) ** 2)) + 0.28 * np.exp(-((d / (2.6 * width)) ** 2)))


def near_line(p: xp.ndarray, points: np.ndarray) -> tuple[xp.ndarray, xp.ndarray]:
    """The distance to a line through `points` in the front view, and the place along the line from 0 to 1. Both sides of the face count."""
    x, y = np.abs(p[:, 0]), p[:, 1]
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
    best, at = xp.full(len(p), 1e9, "f4"), xp.zeros(len(p), "f4")
    for k in range(len(points) - 1):
        (ax, ay), (wx, wy) = points[k].tolist(), (points[k + 1] - points[k]).tolist()
        t = np.clip(((x - ax) * wx + (y - ay) * wy) / (wx * wx + wy * wy), 0, 1)
        d = np.hypot(x - ax - t * wx, y - ay - t * wy)
        closer = d < best
        best = np.where(closer, d, best)
        at = np.where(closer, (float(long[k]) + t * float(long[k + 1] - long[k])) / float(long[-1]), at)
    return best, at


def curve(points: list, steps: int = 24) -> np.ndarray:
    """A smooth curve through a few points."""
    from scipy.interpolate import CubicSpline

    a = np.asarray(points, np.float64)
    t = np.r_[0, np.cumsum(np.linalg.norm(np.diff(a, axis=0), axis=1))]
    return CubicSpline(t, a)(np.linspace(0, t[-1], steps))


def smile_fold(at: dict) -> np.ndarray:
    """The fold from the nose to beside the mouth, on the skin at rest.

    It lies where the scans of smiling people have their valley. The valley was traced on the woman's and the man's smile, and its places
    beside the nose and the mouth agree within 1 mm on both.
    """
    wing, mouth = at["wing"][:2], at["mouth"][:2]
    return curve([wing + [-2.0, -4.5], wing + [1.9, -11.3], mouth + [0.6, 14.6], mouth + [4.4, 9.2], mouth + [8.4, 3.0], mouth + [10.0, -4.0], mouth + [8.8, -13.0]])


def wrinkles(skin, noise, share: dict, seed: int) -> dict[str, xp.ndarray]:
    """Three masks from 0 to 1: the forehead with the lines between the brows, the eyes, and the mouth."""
    rng, p, at = np.random.default_rng(seed + 100), skin.p, places(skin)
    x, y, front = np.abs(p[:, 0]), p[:, 1], c.smoothstep(20, 60, p[:, 2])

    # Lines across the forehead rise over each brow and sink in the middle.
    rise = y - 3.0 * np.sin(np.pi * np.clip(x, 0, 60) / 78) ** 2 + 1.1 * noise(p, 26.0, 0) + 0.25 * noise(p, 6.0, 1)
    field = share["forehead_region"] * (1 - c.smoothstep(38, 60, x + 3 * noise(p, 14.0, 2))) * c.smoothstep(at["brow"] + 9, at["brow"] + 17, y)
    top = lines(rise / 7.4, 7.4, 0.62, rng, noise, p) + 0.35 * lines(rise / 3.1 + 0.4, 3.1, 0.36, rng, noise, p, 1.3)
    frown = xp.zeros(len(p), "f4")
    for side, (middle, tall) in enumerate(((7.4, 8.5), (8.6, 7.0))):
        own = (p[:, 0] > 0) == bool(side)
        d = np.abs(x - middle - 0.13 * (y - at["brow"]) - 0.7 * noise(p, 7.0, 3))
        frown += own * np.exp(-((d / 0.75) ** 2)) * np.exp(-(((y - at["brow"] - 2) / tall) ** 2))
    forehead = np.clip(top * field + 0.8 * frown, 0, 1)

    # Lines run out from the outer corner of the eye like a fan, and in soft arcs below the lid.
    dx, dy = np.hypot(x - at["outer"][0], np.minimum(p[:, 2] - at["outer"][2], 0)) * np.sign(x - at["outer"][0]), y - at["outer"][1]
    r, turn = np.hypot(dx, dy), np.arctan2(dy, dx)
    fan = lines((turn + 0.10 * noise(p, 12.0, 4) + 0.010 * r) / 0.27, 0.27 * np.maximum(r, 3), 0.42, rng, noise, p, 0.7)
    fan *= c.smoothstep(3.0, 8.0, r) * (1 - c.smoothstep(13 + 5 * noise(p, 9.0, 5), 27.0, r)) * (1 - c.smoothstep(0.75, 1.05, np.abs(turn + 0.12)))
    ring = at["ring"]
    low = ring[ring[:, 1] < np.interp(ring[:, 0], [at["inner"][0], at["outer"][0]], [at["inner"][1], at["outer"][1]])]
    low = low[np.argsort(low[:, 0])]
    below = (xp.interp(x, up(low[:, 0]), up(low[:, 1])) - y).astype("f4")
    ends = c.smoothstep(at["inner"][0] - 3, at["inner"][0] + 6, x) * (1 - c.smoothstep(at["outer"][0] - 2, at["outer"][0] + 7, x)) * front
    bag = lines((below + 0.10 * np.abs(x - 34) + 0.7 * noise(p, 9.0, 0)) / 3.3, 3.3, 0.40, rng, noise, p) * ends * c.smoothstep(3.0, 5.0, below) * (1 - c.smoothstep(8.0, 14.0, below))
    eyes = np.clip(fan + 0.65 * bag, 0, 1)

    # The fold from the nose to beside the mouth, the line from the corner down, and fine upright lines above the lips.
    mouth = at["mouth"]
    fold = smile_fold(at)
    d, t = near_line(p + 0.6 * xp.stack([noise(p, 8.0, k) for k in range(3)], 1), fold)
    side = (0.55 * np.exp(-((d / 0.8) ** 2)) + 0.45 * np.exp(-((d / 2.6) ** 2))) * c.smoothstep(0.0, 0.18, t) * (1 - 0.95 * c.smoothstep(0.55, 1.0, t))
    d, t = near_line(p + 0.5 * xp.stack([noise(p, 7.0, k + 2) for k in range(3)], 1), curve([[mouth[0] + 1.5, mouth[1] - 2], [mouth[0] + 4, mouth[1] - 9], [mouth[0] + 4.5, mouth[1] - 18]]))
    down = 0.6 * (0.5 * np.exp(-((d / 0.7) ** 2)) + 0.5 * np.exp(-((d / 2.0) ** 2))) * c.smoothstep(0.0, 0.2, t) * (1 - c.smoothstep(0.35, 1.0, t))
    over = share["upper_lip_region"] * c.smoothstep(at["lip_top"] - 5, at["lip_top"] + 1, y) * (1 - c.smoothstep(at["lip_top"] + 3, at["lip_top"] + 9, y))
    fine = lines((p[:, 0] * (1 + 0.012 * (y - at["lip_top"])) + 0.5 * noise(p, 5.0, 1)) / 2.7, 2.7, 0.34, rng, noise, p, 1.3) * over
    chin = near_line(p, curve([[0, at["lip_low"] - 5.0], [9, at["lip_low"] - 5.6], [18, at["lip_low"] - 9.0]]))[0]
    crease = 0.35 * np.exp(-((chin / 1.9) ** 2))
    around = np.clip((side + down + 0.40 * fine + crease) * front, 0, 1)
    return {"wrinkles_forehead": forehead, "wrinkles_eyes": eyes, "wrinkles_mouth": around}


def spots(skin, noise, gap: float, sizes: tuple[float, float], some: float, rng, spread, nearest, sharp: float = 2.6) -> xp.ndarray:
    """Round spots of uneven strength and size, with a wavy outline. With a low `sharp`, their edges are soft."""
    at = spread(skin, lambda x: np.full(len(x), gap, np.float32), rng)
    bend = xp.stack([noise(skin.p, 1.6 * sizes[1], k) for k in range(3)], 1) * 0.35 * sizes[1]
    d, i = nearest(at, skin.p + bend, 1)
    d, i = d[:, 0], i[:, 0]
    strong = up(np.clip(rng.gamma(1.4, 0.40, len(at)), 0, 1.5) * (rng.random(len(at)) < some))
    wide = up(rng.uniform(*sizes, len(at)))
    return strong[i] * np.exp(-((d / wide[i]) ** sharp))


# Freckles: distance in mm, smallest and largest radius in mm, share of the places that have one, and strength.
FRECKLES = ((1.6, (0.28, 0.55), 0.60, 0.34), (2.8, (0.45, 0.85), 0.50, 0.44), (6.0, (0.70, 1.20), 0.35, 0.50))


def freckles(skin, noise, seed: int, spread, nearest) -> xp.ndarray:
    """Freckles. Most of them are tiny and faint, and only a few are large and dark. They lie in loose groups."""
    rng = np.random.default_rng(seed + 200)
    out = xp.zeros(len(skin.p), "f4")
    for gap, sizes, some, strong in FRECKLES:
        out = np.maximum(out, strong * spots(skin, noise, gap, sizes, some, rng, spread, nearest, 1.7))
    return out * np.clip(0.75 + 0.55 * noise(skin.p, 8.0, 2) + 0.35 * noise(skin.p, 3.5, 4), 0.1, 1.5)


def tiny(skin, noise, seed: int) -> tuple[xp.ndarray, xp.ndarray]:
    """The few small marks that every face has: faint red points, and one to three small moles. Both run from 0 to 1."""
    rng = np.random.default_rng(seed + 300)
    p, at = skin.p, places(skin)
    out = []
    for count, sizes, strong in ((rng.integers(5, 10), (0.35, 0.80), (0.3, 1.0)), (rng.integers(1, 4), (0.30, 0.55), (0.5, 1.0))):
        # The marks lie on the front of the face, away from the eyes and the lips.
        t = rng.choice(len(skin.area), 400, p=skin.area / skin.area.sum())
        x = skin.corners[t].mean(1)
        eye = 0.5 * (at["inner"] + at["outer"])
        far = np.minimum(np.hypot((np.abs(x[:, 0]) - eye[0]) / 1.6, x[:, 1] - eye[1]) / 13, np.hypot(x[:, 0] / 1.8, x[:, 1] - at["mouth"][1]) / 16)
        x = x[(x[:, 2] > 25) & (far > 1) & (x[:, 1] > at["lip_low"] - 35) & (x[:, 1] < at["brow"] + 45)][:count]
        one = xp.zeros(len(p), "f4")
        for k, q in enumerate(x):
            r, much = float(rng.uniform(*sizes)), float(rng.uniform(*strong))
            near = xp.nonzero(np.abs(p - row(*q)).max(1) < 4 * r)[0]
            d = xp.linalg.norm(p[near] - row(*q) + 0.25 * r * noise(p[near], r, k % 6)[:, None], axis=1)
            one[near] = np.maximum(one[near], much * np.exp(-((d / r) ** 2)))
        out.append(one)
    return out[0], out[1]


def pigment(skin, noise, share: dict) -> xp.ndarray:
    """Where a dark skin is darker (above 0) or lighter (below 0) than its own average."""
    p, at = skin.p, places(skin)
    x, y = np.abs(p[:, 0]), p[:, 1]
    blob = lambda px, py, w, h: np.exp(-(((x - px) / w) ** 2) - ((y - py) / h) ** 2) * (p[:, 2] > 40)  # noqa: E731
    eye = 0.5 * (at["inner"] + at["outer"])
    out = 0.85 * blob(eye[0], eye[1] + 1, 23, 15) + 0.50 * blob(at["inner"][0] - 2, eye[1] - 4, 9, 13)
    out += 0.45 * blob(0, at["mouth"][1], at["mouth"][0] + 9, 17) - 0.25 * blob(0, at["nose_low"] - 1, 7, 7)
    out += 0.30 * share["temple"] + 0.25 * share["parotid"] + 0.30 * share["forehead_region"] * c.smoothstep(30, 60, x)
    out -= 0.50 * blob(eye[0] + 9, eye[1] - 25, 19, 13) + 0.40 * blob(0, at["wing"][1] + 14, 7, 24) + 0.35 * blob(0, at["brow"] + 26, 24, 17)
    out -= 0.35 * blob(0, at["lip_low"] - 16, 13, 9)
    return out + 0.16 * noise(p, 16.0, 2) + 0.10 * noise(p, 6.0, 3)
