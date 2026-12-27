"""Gives a skin the fine structure of real skin: `python skin_structure.py <folder of the skin> <female|male> [--freckles 0.5] [--pores 1] [--age 0] [--wrinkles 0]`.

Pictures from an image generator have painted streaks where skin has pores. This keeps what such a picture is good for, which is
the soft colour of the face, and builds everything that is smaller than about 1.5 millimetres itself.

Real skin has small grains that lie in rows, with narrow slits between them, and pores on the nose, the cheeks and the forehead
(`skin_grain.py`). Lips have long creases that run from the inside to the border. The tool works in millimetres on the surface of the
head, so nothing is stretched and no edge of the picture shows. The depth differs between nose, cheeks, forehead, eyelids and neck.

The pictures as they were stay in the folder `first`, and every run starts from them (`finish_skin.py` uses the same folder).
"""
from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass, fields
from functools import lru_cache
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import expressions as ex  # noqa: E402
import gpu  # noqa: E402
import lid_fold  # noqa: E402
import skin_colour as colour  # noqa: E402
import skin_grain as grain  # noqa: E402
import skin_lips  # noqa: E402
import skin_marks as marks  # noqa: E402
from gpu import average, blur, down, grown, half, nearest, row, save, up, xp  # noqa: E402

SIZE, SMALL = 4096, 1024
LIGHT = row(0.3, 0.59, 0.11)
# For each part of the head: depth of the slits between the grains in mm, distance between pores in mm, depth of
# the pores in mm, radius of the pores in mm, strength of the blotches, and how greasy the skin is.
ZONES = {
    "rest": (0.014, 2.4, 0.0, 0.13, 0.7, 0.0),
    "nose_region": (0.010, 0.90, 0.016, 0.135, 1.0, 1.0),
    "cheek": (0.012, 1.45, 0.016, 0.16, 1.0, 0.35),
    "zygomatic": (0.012, 1.60, 0.012, 0.15, 1.0, 0.3),
    "parotid": (0.013, 1.90, 0.0, 0.15, 0.8, 0.0),
    "temple": (0.013, 2.20, 0.0, 0.13, 0.7, 0.1),
    "forehead_region": (0.013, 1.70, 0.006, 0.14, 0.8, 0.7),
    "middle_brow_region": (0.012, 1.50, 0.010, 0.15, 0.8, 0.8),
    "brow": (0.012, 1.70, 0.0, 0.13, 0.7, 0.4),
    "chin_region": (0.012, 1.50, 0.010, 0.16, 0.9, 0.5),
    "upper_lip_region": (0.010, 1.60, 0.0, 0.14, 0.8, 0.2),
    "lower_lip_region": (0.011, 1.60, 0.0, 0.15, 0.8, 0.2),
    "infraorbital": (0.012, 2.60, 0.0, 0.12, 0.7, 0.1),
    "orbital": (0.013, 3.00, 0.0, 0.12, 0.6, 0.2),
    "ears": (0.006, 2.60, 0.0, 0.13, 1.0, 0.2),
}
SIDES = ("cheek", "zygomatic", "parotid", "temple", "brow", "infraorbital", "orbital")
# The height of the grains in millimetres, for a slit of 0.012 in the table above.
GRAIN = 0.015
# The seed of the noise that places the wrinkles, for skin at rest and for moving faces.
MOVING = 21
# Colours of the two things that colour skin. More of one of them multiplies the skin's colour with this.
MELANIN, BLOOD = row(0.80, 0.68, 0.55), row(0.97, 0.80, 0.80)


@dataclass
class Look:
    """What a skin should be like. The amounts run from 0 to about 1."""

    freckles: float = 0.0
    pores: float = 1.0
    age: float = 0.0  # dry skin with a coarse net of furrows
    wrinkles: float = 0.0
    spots: float = 0.0  # the brown spots of old or sunburnt skin
    red: float = 0.0  # red cheeks and nose, with fine veins
    seed: int = 7
    areas: float = 1.0  # how much the parts of the face differ in colour
    marks: float = 1.0  # a few faint red points and small moles
    neck: tuple | None = None  # the colour of the neck, from 0 to 255. Without it, the skin keeps its colour.


@lru_cache(maxsize=1)
def skin_of(gender: str) -> "Skin":
    """The skin's places are the same for every skin of a gender, so a second skin does not need to find them again."""
    return Skin(gender)


class Skin:
    """The place on the head, in millimetres, of each texel of the skin.

    What belongs to the points of the head model lies in the computer's memory, and what belongs to the texels on the graphics card.
    """

    def __init__(self, gender: str) -> None:
        g = c.gnm()
        v = np.load(c.HERO / f"base_{gender}.npz")["placed"] * 1000
        on = np.nonzero(g.group("skin_exterior")[g.quads].all(1))[0]
        q, uv = g.quads[on], g.quad_uvs[on]
        self.v, self.f = v, np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
        xy = np.concatenate([uv[:, [0, 1, 2]], uv[:, [0, 2, 3]]]) * [SIZE, -SIZE] + [-0.5, SIZE - 0.5]
        tri = np.full((SIZE, SIZE), -1, np.int32)
        for k, poly in enumerate(np.ascontiguousarray(np.rint(xy * 16), np.int32)):
            cv2.fillConvexPoly(tri, poly, k, shift=4)
        at = np.nonzero(tri.ravel() >= 0)[0]
        self.at, self.valid = up(at, "i4"), up(tri >= 0, bool)
        k = up(tri.ravel()[at], "i4")
        inv = np.linalg.inv(xy[:, 1:] - xy[:, :1])
        p = v[self.f]
        delta = inv @ (p[:, 1:] - p[:, :1])
        tu, tv = delta[:, 0], delta[:, 1]
        long = np.linalg.norm(tu, axis=1)
        shear = (tu * tv).sum(1) / long**2
        high = np.linalg.norm(tv - tu * shear[:, None], axis=1)
        self.metric = np.stack([1 / long, 1 / high, shear], 1)
        self.metric = up(self.metric, "f2")[k]
        pixel = (xp.stack([self.at % SIZE, self.at // SIZE], 1) - up(xy[:, 0], "f8")[k]).astype("f4")
        self.p = up(p[:, 0])[k] + pixel[:, :1] * up(tu)[k] + pixel[:, 1:] * up(tv)[k]
        area = 0.5 * np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1)
        self.corners, self.area = p, area
        self.k, self.share = k, pixel[:, :1] * up(inv[:, 0])[k] + pixel[:, 1:] * up(inv[:, 1])[k]
        self.corner = up(self.f, "i4")
        self.g, self.q, self.quv = g, q, uv

    def picture(self, a: xp.ndarray, empty=0.0) -> xp.ndarray:
        out = xp.full((SIZE * SIZE,) + a.shape[1:], empty, "f4")
        out[self.at] = a
        return out.reshape((SIZE, SIZE) + a.shape[1:])

    def value(self, a: np.ndarray, only=slice(None)) -> xp.ndarray:
        """A number for each point of the head model, spread evenly between the points. `only` picks some of the texels."""
        x = up(a)[self.corner][self.k[only]]
        return x[:, 0] + (self.share[only] * (x[:, 1:] - x[:, :1])).sum(1)

    @lru_cache(maxsize=1)
    def lips(self) -> tuple[xp.ndarray, xp.ndarray]:
        """How much each texel is lip, and two coordinates in mm: along the line between the lips, and away from it.

        The rings of the lips lie on the picture like ellipses around that line. The second coordinate counts the ellipses.
        """
        g = self.g
        part = c.smoothstep(0.58, 0.94, self.value(g.group("upper_lip") | g.group("lower_lip")))
        inner = (self.at % SIZE)[part > 0.99]
        left, right = int(inner.min()), int(inner.max())
        upper, lower = self.value(g.group("upper_lip")) > 0.99, self.value(g.group("lower_lip")) > 0.99
        x = self.at % SIZE
        mid = np.abs(x - 0.5 * (left + right)) < 30
        line = 0.5 * float((self.at // SIZE)[upper & mid].max() + (self.at // SIZE)[lower & mid].min())
        far = self.far = 0.405 * (right - left)
        self.lip_middle, self.lip_line = 0.5 * (left + right), line
        w = np.arccosh(((x - 0.5 * (left + right)) + 1j * 1.64 * (self.at // SIZE - line)) / far + 1e-6j)
        return part, xp.stack([w.imag * far * 0.13, xp.abs(w.real)], 1).astype("f4")

    @lru_cache(maxsize=1)
    def lids(self) -> dict:
        """Where each texel lies on the eyelids: steps away from the eyeball, place from the inner to the outer corner, and upper or lower lid."""
        side = np.where(self.g.template[:, 0] > 0, 0, 1)
        frame = [ex.lid_frame(x) for x in "lr"]
        pick = lambda k: np.where(side == 0, frame[0][k], frame[1][k])  # noqa: E731
        ring = {x: ex.lid_ring(x) for x in "lr"}
        inner = [self.v[ring[x][frame[k][0][ring[x]].argmin()]] for k, x in enumerate("lr")]
        outer = [self.v[ring[x][frame[k][0][ring[x]].argmax()]] for k, x in enumerate("lr")]
        right = (self.p[:, 0] < 0).astype("i4")
        across = xp.stack([1 - 2 * right, xp.ones_like(right), xp.ones_like(right)], 1).astype("f4")
        return {"step": self.value(ex.lid_levels()), "s": self.value(np.clip(pick(0), -0.6, 1.6)), "up": self.value(pick(1)),
                "near_fold": self.value((lid_fold.rows() < 12) & (lid_fold.share() > 0.01)) > 0.01,
                "inner": xp.linalg.norm(self.p - up(inner)[right], axis=1), "outer": ((self.p - up(outer)[right]) * across).astype("f2")}

    @lru_cache(maxsize=1)
    def open(self) -> xp.ndarray:
        """1 where the skin faces forward and lies free, and 0 below the nose, in the nostrils and in the folds beside them."""
        n = c.smooth_normals(self.v, self.f)
        down = 1 - c.smoothstep(0.05, 0.30, -n[:, 1])
        # In a fold, the points around a point lie in front of it.
        around, count = np.zeros_like(self.v), np.zeros(len(self.v))
        for a, b in ((0, 1), (1, 2), (2, 0)):
            for i, j in ((a, b), (b, a)):
                np.add.at(around, self.f[:, i], self.v[self.f[:, j]] - self.v[self.f[:, i]])
                np.add.at(count, self.f[:, i], 1)
        fold = (around * n).sum(1) / np.maximum(count, 1)
        free = 1 - c.smoothstep(0.02, 0.18, fold)
        return np.clip(self.soft((down * free).astype(np.float32), 3.0) * 1.6 - 0.6, 0, 1)

    def soft(self, amount: np.ndarray, blur: float) -> xp.ndarray:
        """A number for each point of the head model as a soft value for each texel."""
        out, some = np.zeros((SMALL, SMALL), np.float32), np.zeros((SMALL, SMALL), np.float32)
        for poly, a in zip(np.ascontiguousarray(np.rint((self.quv * [SMALL, -SMALL] + [-0.5, SMALL - 0.5]) * 16), np.int32), amount[self.q].mean(1)):
            cv2.fillConvexPoly(out, poly, float(a), shift=4)
            cv2.fillConvexPoly(some, poly, 1.0, shift=4)
        out, some = cv2.GaussianBlur(out, (0, 0), blur), cv2.GaussianBlur(some, (0, 0), blur)
        return up(cv2.resize(out / np.maximum(some, 1e-3), (SIZE, SIZE), interpolation=cv2.INTER_LINEAR)).ravel()[self.at]

    def zones(self) -> tuple[dict, xp.ndarray]:
        """How much each texel belongs to each part of the head, and the numbers of `ZONES` mixed by that."""
        share, total = {}, xp.zeros(len(self.p), "f4")
        zone = xp.zeros((len(total), len(ZONES["rest"])), "f4")

        def add(name: str, w: xp.ndarray) -> None:
            for k, x in enumerate(ZONES[name]):
                zone[:, k] += w * np.float32(x)
            share[name] = w.astype("f2")

        for name in ZONES:
            if name != "rest":
                m = (self.g.group(f"left_{name}_region") | self.g.group(f"right_{name}_region")) if name in SIDES else self.g.group(name)
                w = self.soft(m.astype(np.float32), 6.0)
                total += w
                add(name, w)
        add("rest", np.maximum(1 - total, 0))
        zone /= np.maximum(total, 1)[:, None]
        return share, zone


class Noise:
    """Soft random numbers in space. The same place always gives the same number."""

    def __init__(self, seed: int) -> None:
        self.box = up(np.random.default_rng(seed).normal(size=(6, 48, 48, 48)))

    def __call__(self, p: xp.ndarray, size: float, k: int = 0) -> xp.ndarray:
        p, out = up(p), xp.empty(len(p), "f4")
        for i in range(0, len(p), 3_000_000):
            at = (p[i : i + 3_000_000] / size + 17.3 * k).T
            out[i : i + 3_000_000] = gpu.ndimage.map_coordinates(self.box[k], at, order=1, mode="grid-wrap", output=xp.float32)
        out *= 1.5
        return out


def spread(skin: Skin, gap, rng) -> xp.ndarray:
    """Points on the skin that keep the distance `gap(points)` from each other."""
    least = 0.45
    count = int(skin.area.sum() / least**2 * 2.2)
    t = rng.choice(len(skin.area), count, p=skin.area / skin.area.sum())
    a, b = rng.random((2, count, 1))
    a, b = np.where(a + b > 1, 1 - a, a), np.where(a + b > 1, 1 - b, b)
    x = skin.corners[t]
    p = (x[:, 0] + a * (x[:, 1] - x[:, 0]) + b * (x[:, 2] - x[:, 0])).astype(np.float32)
    r = down(gap(p))
    # Thin the points out by chance first, so that the slow step below has less to do.
    keep = rng.random(count) < np.minimum(1, (least / r) ** 2)
    p, r = p[keep], r[keep]
    rank, p, r = up(rng.permutation(len(p)), "i4"), up(p), up(r)
    # About 5 other points lie so close that only one of them can stay, so 24 neighbours are always enough.
    d, b = nearest(p, p, 24, float(0.84 * r.max()))
    a = xp.broadcast_to(xp.arange(len(p), dtype="i4")[:, None], b.shape)
    near = xp.isfinite(d) & (a != b)
    a, b, d = a[near], b[near], d[near]
    near = d < 0.42 * (r[a] + r[b])
    a, b = a[near], b[near]
    first = xp.where(rank[a] < rank[b], a, b)
    second = a + b - first
    state = xp.zeros(len(p), xp.int8)  # 0 is open, 1 stays, -1 goes
    while (state == 0).any():
        live = (state[first] == 0) & (state[second] == 0)
        beaten = xp.zeros(len(p), bool)
        beaten[second[live]] = True
        now = (state == 0) & ~beaten
        state[now] = 1
        state[second[now[first]]] = -1
    return p[state == 1]


def soft_color(a: xp.ndarray, keep: xp.ndarray, lips: xp.ndarray, painted: xp.ndarray) -> tuple[xp.ndarray, xp.ndarray]:
    """The picture without everything that is smaller than about 1.5 mm, except where `keep` is 1, and the colour of the lips.

    The lips are gone from the picture. `lip_color` puts them back.
    """
    # One colour after the other, because all three at once fill the memory of the graphics card.
    red = np.median(a[painted > 0.92], 0)
    # The skin around the lips must not take red from them, so they do not count when it is blurred.
    skin = blur(1 - grown(np.maximum(lips, painted) > 0.02, 20), 3)
    weight = np.maximum(blur(skin, 45), 1e-3)
    plain, calm = xp.empty(a.shape, xp.float32), xp.empty(a.shape, xp.float32)
    for k in range(3):
        clean = a[..., k] * skin
        clean += blur(clean, 45) / weight * (1 - skin)
        plain[..., k] = 0.55 * blur(clean, 16) + 0.45 * blur(clean, 9)
        calm[..., k] = blur(clean, 70)
        del clean
    del skin, weight
    # Painted faces have yellow and grey patches beside the mouth. There, the skin takes the hue of its wider surroundings.
    beside = blur(grown(lips > 0.5, 90), 28)
    light, far = plain @ LIGHT, calm @ LIGHT
    level = (light + 0.5 * beside * (np.maximum(light, far) - light)) / far
    own = keep * (1 - np.clip(1.5 * lips, 0, 1))
    del light, far
    for k in range(3):
        plain[..., k] += (calm[..., k] * level - plain[..., k]) * beside
        plain[..., k] += (blur(a[..., k], 1.2) - plain[..., k]) * own
    return plain, red


def even(plain: xp.ndarray, use: xp.ndarray, hue: float = 0.85, light: float = 0.55) -> None:
    """Takes away most of the wide yellow, pink and grey areas of a painted face. The eyes, the lips and the ears stay, and so does the neck.

    `skin_colour.py` then gives the face the areas that real faces have. `use` is 1 where the picture shows plain skin. `hue` and `light` say how much of the difference in colour and in brightness goes.
    """
    n = 8
    small = lambda a: a.reshape(SIZE // n, n, SIZE // n, n, -1).mean((1, 3))  # noqa: E731
    w = small(use)
    a = small(plain) * w
    broad = blur(a, 14) / (blur(w, 14) + 1e-3)
    face = (slice(int(0.30 * SIZE / n), int(0.66 * SIZE / n)), slice(int(0.30 * SIZE / n), int(0.70 * SIZE / n)))
    tone = a[face].sum((0, 1)) / w[face].sum()
    own, all_ = np.maximum(broad @ LIGHT, 1)[..., None], tone @ LIGHT
    k = (tone / all_ * own / np.maximum(broad, 1)) ** hue * (all_ / own) ** light
    k = 1 + (k - 1) * np.clip(1.5 * blur(w, 4), 0, 1)
    # The neck must keep the colour of the body.
    k = down(1 + (k - 1) * up(c.smoothstep(0.80, 0.71, np.arange(SIZE // n) * n / SIZE))[:, None, None])
    for i in range(3):
        plain[..., i] *= up(cv2.resize(k[..., i], (SIZE, SIZE), interpolation=cv2.INTER_LINEAR))


def lip_color(new: xp.ndarray, red: xp.ndarray, m: dict) -> xp.ndarray:
    """Puts the lips on the skin `new`. `red` is the colour in the middle of the lips."""
    own = red * (1 + m["tone"])[:, None] * (1 - m["line"][:, None] * row(0.14, 0.24, 0.22))
    own = own * (1 - m["crease"][:, None] * row(0.024, 0.046, 0.040))
    out = new + (own - new) * m["tint"][:, None]
    # The ridge around the lips is a little paler than the skin.
    return (out * (1 + 0.025 * m["roll"][:, None])).astype(np.float32)


def filled(a: xp.ndarray, valid: xp.ndarray, first: xp.ndarray) -> xp.ndarray:
    """The picture with the texels just outside of the skin taken from their neighbours, so that no line shows at a border."""
    rings, have = [], valid
    for _ in range(4):
        some = average(have.astype("f4"), 5)
        add = ~have & (some > 0.01)
        rings.append((add, some))
        have = have | add

    def one(a: xp.ndarray, first: xp.ndarray) -> xp.ndarray:
        out = np.where(valid, a, 0)
        for add, some in rings:
            out = np.where(add, average(out, 5) / np.maximum(some, 1e-3), out)
        return np.where(have, out, first)

    if a.ndim == 2:
        return one(a, first)
    out = xp.empty(a.shape, "f4")
    for k in range(a.shape[2]):
        out[..., k] = one(a[..., k], first[..., k])
    return out


def wander(p: xp.ndarray, noise: Noise) -> xp.ndarray:
    return xp.stack([0.10 * noise(p, 1.3, k) + 0.05 * noise(p, 0.55, k + 3) for k in range(3)], 1)


def small(masks: dict[str, xp.ndarray]) -> dict[str, xp.ndarray]:
    """The same masks with half the memory. A step of a thousandth is fine enough for them."""
    return {k: a.astype("f2") for k, a in masks.items()}


def structure(look: Look, skin: Skin) -> dict:
    rng, noise = np.random.default_rng(look.seed), Noise(look.seed)
    pores, age = look.pores, look.age
    p, (share, zone) = skin.p, skin.zones()
    lip, _ = skin.lips()
    out = {"oily": zone[:, 5].copy(), "lip": lip, "share": share}
    # The noise of the moving wrinkles puts the resting ones in the same places.
    folds = marks.wrinkles(skin, noise, Noise(MOVING), share, look.seed)
    tree_at = np.random.default_rng(1).choice(len(p), 400_000, replace=False)
    lookup, there = gpu.KDTree(p[up(tree_at, "i4")]), zone[up(tree_at, "i4")]
    near = lambda x: there[lookup.query(up(x), k=1)[1].ravel()]  # noqa: E731

    bend = wander(p, noise)
    parts = colour.areas(skin, Noise(look.seed + 3))
    way, clear, deep = grain.rows(skin, parts, noise)
    out["areas"] = {k: colour.shrunk(skin, w) for k, w in parts.items()}
    del parts
    height, furrow = grain.grains(skin, way, clear, noise)
    # Some places are smoother than others.
    deep = deep * zone[:, 0] / 0.012 * np.clip(1 + 0.35 * noise(p, 5.0, 1), 0.4, 1.6)
    height *= GRAIN * deep
    furrow *= np.clip(deep, 0, 1.3)
    if age > 0:
        # Dry skin has larger folds, which cross several grains.
        lines = np.abs(noise((p + 2.0 * bend) * row(0.6, 1.5, 1.0), 2.6, 4))
        height -= 0.010 * age * np.exp(-((lines / 0.16) ** 2)) * (0.4 + share["infraorbital"] + share["orbital"] + share["forehead_region"])
        del lines

    holes = spread(skin, lambda x: near(x)[:, 1], rng)
    _, i = nearest(holes, p + 0.6 * bend, 1)
    i = i[:, 0]
    # A pore is a pit that is drawn out along the rows of the grains.
    d = p + 0.6 * bend - holes[i]
    along = (d * way).sum(1)
    d = np.sqrt(np.maximum((d**2).sum(1) - along**2 * (1 - 1 / (1 + 1.2 * clear) ** 2), 0))
    del along, way, clear, deep
    each = rng.lognormal(-0.15, 0.55, len(holes)).astype(np.float32)
    each[rng.random(len(holes)) < 0.45] *= 0.25
    each = up(each)
    wide = zone[:, 3] * np.sqrt(each[i])
    # The nostrils, the underside of the nose and the folds beside it have no visible pores.
    hole = np.exp(-((d / wide) ** 2)) * skin.open()
    height -= 1.8 * pores * zone[:, 2] * each[i] ** 0.7 * (hole - 0.22 * np.exp(-((d / (2.2 * wide)) ** 2)))
    height += look.wrinkles * sum(folds.values())
    # A furrow keeps light out where the skin beside it stands higher, and nowhere else. A dark line would look like paint.
    sunk = skin.picture(look.wrinkles * (folds["wrinkles_forehead"] + folds["wrinkles_mouth"]))
    sunk = np.clip((0.6 * blur(sunk, 7) + 0.4 * blur(sunk, 18) - sunk).ravel()[skin.at] / 0.22, 0, 1)
    out |= small({"fold": look.wrinkles * folds["wrinkles_eyes"] / -marks.EYES, "sunk": sunk})
    out["folds"] = {k: relief(skin, a).astype("f2") for k, a in folds.items()}
    del d, wide, sunk
    height += grain.swells(p, noise)
    out |= small({"hole": np.clip(hole * each[i], 0, 1.4) * np.clip(zone[:, 2] / 0.03, 0, 1.4), "furrow": furrow})

    blotches = zone[:, 4].copy()
    del hole, furrow, zone, folds, there, lookup, i
    mouth = skin_lips.lips(skin, noise, look.seed, age)
    w = mouth["full"]
    height = height * (1 - w) + mouth.pop("height")
    mouth = small(mouth)
    out |= {"mouth": mouth, "crease": mouth["crease"], "line": mouth["line"]}
    for k in ("hole", "furrow"):
        out[k] = out[k] * (1 - w)

    # Colour: blood and melanin in patches of many sizes, faint brown shades, and freckles.
    red, brown = colour.patches(skin, noise)
    out["blood"], out["melanin"] = blotches * red, blotches * brown + 0.08 * colour.shades(skin, noise) * (1 - w_full(lip))
    del red, brown, bend, blotches
    where = np.clip(0.9 * share["nose_region"] + 0.6 * share["cheek"] + 1.0 * share["zygomatic"] + 0.5 * share["infraorbital"], 0, 1) * skin.open() * (1 - w_full(lip))
    out["freckles"] = np.clip(where * marks.freckles(skin, noise, look.seed, spread, nearest), 0, 1)
    out["melanin"] += look.freckles * 0.42 * out["freckles"]
    if look.marks > 0:
        points, moles = marks.tiny(skin, noise, look.seed)
        out["blood"] += look.marks * 1.1 * points * (1 - w_full(lip))
        out["melanin"] += look.marks * 2.2 * moles * (1 - w_full(lip))
        height += look.marks * 0.05 * moles
    if look.spots > 0:
        sunny = np.clip(share["temple"] + 0.8 * share["forehead_region"] + share["zygomatic"] + 0.6 * share["cheek"] + 0.7 * share["parotid"], 0, 1) * (1 - w_full(lip))
        big = marks.spots(skin, noise, 8.0, (0.8, 2.8), 0.40, rng, spread, nearest)
        out["melanin"] += look.spots * sunny * (0.75 * big + 0.35 * marks.spots(skin, noise, 4.0, (0.4, 1.1), 0.3, rng, spread, nearest))
    if look.red > 0:
        warm = np.clip(1.0 * share["nose_region"] + 0.9 * share["cheek"] + 0.8 * share["zygomatic"] + 0.35 * share["chin_region"], 0, 1) * (1 - w_full(lip))
        vein = np.exp(-((noise(p + 2 * wander(p, noise), 3.6, 2) / 0.06) ** 2)) * np.clip(noise(p, 7.0, 4), 0, 1)
        out["blood"] += look.red * warm * (0.45 + 0.30 * noise(p, 6.0, 3) + 0.45 * vein)
    out["height"] = height
    out |= small({k: out[k] for k in ("oily", "lip", "blood", "melanin", "freckles")})
    # These two are quick to compute again for the next skin.
    skin.lips.cache_clear()
    skin.open.cache_clear()
    # `build` and `skin_marks.pigment` need only these parts of the head.
    out["share"] = {k: share[k] for k in ("orbital", "ears", "forehead_region", "temple", "parotid")}
    return out


def paint_lids(skin: Skin, noise: Noise, new: xp.ndarray, rough: xp.ndarray, height: xp.ndarray) -> dict:
    """Gives the lids their wet pink rim and the shadow where the lashes grow. Changes the given arrays, and returns the masks of the makeup."""
    lid = skin.lids()
    p, s, up = skin.p, lid["s"], np.clip(lid["up"], 0, 1)
    step = lid["step"] + 0.11 * noise(p, 1.8, 1) + 0.04 * noise(p, 0.7, 2)
    at = lid["step"] < 8.99
    # Painted faces are often red beside the outer corner. The picture on the screen makes that twice as strong, like a sore eye.
    # The skin there takes the hue of the temple, and most of its brightness.
    far = np.sqrt((lid["outer"] ** 2).sum(1))
    calm = np.median(new[(far > 17) & (far < 26)], 0)
    own = calm * (((new @ LIGHT) / (calm @ LIGHT)) ** 0.5)[:, None]
    new += (own - new) * (0.8 * np.exp(-((far / 13) ** 4)) * c.smoothstep(3.0, 5.0, step))[:, None]
    del far, own
    around = np.median(new[(lid["step"] > 5) & (lid["step"] < 8) & (up < 0.1)], 0)
    band = lambda middle, wide: np.exp(-(((step - middle) / wide) ** 2)) * at  # noqa: E731
    rim = (1 - c.smoothstep(2.0, 3.0, step)) * at
    deep = 1 - c.smoothstep(0.0, 1.6, step)
    corner = np.exp(-((lid["inner"] / 2.2) ** 2))
    # The engine lets light shine red through this thin rim, so its own colour is a pale pink. Only the inner corner is red.
    m = np.nonzero(np.maximum(rim, corner) > 1e-3)[0]
    pink = around * (row(1.05, 0.99, 1.02) - deep[m, None] * row(0.0, 0.03, 0.02) - corner[m, None] * row(0.0, 0.16, 0.15))
    pink = pink * (1 + 0.05 * noise(p[m], 0.7, 3))[:, None]
    new[m] += (pink - new[m]) * (0.92 * np.maximum(rim[m], corner[m]))[:, None]
    del pink, deep, m
    # Between the roots of the lashes the skin is darker, most of all on the upper lid and toward the outer corner.
    root = band(3.0, 0.75) * np.clip(1 + 0.45 * noise(p, 0.8, 4), 0.3, 1.6) * (0.40 + 0.60 * c.smoothstep(0.1, 0.8, s)) * (0.75 + 0.45 * up)
    new *= 1 - np.clip(root, 0, 1.2)[:, None] * row(0.26, 0.36, 0.37)
    new *= 1 - (band(4.6, 1.6) * (1 - 0.5 * up))[:, None] * row(0.04, 0.09, 0.08)
    wet = np.maximum(rim, corner)
    # The rim of the upper lid faces down and would mirror the bright ground, so it is less shiny.
    # The rim of the lower lid only shines beside the eyeball, so that no grey patch shows at the outer corner.
    rough += (0.27 + 0.20 * np.maximum(up, c.smoothstep(0.75, 0.95, s)) - rough) * wet
    height *= 1 - 0.9 * wet

    # The fold of the upper lid (`lid_fold.py`): a fine dark line where the skin rolls in, softer above it.
    m = np.nonzero(lid["near_fold"])[0]
    line, fold = skin.value(lid_fold.rows().astype(np.float32), m) + 0.10 * noise(p[m], 2.2, 5), skin.value(lid_fold.share(), m)
    new[m] *= 1 - (fold * (0.34 * np.exp(-(((line - 8.0) / 0.42) ** 2)) + 0.12 * np.exp(-(((line - 8.6) / 1.3) ** 2))))[:, None] * row(0.80, 1.0, 1.0)
    height[m] -= 0.10 * fold * np.exp(-(((line - 8.0) / 0.40) ** 2))

    # The liner follows the roots of the upper lashes, grows wider outward, and ends in a short soft point. The rim stays free.
    grow = c.smoothstep(0.15, 0.95, s)
    upper = c.smoothstep(2.1, 2.9, step) * (1 - c.smoothstep(3.0 + 0.9 * grow, 4.3 + 1.5 * grow, step)) * c.smoothstep(0.08, 0.45, s) * c.smoothstep(0.25, 0.75, up) * (s < 1.02)
    x, y = lid["outer"][:, 0] - 0.3, lid["outer"][:, 1] - 0.7
    way = (0.90, 0.44)
    t = np.clip((x * way[0] + y * way[1]) / 4.2, 0, 1)
    d = np.hypot(x - 4.2 * t * way[0], y - 4.2 * t * way[1])
    point = (1 - c.smoothstep(0.35, 1.35, d / (0.62 * (1 - 0.75 * t)))) * (1 - 0.65 * t) * (np.abs(lid["outer"][:, 2]) < 12)
    lower = 0.42 * band(3.0, 0.7) * (1 - up) * c.smoothstep(0.35, 0.95, s)
    smoke = 0.55 * band(3.4, 1.5) * (1 - up) * c.smoothstep(0.15, 0.85, s)
    return {"eyeliner": np.maximum(np.maximum(upper, point), lower), "smoke": smoke, "free": c.smoothstep(1.7, 2.9, step) * (1 - 0.7 * corner), "corner": corner}


def w_full(lip: xp.ndarray) -> xp.ndarray:
    return c.smoothstep(0.05, 0.4, lip)


def relief(skin: Skin, height: xp.ndarray) -> xp.ndarray:
    """The slope of the height across and up, for each texel."""
    h = skin.picture(height)
    # The texels around the skin take the height of their neighbours, so that the border has no step.
    soft = average(h, 5) / np.maximum(average(skin.valid.astype("f4"), 5), 1e-3)
    h = np.where(skin.valid, h, soft)
    gx, gy = ((gpu.ndimage.sobel(h, axis=k, mode="mirror") / 8).ravel()[skin.at] for k in (1, 0))
    a, b, s = skin.metric.T
    return xp.stack([-gx * a, (gy - s * gx) * b], 1)


def save_folds(file: Path, skin: Skin, slope: xp.ndarray) -> None:
    """Writes the wrinkles behind a slider of the creator as a normal map with green up. 128 is flat skin."""
    xy = skin.picture(np.clip(slope.astype("f4"), -0.75, 0.75))
    xy = half(filled(xy, skin.valid, xp.zeros_like(xy)))
    z = np.sqrt(1 - np.minimum((xy**2).sum(-1), 0.95))
    save(file, xp.dstack([xy, z]) * 127 + 128)


def darken(skin: Skin, noise: Noise, new: xp.ndarray, s: dict, own: xp.ndarray, neck: xp.ndarray) -> xp.ndarray:
    """Turns the colour of a skin with the neck colour `own` into that of a skin with the neck colour `neck`.

    Darker skin is not the same picture made darker. Its red shows less, its pigment gathers around the eyes, the mouth and the
    temples, and its lips have two colours.
    """
    dark = float(np.clip(1 - (neck @ LIGHT) / (own @ LIGHT), 0, 1))
    part = new / own
    grey = (part @ LIGHT)[:, None]
    part = grey * (1 + (part / grey - 1) * (1 - 0.55 * dark))
    way = np.log(neck / own) - row(0.10, 0.14, 0.18) * dark
    out = neck * part * np.exp(0.20 * marks.pigment(skin, noise, s["share"])[:, None] * way)
    upper = c.smoothstep(0.3, 0.7, skin.value(skin.g.group("upper_lip")))[:, None]
    lips = neck * (upper * row(0.84, 0.70, 0.72) + (1 - upper) * row(1.04, 0.76, 0.77))
    lips = lips * (1 + 0.06 * noise(skin.p, 3.0, 1) - 0.40 * s["line"])[:, None]
    lips = lips * (1 + s["mouth"]["tone"])[:, None]
    much = (s["mouth"]["tint"] * min(1.0, 1.7 * dark))[:, None]
    return (out * (1 - much) + lips * much).astype(np.float32)


def nostrils(own: Path) -> tuple[xp.ndarray, xp.ndarray]:
    """How far inside a nostril each texel lies, and how deep, both from 0 to 1.

    The painted pictures have patches with hard edges there, some light and some nearly black. Every head has the nostrils at the same place.
    """
    hidden = 1 - blur(grey(own / "face_open.png"), 3)
    y, x = (up(np.arange(SIZE, dtype=np.float32) + 0.5) / SIZE for _ in range(2))
    near = c.smoothstep(0.050, 0.040, abs(x - 0.5))[None, :] * (c.smoothstep(0.500, 0.510, 1 - y) * c.smoothstep(0.565, 0.555, 1 - y))[:, None]
    hidden = hidden * near
    return c.smoothstep(0.16, 0.42, hidden), c.smoothstep(0.35, 0.75, hidden)


def neck_of(folder: Path, gender: str) -> xp.ndarray:
    """The colour of the neck of a finished skin, from 0 to 255."""
    from skin_surface import neck_colour

    neck = json.loads((folder / "notes.json").read_text(encoding="utf8")).get("neck_rgb")
    return up(neck if neck else neck_colour(gender, c.body(gender)).mean(0))


def build(folder: Path, gender: str, look: Look, source: Path | None = None) -> None:
    """Writes the pictures of a skin into `folder`. With `source`, it is a new skin made from the painted skin in that folder."""
    pores, seed = look.pores, look.seed
    own = source or folder
    first = own / "first"
    first.mkdir(exist_ok=True)
    if source:
        (folder / "layers").mkdir(parents=True, exist_ok=True)
        for f in [source / "face_thin.png", *(source / "layers").glob("*.png")]:
            (folder / f.relative_to(source)).unlink(missing_ok=True)
            (folder / f.relative_to(source)).hardlink_to(f)
    for n in ("color", "normal", "rough", "cavity"):
        if not (first / f"face_{n}.png").is_file():
            (first / f"face_{n}.png").write_bytes((own / f"face_{n}.png").read_bytes())
    for n in ("lipstick", "eyeliner", "smoky_eye"):
        if not (first / f"{n}.png").is_file():
            (first / f"{n}.png").write_bytes((own / f"layers/{n}.png").read_bytes())
    skin = skin_of(gender)
    s = structure(look, skin)
    # These go first, because they need much memory.
    for n, slope in s.pop("folds").items():
        save_folds(folder / f"layers/{n}_n.png", skin, slope)
    del slope
    lips = skin.picture(s["lip"])
    save(folder / "layers/lipstick.png", half(skin.picture(s["mouth"]["stick"])) * 255)

    # The rims of the lids, the insides of nose and ears, and moles are much darker than the skin around them. They keep their detail.
    color = gpu.read(first / "face_color.png")
    light = color @ LIGHT
    dark = 1 - c.smoothstep(0.74, 0.90, blur(light, 1.5) / np.maximum(blur(light, 22), 8))
    dark = np.clip(1.3 * blur(gpu.ndimage.maximum_filter(dark, 9, mode="mirror"), 4), 0, 1)
    keep = blur(skin.picture(0.3 * s["share"]["orbital"] + 0.3 * s["share"]["ears"], 1.0), 3)
    around = blur(grown(lips > 0.05, 30), 6)
    # The dark spot that the picture has in the inner corner of the eye goes as well.
    lid = skin.lids()
    keep = np.maximum(keep, dark) * (1 - around) * (1 - skin.picture(np.exp(-((lid["inner"] / 4.5) ** 4))))
    # The model has a real crease above the upper lid, so the painted line goes.
    crease = c.smoothstep(2.6, 3.2, lid["step"]) * c.smoothstep(9.0, 8.2, lid["step"]) * (lid["up"] > 0) * c.smoothstep(-0.05, 0.10, lid["s"])
    keep *= 1 - blur(skin.picture(crease), 3)

    del lid, crease, light, dark, around
    plain, red = soft_color(color, keep, lips, grey(first / "lipstick.png"))
    even(plain, (1 - keep) * (1 - np.clip(3 * lips, 0, 1)) * skin.picture(1 - s["share"]["ears"]))
    new = plain.reshape(-1, 3)[skin.at] / 255
    del plain, color, lips
    # The areas of the face get the colours of a real one. The neck must keep the colour of the body.
    face = up(c.smoothstep(0.80, 0.71, np.arange(SIZE) / SIZE))[skin.at // SIZE][:, None]
    factor, sheen, sure = colour.tint(skin, s.pop("areas"), new, look.areas)
    new *= 1 + (factor - 1) * face
    del factor
    # Strong colours of thin skin, such as the lips and the ears, need smaller blotches.
    amount = s["melanin"] + 0.012 * s["hole"] * pores + 0.030 * s["furrow"]
    new *= np.exp(np.log(MELANIN) * amount[:, None]) * np.exp(np.log(BLOOD) * (s["blood"] + 0.05 * s["hole"] * pores)[:, None])
    new = lip_color(new, red / 255, s["mouth"])
    new *= 1 - s["mouth"]["corner"][:, None] * row(0.26, 0.50, 0.47)
    new *= 1 - s["fold"][:, None] * row(0.10, 0.16, 0.16) - s["sunk"][:, None] * row(0.0, 0.02, 0.02)
    if look.neck is not None:
        was, neck = neck_of(own, gender), row(*look.neck)
        new = darken(skin, Noise(seed + 2), new, s, was / 255, neck / 255)
        notes = {"gender": gender, "prefix": c.PREFIX[gender], "neck_rgb": [round(float(x), 2) for x in neck], "keep_neck_color": True}
        (folder / "notes.json").write_text(json.dumps(notes, indent=1), encoding="utf8")

    rough = grey(first / "face_rough.png")
    r = blur(rough, 9).ravel()[skin.at] - 0.055 * s["oily"]
    r += (sheen - r) * 0.7 * sure
    del sheen, sure
    patch = Noise(seed + 1)
    r = r + 0.09 * s["hole"] + 0.05 * s["furrow"] + 0.022 * patch(skin.p, 3.0) + 0.018 * patch(skin.p, 1.1, 1)
    # Lips are moist, most of all where they meet, but not evenly. So their shine is broken.
    w, mouth = s["mouth"]["full"], s["mouth"]
    r = r * (1 - w) + w * (0.36 - 0.08 * mouth["wet"] + 0.07 * mouth["crease"] + 0.05 * patch(skin.p, 1.7, 2) + 0.035 * patch(skin.p, 0.6, 3))
    eye = paint_lids(skin, patch, new, r, s["height"])
    save(folder / "layers/eyeliner.png", half(blur(skin.picture(eye["eyeliner"]), 1.5)) * 255)
    smoky = grey(first / "smoky_eye.png")
    save(folder / "layers/smoky_eye.png", half(np.maximum(smoky, skin.picture(eye["smoke"])) * skin.picture(0.12 + 0.88 * eye["free"])) * 255)
    save(folder / "layers/freckles.png", half(skin.picture(s["freckles"])) * 255)
    # What the last pictures need is little, and the rest makes room.
    del eye, smoky, w, mouth
    s = {k: s[k] for k in ("height", "hole", "furrow", "crease", "fold", "sunk")}
    skin.lids.cache_clear()
    new *= 255
    new = filled(skin.picture(new), skin.valid, gpu.read(first / "face_color.png"))
    inside, deep = nostrils(own)
    # The lining is the skin around the opening, but redder, and it gets darker with the depth.
    outside = 1 - grown(inside > 0.02, 6)
    around = blur(new * outside[..., None], 30) / np.maximum(blur(outside.astype(np.float32), 30), 0.02)[..., None]
    lining = around * (row(0.62, 0.42, 0.38) + (row(0.40, 0.23, 0.20) - row(0.62, 0.42, 0.38)) * deep[..., None])
    save(folder / "face_color.png", new + (lining - new) * inside[..., None])
    del new, around, lining, outside, deep
    r = filled(skin.picture(np.clip(r, 0.22, 0.8)), skin.valid, rough)
    save(folder / "face_rough.png", (r + (0.62 - r) * inside) * 255)

    del r, rough
    xy = gpu.read(first / "face_normal.png")[..., :2] / 127.5 - 1
    # The painted relief holds the folds of the lids and the wrinkles. Its fine part goes.
    big, fine = blur(xy, 7), blur(xy, 1.0)
    xy = big + (fine - big) * keep[..., None] * 0.7
    del big, fine, keep
    slope = skin.picture(relief(skin, s["height"]))
    xy = filled(np.clip(xy + slope, -0.75, 0.75), skin.valid, xy) * (1 - inside)[..., None]
    z = np.sqrt(1 - np.minimum((xy**2).sum(-1), 0.95))
    save(folder / "face_normal.png", xp.dstack([xy, z]) * 127.5 + 127.5)

    cavity = grey(first / "face_cavity.png")
    k = blur(cavity, 9).ravel()[skin.at] * (1 - 0.22 * np.clip(s["hole"], 0, 1)) * (1 - 0.05 * s["furrow"]) * (1 - 0.08 * np.clip(s["crease"], 0, 1)) * (1 - 0.35 * s["fold"]) * (1 - 0.09 * s["sunk"])
    k = filled(skin.picture(k), skin.valid, cavity)
    save(folder / "face_cavity.png", (k + (0.75 - k) * inside) * 255)
    print(f"{folder.name}: relief {float(s['height'].std()) * 1000:.0f} micrometres, slope {float(abs(slope[skin.valid]).mean()):.3f}", flush=True)


def grey(f: Path) -> xp.ndarray:
    """A picture without colour at the full size, with values from 0 to 1."""
    return gpu.read(f, "L", SIZE) / 255


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder", type=Path)
    p.add_argument("gender", choices=c.GENDERS)
    for f in fields(Look):
        if f.name != "neck":
            p.add_argument(f"--{f.name}", type=int if f.name == "seed" else float, default=f.default)
    a = vars(p.parse_args())
    build(a.pop("folder").resolve(), a.pop("gender"), Look(**a))
    gpu.finish()
