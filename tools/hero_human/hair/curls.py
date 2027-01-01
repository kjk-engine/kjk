"""Paints tightly curled hair for the afros: a closed layer, tufts, and single curly hairs.

The pictures have the same layout rules as `strands.py`. Columns from 0.80 on hold the loose hairs, which the engine blends softly.
All lengths are in millimetres.
"""
from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np
from PIL import Image

from mesh import c, unit

SIZE = 4096
FINE = 2  # The painter works at twice the size of the picture.
GUTTER = 5

# Each card: the first and last column, the first and last row from the bottom, its width and height in mm, and how it is painted.
CARDS: dict[str, tuple] = {"carpet": (0, 3264, 2064, 4096, 0, 0, {})}
for _k in range(16):
    _x, _y = 4 + 408 * (_k % 8), 1036 + 512 * (_k // 8)
    CARDS[f"tuft{_k}"] = (_x, _x + 404, _y, _y + 508, 20, 25, dict(locks=(7, 6, 8, 5, 6, 5, 7, 4)[_k % 8], hairs=34, seed=20 + _k))
for _k in range(8):
    CARDS[f"short{_k}"] = (4 + 408 * _k, 408 + 408 * _k, 520, 1030, 14, 17.5, dict(locks=(6, 5, 6, 4, 6, 5, 4, 5)[_k], hairs=15, seed=40 + _k, tight=.75))
for _k in range(4):
    CARDS[f"frizz{_k}"] = (3284 + 202 * _k, 3484 + 202 * _k, 2064, 4090, 7, 34, dict(singles=(3, 4, 6, 8)[_k], seed=60 + _k, width=.19))
for _k in range(4):
    CARDS[f"edge{_k}"] = (3284 + 202 * _k, 3484 + 202 * _k, 1036, 2056, 7, 17, dict(singles=(6, 8, 9, 11)[_k], seed=70 + _k, tight=.75, width=.17))


def place(name: str, u, t):
    """The texture coordinates of a card. `u` runs across it and `t` from the root to the tip, both from 0 to 1."""
    a, b, lo, hi, *_ = CARDS[name]
    u = (a + 2 + np.clip(u, 0, 1) * (b - a - 4)) / SIZE
    v = (lo + 2 + np.clip(t, 0, 1) * (hi - lo - 4)) / SIZE
    return np.stack(np.broadcast_arrays(u, v), -1)


def coil(rng, base, way, long, radius, turns, points, start=0.0):
    """The middle line of a curl that winds around the line from `base` along `way`. Gives places, the height above the card and the part of the length."""
    t = np.linspace(0, 1, points)
    side = np.array([way[1], -way[0]])
    sway = sum(rng.normal() / (k + 1) * np.sin(np.pi * (k + 1) * t + rng.uniform(0, 6.3)) for k in range(3)) * long * .035
    angle = 2 * np.pi * (turns * (t + .05 * np.sin(5 * t + rng.uniform(0, 6)))) + start
    r = radius * (.45 + .55 * c.smoothstep(0, .25, t)) * (1 - .25 * t)
    p = base + way * (long * t)[:, None] + side * (sway + r * np.cos(angle))[:, None] + way * (.62 * r * np.sin(angle))[:, None]
    return p, r * np.sin(angle + .5), t


def held(x, wide):
    """Moves places near the edges of a card inwards, so that no hair is cut off."""
    k = x / wide - .5
    return wide * (.5 + np.sign(k) * np.minimum(abs(k), .33 + .14 * np.tanh(np.maximum(abs(k) - .33, 0) / .14)))


def lock(rng, base, way, long, radius, turns, hairs, points=64, deep=0.0, tone=1.0):
    """Many hairs that wind together as one curl."""
    start = rng.uniform(0, 6.3)
    state = rng.bit_generator.state
    out = []
    number = rng.uniform(.15, .85)
    for _ in range(hairs):
        keep = np.random.default_rng()
        keep.bit_generator.state = state  # All hairs of a curl follow the same line.
        far = rng.normal(0, .34)
        p, z, t = coil(keep, base + rng.normal(0, .22 * radius, 2), way, long * rng.uniform(.82, 1.05), radius * (1 + far * .55), turns * (1 + rng.normal(0, .012)), points, start + rng.normal(0, .22))
        out.append(dict(p=p + rng.normal(0, .12) * radius, z=z + deep + rng.normal(0, .15), t=t, width=rng.uniform(.085, .12), tone=tone * rng.uniform(.80, 1.18) * (.52 + .62 * c.smoothstep(-1.0, 1.0, z / radius)), number=np.clip(number + rng.normal(0, .12), 0, 1)))
    return out


def paint(hairs, width, height, wide, tall, single=False):
    """Draws the hairs from the deepest to the highest. Gives 10 numbers for each place of the picture, like `strands.draw`."""
    w, h = width * FINE, height * FINE
    sx, sy = w / wide, h / tall
    segments, level = [], []
    for q in hairs:
        p, z, t = q["p"], q["z"], q["t"]
        a, b = p[:-1], p[1:]
        m = len(a)
        row = np.concatenate([a, b, np.stack([(z[:-1] + z[1:]) / 2, (t[:-1] + t[1:]) / 2, np.full(m, q["width"]), np.broadcast_to(q["tone"], (m + 1,))[:-1] if np.ndim(q["tone"]) else np.full(m, q["tone"]), np.full(m, q["number"])], 1)], 1)
        segments.append(row)
        level.append((z[:-1] + z[1:]) / 2)
    s = np.concatenate(segments)
    s = s[np.argsort(np.concatenate(level), kind="stable")]
    ends = s[:, :4] * [sx, sy, sx, sy]
    seen = np.zeros((h, w), np.int32)
    fixed = np.round(ends * 16).astype(np.int32)
    thick = np.maximum(1, np.round(s[:, 6] * (1 - .75 * c.smoothstep(.7, 1, s[:, 5])) * sx)).astype(int)
    for i in range(len(s)):
        x0, y0, x1, y1 = fixed[i].tolist()
        cv2.line(seen, (x0, y0), (x1, y1), i + 1, int(thick[i]), cv2.LINE_8, 4)
    cut = GUTTER * FINE
    seen[:cut] = seen[-cut:] = 0
    seen[:, :cut] = seen[:, -cut:] = 0
    got = seen > 0
    k = np.maximum(seen - 1, 0)
    yy, xx = np.mgrid[:h, :w].astype(np.float32)
    e = ends.astype(np.float32)[k]
    d = e[..., 2:] - e[..., :2]
    far = np.maximum(np.linalg.norm(d, axis=-1), 1e-3)
    across = ((xx - e[..., 0]) * d[..., 1] - (yy - e[..., 1]) * d[..., 0]) / far / np.maximum(thick[k] * .5, .7)
    across = np.clip(across, -1, 1)
    q = s.astype(np.float32)[k]
    z = np.where(got, q[..., 4], -9)
    # Hairs that lie deeper than the curls around them get less light.
    near = int(1.1 * sx) | 1
    top = cv2.GaussianBlur(cv2.dilate(z, np.ones((near, near), np.uint8)), (0, 0), 1.0 * sx)
    opened = np.ones_like(z) if single else np.exp(-np.maximum(top - z - .5, 0) / 1.7)
    tone = q[..., 7] * (1 - .3 * across**2)
    if not single:
        tone = tone * (.62 + .38 * opened)
    warm = np.sin(q[..., 8] * 40)
    colour = np.stack([tone, tone * (.812 - .015 * warm), tone * (.688 - .02 * warm)], -1) * 104
    way = d / far[..., None] * [wide / width / (tall / height), 1]
    way /= np.maximum(np.linalg.norm(way, axis=-1, keepdims=True), 1e-6)
    data = np.dstack([colour, got * 255.0, 128 + 20 * np.sin(q[..., 8] * 70), q[..., 8] * 255, 30 + 225 * opened, 255 * (.2 + .8 * q[..., 5]), 127.5 + 127.5 * way[..., 0], 127.5 - 127.5 * way[..., 1]]).astype(np.float32)
    weight = got.astype(np.float32)[..., None]
    size = (width, height)
    cover = cv2.resize(weight, size, interpolation=cv2.INTER_AREA)
    out = np.concatenate([cv2.resize(data[..., j : j + 4] * weight, size, interpolation=cv2.INTER_AREA).reshape(height, width, -1) for j in (0, 4, 8)], -1) / np.maximum(cover, 1e-4)[..., None]
    out[..., 3] = cover * 255
    gap = out[..., 3] < 1
    if gap.any():
        _, labels = cv2.distanceTransformWithLabels(gap.astype("uint8"), cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL)
        alpha = out[..., 3].copy()
        out[gap] = out[~gap][labels[gap] - 1]
        out[..., 3] = np.where(gap, 0, alpha)
    return out


def card(name: str) -> np.ndarray:
    a, b, lo, hi, wide, tall, o = CARDS[name]
    if name == "carpet":
        return carpet(b - a, hi - lo)
    rng = np.random.default_rng(o["seed"])
    tight = o.get("tight", 1.0)
    hairs = []
    if "singles" in o:
        for _ in range(o["singles"]):
            base = np.array([wide * rng.uniform(.25, .75), rng.uniform(0, .10) * tall])
            way = unit(np.array([rng.normal(0, .22), 1.0]))
            long = tall * rng.uniform(.35, .9)
            r = rng.uniform(.6, 1.5) * tight
            p, z, t = coil(rng, base, way, long, r, long / rng.uniform(4.5, 8) / tight, 90, rng.uniform(0, 6.3))
            p[:, 0] = held(p[:, 0], wide)
            hairs.append(dict(p=p, z=z, t=t, width=o.get("width", .15), tone=rng.uniform(.85, 1.2), number=rng.uniform(.2, .8)))
        return paint(hairs, b - a, hi - lo, wide, tall, single=True)
    n = o["locks"]
    for j in range(n):
        x = (j + .5 + rng.uniform(-.35, .35)) / n
        r = rng.uniform(1.3, 2.3) * tight
        # The curls start close together and spread out to their ends.
        base = np.array([wide * (.5 + .62 * (x - .5)), 0.0])
        way = unit(np.array([(x - .5) * .55 + rng.normal(0, .10), 1.0]))
        long = tall * (rng.uniform(.62, .93) - .35 * abs(x - .5) ** 1.2)
        deep = rng.uniform(-1.5, 1.5)
        hairs += lock(rng, base, way, long, r, long / rng.uniform(5.0, 7.5) / tight, o["hairs"], points=max(48, int(long * 4 / tight)), deep=deep, tone=.93 + .06 * deep)
        # A few hairs leave their curl.
        for _ in range(4):
            p, z, t = coil(rng, base, unit(way + rng.normal(0, .16, 2)), long * rng.uniform(.8, 1.06), r * rng.uniform(.8, 1.7), long / rng.uniform(4, 8) / tight, 90, rng.uniform(0, 6.3))
            hairs.append(dict(p=p, z=z + deep, t=t, width=.10, tone=rng.uniform(.85, 1.2), number=rng.uniform(.2, .8)))
    for q in hairs:
        q["p"][:, 0] = held(q["p"][:, 0], wide)
    return paint(hairs, b - a, hi - lo, wide, tall)


def carpet(width: int, height: int) -> np.ndarray:
    """The closed layer: curls that lie in all directions over dark hair."""
    # One small piece is painted and repeated. Its curls run over its edges, so no seam shows.
    piece, long = 544, 34.0
    rng = np.random.default_rng(3)
    hairs = []
    for _ in range(330):
        angle = rng.uniform(0, 2 * np.pi)
        base = rng.uniform(0, long, 2)
        for q in lock(rng, base, np.array([np.cos(angle), np.sin(angle)]), rng.uniform(7, 14), rng.uniform(.9, 1.7), rng.uniform(1.4, 2.6), 9, points=40, deep=rng.uniform(-2, 2), tone=.9):
            middle = q["p"].mean(0)
            for dx in (-long, 0, long):
                for dy in (-long, 0, long):
                    if abs(middle[0] + dx - long / 2) < long / 2 + 9 and abs(middle[1] + dy - long / 2) < long / 2 + 9:
                        hairs.append(dict(q, p=q["p"] + [dx + GUTTER * long / piece, dy + GUTTER * long / piece]))
    more = piece + 2 * GUTTER
    out = paint(hairs, more, more, long * more / piece, long * more / piece)[GUTTER:-GUTTER, GUTTER:-GUTTER]
    cover = out[..., 3:4] / 255
    out = out * cover + np.array([46, 37, 31, 255, 140, 90, 40, 60, 127.5, 0], np.float32) * (1 - cover)
    out[..., 3] = 255
    return np.tile(out, (height // piece + 1, width // piece + 1, 1))[:height, :width]


def make(folder: Path) -> None:
    """Writes `hair.png`, `hair_rm.png` and `hair_n.png`."""
    from concurrent.futures import ThreadPoolExecutor

    sheet = np.zeros((SIZE, SIZE, 10), np.float32)
    sheet[..., :3], sheet[..., 4:] = (70, 57, 48), (128, 128, 200, 128, 127.5, 0)
    with ThreadPoolExecutor(5) as pool:
        for (a, b, lo, hi, *_), out in zip(CARDS.values(), pool.map(card, CARDS)):
            sheet[lo:hi, a:b] = out
    # The mean colour is that of the old picture, so that the hair colours of Studio stay right.
    known = sheet[..., 3:4]
    mean = (sheet[..., :3] * known).sum((0, 1)) / known.sum()
    sheet[..., :3] *= np.array([86.5, 71.4, 61.0]) / mean
    out = np.clip(sheet[::-1] + .5, 0, 255).astype(np.uint8)
    for name, k in (("hair", [0, 1, 2, 3]), ("hair_rm", [4, 5, 6, 7])):
        Image.fromarray(out[..., k]).save(folder / f"{name}.png", compress_level=1)
    flat = np.full((SIZE, SIZE), 128, np.uint8)
    Image.fromarray(np.dstack([out[..., 8], out[..., 9], flat])).save(folder / "hair_n.png", compress_level=1)


if __name__ == "__main__":
    import sys

    make(Path(sys.argv[1]))
