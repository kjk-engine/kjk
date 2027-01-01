"""Lays an original outfit on one of our bodies.

All outfits of KOTOR were built around the same naked body. That body is wrapped onto ours once for each gender. The same
wrap then carries every outfit over, together with its own thickness and form.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import originals
import source_body as sb
import warp
from common import GENDER, core, say
from place import Skin, wrapped
from read_files import Gltf


LEG = 0.33                 # what lies farther out than this belongs to an arm, in metres
HIP = 0.72, 0.90           # `centre_legs` moves everything below the first height, and nothing above the second
ANKLE = 0.17


@lru_cache(maxsize=2)
def skin(side: str) -> Skin:
    return Skin(GENDER[side], "supported")


@lru_cache(maxsize=2)
def surface(side: str):
    """Finds the nearest place on the skin of the base body."""
    return core.B.Surface(skin(side).v, skin(side).f, 24)


@lru_cache(maxsize=2)
def base(side: str):
    """KOTOR's naked body in our axes and size, and the place on our skin for each of its points."""
    k = originals.naked(side)
    s = sb.from_skeleton(k, GENDER[side])
    g = s.garment
    size, turn, move = core.similarity(k.v, g.v)
    # A bone that carries no skin is missing in the list of joints. Its node still tells its place.
    d = Gltf(originals.model("k1", originals.NAKED[side]))
    for node, m in zip(d.g["nodes"], d.worlds()):
        for part, name in (("neck", "necklwr_g"), ("head", "head_g")):
            if node.get("name") == name and part not in s.joints:
                s.joints[part] = size * turn @ m[:3, 3] + move
    src = sb.Source("own body", g, g.v, g.f, s.joints, note="KOTOR's own body")
    src.marks = sb.body_marks(g.v, g.f, s.joints, GENDER[side])
    w = wrapped(src, skin(side))
    return src, w, (size, turn, move)


def carry(side: str, x: np.ndarray) -> np.ndarray:
    """Places of the game's file on our base body."""
    src, w, (size, turn, move) = base(side)
    y = size * x @ turn.T + move
    good = (w.miss < 0.012) & (w.agree > 0.5)
    a = warp.anchors_near(src.v, y, use=good, count=900)
    return warp.Warp(src.v[a], soft=6e-3).move(y, w.at[a] - src.v[a])


def centre_legs(side: str, x: np.ndarray, f: np.ndarray) -> np.ndarray:
    """Moves the legs of an original on our body, until they stand around our own legs. Their width and their form stay.

    The female armors of both games have their legs 1.5 to 2.5 cm farther out than the game's own naked woman. The inner side of the
    trousers would have to be pushed off our skin, while the outer side stays, and the leg would get that much wider."""
    def middle(v, f, high):
        """The middle of the left leg at each height, sideways and forward, from the places where the edges of the mesh cross that height."""
        e = np.unique(np.sort(np.r_[f[:, :2], f[:, 1:], f[:, ::2]], 1), axis=0)
        a, b = v[e[:, 0]], v[e[:, 1]]
        out = np.full((len(high), 2), np.nan)
        for n, h in enumerate(high):
            k = (a[:, 1] - h) * (b[:, 1] - h) < 0
            at = a[k] + (b[k] - a[k]) * ((h - a[k, 1]) / (b[k, 1] - a[k, 1]))[:, None]
            at = at[(at[:, 0] > 0) & (at[:, 0] < LEG)][:, ::2]
            if len(at):
                out[n] = (at.min(0) + at.max(0)) / 2
        return out

    s, high = skin(side), np.arange(0.02, 0.721, 0.01)
    y = x.copy()
    for sign in (1, -1):
        turn = np.array([sign, 1, 1])
        way = middle(s.v * turn, s.f, high) - middle(x * turn, f, high)
        ok = np.isfinite(way).all(1)
        way = np.stack([np.interp(high, high[ok], way[ok, k]) for k in (0, 1)], 1)
        # A shoe is longer than a foot, so its middle says nothing about where the leg stands. Feet only move sideways.
        way[:, 1] = np.where(high < ANKLE, way[np.argmax(high >= ANKLE), 1], way[:, 1]) * core.smoothstep(0.05, ANKLE, high)
        for _ in range(40):
            way = np.pad(way, ((1, 1), (0, 0)), "edge")
            way = 0.25 * way[:-2] + 0.5 * way[1:-1] + 0.25 * way[2:]
        i = np.nonzero((x[:, 0] * sign > 0) & (x[:, 0] * sign < LEG) & (x[:, 1] < HIP[1]))[0]
        # The hips stay, and so does the line between the legs.
        share = core.smoothstep(HIP[1], HIP[0], x[i, 1]) * core.smoothstep(0.0, 0.03, x[i, 0] * sign)
        y[i, 0] += sign * share * np.interp(x[i, 1], high, way[:, 0])
        y[i, 2] += share * np.interp(x[i, 1], high, way[:, 1])
    return y


if __name__ == "__main__":
    import sys

    from common import EQ
    from render import Mesh, renderer, sheet

    side, name, tex, out = sys.argv[1:5]
    g = originals.garment("k1", name)
    x = carry(side, g.v)
    say(name, "on our body:", np.round(x.min(0), 3), np.round(x.max(0), 3))
    pic = originals.picture("k1", tex)[..., :3]
    s = skin(side)
    src, w, (size, turn, move) = base(side)
    y = size * g.v @ turn.T + move
    f = g.f
    def flat(v):
        # The texture has its own corners, so each triangle gets its own points.
        p = v[f].reshape(-1, 3)
        n = core.normals(v, f)[f].reshape(-1, 3)
        return Mesh(p, np.arange(len(p)).reshape(-1, 3), n, g.uv[g.fuv].reshape(-1, 2), (1, 1, 1), texture=pic, two=True)
    r = renderer()
    rows = []
    for m in ([flat(y)], [flat(x), Mesh(s.v, s.f, colour=(0.6, 0.42, 0.33))], [Mesh(s.v, s.f, colour=(0.6, 0.42, 0.33))]):
        rows.append([r.look(m, yaw, pitch, (0, 0.85, 0), 1.8, (640, 640)) for yaw, pitch in ((0, 0), (40, 8), (90, 0), (180, 0))])
    sheet(rows, out)
