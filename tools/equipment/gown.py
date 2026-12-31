"""Adds a long pleated skirt, the legs below it and a draped cowl to a garment of plates, as on the robe J of Darth Revan.

    python gown.py build j_m                  makes all parts of the garment, as `build.py` does
    python gown.py guide j_m                  writes the guide of the skirt, as `guides.py` does for a robe
    python gown.py game <mod> j_m             writes the files of the game, as `to_game.py` does

`rebuild.py` starts this program for an outfit file with the field `gown`. `build.py` makes the vest, the sleeves and all plates from the
original without the pieces in `leave`. This program makes the rest from cloth.

The field `gown` has these keys. Heights are in centimetres above the floor, angles in degrees with 0 in front and 180 behind, and lengths in millimetres.

    leave      areas of the original's texture: left, right, bottom, top. Each piece of the original that lies inside one of them is left out.
               The first area holds the skirt, the second one the legs with the boots and the third one the hood on the back
    sleeve     the place along the arm where a new long sleeve begins (1 is the elbow, 2 the wrist). It is for an original whose sleeves end
               at the elbow and leave skin bare above the forearm
    trousers   the legs, as in the layers of `cloth_layers.py`
    boots      the same for the boots
    skirt      top (hidden below the vest), hem, thick, pleats (their number), deep (their depth at the hem), hang (the folds of the cloth between
               them), gather (soft folds in place of the pleats: folds, their even number around the body, deep, their depth at the hem,
               least, their depth at the belt, long, how far below the belt they are fully deep, uneven, how much they differ, sway, how many
               degrees they hang askew, and small, the short gathers at the belt: their number, their depth and how far they run down),
               grid (even triangles for the largest light mesh, only with gather: columns, their number for each fold, and high, the height of
               a row in millimetres), round (over how many millimetres the outline goes in a curve below the belt), room (the least distance to the legs), legs (how much the hem follows the thighs), below (the first name of the
               parts that the skirt hangs from), slit (a hidden opening in the fold in the middle of the back: high, the height of its upper
               end, flap, the degrees that one panel goes on below the other, and under, how far below) and guide (columns, rows, first,
               ease, seat, slip, soft, mean, and the keys test_gap, fold,
               arm, crease, hilt, spread and lap of `guides.py`. apart is the thickness of the simulated cloth. Without it,
               that is half of `thick`. With more, the deep pleats keep more room above the legs. hold
               is a list with one number for each row below the belt, and 0 for the rows after its end: how firmly the bones pull it to its place, from 0 to 1. It is
               `held` in `docs/EQUIPMENT-BUILD.md`. Below 0.5 the pull is weak and gives way to the legs. It keeps a long skirt from
               turning over the body in a fall)
    links      oval rings that hold the skirt: at (angles for the left side), size (width and height), rod (the diameter), strap (the width)
    cowl       edge (the lower edge as angle and height), top (the upper edge in the same way), hood (half of its width, its depth and the
               height of its middle), round (the form of its tip), folds in front and behind, room, thick
"""
from __future__ import annotations

import sys
import time
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import scipy.sparse as sp
from scipy import ndimage

import build
import cloth_layers as cl
import coat
import drape
import fine
import guides
import layout
import onto_body
import parts as pt
import sheets as sh
from common import BUILD, core, save, say

HERE = Path(__file__).resolve().parent
STEP = core.smoothstep


def without(s: fine.Surface, areas: list) -> fine.Surface:
    """The original without the pieces that lie inside one of these areas of its texture."""
    who = s.piece[s.f[:, 0]]
    uv = s.uv.reshape(len(s.f), -1) % 1
    gone = np.zeros(len(s.f), bool)
    for left, right, low, high in areas:
        out = (uv[:, 0::2] < left - 0.01) | (uv[:, 0::2] > right + 0.01) | (uv[:, 1::2] < low - 0.01) | (uv[:, 1::2] > high + 0.01)
        gone |= (np.bincount(who, weights=out.any(1)) < 0.02 * np.bincount(who))[who]
    used, new = np.unique(s.f[~gone], return_inverse=True)
    f = new.reshape(-1, 3)
    say(f"  left out {len(np.unique(who[gone]))} pieces of the original with {int(gone.sum())} triangles")
    return fine.Surface(s.v0[used], s.v[used], f, s.uv[~gone], s.old[~gone], core.pieces(f, len(used)), s.w[used], s.bones)


def with_legs(s: fine.Surface, side: str, low: float) -> fine.Surface:
    """The original with the legs of our body from a height upward, because the charts of the legs need something that they lie on."""
    k = onto_body.skin(side)
    v, f, _, _ = build.tidy(k.v, k.f[((k.v[:, 1] > low) & (k.v[:, 1] < k.crotch - 0.05) & (np.abs(k.v[:, 0]) < 0.3))[k.f].all(1)], [])
    # Pieces with few triangles count as crumbs in `sheets.mended`.
    for _ in range(2):
        v, f, _ = sh.finer(v, f, [])
    # `charts.py` asks the bones which limb a point belongs to.
    j = cl.joints(side)
    share = np.zeros((len(v), len(s.bones)), s.w.dtype)
    limb = np.where(v[:, 1] > j["shin_l"][1], "thigh_g", np.where(v[:, 1] > j["foot_l"][1], "shin_g", "foot_g"))
    share[np.arange(len(v)), [s.bones.index(("l" if x > 0 else "r") + b) for x, b in zip(v[:, 0], limb)]] = 1
    f = np.r_[s.f, f + len(s.v)]
    more = len(f) - len(s.f)
    return fine.Surface(np.r_[s.v0, v], np.r_[s.v, v], f, np.r_[s.uv, np.zeros((more, 3, 2), s.uv.dtype)], np.r_[s.old, np.zeros(more, s.old.dtype)], core.pieces(f, len(s.v) + len(v)), np.r_[s.w, share], s.bones)


def long_sleeves(s: fine.Surface, side: str, place: float) -> fine.Surface:
    """The original with sleeves that go on to the wrists. Its own sleeves end below the elbow, and a second piece begins there for the forearm
    and the hand, so skin shows between the two. The sleeve is cut at `place` along the arm, where 1 is the elbow and 2 the wrist, and a
    new tube follows from there. The tube gets the width of the second piece, which goes away."""
    on = np.where(s.v[:, 0] > 0, 1, -1)
    at, far = np.zeros(len(s.v)), np.zeros(len(s.v))
    for sign in (1, -1):
        at[on == sign], far[on == sign], _ = cl.limb(side, "arm", s.v[on == sign], sign)
    arm = far < 0.15
    lower = np.zeros(len(s.v), bool)
    for k in np.unique(s.piece):
        i = s.piece == k
        lower |= i & (at[i].min() > 1.05) & (np.median(at[i]) > 1.3)
    if not lower.any():
        raise SystemExit("The original has no pieces of its own for the forearms, so its sleeves cannot be made longer.")
    j = cl.joints(side)
    a, b = (np.asarray(j[k], float) for k in cl.LINES["arm"][1])
    long = np.linalg.norm(b - a)
    steps = np.linspace(place, 2.06, int((2.06 - place) * long / 0.005))[1:]
    bins = np.linspace(1.3, 1.9, 13)
    width = [np.median(far[lower & arm & (np.abs(at - t) < 0.04)]) for t in bins]
    f = s.f[~lower[s.f].any(1)]
    d = np.where(arm, (place - at) * long, 1.0)
    v, f, (v0, w), d = build.cut(s.v, f, [s.v0, s.w], d, 1.5e-3)
    v, f, (v0, w, d), _ = build.tidy(v, f[(d[f] >= 0).all(1) & (d[f] > 0).any(1)], [v0, w, d])
    for sign in (1, -1):
        e = core.open_edges(f)
        e = e[(d[e] == 0).all(1) & (v[e, 0].mean(1) * sign > 0)]
        # `open_edges` does not tell the direction of an edge, so it comes from the triangles.
        code = lambda a: a[:, 0].astype(np.int64) * len(v) + a[:, 1]  # noqa: E731, B023
        e = np.where(np.isin(code(e), code(np.r_[f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]))[:, None], e, e[:, ::-1])
        ring, new = np.unique(e, return_inverse=True)
        new = new.reshape(-1, 2)
        start, way = a * [sign, 1, 1], (b - a) * [sign, 1, 1]
        t0 = (v[ring] - start) @ way / long ** 2
        out = v[ring] - start - t0[:, None] * way
        wide = np.linalg.norm(out, axis=1)
        n = len(ring)
        x, tri, low = [], [], ring
        for k, t in enumerate(steps):
            share = STEP(place, place + 0.3, t)
            r = wide * (1 - share) + np.interp(t, bins, width) * share
            x.append(start + (t0 + (t - place))[:, None] * way + out * (r / wide)[:, None])
            up = len(v) + k * n + np.arange(n)
            tri += [np.stack([low[new[:, 1]], low[new[:, 0]], up[new[:, 0]]], 1), np.stack([low[new[:, 1]], up[new[:, 0]], up[new[:, 1]]], 1)]
            low = up
        x = np.concatenate(x)
        own = np.zeros((len(x), w.shape[1]), w.dtype)
        own[:, s.bones.index(("l" if sign > 0 else "r") + "forearm_g")] = 1
        v0 = np.r_[v0, np.tile(v0[ring] - v[ring], (len(steps), 1)) + x]
        v, w, d, f = np.r_[v, x], np.r_[w, own], np.r_[d, np.ones(len(x))], np.r_[f, *tri]
        say(f"  a sleeve goes on to the wrist from a ring of {n} points")
    return fine.Surface(v0, v, f, np.zeros((len(f), 3, 2), s.uv.dtype), np.zeros(len(f), s.old.dtype), core.pieces(f, len(v)), w, s.bones)


def without_legs(out: dict, high: float) -> dict:
    """The garment without the part of the suit that lies below a height. The cloth of `layers` takes its place."""
    v, f = out["v"], out["f"]
    gone = (out["part"] < 0) & ((v[f, 1] < high) & (np.abs(v[f, 0]) < 0.3)).all(1)
    used, new = np.unique(f[~gone], return_inverse=True)
    number = np.full(len(v), -1)
    number[used] = np.arange(len(used))
    say(f"  left out {int(gone.sum())} triangles of the suit below {100 * high:.0f} cm")
    out = {k: a[used] if len(a) == len(v) else a[~gone] if len(a) == len(f) else a for k, a in out.items()}
    return {**out, "f": new.reshape(-1, 3), **{k: number[out[k]] for k in ("merge", "foot", "flat")}}


def only(o: dict, areas: list, go, legs: float = 0.0, sleeve: float = 0.0):
    """Runs `go` while the original has no pieces in these areas. It gets the legs of our body from the height `legs` upward, and with
    `sleeve` it gets long sleeves from that place along the arm."""
    whole = fine.load
    arms = lambda s: long_sleeves(s, o["side"], sleeve) if sleeve else s  # noqa: E731
    fine.load = lambda *a: with_legs(arms(without(whole(*a), areas)), o["side"], legs)
    try:
        return go()
    finally:
        fine.load = whole


# ------------------------------------------------ the skirt


def hull(at: np.ndarray, r: np.ndarray) -> np.ndarray:
    """The smallest line without a hollow that lies nowhere below `r`."""
    keep = []
    for k in range(len(at)):
        while len(keep) > 1 and (r[keep[-1]] - r[keep[-2]]) * (at[k] - at[keep[-2]]) <= (r[k] - r[keep[-2]]) * (at[keep[-1]] - at[keep[-2]]):
            keep.pop()
        keep.append(k)
    return np.interp(at, at[keep], r[keep])


class Gown:
    """A closed skirt on a map of the angle and the height. Its form comes from the original, and its pleats are new."""

    def __init__(self, o: dict, legs, band) -> None:
        p = self.p = o["gown"]["skirt"]
        self.axis = np.array([0, 0, p.get("middle", -15) / 1000])
        self.top, self.hem = p["top"] / 100, p["hem"] / 100
        s = fine.load(o["game"], o["model"], o["side"])
        left, right, low, high = o["gown"]["leave"][0]
        at = s.uv.mean(1) % 1
        x = s.v[np.unique(s.f[(at[:, 0] > left) & (at[:, 0] < right) & (at[:, 1] > low) & (at[:, 1] < high)])]
        u, r = self.polar(x)
        self.gu, self.gy = np.arange(0, 360, 3.0), np.arange(self.hem - 0.04, self.top + 0.03, 0.01)
        uu, yy = np.meshgrid(self.gu, self.gy, indexing="ij")
        flat = lambda u, y: np.c_[np.sin(np.radians(u)) * 0.2, np.cos(np.radians(u)) * 0.2, y]  # noqa: E731
        # Both sides get the same form.
        d, i = core.B.cKDTree(flat(np.r_[u, -u], np.r_[x[:, 1], x[:, 1]])).query(flat(uu.ravel(), yy.ravel()), k=40)
        w = 1 / (d + 0.01) ** 2
        got = ((np.r_[r, r][i] * w).sum(1) / w.sum(1)).reshape(uu.shape)
        got = ndimage.gaussian_filter(got, (4, 4), mode=("wrap", "nearest"))
        # The skirt may be narrower than the original at its hem, by `narrow` millimetres on each side.
        got = got - p.get("narrow", 0) / 1000 * STEP(0.0, 1.0, (self.top - self.gy) / (self.top - self.hem))
        # The legs need room.
        lu, lr = self.polar(legs)
        inner = np.zeros_like(got)
        on = (legs[:, 1] > self.gy[0]) & (legs[:, 1] < self.gy[-1])
        np.maximum.at(inner, (np.round(lu[on] / 3).astype(int) % 120, np.round((legs[on, 1] - self.gy[0]) / 0.01).astype(int).clip(0, len(self.gy) - 1)), lr[on])
        got = np.maximum(got, np.where(inner > 0, ndimage.maximum_filter(inner, 5, mode=("wrap", "nearest")) + p.get("room", 12) / 1000, 0))
        # Heavy cloth hangs in a straight line over a hollow, so no place lies further in than the line between two others.
        if p.get("straight"):
            got = np.array([hull(self.gy, r) for r in got])
        # The upper end lies behind the band of the vest, and the cloth comes out from there.
        near = band[band[:, 1] < band[:, 1].min() + 0.03]
        bu, br = self.polar(near)
        self.low = float(near[:, 1].min())
        wall = np.array([br[np.abs((bu - a + 180) % 360 - 180) < 5].min(initial=9) for a in self.gu])
        wall = ndimage.gaussian_filter1d(ndimage.minimum_filter1d(wall, 3, mode="wrap"), 1.5, mode="wrap") - p["thick"] / 2000 - 0.0012
        down = np.maximum(self.low - self.gy, 0)
        got = np.minimum(np.maximum(got, wall[:, None] * (down > 0)), wall[:, None] + p.get("flare", 0.5) * down)
        # The seat stands out right below the band, more than the flare allows.
        seat = np.where(inner > 0, ndimage.maximum_filter(inner, 3, mode=("wrap", "nearest")) + p["thick"] / 2000 + p.get("clear", 7) / 1000, 0)
        got = np.maximum(got, seat * (down > 0))
        for k in range(len(self.gy) - 2, -1, -1):
            got[:, k] = np.maximum(got[:, k], got[:, k + 1])
        got = ndimage.gaussian_filter(got, (2, 2.5), mode=("wrap", "nearest"))
        # The smoothing draws the cloth inward below the band. With `cover` it stays outside the legs there.
        if p.get("cover"):
            got = np.maximum(got, ndimage.gaussian_filter1d(ndimage.maximum_filter1d(seat, 3, axis=0, mode="wrap"), 1.5, axis=0, mode="wrap") * (down > 0))
        # `cover` and the flare leave corners where they end. With `round` the outline goes over them in a curve and still stays outside the legs.
        if p.get("round"):
            most = np.maximum(seat, wall[:, None]) * (down > 0)
            soft = [ndimage.gaussian_filter(got, (2, much * p["round"] / 10), mode=("wrap", "nearest")) for much in (1, 3)]
            # The long way down to the hem gets a longer curve than the hips.
            got = soft[0] + (soft[1] - soft[0]) * STEP(0.1, 0.35, down)
            lacks = np.maximum(most - got, 0)
            got = got + np.maximum(ndimage.gaussian_filter(ndimage.maximum_filter(lacks, (3, 3), mode=("wrap", "nearest")), (1.5, p["round"] / 20), mode=("wrap", "nearest")), lacks)
        self.radius = np.where(self.gy[None] > self.low - 0.004, wall[:, None], got)
        self.bones = s

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[:, 0], q[:, 2])) % 360, np.hypot(q[:, 0], q[:, 2])

    def reach(self, u, y):
        wide = np.pad(self.radius, ((4, 4), (0, 0)), mode="wrap")
        return ndimage.map_coordinates(wide, [np.asarray(u) % 360 / 3 + 4, np.clip((np.asarray(y) - self.gy[0]) / 0.01, 0, len(self.gy) - 1.001)], order=1, mode="nearest")

    def folds(self, u, y, pleats: float = 1.0):
        """Knife pleats that all look away from the front, and softer folds of the cloth between them."""

        p, down = self.p, np.maximum(self.low - y, 0)
        if "gather" in p:
            return self.gathered(u, down)
        rng = np.random.default_rng(p.get("seed", 6))
        half = p["pleats"] // 2
        # Pleats with a little uneven width. The right half is the mirror image of the left one.
        way = np.cumsum(np.r_[0, rng.uniform(0.85, 1.15, half)])
        at = way / way[-1] * 180
        a = 180 - np.abs(np.asarray(u) % 360 - 180)
        a = np.clip(a + 1.6 * np.sin(down * 7 + 5 * np.round(a / 15)) * STEP(0.1, 0.6, down) * STEP(2, 12, a) * STEP(178, 168, a), 0, 179.999)
        k = np.searchsorted(at, a, side="right") - 1
        t = (a - at[k]) / (at[k + 1] - at[k])
        # The upper layer rises slowly and ends in a fold, below which the next one lies.
        saw = np.where(t < 0.86, t / 0.86, 1 - STEP(0.86, 1.0, t))
        tall = p.get("least", 2.5) / 1000 + (p["deep"] - p.get("least", 2.5)) / 1000 * STEP(0.02, 0.75, down)
        q = p.get("hang", {})
        like = SimpleNamespace(p={"seed": q.get("seed", 3), "space": q.get("space", 130), "fold": 1000}, mean=0.22, hoop=SimpleNamespace(lower=lambda u: self.low))
        wave = cl.Skirt.hang(like, np.c_[np.radians(np.asarray(u) % 360) * 0.22, y])
        return (saw * tall * pleats + wave * q.get("deep", 14) / 1000 * STEP(0.08, 0.8, down)) * STEP(0.002, 0.03, down)

    def gathered(self, u, down):
        """Soft folds of cloth that is gathered at the belt. They are waves with round backs and round valleys, so no part of the cloth ever
        lies over another one, also when the skirt gets narrower. The right half is the mirror image of the left one."""
        p = self.p["gather"]

        def waves(count: int, seed: int, uneven: float, sway: float):
            """The waves between 0 and 1, and the uneven depth of the folds. There is a back in front, one behind, and `count` around the body."""
            at, tall = self.backs(count, seed, uneven)
            b = self.along(u, down, seed, sway)
            k = np.clip(np.searchsorted(at, b, side="right") - 1, 0, count // 2 - 1)
            t = np.clip((b - at[k]) / (at[k + 1] - at[k]), 0, 1)
            # The backs are a little broader than the valleys.
            wave = 0.5 + 0.5 * np.cos(2 * np.pi * t)
            return wave ** 0.85 * (tall[k] + (tall[k + 1] - tall[k]) * STEP(0, 1, t))

        out = waves(p["folds"], p.get("seed", 5), p.get("uneven", 0.25), p.get("sway", 2.5)) * (p.get("least", 3) + (p["deep"] - p.get("least", 3)) * STEP(0.0, p.get("long", 700) / 1000, down))
        if "small" in p:
            count, deep, ends = p["small"]
            out = out + waves(count, p.get("seed", 5) + 1, 0.3, 0.5) * deep * np.exp(-((down / (ends / 1000)) ** 2))
        return out / 1000 * STEP(0.0, 0.035, down)

    @staticmethod
    def backs(count: int, seed: int, uneven: float):
        """Where the backs of `count` folds lie, from 0 in front to 180 behind, and how tall they are."""
        rng, half = np.random.default_rng(seed), count // 2
        at = np.cumsum(np.r_[0, rng.uniform(1 - uneven, 1 + uneven, half)])
        return at / at[-1] * 180, rng.uniform(1 - 1.4 * uneven, 1, half + 1)

    def along(self, u, down, seed: int, sway: float):
        """How far around the body a place lies, from 0 in front to 180 behind. The folds are evenly wide along the hem and not in degrees,
        because the skirt is much wider than deep. They hang a little askew. The way changes slowly from fold to fold, and not at all in front
        and behind."""
        turn, r = np.arange(0, 181, 3.0), self.radius[:61, 4]
        long = np.r_[0, np.cumsum(np.hypot(np.diff(r), np.radians(3) * (r[1:] + r[:-1]) / 2))]
        a = np.interp(180 - np.abs(np.asarray(u) % 360 - 180), turn, long / long[-1] * 180)
        return a + sway * np.sin(down * 5 + a * 0.045 + seed) * STEP(0.05, 0.5, down) * np.sin(np.radians(a)) ** 0.5

    def grid(self) -> np.ndarray:
        """Few triangles over the points of `sheet`, for the largest light mesh. Their columns follow the backs and the valleys of the folds, and
        their rows are nearly evenly high. The simplifier of `light.py` would leave triangles of half a metre there, which run askew over the folds. The
        game would then bend them through each other."""
        p, q = self.p["grid"], self.p["gather"]
        n, u, y = self.size
        i = np.arange(n * len(y)).reshape(n, len(y))
        # The rows are half as high where the outline turns downward below the belt.
        way = np.cumsum(np.r_[0, np.diff(-y) * np.where(y[1:] > self.low - 0.1, 2, 1)])
        rows = np.unique(np.interp(np.linspace(0, way[-1], int(round(way[-1] * 1000 / p["high"])) + 1), way, np.arange(len(y))).round().astype(int))
        # One row begins at the upper end of the slit.
        tip = int(np.nonzero(y < self.p["slit"]["high"] / 100)[0][0]) - 1 if "slit" in self.p else -1
        if tip >= 0:
            rows[np.abs(rows - tip).argmin()] = tip
        at = self.backs(q["folds"], q.get("seed", 5), q.get("uneven", 0.25))[0]
        half = np.r_[(at[:-1, None] + np.diff(at)[:, None] * np.arange(p["columns"]) / p["columns"]).ravel(), 180]
        want = np.r_[half, 360 - half[-2:0:-1]]
        left = u <= 180
        ids = np.empty((len(want), len(rows)), int)
        for j, row in enumerate(rows):
            b = self.along(u, np.full(n, max(self.low - y[row], 0)), q.get("seed", 5), q.get("sway", 2.5))
            ids[:, j] = i[np.round(np.interp(want, np.where(left, b, 360 - b), np.arange(n))).astype(int), row]
        assert (np.diff(ids, axis=0) > 0).all(), "two columns of the grid are the same"
        a, c = ids[:, :-1], ids[:, 1:]
        b, d = np.roll(ids, -1, 0)[:, :-1], np.roll(ids, -1, 0)[:, 1:]
        if tip >= 0:
            # Behind the slit begins the edge of the other panel, and the flap goes on below it.
            mine, flap = self.other
            middle, j = len(half) - 1, int(np.nonzero(rows == tip)[0][0])
            a, c = a.copy(), c.copy()
            a[middle, j + 1 :], c[middle, j:] = mine[rows[j + 1 : -1] - tip - 1], mine[rows[j + 1 :] - tip - 1]
            steps = np.unique(np.linspace(0, len(flap) - 1, 3).astype(int))
            low = flap[steps][:, rows[j + 1 :] - tip - 1]
        v = self.points
        quads = [np.stack([a, c, b, d], -1).reshape(-1, 4)]
        more = []
        if tip >= 0:
            quads.append(np.stack([low[:-1, :-1], low[:-1, 1:], low[1:, :-1], low[1:, 1:]], -1).reshape(-1, 4))
            more = [np.stack([np.full(len(low) - 1, i[flap[0, 0] // len(y), tip]), low[:-1, 0], low[1:, 0]], 1)]
        a, c, b, d = np.concatenate(quads).T
        # Each field is cut along its shorter way.
        way = np.linalg.norm(v[a] - v[d], axis=1) <= np.linalg.norm(v[b] - v[c], axis=1)
        f = np.r_[np.where(way[:, None], np.c_[a, c, d], np.c_[a, c, b]), np.where(way[:, None], np.c_[a, d, b], np.c_[b, c, d])]
        f = np.concatenate([f, *more])
        return f[:, ::-1] if self.turned else f

    def point(self, u, y, more=0.0):
        r = self.reach(u, y) + self.folds(u, y) + more
        a = np.radians(u)
        return self.axis + np.stack([np.sin(a) * r, y, np.cos(a) * r], -1)

    def sheet(self, size: float = 0.0045):
        n = int(round(2 * np.pi * self.radius[:, 0].max() / size / 4)) * 4
        rows = int((self.top - self.hem) / 0.006) + 1
        u, y = np.meshgrid(np.arange(n) * 360 / n, np.linspace(self.top, self.hem, rows), indexing="ij")
        v = self.point(u.ravel(), y.ravel())
        i = np.arange(n * rows).reshape(n, rows)
        a, b, c, d = i[:, :-1], np.roll(i, -1, 0)[:, :-1], i[:, 1:], np.roll(i, -1, 0)[:, 1:]
        f = np.stack([np.stack([a, c, d], -1), np.stack([a, d, b], -1)], 2).reshape(-1, 3)
        if "slit" in self.p:
            v, f = self.slit(v, f, i, u[:, 0], y[0])
        self.size, self.points = (n, u[:, 0], y[0]), v
        self.turned = ((v - self.axis) * core.normals(v, f))[:, [0, 2]].sum() < 0
        if self.turned:
            f = f[:, ::-1]
        return v, f

    def slit(self, v, f, i, u, y):
        """Opens the sheet in the fold in the middle of the back. The panel on the character's left side goes on below the other one, so that
        nothing shows between the two at rest. `i` has the number of each point, with one row for each angle `u` and one column for each height `y`."""
        p = self.p["slit"]
        high, wide, under = p["high"] / 100, p.get("flap", 8.0), p.get("under", 4.2) / 1000
        c = int(np.abs(u - 180).argmin())
        low = np.nonzero(y < high)[0]
        # The panels part slowly below the upper end of the slit.
        deep = under * STEP(0.0, 0.04, high - y)
        part = lambda a: STEP(-2.5, -0.2, a - 180)  # noqa: E731
        for k in np.nonzero((u > 177) & (u <= 180.01))[0]:
            a = np.radians(u[k])
            v[i[k]] -= np.stack([np.sin(a) * deep, 0 * deep, np.cos(a) * deep], -1) * part(u[k])
        # The other panel gets an edge of its own.
        mine = len(v) + np.arange(len(low))
        own = np.full(len(y), -1)
        own[low] = mine
        edge = self.point(np.full(len(low), 180.4), y[low])
        at = np.isin(f, i[c, low]) & (np.isin(f, i[c + 1]).any(1))[:, None]
        back = {int(a): int(b) for a, b in zip(i[c, low], mine)}
        f = f.copy()
        f[at] = [back[int(k)] for k in f[at]]
        v = np.r_[v, edge]
        # The flap begins as a point at the upper end of the slit.
        steps = max(3, int(round(np.radians(wide) * 0.23 / 0.0045)))
        broad = wide * np.clip((high - y[low]) / 0.06, 0.15, 1)
        t = np.arange(1, steps + 1) / steps
        uu, yy = 180 + broad[None] * t[:, None], np.repeat(y[low][None], steps, 0)
        r = self.reach(uu, yy) + self.folds(uu.ravel(), yy.ravel(), 0.0).reshape(uu.shape) - deep[low][None]
        a = np.radians(uu)
        flap = self.axis + np.stack([np.sin(a) * r, yy, np.cos(a) * r], -1)
        ids = np.r_[i[c, low][None], len(v) + np.arange(steps * len(low)).reshape(steps, -1)]
        a, b, d, e = ids[:-1, :-1], ids[1:, :-1], ids[:-1, 1:], ids[1:, 1:]
        more = np.stack([np.stack([a, d, e], -1), np.stack([a, e, b], -1)], 2).reshape(-1, 3)
        tip = np.full(steps, i[c, low[0] - 1])
        self.other = mine, ids
        return np.r_[v, flap.reshape(-1, 3)], np.r_[f, more, np.stack([tip, ids[:-1, 0], ids[1:, 0]], 1)]


# ------------------------------------------------ the rings that hold the skirt


def tube(line: np.ndarray, r: float, around: int = 10):
    """A closed tube along a closed flat line in the plane of x and y."""
    n = len(line)
    way = core.unit(np.roll(line, -1, 0) - np.roll(line, 1, 0))
    side = np.c_[way[:, 1], -way[:, 0], np.zeros(n)]
    a = np.arange(around) * 2 * np.pi / around
    v = line[:, None] + r * (np.cos(a)[None, :, None] * side[:, None] + np.sin(a)[None, :, None] * np.array([0, 0, 1.0]))
    i = np.arange(n * around).reshape(n, around)
    p, q, s, t = i, np.roll(i, -1, 0), np.roll(np.roll(i, -1, 0), -1, 1), np.roll(i, -1, 1)
    return v.reshape(-1, 3), outward(v.reshape(-1, 3), np.stack([np.stack([p, q, s], -1), np.stack([p, s, t], -1)], 2).reshape(-1, 3))


def slab(wide: float, high: float, thick: float, corner: float, r: float = 0.0009):
    """A flat piece with rounded corners and a rounded upper edge, whose lower side is open."""
    c = np.linspace(0, np.pi / 2, 6)
    q = [(sx * (wide / 2 - corner) + corner * np.cos(a), sy * (high / 2 - corner) + corner * np.sin(a)) for sx, sy, b in ((1, 1, 0), (-1, 1, 1), (-1, -1, 2), (1, -1, 3)) for a in c + b * np.pi / 2]
    q = np.array(q)
    rows = [(0.0, 0.0)] + [(r * (1 - np.cos(a)), thick - r + r * np.sin(a)) for a in np.linspace(0, np.pi / 2, 4)]
    way = core.unit(np.roll(q, -1, 0) - np.roll(q, 1, 0))
    side = np.c_[way[:, 1], -way[:, 0]]
    v = np.concatenate([np.c_[q - side * k, np.full(len(q), z)] for k, z in rows] + [[[0, 0, thick]]])
    n, i = len(q), np.arange(len(q) * len(rows)).reshape(len(rows), len(q))
    p, s, t, u = i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]
    f = np.stack([np.stack([p, s, t], -1), np.stack([p, t, u], -1)], 2).reshape(-1, 3)
    return v, np.r_[f, np.c_[i[-1], np.roll(i[-1], -1), np.full(n, len(v) - 1)]]


def dome(size: float, high: float, around: int = 14, rows: int = 4):
    """The head of a rivet."""
    a = np.arange(around) * 2 * np.pi / around
    b = np.linspace(0, np.pi / 2, rows + 1)[:-1]
    v = np.concatenate([np.c_[np.cos(a) * size / 2 * np.cos(c), np.sin(a) * size / 2 * np.cos(c), np.full(around, high * np.sin(c))] for c in b] + [[[0, 0, high]]])
    i = np.arange(around * rows).reshape(rows, around)
    p, s, t, u = i[:-1], np.roll(i, -1, 1)[:-1], np.roll(i, -1, 1)[1:], i[1:]
    return v, np.r_[np.stack([np.stack([p, s, t], -1), np.stack([p, t, u], -1)], 2).reshape(-1, 3), np.c_[i[-1], np.roll(i[-1], -1), np.full(around, len(v) - 1)]]


def outward(v, f):
    q = v[f]
    return f if np.einsum("ij,ij->i", q[:, 0], np.cross(q[:, 1], q[:, 2])).sum() > 0 else f[:, ::-1]


def links(g: Gown, p: dict, outer) -> list:
    """The oval rings and their leather tabs all around the upper edge of the skirt. Gives the names, the materials, the points and the triangles."""
    wide, high = (k / 1000 for k in p.get("size", [22, 36]))
    rod, strap = p.get("rod", 4.5) / 1000, p.get("strap", 16) / 1000
    a = np.linspace(0, 2 * np.pi, 48, endpoint=False)
    power = lambda x: np.sign(x) * np.abs(x) ** 0.62  # noqa: E731
    oval = np.c_[power(np.cos(a)) * (wide - rod) / 2, power(np.sin(a)) * (high - rod) / 2, np.zeros(48)]
    ring, tab = tube(oval, rod / 2), rod + 0.003
    # The upper tab comes out from below the vest and goes around the upper bar of the ring, and the lower one holds the ring to the cloth.
    one = [("link", p.get("material", "steel"), [(*ring, (0, 0, rod / 2 + 0.0008))]),
           ("tab", p.get("leather", "strap"), [(*slab(strap, 0.024, tab, 0.0015), (0, high / 2 + 0.0055, 0)), (*slab(strap * 0.92, 0.032, tab, 0.0045), (0, -high / 2 - 0.0095, 0))]),
           ("rivet", p.get("material", "steel"), [(*dome(0.006, 0.0022), (0, -high / 2 - 0.0165, tab - 0.0002))])]
    middle = g.low - 0.010 - high / 2
    made = {name: ([], [], material, [0]) for name, material, _ in one}
    tree = core.B.cKDTree(outer)
    for u in [q for b in p["at"] for q in ((b,) if b in (0, 180) else (b, 360 - b))]:
        way = np.array([np.sin(np.radians(u)), 0, np.cos(np.radians(u))])
        ys = np.linspace(middle - 0.035, middle + 0.026, 12)
        # The frame leans with the cloth and lies on its highest folds.
        spots = [outer[tree.query_ball_point(g.point(np.array([u]), np.array([y]))[0], 0.012)] for y in ys]
        far = np.array([((q - g.axis) @ way).max() if len(q) else np.nan for q in spots])
        ok = np.isfinite(far)
        lean, start = np.polyfit(ys[ok], far[ok], 1)
        start += np.maximum(far[ok] - (lean * ys[ok] + start), 0).max()
        up = core.unit(np.array([[way[0] * lean, 1.0, way[2] * lean]]))[0]
        side = np.array([way[2], 0, -way[0]])
        out = np.cross(side, up)
        out *= np.sign(out @ way)
        side = np.cross(up, out)
        at = g.axis + way * (lean * middle + start) + np.array([0, middle, 0])
        for name, _, forms in one:
            v, f, _, count = made[name]
            for x, t, move in forms:
                x = x + np.array(move)
                v.append(at + x[:, :1] * side + x[:, 1:2] * up + x[:, 2:] * out)
                f.append(t + count[0])
                count[0] += len(x)
    return [(name, material, np.concatenate(v), np.concatenate(f)) for name, (v, f, material, _) in made.items()]


# ------------------------------------------------ the cowl


def cover(x, f, sheets: list, far: float = 0.08, reach: float = 0.025, rounds: int = 6):
    """Lifts a sheet smoothly over several open sheets at once. `sheets` holds points, triangles, and the room in metres above them.

    `cl.above` does this for one sheet that is near. Here the sheet may start up to `far` metres below the others."""
    long = float(np.median(np.linalg.norm(x[f[:, 0]] - x[f[:, 1]], axis=1)))
    solve = cl.solver(sp.eye(len(x)) + (reach / long) ** 2 / 6 * core.edge_laplacian(x, f)).solve
    below = []
    for g, h, room in sheets:
        rim = np.zeros(len(g), bool)
        rim[layout.rim_of(h).ravel()] = True
        below.append((core.B.Surface(g, h, 16), core.B.cKDTree(g), rim[h].any(1), room))
    for _ in range(rounds):
        n = core.unit(build.even(x, f, core.normals(x, f), 0.02))
        need = np.zeros(len(x))
        for surf, tree, open_, room in below:
            near = np.nonzero(tree.query(x, distance_upper_bound=far)[0] < far)[0]
            if not len(near):
                continue
            _, tri, _, d = surf.closest(x[near], n[near], far)
            on = ~open_[tri] & (np.abs(d) < far) & ((surf.fn[tri] * n[near]).sum(1) > 0.3)
            need[near] = np.maximum(need[near], np.where(on, np.clip(room - d, 0, far), 0))
        if need.max() < 3e-4:
            break
        up = need.copy()
        for _ in range(12):
            q = np.maximum(solve(up), 0)
            up += np.maximum(need - q, 0)
        x = x + q[:, None] * n
    return x


class Cowl:
    """A wide collar that lies in folds on the chest and the shoulders and ends behind as a pointed hood."""

    def __init__(self, w: cl.Work, p: dict) -> None:
        self.w, self.p, self.neck = w, p, cl.joints(w.side)["neck"]

    def polar(self, x):
        q = x - self.neck
        return np.abs(np.degrees(np.arctan2(q[:, 0], q[:, 2]))), np.hypot(q[:, 0], q[:, 2])

    hood = lambda self, x: coat.Coat.hood(SimpleNamespace(p={"shawl": self.p}), x)  # noqa: E731

    def inside(self, x):
        """How far inside the outline a place lies, in metres."""
        p, (u, r) = self.p, self.polar(x)
        low, high = (np.interp(u, *np.array(p[k], float).T) / 100 for k in ("edge", "top"))
        front = np.minimum(x[:, 1] - low, p.get("wide", 190) / 1000 - r)
        back = np.where(x[:, 2] < self.neck[2] + 0.01, (1 - self.hood(x)) * 0.5 * (p["hood"][0] + p["hood"][1]) / 1000, -0.3)
        k = 0.010
        return np.minimum(k * np.log(np.exp(np.clip(front, -0.3, 0.3) / k) + np.exp(np.clip(back, -0.3, 0.3) / k)), high - x[:, 1])

    def lift(self, x):
        """Heavy rolls that sag in front, and the folds of the hood behind."""
        p, (u, r) = self.p, self.polar(x)
        low, high = (np.interp(u, *np.array(p[k], float).T) / 100 for k in ("edge", "top"))
        behind = STEP(80, 125, u)
        turn = np.arctan2(x[:, 0], x[:, 2] - self.neck[2])
        s = (x[:, 1] - low) / np.maximum(high - low, 0.02) + 0.10 * np.sin(turn * 2.3 + 0.7) + 0.05 * np.sin(turn * 5.1 + 2.0)
        rho = self.hood(x) + 0.02 * np.sin(x[:, 0] * 23 + 1.1) + 0.012 * np.sin(x[:, 0] * 41 + x[:, 1] * 17)
        out = np.zeros(len(x))
        for t, share in ((s, 1 - behind), (1 - rho, behind)):
            for at, wide, tall in p["folds" if t is s else "folds_back"]:
                q = (t - at) / wide
                # Each fold hangs over on its lower side.
                out += share * tall / 1000 * np.where(q < 0, np.exp(-((q / 0.55) ** 2)), np.exp(-((q / 1.25) ** 2)))
        return out

    GRID, BOX = 0.005, np.array([[-0.33, 1.15, -0.24], [0.33, 1.66, 0.22]])

    def around(self):
        """The distance to the body in a grid, less the room between the body and the cowl."""
        w, p, grid, box = self.w, self.p, self.GRID, self.BOX
        near = drape.Solid(w.skin.v, w.skin.f, grid=grid, box=box, whole_box=True).field
        # `room` is one number, or a list of heights and numbers. With a list the cowl can lie wide on the shoulders and close to the neck.
        room = np.array([[0, p.get("room", 16)]] if np.isscalar(p.get("room", 16)) else p["room"], float)
        y = box[0][1] + grid * np.arange(near.shape[1])
        skin, near = near, near - np.interp(y, room[:, 0] / 100, room[:, 1] / 1000)[None, :, None]
        if "stand" in p:
            # Above this height the cowl is a standing collar. It keeps the form of the neck there and leans with the neck, but it does not
            # follow the skin forward under the chin.
            j, k = cl.joints(w.side), int(np.searchsorted(y, p["stand"] / 100))
            lean = (j["head"] - j["neck"])[2] / (j["head"] - j["neck"])[1]
            # Only the front needs this. At the sides the cut at this height still holds the slope of the shoulders, and a collar with that
            # form would stand out as a shelf there and tear.
            across, deep = (box[0][n] + grid * np.arange(near.shape[n]) for n in (0, 2))
            side = STEP(50, 85, np.abs(np.degrees(np.arctan2(across[:, None], deep[None] - self.neck[2]))))
            for i in range(k + 1, len(y)):
                stand = np.minimum(ndimage.shift(near[:, k], (0, lean * (i - k)), order=1, mode="nearest"), skin[:, i] - 0.004)
                near[:, i] = stand * (1 - side) + near[:, i] * side
        return near

    def taut(self, x, f, below: list, span: float):
        """Lays the sheet over everything below it as heavy cloth lies, which spans a hollow and does not show each plate. The body and the
        sheets below become one form, all hollows of it that are narrower than `span` metres are filled, and each point moves out to that form."""
        grid, box = self.GRID, self.BOX
        near = self.around()
        at = np.stack(np.meshgrid(*(box[0][k] + grid * np.arange(near.shape[k]) for k in range(3)), indexing="ij"), -1)
        for g, h, room in below:
            near = np.minimum(near, core.B.cKDTree(g[np.unique(h)]).query(at, distance_upper_bound=0.15, workers=2)[0].clip(max=0.15) - room)
        # The grid has to be wider than the span, or the filling would stop at its edge.
        wide = int(span / grid) + 2
        near = np.pad(near, wide, mode="edge")
        form = np.minimum(near, span - (ndimage.distance_transform_edt(near < span) - 0.5) * grid)
        steps, one = np.arange(0, 0.08, 0.002), np.arange(len(x))

        def out(x, n, form):
            """How far each point has to go along `n` to leave the form for the first time. Later the way could enter the filled hollow between
            the shoulder and the head."""
            value = np.stack([ndimage.map_coordinates(form, ((x + n * t - box[0]) / grid + wide).T, order=1, mode="nearest") for t in steps], 1)
            inside = value < 0
            gone = ~inside & (np.cumsum(inside, 1) > 0)
            last = np.where(gone.any(1), np.argmax(gone, 1) - 1, np.where(inside.any(1), len(steps) - 1, 0))
            here, after = value[one, last], value[one, np.minimum(last + 1, len(steps) - 1)]
            # The exact place lies between two steps. Without this the cloth gets rings, like the lines of a map.
            return np.where(inside.any(1), steps[last] + 0.002 * np.clip(here / np.minimum(here - after, -1e-9), 0, 1), 0.0)

        n = core.unit(build.even(x, f, core.normals(x, f), 0.05))
        x = x + n * fine.fair(out(x, n, ndimage.gaussian_filter(form, 0.012 / grid))[:, None], f, 0.012, v=x)
        # A narrow peak can still stand out of the smooth form. Its whole surroundings rise with it, so that it leaves no knob in the cloth.
        # `cover` cannot do this. It goes by the direction of the nearest triangle, and above the upper edge of a sheet that is wrong.
        n = core.unit(build.even(x, f, core.normals(x, f), 0.03))
        up = out(x, n, form)
        up = np.array([up[i].max() for i in core.B.cKDTree(x).query_ball_point(x, 0.045)])
        return x + n * fine.fair(up[:, None], f, 0.03, v=x)

    def sheet(self, size: float = 0.004):
        from skimage.measure import marching_cubes

        grid, box = self.GRID, self.BOX
        near = self.around()
        span = 0.09
        far = span - (ndimage.distance_transform_edt(near < span) - 0.5) * grid
        x, f, _, _ = marching_cubes(ndimage.gaussian_filter(np.minimum(near, far), 0.010 / grid), 0.0)
        x = x * grid + box[0]
        f = outward(x - x.mean(0), f.astype(int))
        d = self.inside(x)
        x, f, _, _ = build.tidy(x, f[(d > -0.03)[f].any(1)], [])
        x, f = sh.evenly(x, f, 1.5 * size, 3)
        x, f, _, _ = sh.cut(x, f, [], np.clip(self.inside(x), -0.05, 0.05), 1.5 * size, 1)
        x, f, _ = sh.biggest(x, f, [], 0.5)
        return sh.evenly(build.along(layout.rim_of(f), x, x, 0.015), f, size, 3)


def lay_cowl(c: Cowl, plain, f, out: dict, names: list) -> dict:
    """Lays the sheet of the cowl over the vest, the sleeves and the shoulder plates, and gives it its folds and its thickness."""
    q = c.p
    below, close = [], core.B.cKDTree(plain[::7]).query(out["v"], distance_upper_bound=0.09)[0] < 0.09
    # The suit of the original can stand far off from our shoulders, so it counts as well.
    for k, name in enumerate(["", *names], -1):
        on = out["point_part"] == k
        if name.startswith("glove") or not on.any() or (core.B.cKDTree(plain[::7]).query(out["v"][on][::5])[0] > 0.05).all():
            continue
        t = out["f"][(out["part"] == k) & (out["face"] == 0)]
        t = t[close[t].all(1)]
        if len(t):
            below.append((*build.tidy(out["v"], t, [])[:2], q.get("clear", 2.0) / 1000 + q["thick"] / 2000))
    if "taut" in q:
        x = c.taut(plain, f, below, q["taut"] / 1000)
    else:
        x = cover(fine.fair(cover(plain, f, below), f, 0.012), f, below, rounds=3)
    n = core.unit(build.even(x, f, core.normals(x, f), 0.012))
    rim = sh.from_edge(x, f, 0.03)
    x = x + n * (c.lift(plain) * (0.35 + 0.65 * STEP(0.0, 0.02, rim)))[:, None]
    m = sh.thicken(x, f, q["thick"] / 1000, q["thick"] / 2200, source=plain)
    m["pair"] = m["sheet"].copy()
    return m


# ------------------------------------------------ the whole garment


def layers(o: dict, out: dict, keep: dict) -> cl.Pile:
    """Everything that `build.py` does not make."""
    t0, p, side = time.time(), o["gown"], o["side"]

    def once(key, settings, go):
        code = repr(settings)
        if keep.get(key, (None,))[0] != code:
            keep[key] = (code, go())
            say(f"  {key}: {time.time() - t0:.0f} s")
        return keep[key][1]

    names = [str(n) for n in out["names"]]
    of = lambda *some: np.isin(out["point_part"], [k for k, n in enumerate(names) if n.startswith(some)])  # noqa: E731
    w = once("the legs of the original", (o["model"], p["leave"]), lambda: coat.inner(only(o, [p["leave"][0], p["leave"][2]], lambda: cl.Work(o), cl.joints(side)["shin_l"][1])))
    body = drape.Solid(w.skin.v, w.skin.f, 0.006, 0.005)
    pile = cl.Pile()
    tro = once("trousers", p["trousers"], lambda: cl.Trousers(w, p["trousers"]))
    leg = once("folds of the trousers", p["trousers"], lambda: cl.lay(tro.v, tro.f, tro.cloth, [body], (), folds=tro.folds, **p["trousers"]["sim"]))
    pile.add("trousers", "trousers", sh.thicken(leg[1], leg[2], p["trousers"]["thick"] / 1000, 0.001, inside=np.zeros(len(leg[1]), bool), source=leg[0]))
    boot = once("boots", p["boots"], lambda: cl.Boots(w, p["boots"]))
    shoe = boot.v + core.normals(boot.v, boot.f) * boot.creases(boot.v)[:, None]
    m, sole = sh.thicken(shoe, boot.f, p["boots"]["thick"] / 1000, 0.0012, inside=cl.limb(side, "leg", shoe, 1)[0] < p["boots"]["top"] + 0.12, source=boot.v), boot.sole()
    for tag, go in (("l", dict), ("r", cl.mirrored)):
        pile.add(f"boot_{tag}", "boot", go(m))
        pile.add(f"sole_{tag}", "sole", go(sole))
    # ---- the skirt with its rings
    q = p["skirt"]
    g = Gown(o, np.r_[leg[1], shoe, shoe * [-1, 1, 1]], out["v"][of(q.get("below", "hip"))])
    x, f = g.sheet()
    m = sh.thicken(x, f, q["thick"] / 1000, q["thick"] / 2200)
    m["pair"] = m["sheet"].copy()
    share = lambda x: cl.thigh_share(side, x, q.get("legs", 0.7), g.low, 0.62 * g.low)  # noqa: E731
    m["thighs"] = share(m["v"])
    if "grid" in q:
        m["grid"] = g.grid()
    pile.add("skirt", "skirt", m)
    if "links" in p:
        outer = x + core.normals(x, f) * q["thick"] / 2000
        for name, material, v, t in links(g, p["links"], outer[outer[:, 1] > g.low - 0.12]):
            pile.add(name, material, {"v": v, "f": t, "source": v, "face": np.zeros(len(t), int), "deep": np.full(len(v), 0.002), "thighs": share(v)}, on="skirt", worth=0.6)
    # ---- the cowl lies on the vest, the sleeves and the shoulder plates
    if "cowl" in p:
        q = p["cowl"]
        c = Cowl(w, q)
        plain, f = once("cowl", {k: a for k, a in q.items() if not k.startswith("folds") and k not in ("thick", "clear")}, c.sheet)
        pile.add("cowl", "cowl", lay_cowl(c, plain, f, out, names))
    for m in pile.rows:
        m.pop("face_points", None)
        m.pop("sheet", None)
        if m["name"] in ("trousers", "skirt", "cowl") or m["name"].startswith("boot_"):
            m["cloth"] = True
            kind = m["name"].rsplit("_", 1)[0]
            # A layer of the outfit file may ask for a more exact shape of its own in the light meshes with `worth`.
            own = o["gown"].get({"boot": "boots"}.get(kind, kind), {}).get("worth")
            m["worth"], m["sink"] = own or {**cl.SOFT, "cowl": 0.4}.get(kind, 1.0), cl.SINK.get(kind, 0.0)
    return pile


def join(out: dict, more: dict) -> dict:
    """The parts of `build.py` and the parts of cloth in one garment."""
    at, k, n, count = len(out["v"]), len(out["names"]), len(out["v"]), len(out["names"])
    move = {"f": at, "part": k, "point_part": k, "grid": at}
    # A glove whose fingers get too thin shows its inner side in a fist, so it may lose only half as much as the other parts.
    worth = np.where([str(q).startswith("glove") for q in out["names"]], 0.5 * cl.WORTH, cl.WORTH)
    plain = {"thighs": np.full((n, 2), np.nan), "pair": np.full(n, -1), "worth": worth, "sink": np.zeros(count), "cloth": np.zeros(count, bool)}
    more = {**more, "pair": np.where(more["pair"] >= 0, more["pair"], -1)}
    if "grid" in more:
        plain["grid"] = np.zeros((0, 3), int)
    return {key: np.concatenate([out.get(key, plain.get(key)), a + move.get(key, 0) if key in move else a]) for key, a in more.items()}


def metal(go):
    """Runs `go` while parts with `"straight": true` are made as flat pieces of metal by `cl.crisp`."""
    plain = build.plate
    build.plate = lambda p, ch, s, over, n, height, *more: cl.crisp(p, ch, s, over, n, height) if p.p.get("straight") else plain(p, ch, s, over, n, height, *more)
    try:
        return go()
    finally:
        build.plate = plain


def plates(name: str, o: dict) -> dict:
    """The parts that `build.py` makes, without its legs."""
    return without_legs(only(o, o["gown"]["leave"], lambda: metal(lambda: build.build(name)), sleeve=o["gown"].get("sleeve", 0)), o["gown"]["skirt"]["top"] / 100 - 0.04)


def make(name: str, o: dict, keep: dict | None = None) -> dict:
    out = plates(name, o)
    m = join(out, layers(o, out, {} if keep is None else keep).out())
    # A part of the outfit file may ask for a more exact shape of its own in the light meshes with `worth`.
    own = {p["name"]: p["worth"] for p in o["parts"] if "worth" in p}
    for k, n in enumerate(m["names"]):
        n = str(n)
        m["worth"][k] = own.get(n, own.get(n[:-2], m["worth"][k]) if n.endswith(("_l", "_r")) else m["worth"][k])
    return m


def build_all(name: str) -> dict:
    o = pt.load(name)
    out = make(name, o)
    save(BUILD / name / "parts.npz", **out)
    build.look(out, o["side"], BUILD / name / "parts.png")
    say(f"{name}: {len(out['names'])} parts, {len(out['f'])} triangles")
    return out


# ------------------------------------------------ the guide


def opened(ring, high: float) -> None:
    """Opens the guide in the middle of the back, below the row that is nearest to the height `high`. This row then lies at that height."""
    rows = len(ring.s)
    r = 1 + int(np.abs(ring.top - ring.s[1:-1] * (ring.top - ring.h[0]) - high).argmin())
    ring.s[r] = (ring.top - high) / (ring.top - ring.h[0])
    ring.flat[:, 1] = (ring.top - ring.s[None] * (ring.top - ring.h[:-1, None])).ravel()
    new = len(ring.flat) + np.arange(rows - r - 1)
    ring.id = ring.id.copy()
    ring.id[-1, r + 1:] = new
    ring.flat = np.r_[ring.flat, np.stack([np.full(len(new), 180.0), ring.flat[ring.id[0, r + 1:], 1]], 1)]
    ring.held = np.r_[ring.held, np.zeros(len(new), ring.held.dtype)]
    ring.f, ring.turn = coat.faces(ring.id, ring.u[:-1] + ring.u[1:] > 0), 0.0


def panel(ring, x, f, high: float):
    """The angle of each point on the opened skirt. The two panels lie on each other behind, so the angle around the body does not tell them
    apart. This goes from point to point along the cloth below the slit and counts on beyond 180."""
    from scipy.sparse.csgraph import breadth_first_order, connected_components

    u = ring.polar(x)[0]
    out = u.copy()
    f = f[(x[f, 1] < high - 0.002).all(1)]
    ids, g = np.unique(f, return_inverse=True)
    g = g.reshape(-1, 3)
    e = np.concatenate([g[:, [0, 1]], g[:, [1, 2]], g[:, [2, 0]]])
    net = sp.coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), (len(ids),) * 2).tocsr()
    n, who = connected_components(net, directed=False)
    size = np.bincount(who)
    say(f"  below the slit the skirt has {n} pieces with {size.tolist()[:6]} points")
    if size.max() < 0.98 * len(ids):
        raise SystemExit("The skirt falls into several pieces below its slit.")
    front = np.nonzero((who == size.argmax()) & (np.abs(u[ids]) < 20))[0][0]
    order, before = breadth_first_order(net, front, directed=False)
    a = u[ids]
    for k in order[1:]:
        a[k] = a[before[k]] + (a[k] - a[before[k]] + 180) % 360 - 180
    # Each edge must agree with this. Otherwise the two panels still hang together somewhere.
    if (np.abs(a[e[:, 0]] - a[e[:, 1]])[np.isin(who[e[:, 0]], size.argmax())] > 90).any():
        raise SystemExit("The two panels hang together below the slit.")
    say(f"  the open skirt goes from {a[order].min():.1f} to {a[order].max():.1f} degrees")
    out[ids[order]] = a[order]
    return out


def guide(name: str) -> dict:
    """Writes cloth.npz, one simple closed sheet for the skirt."""
    o = pt.load(name)
    p = o["gown"]["skirt"]
    g = p.get("guide", {})
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("v", "source", "point_part", "names")}
    with np.load(BUILD / name / "bind.npz") as z:
        b = {k: z[k] for k in z.files}
    with np.load(BUILD / name / "light.npz") as z:
        x, part = z["source"].astype(float), z["point_part"]
    names = [str(n) for n in m["names"]]
    kind = lambda *some: np.array([n.startswith(some) for n in names] + [False])  # noqa: E731
    top = float(m["v"][kind(p.get("below", "hip"))[m["point_part"]], 1].min()) + 0.004
    flat_hem = [[-180, p["hem"]], [180, p["hem"]]]
    ring = coat.Loop({"guide": g, "middle": p.get("middle", -15), "radius": 220, "left": flat_hem, "right": flat_hem}, top)
    if "slit" in p:
        opened(ring, p["slit"]["high"] / 100)
    for row, much in enumerate(g.get("hold", []), 1):
        ring.held[ring.id[:, row]] = much
    if len(ring.flat) > guides.MOST:
        raise SystemExit(f"The guide has {len(ring.flat)} points, and the game allows {guides.MOST}.")
    mine = kind("skirt")
    ids = np.nonzero(mine[m["point_part"]])[0]
    u, r, y = ring.polar(m["source"][ids])
    flat = lambda u, y: np.c_[np.sin(np.radians(u)) * 0.2, np.cos(np.radians(u)) * 0.2, y]  # noqa: E731
    # The guide is the mean of the pleats around each point.
    d, i = core.B.cKDTree(flat(u, y)).query(flat(*ring.flat.T), k=g.get("mean", 200))
    w = 1 / (d + 0.006) ** 2
    w /= w.sum(1, keepdims=True)
    down, behind, a = STEP(0, 0.1, ring.top - ring.flat[:, 1]), STEP(90, 140, np.abs(ring.flat[:, 0])), np.radians(ring.flat[:, 0])
    rr = (r[i] * w).sum(1) + (g.get("ease", 0) * (1 - behind) + g.get("seat", g.get("ease", 0)) * behind) / 1000 * down
    v = ring.axis * [1, 0, 1] + np.c_[np.sin(a) * rr, ring.flat[:, 1], np.cos(a) * rr]
    f = ring.f if ((v - ring.axis) * core.normals(v, ring.f))[:, [0, 2]].sum() > 0 else ring.f[:, ::-1]
    on = (mine | kind("link", "tab", "rivet"))[part]
    along = None
    if "slit" in p:
        with np.load(BUILD / name / "light.npz") as z:
            tri = np.concatenate([z[f"k{k}"][z[f"f{k}"]] for k in range(3)])
        along = panel(ring, x, tri[(kind("skirt")[part])[tri].all(1)], p["slit"]["high"] / 100)
    ids_of, much = ring.links(x, np.zeros(len(x)), along)
    share = np.where(on, STEP(0.0, g.get("soft", 30) / 1000, ring.top - x[:, 1]), 0)
    # What lies on the skirt, and the vest above it, are not below the cloth (see `guides.make`).
    above = on | kind(p.get("below", "hip"), "belt", "vest")[part] | (x[:, 1] > top) & (x[:, 1] < top + 0.15) & (np.hypot(x[:, 0], x[:, 2]) < 0.25)
    share[above & (share <= 0)] = guides.ABOVE
    got = {"name": np.array("skirt"), "kind": np.array("skirt"), "points": v.astype("f4"), "triangles": f.astype("u4"), "held": ring.held, "bones": b["bones"], "weight": np.einsum("pk,pkb->pb", w, b["weight"][ids[i]]).astype("f4"),
           "channels": b["channels"], "moves": np.einsum("pk,cpki->cpi", w, b["move"][:, ids[i]]).astype("f4"), "thickness": np.array(g["apart"] / 1000 if "apart" in g else p["thick"] / 2000), "links": ids_of.astype("u4"), "link_weights": much.astype("f4"), "share": share.astype("f4")}
    got.update(guides.wool(g))
    save(BUILD / name / "cloth.npz", **got)
    e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1) * 100
    say(f"{name}: the guide of the skirt has {len(v)} points, {long.min():.1f} to {long.max():.1f} cm between them, and {int((share > 0).sum())} points of the light meshes follow it")
    return got


def game(mod: str, name: str) -> None:
    """`to_game.py`, which asks `guides.py` for the guide of a robe. Here it gets the guide of the skirt."""
    import runpy

    robe, guides.make = guides.make, guide
    sys.argv = ["to_game.py", mod, name]
    try:
        runpy.run_path(str(HERE / "to_game.py"), run_name="__main__")
    finally:
        guides.make = robe


if __name__ == "__main__":
    what, *more = sys.argv[1:]
    {"build": build_all, "guide": guide, "game": game}[what](*more)
