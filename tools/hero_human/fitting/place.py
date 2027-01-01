"""Brings a garment file onto our base body. The result still has the garment's own form and its own distance to the skin."""
from __future__ import annotations

import hashlib
from pathlib import Path

import numpy as np

import core as c
import register
import source_body as sb
import subdivide
import warp

VERSION = 3


class Skin:
    """The base body that a garment lies on, with the chest as the garment holds it."""

    def __init__(self, gender: str, chest: str = "supported") -> None:
        b = c.body(gender)
        self.gender, self.chest = gender, chest
        self.f = b["f"]
        self.held = c.chest_moves(gender)[chest]
        self.v = b["v"] + self.held
        self.n = c.normals(self.v, self.f)
        self.joints = register.our_joints(gender)
        self.marks = sb.body_marks(self.v, self.f, self.joints, gender)
        self.crotch = float(self.v[self.marks["crotch"], 1])

    def moves(self) -> dict:
        return c.moves(self.gender)


def wrapped(src: sb.Source, skin: Skin) -> register.Wrap:
    """The source body on our body. It takes some seconds, so it is kept on disk."""
    h = hashlib.sha1(np.round(src.v, 6).tobytes() + skin.v.astype(np.float32).tobytes() + bytes([VERSION])).hexdigest()[:20]
    path = c.OUTFITS / "cache" / f"wrap_{h}.npz"
    if path.is_file():
        w = register.Wrap.__new__(register.Wrap)
        w.v, w.f = src.v, src.f
        with np.load(path) as z:
            w.at, w.miss, w.agree = z["at"], z["miss"], z["agree"]
        return w
    marks = [(i, skin.v[skin.marks[k]]) for k, i in src.marks.items() if k in skin.marks]
    w = register.Wrap(src.v, src.f, src.joints, skin.gender, skin.held, marks)
    path.parent.mkdir(parents=True, exist_ok=True)
    np.savez(path, at=w.at, miss=w.miss, agree=w.agree)
    return w


def bring_in(path: Path, skin: Skin, settings: dict):
    """The garment with fine enough faces, and the places of its points on our base body."""
    src = sb.find(Path(path), skin.gender, settings)
    c.say(f"  {src.note}")
    g = src.garment
    if settings.get("refine", True):
        n = len(g.f)
        g = subdivide.refine(g)
        if src.bent is not None and len(g.f) != n:
            src.bent = subdivide.refine(src.garment.copy(v=src.bent), edge=0).v
        if len(g.f) != n:
            c.say(f"  refined from {n} to {len(g.f)} triangles")
    if src.v is None:
        x = src.bent.copy() if src.bent is not None else g.v.copy()
        return g, shoes(g, x, settings) if c.has_shoes(settings) else x, src
    if src.kind == "ours":
        at = skin.v
        a = warp.anchors_near(src.v, g.v)
        return g, warp.Warp(src.v[a]).move(g.v, at[a] - src.v[a]), src
    w = wrapped(src, skin)
    good = (w.miss < 0.01) & (w.agree > 0.5)
    a = warp.anchors_near(src.v, g.v, use=good)
    x = warp.Warp(src.v[a]).move(g.v, w.at[a] - src.v[a])
    if c.has_shoes(settings):
        x = shoes(g, x, settings)
    return g, x, src


ANKLE = 0.11
TILT = 2.0   # A sole that leans by fewer degrees has its own form, for example a toe that is bent up a little.


def level(x, near) -> np.ndarray:
    """Turns a shoe around the ankle until it stands on its heel and its ball. `near` holds the points of the shoe.

    The foot of a source body may point up or down, and then the warp leaves the sole of its shoe leaning.
    """
    from scipy.spatial import ConvexHull

    q = x[near][:, [2, 1]]
    middle = (q[:, 0].min() + q[:, 0].max()) / 2
    way, height = 0.0, np.inf
    for i, k in ConvexHull(q).simplices:
        (z0, y0), (z1, y1) = sorted((q[i].tolist(), q[k].tolist()))
        # The lowest edge below the middle of the foot is the line that touches the ground.
        if z0 <= middle <= z1 and z1 - z0 > 1e-6:
            y = y0 + (middle - z0) * (y1 - y0) / (z1 - z0)
            if y < height:
                way, height = np.arctan2(y1 - y0, z1 - z0), y
    if abs(np.degrees(way)) < TILT:
        return x
    c.say(f"  the sole leaned by {np.degrees(way):.1f} degrees and was turned level")
    pivot = np.array([0, ANKLE, np.median(q[q[:, 1] > ANKLE - 0.02, 0]) if (q[:, 1] > ANKLE - 0.02).any() else middle])
    k, s = np.cos(way), np.sin(way)
    d = x - pivot
    return pivot + np.c_[d[:, 0], k * d[:, 1] - s * d[:, 2], s * d[:, 1] + k * d[:, 2]]


def shoes(g, x, settings: dict) -> np.ndarray:
    """A shoe keeps its form. It is only moved, turned and stretched as a whole, and its sole comes to stand on the ground.

    The bare foot of our body stands on the ground too, so a sole below it would sink in. The foot inside is never seen, so
    the lower part of the shoe may move up into it. With "ground": false the sole stays below the foot.
    """
    out = x.copy()
    part = c.pieces(g.f, len(x))
    for side in (1, -1):
        foot = side * x[:, 0] > 0
        if not foot.any():
            continue
        low = x[foot, 1].min()
        # The pieces that reach the sole are the shoe. Socks and trouser legs stay as the warp has them.
        shoe = foot & np.isin(part, np.unique(part[foot & (x[:, 1] < low + 0.01)]))
        near = shoe & (x[:, 1] < ANKLE + 0.02)
        a = np.c_[g.v, np.ones(len(x))]
        m = np.linalg.lstsq(a[near], x[near], rcond=None)[0]
        stiff = level(a @ m, near)
        keep = 1 - c.smoothstep(ANKLE - 0.01, ANKLE + 0.06, x[:, 1])
        out[shoe] = (keep[:, None] * stiff + (1 - keep[:, None]) * x)[shoe]
        if settings.get("ground", True):
            low = out[shoe, 1].min()
            up = -0.002 - low
            t = np.clip((out[foot, 1] - low - 0.02) / (ANKLE - low - 0.02), 0, 1)
            out[foot, 1] += up * (1 - c.smoothstep(0, 1, t))
    return out
