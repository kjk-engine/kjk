"""Takes painted seams away that a look does not have, and draws the pattern of the original there in one piece.

    python redraw.py f_m             all looks of this garment that its file in `redrawn` names
    python redraw.py f_m k1_05       only this look

All looks of a garment share one mesh. The first look of an armor can have a chest of four pads, and other looks show one smooth plate there
with thin lines on it. `flush` takes the edges of the pads away. But the painter saw the pads in the picture below, painted dark grooves
between them, and let the lines of the pattern bend and break there.

This step runs after `overpaint.py back` and before `maps.py`. For each look the pattern of these plates comes from the original: its place, the
course of its lines, and its soft light and dark. The texture of the original is small, so its lines are drawn again: each line becomes even and
gets sharp borders. The fine detail of the surface, such as grain and scratches, comes from the painting, and so does the colour. No image
service is needed.

The pattern then goes onto the dots of the texture, into the file `detail_<look>.npz` that `overpaint.py` has made. It cannot go into the painted
picture. `overpaint.py` moves the lines of a picture to the edges of the pads and takes away what runs along them, and that would tear the new
lines there. The painted pictures stay as they are.

The file `redrawn/<garment>.json` says which plates belong together, and which points of the original lie on which points of ours. All points are
those of a front picture with 2048 dots, on the left half of the picture. The right half is its mirror image. With `"black": true` the lamps and
the thin lines of the painter stay, and they lie on one black plate. `"inside": [[598, 455], [745, 422], ...]` is an outline in the same picture, on
the left half too. Only the paint inside it is drawn again, for one part of a pattern that the painter did not see, such as the end of a flap.
With `"half": "left"` both sides get the left half of the original. It helps when the two halves of the original are not the same.

A painter can also draw no more than a thin frame along the edge of a raised plate that the look does not have. Then `"heal": ["back_panel"]`
names this plate, and the paint from both sides of its edge goes on over the edge. `plates` names it too, and the plates around it. Nothing of
the original is needed. `"wide": 14` is for a wider frame or a ragged edge: so many dots to both sides of the edge get new paint, and two different
colours still meet at the edge.

And a painter can give a plate another tint than the original has. `"hue": ["shoulder"]` gives the paint of these plates the hue of the original:
the bright places get the hue of its bright places there, and the dark ones that of its dark ones. The paint keeps its brightness. It is
for plates of one metal or one colour, because two paints of the same brightness would become one. With `"dark": 0.12` only the dark lines and
fields change: those that are darker than this share of the bright places. They also get as dark as in the original, and faint marks on them get
weaker. A painter often draws dark places in a grey or brown black.

`overpaint.py` also takes away what runs along the edge of a plate, because a painter draws a dark or a bright line there. A lamp that runs along
the edge of a strap then gets thin or goes away. When a look has no such strap, `"around": ["back_strap"]` names it: this step works only on the
strap and close to it, and the other plates keep their paint. `"view": "back_top"` is for plates on the back."""
from __future__ import annotations

import json
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

import maps
import materials
import overpaint
import parts as pt
from canvas import Dots, spread
from common import HERE, core, save, say
from render import camera

FRAME = 2048            # The pattern is drawn at this size.
VIEW = "front_top"      # The pattern is laid out in this picture.
RIM = 14                # So many dots from the border between two plates the painting shows a groove or a rounded edge.
OUTER = 10              # Over so many dots the new pattern fades into the painting at the outer edge of the plates.
FINE = 9.0              # Detail finer than this, in dots, comes from the painting, and everything broader from the original.
DEEPEST = 0.16          # Fine detail changes the brightness by this much at most, as a logarithm. More than that is a line of the painter.
WHITE = 0.22            # A painted line on a black plate is brighter than this share of white.
HUE = 0.5               # So much of the painter's hue counts beside that of the original.
ALONG = 10              # A line gets even over so many dots to both sides.
NARROW = 4.0            # How strongly a border becomes narrow.
DEEP = 0.02             # So far behind the surface of the picture, in metres, a dot can lie in a gap between two pads.
BRIGHTEST = 0.8         # As linear light. `lay` cuts each colour off a little above this.
MARK = "redrawn"        # The array in the file of the look with the numbers from before. It also tells `rebuild.py` that this step has run.
HEAL = 8                # So many dots to both sides of an edge get their paint from beyond.
UNDER = 0.001           # A dot that lies this far below a raised plate, in metres, is hidden by it.
TINTS = 24              # `hue` compares the plates in so many steps from dark to bright.
OWN = 0.04              # As a logarithm. So much of its own hue a dot keeps at most.
CALM = 0.5              # With `dark`, the brightness of dark paint differs only by this power from place to place.
AROUND = 24             # So many dots around a plate that `around` names this step works too.
LINE = 0.10, 0.22       # From which contrast on something in the original is a line with sharp borders, and from which on it is one for sure.


def file_of(name: str) -> Path:
    return HERE / "redrawn" / f"{name}.json"


def light(a: np.ndarray) -> np.ndarray:
    return (np.asarray(a, np.float32) / 255).clip(0, 1) ** 2.2


def grey(a: np.ndarray) -> np.ndarray:
    return a @ np.array([0.3, 0.55, 0.15], a.dtype)


def soft(a: np.ndarray, wide: float) -> np.ndarray:
    return cv2.GaussianBlur(a, (0, 0), wide)


def ramp(x, a: float, b: float):
    x = np.clip((x - a) / (b - a), 0, 1)
    return x * x * (3 - 2 * x)


def over_holes(a: np.ndarray, good: np.ndarray, wide: float) -> np.ndarray:
    """The picture with its holes filled from around them, and blurred. `good` tells how much each dot counts."""
    good = good.astype(np.float32)
    out, much = np.zeros_like(a), np.zeros(a.shape[:2], np.float32)
    for w in (wide, 2 * wide, 4 * wide, 8 * wide, 16 * wide):
        k = soft(good, w)
        part = np.clip(k / 0.15, 0, 1) * (1 - much)
        out += soft(a * good[..., None], w).reshape(a.shape) / np.maximum(k, 1e-4)[..., None] * part[..., None]
        much += part
    return out / np.maximum(much, 1e-4)[..., None]


class Picture:
    """What one painted picture shows at each dot: the plate, the place and the direction of the surface."""

    def __init__(self, at: Path, tile: tuple, across: int, high: int) -> None:
        with np.load(at / "dots.npz") as z:
            pos, nor, part, self.names = z["pos"].astype(float), z["nor"].astype(float), z["part"], [str(x) for x in z["names"]]
        self.m, self.eye = camera(*tile, across / high)
        eye = self.eye
        self.shape = high, across
        x, y, d = self.at(pos)
        on = (x > -4) & (x < across + 4) & (y > -4) & (y < high + 4) & (nor @ eye > 0.02)
        x, y, d, pos, nor, part = x[on], y[on], d[on], pos[on], nor[on], part[on]
        cell = (y // 6 + 1).astype(int) * (across // 6 + 3) + (x // 6 + 1).astype(int)
        near = np.full(cell.max() + 1, 9.0)
        np.minimum.at(near, cell, d)
        free = (d - near[cell]) * 4 < 0.006
        self.x, self.y, self.pos, self.nor, self.part = x[free], y[free], pos[free], nor[free], part[free]

    def at(self, pos: np.ndarray) -> tuple:
        q = pos @ self.m[:3, :3].T + self.m[:3, 3]
        return (q[:, 0] * 0.5 + 0.5) * self.shape[1], (0.5 - q[:, 1] * 0.5) * self.shape[0], q[:, 2]

    def box(self, plates: list, more: int) -> tuple:
        on = np.isin(self.part, plates)
        if not on.any():
            return None
        x, y = self.x[on], self.y[on]
        return max(int(y.min()) - more, 0), min(int(y.max()) + more, self.shape[0]), max(int(x.min()) - more, 0), min(int(x.max()) + more, self.shape[1])

    def read(self, box: tuple) -> tuple:
        """Part, place and direction for each dot of a box. A dot that nothing covers gets the part -9."""
        gy, gx = np.mgrid[box[0] : box[1], box[2] : box[3]] + 0.5
        near = (self.x > box[2] - 8) & (self.x < box[3] + 8) & (self.y > box[0] - 8) & (self.y < box[1] + 8)
        far, i = core.B.cKDTree(np.c_[self.x[near], self.y[near]]).query(np.c_[gx.ravel(), gy.ravel()], k=4)
        w = 1 / (far + 0.3) ** 2
        w /= w.sum(1, keepdims=True)
        mix = lambda a: np.einsum("nk,nkc->nc", w, a[near][i]).reshape(*gx.shape, 3)  # noqa: E731
        part = np.where(far[:, 0] < 8, self.part[near][i[:, 0]], -9).reshape(gx.shape)
        nor = mix(self.nor)
        return part, mix(self.pos), nor / np.linalg.norm(nor, axis=2, keepdims=True).clip(1e-6)


def bare(mesh, m: np.ndarray, size: int) -> tuple[np.ndarray, np.ndarray]:
    """The texture of a mesh as a camera sees it, without any light, and where there is something at all."""
    q = mesh.v.astype(float) @ m[:3, :3].T + m[:3, 3]
    p = np.c_[(q[:, 0] * 0.5 + 0.5) * size, (0.5 - q[:, 1] * 0.5) * size]
    back = -m[2, :3] / np.linalg.norm(m[2, :3])
    deep, uv = np.full((size, size), 9.0), np.zeros((size, size, 2), np.float32)
    for f in mesh.f[(mesh.n[mesh.f].mean(1) @ back) > 0]:
        a, b, c = p[f]
        area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        lo, hi = np.floor(p[f].min(0)).astype(int).clip(0, size), np.ceil(p[f].max(0)).astype(int).clip(0, size)
        if abs(area) < 1e-9 or (hi <= lo).any():
            continue
        y, x = np.mgrid[lo[1] : hi[1], lo[0] : hi[0]] + 0.5
        v = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / area
        w = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / area
        d = q[f[0], 2] * (1 - v - w) + q[f[1], 2] * v + q[f[2], 2] * w
        here = np.s_[lo[1] : hi[1], lo[0] : hi[0]]
        on = (v >= -1e-6) & (w >= -1e-6) & (v + w <= 1 + 1e-6) & (d < deep[here])
        deep[here][on] = d[on]
        uv[here][on] = (mesh.uv[f[0]] * (1 - v - w)[..., None] + mesh.uv[f[1]] * v[..., None] + mesh.uv[f[2]] * w[..., None])[on]
    t = mesh.texture
    x, y = uv[..., 0] % 1 * t.shape[1] - 0.5, (1 - uv[..., 1]) % 1 * t.shape[0] - 0.5          # Texture places count from the bottom.
    out = cv2.remap(t[..., :3], x.astype(np.float32), y.astype(np.float32), cv2.INTER_CUBIC, borderMode=cv2.BORDER_WRAP)
    return 255 * out.clip(0, 1), deep < 9


def spline(there: np.ndarray, here: np.ndarray, at: np.ndarray) -> np.ndarray:
    """A thin plate spline that takes the points `here` to the points `there`, for the places `at`."""
    def bend(a, b):
        r = ((a[:, None] - b[None]) ** 2).sum(2)
        return r * np.log(r + 1e-9)

    n, k = len(here), 1 / 500
    a = np.zeros((n + 3, n + 3))
    a[:n, :n], a[:n, n:], a[n:, :n] = bend(here * k, here * k) + 1e-4 * np.eye(n), np.c_[np.ones(n), here * k], np.c_[np.ones(n), here * k].T
    w = np.linalg.solve(a, np.r_[there, np.zeros((3, 2))])
    return np.concatenate([bend(x * k, here * k) @ w[:n] + np.c_[np.ones(len(x)), x * k] @ w[n:] for x in np.array_split(at, len(at) // 50000 + 1)])


def crisp(a: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """A picture whose lines and borders are drawn again, and where it has such lines. The small steps of an enlarged texture become even lines,
    because the colours are blurred along each line and not across it. Then each border gets narrow. What has no lines stays soft."""
    gy, gx = np.mgrid[: a.shape[0], : a.shape[1]].astype(np.float32)
    move = lambda x, dx, dy: cv2.remap(x, gx + dx, gy + dy, cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)  # noqa: E731
    calm = out = soft(a, 1.4)
    for _ in range(2):
        g = np.log(out + 0.02)
        dx, dy = cv2.Sobel(g, cv2.CV_32F, 1, 0), cv2.Sobel(g, cv2.CV_32F, 0, 1)
        xx, yy, xy = (soft(x.sum(2), 3.5) for x in (dx * dx, dy * dy, dx * dy))
        turn = 0.5 * np.arctan2(2 * xy, xx - yy) + np.pi / 2
        x, y = np.cos(turn), np.sin(turn)
        steps = range(-ALONG, ALONG + 1, 2)
        k = [float(np.exp(-0.5 * (s / (ALONG / 2)) ** 2)) for s in steps]
        out = sum(w / sum(k) * move(out, s * x, s * y) for s, w in zip(steps, k))
    for _ in range(3):
        g = np.log(out + 0.02)
        steep = soft(np.sqrt((cv2.Sobel(g, cv2.CV_32F, 1, 0) ** 2 + cv2.Sobel(g, cv2.CV_32F, 0, 1) ** 2).sum(2) / 3), 1.5)
        dx, dy = cv2.Sobel(steep, cv2.CV_32F, 1, 0), cv2.Sobel(steep, cv2.CV_32F, 0, 1)
        # Each dot takes its colour from a place that lies a little further away from the border.
        far = np.hypot(dx, dy)
        much = np.minimum(NARROW * far, 1.2) / np.maximum(far, 1e-6)
        out = move(out, -dx * much, -dy * much)
    # A line differs from the ground beside it, and a soft shadow does not.
    much = np.abs(np.log((soft(calm, 1.0) + 0.02) / (soft(calm, 6.0) + 0.02))).max(2)
    much = soft(cv2.dilate(much.astype(np.float32), np.ones((9, 9), np.uint8)), 3.0)
    return out, ramp(much, *LINE)


def grain(paint: np.ndarray, good: np.ndarray) -> np.ndarray:
    """The fine detail of the painting as a logarithm. Where the painter drew a groove or a line, the detail of a place close by goes on."""
    a = np.log(grey(paint) + 0.01)[..., None]
    fine = np.clip(a - over_holes(a, good, FINE), -DEEPEST, DEEPEST).astype(np.float32)[..., 0]
    out, much = fine * good, good.astype(np.float32)
    rng = np.random.default_rng(3)
    moves = sorted((tuple(x) for x in rng.integers(-90, 91, (160, 2))), key=lambda m: m[0] ** 2 + m[1] ** 2)
    for dx, dy in moves:
        if much.min() >= 1 or max(abs(dx), abs(dy)) < 12:
            continue
        m = np.float32([[1, 0, dx], [0, 1, dy]])
        size = good.shape[::-1]
        there = cv2.warpAffine(good.astype(np.float32), m, size)
        take = np.minimum(there, 1 - much)
        out += cv2.warpAffine(fine * good, m, size) * (take / np.maximum(there, 1e-4))
        much += take
    return out[..., None]


class Plates:
    """The plates of one picture: where they are, how far from a border between two of them, how far from their outer edge, and their light."""

    def __init__(self, at: Path, k: str, tile: int, names: set) -> None:
        tiles = overpaint.PLACES[k]
        wide = FRAME // len(tiles)
        self.seen = Picture(at, tiles[tile], wide, FRAME)
        ids = [i for i, n in enumerate(self.seen.names) if n in names or n[:-2] in names]
        box = self.box = self.seen.box(ids, 60)
        if box is None:
            return
        self.cut = np.s_[box[0] : box[1], box[2] + tile * wide : box[3] + tile * wide]
        part, self.pos, nor = self.seen.read(box)
        self.part, mine = part, np.isin(part, ids)
        self.every = cv2.morphologyEx(mine.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((13, 13), np.uint8))
        border = np.zeros(part.shape, np.uint8)
        border[:, 1:] |= (part[:, 1:] != part[:, :-1]).astype(np.uint8)
        border[1:] |= (part[1:] != part[:-1]).astype(np.uint8)
        self.inner = mine & (cv2.distanceTransform(1 - border, cv2.DIST_L2, 5) > RIM)
        self.share = ramp(cv2.distanceTransform(self.every, cv2.DIST_L2, 5), 2.0, 2.0 + OUTER) * self.every
        # Between two pads the plate goes on as if they were flat.
        flat = over_holes(nor.astype(np.float32), self.inner, 6.0)
        self.nor = np.where(self.inner[..., None], nor, flat / np.linalg.norm(flat, axis=2, keepdims=True).clip(1e-6)).astype(np.float32)
        self.white = overpaint.diffuse(overpaint.T(self.nor.reshape(-1, 3))).clamp_min(0.25).cpu().numpy().reshape(nor.shape)
        self.steep = overpaint.diffuse(overpaint.T(nor.reshape(-1, 3).astype(np.float32))).clamp_min(0.25).cpu().numpy().reshape(nor.shape)


def big(path: Path) -> np.ndarray:
    return np.array(Image.open(path).convert("RGB").resize((FRAME, FRAME), Image.LANCZOS))


def marks(a: np.ndarray) -> np.ndarray:
    """What a painter drew on a black plate: its lamps, which are clearly blue, and its thin white lines. A broad bright spot is a highlight, and a
    short one is a worn edge."""
    def long_ones(on: np.ndarray, least: int) -> np.ndarray:
        _, number, size, _ = cv2.connectedComponentsWithStats(cv2.morphologyEx(on.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((5, 5), np.uint8)))
        return np.r_[False, size[1:, [cv2.CC_STAT_WIDTH, cv2.CC_STAT_HEIGHT]].max(1) > least][number].astype(np.uint8)

    g = grey(a).astype(np.float32)
    thin = g - cv2.morphologyEx(g, cv2.MORPH_OPEN, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (19, 19)))
    lamps = long_ones((a[..., 2] - a[..., 0] > 0.05) & (a[..., 2] > 2 * a[..., 0]), 60)
    lines = long_ones((thin > WHITE) & (cv2.dilate(lamps, np.ones((41, 41), np.uint8)) == 0), 90)
    # A painter draws faint grey edges beside a lamp. They are part of the light on the pads and not of the lamp.
    blue = ramp(soft(a[..., 2] - a[..., 0], 0.7), 0.01, 0.05)
    lamps, lines = (soft(cv2.dilate(x, np.ones((7, 7), np.uint8)).astype(np.float32), 1.0) for x in (lamps, lines))
    return np.maximum(lamps * blue, lines)


def pattern(name: str, o: dict, look: dict, how: dict, c: Plates, paint: np.ndarray, good: np.ndarray) -> np.ndarray:
    """The original laid onto our plates, with the fine detail and the brightness of the painting."""
    theirs, _ = bare(overpaint.original(o, o["side"], look["texture"], look.get("game")), c.seen.m, FRAME)
    pairs, box = np.array(how["points"], float), c.box
    gy, gx = np.mgrid[box[0] : box[1], box[2] : box[3]] + 0.5
    other = gx > FRAME / 2
    to = spline(pairs[:, :2], pairs[:, 2:], np.c_[np.where(other, FRAME - gx, gx).ravel(), gy.ravel()]).reshape(*gx.shape, 2).astype(np.float32)
    if how.get("half") != "left":
        to[..., 0] = np.where(other, FRAME - to[..., 0], to[..., 0])
    laid = light(cv2.remap(theirs, to[..., 0] - 0.5, to[..., 1] - 0.5, cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE))
    sharp, line = crisp(laid)
    laid = soft(laid, 3.0) * (1 - line[..., None]) + sharp * line[..., None]
    if "inside" in how:
        # The place is too small to compare it with the painting. The painter has mixed the colours after the same original.
        say(f"    {look['name']}: the original is laid onto one part of the plates")
        return laid * np.exp(grain(paint, good))
    # The painting tells how bright the plates are. The hue lies between the original and the painting, because the plates beside them have the
    # painter's hue. A place where the painter has another pattern does not count.
    on = (good > 0.5) & (line < 0.5)
    ours, others = paint[on], laid[on]
    off = np.log((grey(ours) + 0.01) / (grey(others) + 0.01))
    near = np.abs(off - np.median(off)) < 0.7
    hue = np.log((ours[near].mean(0) + 0.02) / (others[near].mean(0) + 0.02))
    gain = grey(ours[near]).mean() / grey(others[near]).mean() * np.exp(HUE * (hue - hue.mean())).astype(np.float32)
    say(f"    {look['name']}: the original is laid onto the plates and gets {gain.mean():.2f} times as bright")
    new = laid * gain * np.exp(grain(paint, good))
    return new * np.minimum(1, BRIGHTEST / new.max(2, keepdims=True).clip(1e-6))          # A bright mark that gets too bright for one colour keeps its hue.


class Paint:
    """The painted numbers of a look on the dots of the texture, as `overpaint.lay_whole` reads them."""

    def __init__(self, name: str, look: dict, plates: set, exact: bool = False) -> None:
        self.exact = exact
        self.path = overpaint.detail_file(name, look)
        with np.load(self.path) as z:
            self.whole, self.sure, self.before = z["whole"].astype(np.float32), z["sure"].astype(np.float32), z[MARK] if MARK in z.files else None
        self.dots = Dots(name, 0, self.whole.shape[0])
        self.at = np.nonzero(self.dots.seen)
        self.part = self.dots.part.cpu().numpy()
        at = tuple(a[self.of(plates)] for a in self.at)
        if self.before is None:
            self.before = np.concatenate([self.whole[at], self.sure[at]], 1).astype(np.float16)
        self.whole[at], self.sure[at] = self.before[:, :-1], self.before[:, -1:]          # A second run begins with the same numbers as the first one.

    def of(self, plates: set) -> np.ndarray:
        """The numbers of the dots on these plates."""
        return np.nonzero(np.isin(self.part, [k for k, n in enumerate(self.dots.names) if n in plates or n[:-2] in plates]))[0]

    def read(self, i: np.ndarray) -> np.ndarray:
        """The painted colour of these dots."""
        w = self.whole[tuple(a[i] for a in self.at)]
        paint = w[:, 3:6] + w[:, 12:15]
        if not self.exact:
            return paint
        # The factor and the added light do not agree on every dark place. The maps then show the darker one, as `overpaint.lay_whole` does.
        by = w[:, 12:15] * np.exp(w[:, :3])
        return np.where(w[:, 3:6] > 0, np.maximum(by, paint), np.maximum(np.minimum(by, paint), 0.5 * by))

    def put(self, i: np.ndarray, new: np.ndarray, share: np.ndarray) -> None:
        """Another colour for these dots: a factor on the plain colour, and the added light. `share` tells how much of it each dot takes."""
        at, share = tuple(a[i] for a in self.at), share[:, None]
        under = self.whole[at][:, 12:15]
        paint = ((under + self.whole[at][:, 3:6]) * (1 - share) + new * share).clip(0, 0.85)
        mine = np.concatenate([np.log((paint + 0.006) / (under + 0.006)), paint - under, np.zeros((len(i), 6), np.float32), under], 1)          # as `overpaint.off`
        self.whole[at], self.sure[at] = np.where(share > 0, mine, self.whole[at]), np.maximum(self.sure[at], share)

    def save(self) -> None:
        whole, sure = (spread(a, self.dots.seen).astype(np.float16) for a in (self.whole, self.sure))
        save(self.path, True, whole=whole, sure=sure, **{MARK: self.before})


def tint(p: Paint, o: dict, look: dict, plates: list, dark: float | None = None) -> None:
    """Gives the paint of some plates the hue of the original. With `dark`, only places darker than this share of the bright ones get it."""
    mesh = overpaint.original(o, o["side"], look["texture"], look.get("game"))
    rng, tri = np.random.default_rng(1), mesh.v[mesh.f].astype(float)
    size = np.linalg.norm(np.cross(tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0]), axis=1)
    f = rng.choice(len(size), 200000, p=size / size.sum())
    w = rng.dirichlet(np.ones(3), len(f))[..., None]
    at, uv = (tri[f] * w).sum(1), (mesh.uv[mesh.f[f]] * w).sum(1)
    high, wide = mesh.texture.shape[:2]
    theirs = light(255 * mesh.texture[((1 - uv[:, 1]) % 1 * high).astype(int) % high, (uv[:, 0] % 1 * wide).astype(int) % wide, :3])
    near, hues = core.B.cKDTree(at), lambda a: np.log((a + 0.006) / (grey(a)[:, None] + 0.006))
    for n in plates:
        i = p.of({n})
        old, sure = p.read(i).clip(0.0005), p.sure[tuple(a[i] for a in p.at)][:, 0]
        far, k = near.query(p.dots.pos.cpu().numpy()[i[::20]])
        there = theirs[k[far < 0.03]]
        # How bright a place is, compared with the bright places of the same plate.
        level = lambda a, by: np.log(grey(a) / np.quantile(grey(by), 0.9) + 0.01)  # noqa: E731

        def usual(a: np.ndarray) -> np.ndarray:
            """The usual hue in the paint `a` for the brightness of each dot."""
            x = level(a, a)
            parts = np.array_split(np.argsort(x), TINTS)
            c = cv2.GaussianBlur(np.array([np.median(hues(a[j]), 0) for j in parts], np.float32), (1, 5), 0)
            return np.stack([np.interp(level(old, old[sure > 0.5]), [np.median(x[j]) for j in parts], c[:, k]) for k in range(3)], 1)

        goal, was = usual(there), usual(old[sure > 0.5])
        new = np.exp(goal + np.clip(hues(old) - was, -OWN, OWN))
        new *= (grey(old) / grey(new))[:, None]
        share = np.ones(len(i))
        if dark is not None:
            # The dark places also get as dark as in the original, and their faint marks get half as strong.
            much, deep = (g / np.quantile(g, 0.9) / dark for g in (grey(old), grey(there)))
            black, middle = np.median(grey(there)[deep < 1]), np.median(grey(old)[much < 1])
            new *= (black / middle * (grey(old) / middle) ** (CALM - 1))[:, None]
            share = ramp(-much, -1.3, -0.7)
        p.put(i, new.astype(np.float32), ((sure > 0) * share).astype(np.float32))
        say(f"    {look['name']}: {n} gets the hue of the original, {', '.join(f'{x:.2f}' for x in (new * share[:, None]).mean(0) / (old * share[:, None]).mean(0))} times as much red, green and blue")


def heal(p: Paint, look: dict, how: dict, c: Plates) -> None:
    """Lets the paint of the dots go on over the edges of some plates."""
    i, wide = p.of(set(how["plates"])), how.get("wide", HEAL)
    pos, nor = p.dots.pos.cpu().numpy()[i].astype(float), p.dots.nor.cpu().numpy()[i]
    paint = p.read(i)
    raised = np.isin(i, p.of(set(how["heal"])))
    (x, y, _), deep, box = c.seen.at(pos), pos @ c.seen.eye, c.box
    on = (nor @ c.seen.eye > 0.3) & (x > box[2]) & (x < box[3]) & (y > box[0]) & (y < box[1])
    # The plate goes on below a raised one, and the picture shows only the upper one.
    top = np.nonzero(on & raised)[0]
    far, k = core.B.cKDTree(np.c_[x[top], y[top]]).query(np.c_[x[on], y[on]], distance_upper_bound=3.0)
    under = np.isfinite(far)
    under[under] = deep[top[k[under]]] - deep[on][under] > UNDER
    on[on] = ~under
    gy, gx = np.mgrid[box[0] : box[1], box[2] : box[3]] + 0.5
    far, k = core.B.cKDTree(np.c_[x[on], y[on]]).query(np.c_[gx.ravel(), gy.ravel()], k=4)
    w = 1 / (far + 0.3) ** 2
    seen = np.einsum("nk,nkc->nc", w / w.sum(1, keepdims=True), paint[on][k]).reshape(*gx.shape, 3).astype(np.float32)

    these = cv2.medianBlur(raised[on][k[:, 0]].reshape(gx.shape).astype(np.uint8), 5)
    # How far a dot lies from the edge: more than 0 on the raised plate, and less than 0 around it.
    far = cv2.distanceTransform(these, cv2.DIST_L2, 5) - cv2.distanceTransform(1 - these, cv2.DIST_L2, 5)
    hole = (np.abs(far) < wide) & (cv2.distanceTransform(c.every, cv2.DIST_L2, 5) > 2 * wide)          # The rim of the plate has paint on one side only.
    dx, dy = (cv2.Sobel(soft(far, 2.0), cv2.CV_32F, *k) for k in ((1, 0), (0, 1)))
    dx, dy = dx / np.hypot(dx, dy).clip(1e-6), dy / np.hypot(dx, dy).clip(1e-6)
    # Straight across the edge from the paint on one side to that on the other. So a stripe that crosses the edge stays sharp.
    x, y = (gx - box[2] - 0.5).astype(np.float32), (gy - box[0] - 0.5).astype(np.float32)
    beyond = lambda to: cv2.remap(seen, x + (to - far) * dx, y + (to - far) * dy, cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)  # noqa: E731
    over = 2 if "wide" in how else HEAL
    much = ((far + over) / (2 * over)).clip(0, 1)[..., None]
    new = beyond(-wide) * (1 - much) + beyond(wide) * much
    c.share = soft(hole.astype(np.float32), 0.8) * c.every
    say(f"    {look['name']}: the paint goes on over the edges of {', '.join(how['heal'])}")
    lay(p, c, i, new.astype(np.float32))


def redraw(name: str, o: dict, look: dict, how: dict, p: Paint) -> None:
    if "hue" in how:
        return tint(p, o, look, how["hue"], how.get("dark"))
    at, names = overpaint.folder(name, look), set(how["plates"])
    c = Plates(at, how.get("view", VIEW), 0, names)
    if "heal" in how:
        return heal(p, look, how, c)
    now, was = (big(at / f"{how.get('view', VIEW)}{end}.png") for end in ("_painted", ""))
    if "around" in how:
        these = np.isin(c.part, [k for k, n in enumerate(c.seen.names) if n in how["around"] or n[:-2] in how["around"]]).astype(np.uint8)
        c.share *= soft(cv2.dilate(these, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (2 * AROUND + 1,) * 2)).astype(np.float32), 2.0)

    # The paint without its light. The picture below tells where our lamps put a highlight on the pads.
    below = overpaint.light_of(was[c.cut]) / c.steep
    shine = (below - np.quantile(below[c.inner], 0.3, axis=0)).min(2).clip(0) * c.inner
    paint = (overpaint.light_of(now[c.cut]) / c.steep - shine[..., None]).clip(0.002)
    lines = np.abs(np.log((soft(paint, 1.2) + 0.01) / (over_holes(paint, c.inner, 14.0) + 0.01))).max(2)          # and borders between two colours
    drawn = cv2.dilate((lines > 0.22).astype(np.uint8), np.ones((9, 9), np.uint8)) > 0
    good = soft(cv2.erode((c.inner & ~drawn).astype(np.uint8), np.ones((3, 3), np.uint8)).astype(np.float32), 1.0) * c.inner
    if "inside" in how:
        half = np.array(how["inside"], float)
        area = cv2.fillPoly(np.zeros((FRAME, FRAME), np.uint8), [np.round(x).astype(np.int32) for x in (half, half * (-1, 1) + (FRAME, 0))], 1)
        area = soft(area[c.box[0] : c.box[1], c.box[2] : c.box[3]].astype(np.float32), 3.0)
        c.share = c.share * area

    if how.get("black"):
        # The plate of the original is black without any shades. The painter drew the lamps and lines right across the pads, so they stay.
        flat = overpaint.light_of(now[c.cut]) / c.white
        kept_ = marks(flat)[..., None]
        good *= 1 - np.minimum(cv2.dilate(kept_[..., 0], np.ones((9, 9), np.uint8)) * 2, 1)
        # A painter leaves some shine on black paint. So the plate has the colour that the look gives it, and the haze goes away from the lamps too.
        own = [v for k, v in look["colours"].items() if k.split("/")[0] in names]
        ground = materials.lin(np.median(np.array(own, float), 0)).astype(np.float32) * np.exp(grain(paint, good))
        new = ground + (flat - over_holes(flat, good, 24.0)).clip(0) * kept_
        say(f"    {look['name']}: the painted lamps and lines stay on one black plate")
    else:
        new = pattern(name, o, look, how, c, paint, good)
    lay(p, c, p.of(names), new)


def lay(p: Paint, c: Plates, i: np.ndarray, new: np.ndarray) -> None:
    """The new paint of a picture on the dots `i` of the texture."""
    pos = p.dots.pos.cpu().numpy()[i].astype(float)
    x, y, _ = c.seen.at(pos)
    # OpenCV takes no picture with more than 32767 dots in one row, so the dots lie in rows of 4096.
    x, y = (np.pad(a - b - 0.5, (0, -len(i) % 4096), "edge").reshape(-1, 4096).astype(np.float32) for a, b in ((x, c.box[2]), (y, c.box[0])))
    take = lambda a: cv2.remap(a.astype(np.float32), x, y, cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE).reshape(-1, *a.shape[2:])[: len(i)]  # noqa: E731
    eye = c.seen.eye
    # The picture shows a place well enough when the surface does not turn too far away from it. Behind the plates it shows nothing.
    share = take(c.share).clip(0, 1) * ramp(take(c.nor @ eye), 0.15, 0.35) * (np.abs(take(c.pos @ eye) - pos @ eye) < DEEP)
    p.put(i, take(cv2.GaussianBlur(new, (0, 0), 0.6)), share)


def main(name: str, only: str | None = None) -> None:
    o, work = pt.load(name, more=True), json.loads(file_of(name).read_text(encoding="utf-8"))
    for l in dict.fromkeys(l for how in work for l in how["looks"]):
        if only in (None, l):
            look, mine = maps.look_of(o, l), [how for how in work if l in how["looks"]]
            p = Paint(name, look, {n for how in mine for n in how.get("plates", []) + how.get("hue", [])}, any("dark" in how or "wide" in how for how in mine))
            for how in mine:
                redraw(name, o, look, how, p)
            p.save()
    say(f"{name}: the paint of {file_of(name).name} lies on the plates")


if __name__ == "__main__":
    main(*sys.argv[1:])
