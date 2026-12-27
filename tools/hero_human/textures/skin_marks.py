"""Wrinkles, freckles, age spots and the pattern of pigment, drawn in millimetres on the surface of the head.

`skin_structure.py` uses these for the relief and the colour of a skin, and for the pictures behind the creator's wrinkle and freckle sliders.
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


def beside(p: xp.ndarray, points: np.ndarray) -> tuple[xp.ndarray, xp.ndarray]:
    """How far each texel lies outside of a line that runs down the face, and the place along the line from 0 to 1. Inside is below 0.

    The nearest point of the line would jump where the line bends, and leave a scar on the cheek. So each texel takes the mean of the
    line's points, and near points count far more than others. The line goes on straight for 8 mm at both ends, and the place there is
    0 or 1.
    """
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
    even = np.arange(0, long[-1], 0.7)
    line = np.stack([np.interp(even, long, points[:, k]) for k in range(2)], 1)
    ways = np.gradient(line, axis=0)
    ways /= np.linalg.norm(ways, axis=1, keepdims=True)
    more = np.arange(0.7, 8.0, 0.7)[:, None]
    line = np.concatenate([line[0] - more[::-1] * ways[0], line, line[-1] + more * ways[-1]])
    places = np.r_[-more[::-1, 0], even, even[-1] + more[:, 0]] / even[-1]
    ways = np.pad(ways, ((len(more), len(more)), (0, 0)), mode="edge")
    out, place = xp.empty(len(p), "f4"), xp.empty(len(p), "f4")
    flat = lambda a: up(a.astype("f4"))[None]  # noqa: E731
    px, py, wx, wy, t = flat(line[:, 0]), flat(line[:, 1]), flat(ways[:, 0]), flat(ways[:, 1]), flat(places)
    for i in range(0, len(p), 200_000):
        dx, dy = np.abs(p[i : i + 200_000, :1]) - px, p[i : i + 200_000, 1:2] - py
        near = np.exp(-np.sqrt(dx * dx + dy * dy) / 1.5)
        total = np.maximum(near.sum(1), 1e-30)
        # The line runs down the face, so its outer side is on the right of its way.
        out[i : i + 200_000] = (near * (dy * wx - dx * wy)).sum(1) / total
        place[i : i + 200_000] = np.clip((near * t).sum(1) / total, 0, 1)
    return out, place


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


FURROW = 6.6  # millimetres between two furrows of a forehead
EYES = 0.14  # millimetres that the lines beside the eyes are deep


def rolls(d: xp.ndarray, gap: float, wide: xp.ndarray | float) -> xp.ndarray:
    """How deep the skin lies from 0 to 1 at distance `d` from a crease. The skin between two creases is a roll, and halfway it is 0 deep."""
    return 1 - np.sin(np.pi * np.clip(np.sqrt(d * d + 0.10 * wide * wide) / gap, 0, 0.5)) ** 0.85


def bent(noise, p: xp.ndarray, size: float, k: int) -> xp.ndarray:
    """Noise without corners. The plain noise is straight between two of its points, and a long furrow would show each bend."""
    return 0.24 * sum(noise(p + row(s * size, 0, 0), size, k) for s in (-0.5, -0.25, 0.0, 0.25, 0.5))


def smooth(noise, p: xp.ndarray, size: float, k: int) -> xp.ndarray:
    """Noise that has no corner in any direction. A corner in the way of a fold would show as an edge across the cheek."""
    out = xp.empty(len(p), "f4")
    # In pieces, because a whole face would need too much memory.
    for i in range(0, len(p), 1_000_000):
        at = p[i : i + 1_000_000] / size + 17.3 * k
        low = np.floor(at)
        at -= low
        out[i : i + 1_000_000] = noise((low + at * at * (3 - 2 * at) - 17.3 * k) * size, size, k)
    return out


def crows_feet(skin, noise, seed: int) -> xp.ndarray:
    """A mask from 0 to 1 of the fine lines beside and below the eyes."""
    rng, p, at = np.random.default_rng(seed + 100), skin.p, places(skin)
    x, y, front = np.abs(p[:, 0]), p[:, 1], c.smoothstep(20, 60, p[:, 2])
    # Other lines took these numbers once. Without this, the lines beside the eyes of every skin would change.
    rng.uniform(size=1024)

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
    return np.clip(fan + 0.65 * bag, 0, 1)


def forehead_folds(p: xp.ndarray, at: dict, share: dict, same) -> tuple[xp.ndarray, xp.ndarray]:
    """How many millimetres each texel lies above the first furrow of the forehead, and how much the forehead folds there.

    `same` is the noise that all skins share. So a moving face deepens the furrows that it has at rest.
    """
    x, y = np.sqrt(p[:, 0] ** 2 + 64) - 8, p[:, 1]
    bend = 2.2 * bent(same, p, 34.0, 0) + 1.2 * bent(same, p, 13.0, 1) + 0.25 * bent(same, p, 5.0, 2)
    rise = y - at["brow"] - 3.2 * np.sin(np.pi * np.clip(x, 0, 60) / 78) ** 2 + bend + 2.0
    return rise, share["forehead_region"] * (1 - c.smoothstep(36, 60, x + 3 * same(p, 14.0, 2))) * c.smoothstep(at["brow"] + 6, at["brow"] + 18, y)


def frown_folds(p: xp.ndarray, at: dict, same, wide: float = 0.9):
    """The height of the two upright folds between the brows, from -1 to about 0.2. They differ, and they are uneven."""
    x, out = np.abs(p[:, 0]), xp.zeros(len(p), "f4")
    for side, (middle, low, high, deep, lean) in enumerate(((7.4, 8.0, 11.0, 1.0, 0.17), (9.0, 7.5, 9.0, 0.9, 0.10))):
        own = (p[:, 0] > 0) == bool(side)
        up_from = p[:, 1] - at["brow"] - 1.0
        d = x - middle - lean * up_from - 0.016 * up_from * np.abs(up_from) - 1.3 * smooth(same, p, 11.0, 3) - 0.4 * smooth(same, p, 4.0, 1)
        tall = np.exp(-(np.abs(up_from / np.where(up_from > 0, high, low)) ** 2.0)) * np.clip(0.9 + 0.3 * smooth(same, p, 6.0, 5), 0.6, 1.2)
        w = wide * np.clip(1 + 0.4 * smooth(same, p, 7.0, 1), 0.6, 1.6)
        out += own * tall * (0.17 * np.exp(-(((np.abs(d) - 4.6) / 2.6) ** 2)) - deep * (0.22 * np.exp(-((d / w) ** 2)) + 0.78 * np.exp(-((np.abs(d) / 2.6) ** 1.3))))
    return out


def wrinkles(skin, noise, same, share: dict, seed: int) -> dict[str, xp.ndarray]:
    """The heights in millimetres of the wrinkles of the forehead with the folds between the brows, of the eyes, and around the mouth.

    Wrinkles are folds of the skin and not lines on it. So the skin between two furrows swells, and the cheek hangs over the lip.
    """
    rng, p, at = np.random.default_rng(seed + 300), skin.p, places(skin)
    x, y, front = np.abs(p[:, 0]), p[:, 1], c.smoothstep(20, 60, p[:, 2])

    # The skin between two furrows is a roll, and two rolls meet in a crease.
    # Each furrow has its own depth, length and middle. Halfway between two furrows the height is 0.
    def furrows(rise, gap, deep, crease, wide, reach, uneven):
        phase = rise / gap
        k = np.round(phase)
        n = k.astype("i4") % 64
        d = np.abs(phase - k) * gap
        each = up(rng.uniform(0.35, 1.0, 64))[n]
        middle, half = up(rng.uniform(-16, 16, 64))[n], up(rng.uniform(*reach, 64))[n]
        ends = np.exp(-(np.abs((p[:, 0] - middle) / half) ** 2.6))
        along = np.clip(0.78 + uneven * noise(p * row(1, 0.3, 1) + (k * 13.7)[:, None], 13.0, 5), 0.0, 1.3)
        w = wide * np.clip(1 + 0.45 * noise(p + (k * 7.1)[:, None], 9.0, 4), 0.55, 1.7)
        return -each * ends * along * (deep * rolls(d, gap, w) + crease * np.exp(-((d / w) ** 2)))

    rise, field = forehead_folds(p, at, share, same)
    # Real foreheads have a furrow about every 6 mm. Some are deep and long, and finer ones lie between them.
    forehead = field * furrows(rise, FURROW, 1.35, 0.20, 0.95, (26, 60), 0.45)
    forehead += field * furrows(rise + 1.8 * noise(p, 9.0, 3), 2.9, 0.09, 0.05, 0.42, (8, 22), 0.95)
    forehead += 1.15 * front * frown_folds(p, at, same)

    # From the nose to beside the mouth the cheek hangs over the lip. So the fold is a step and not a line.
    def step(line, wander, high, soft, reach, deep, wide, ways, blunt=0.0):
        d, t = beside(p + wander * xp.stack([smooth(noise, p, 9.0, k) for k in range(3)], 1), line)
        over = np.maximum(d, 0)
        # The fold begins as a round dent beside the nose, turns into a step further down, and runs out softly.
        soft = soft * (1 + blunt * (1 - c.smoothstep(0.0, 0.45, t)) + 0.9 * c.smoothstep(0.45, 0.9, t))
        hang = high * (1 - np.exp(-((over / soft) ** 1.7))) * np.exp(-((over / reach) ** 2))
        w = wide * np.clip(1 + 0.35 * smooth(noise, p, 6.0, 4), 0.5, 1.6) * (1 + 0.8 * c.smoothstep(0.45, 0.9, t))
        return front * ways(t) * (hang - deep * np.exp(-((np.minimum(d, 0) / (3.0 * w)) ** 2)) * np.exp(-((over / (1.4 * w)) ** 2)))

    mouth = at["mouth"]
    around = step(smile_fold(at), 0.9, 2.5, 4.2, 15.0, 0.50, 1.05, lambda t: c.smoothstep(0.0, 0.28, t) * (1 - c.smoothstep(0.42, 0.92, t)), 0.8)
    down = curve([[mouth[0] + 1.5, mouth[1] - 2], [mouth[0] + 4, mouth[1] - 9], [mouth[0] + 4.5, mouth[1] - 20]])
    around += step(down, 0.9, 1.1, 4.2, 10.0, 0.40, 1.0, lambda t: c.smoothstep(0.0, 0.25, t) * (1 - c.smoothstep(0.4, 1.0, t)))

    # A second, softer fold hangs beside the first one.
    wing = at["wing"]
    outer = curve([[wing[0] + 17, wing[1] - 8], [mouth[0] + 15, mouth[1] + 9], [mouth[0] + 18, mouth[1] - 4], [mouth[0] + 15, mouth[1] - 17]])
    around += step(outer, 1.6, 0.9, 4.6, 11.0, 0.12, 1.3, lambda t: c.smoothstep(0.1, 0.5, t) * (1 - c.smoothstep(0.6, 1.0, t)))

    # Fine upright lines above the lips. They begin at the lip, and few of them are long.
    above = y - at["lip_top"]
    ray = p[:, 0] * (1 + 0.010 * above) + 0.9 * noise(p, 6.0, 1)
    k = np.round(ray / 2.9)
    n = k.astype("i4") % 64
    long = up(rng.uniform(1.5, 8.0, 64))[n]
    d = (ray / 2.9 - k) * 2.9 + up(rng.uniform(-0.7, 0.7, 64))[n]
    fine = up(rng.uniform(0.15, 1.0, 64))[n] * np.exp(-((d / 0.55) ** 2)) * (1 - c.smoothstep(0.3, 1.0, above / long))
    around -= 0.16 * fine * share["upper_lip_region"] * c.smoothstep(-4, 0.5, above) * front
    return {"wrinkles_forehead": forehead, "wrinkles_eyes": -EYES * crows_feet(skin, noise, seed), "wrinkles_mouth": around}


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
