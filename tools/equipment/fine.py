"""Makes the coarse surface of an original outfit fine and round, and lays it on our body.

The new points follow the curve that the directions of the old corners describe. A fairing then takes the last corners out
of the outline. All edges end up shorter than 13 mm. `build.py` makes the borders of plates finer.
"""
from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np
import scipy.sparse as sp

import onto_body
import originals
from common import BUILD, core, save, say, solver


@dataclass
class Surface:
    """Welded points `v` on our body and `v0` in the game's file, triangles, and texture places for each corner."""

    v0: np.ndarray
    v: np.ndarray
    f: np.ndarray
    uv: np.ndarray                 # triangles x 3 x 2, counted from the bottom of the picture
    old: np.ndarray                # the original triangle of each triangle
    piece: np.ndarray              # the connected piece of each point
    w: np.ndarray                  # the original weights, points x bones
    bones: list = field(default_factory=list)

    def write(self, path) -> None:
        save(path, **{**self.__dict__, "bones": np.array(self.bones)})


def read(path) -> Surface:
    with np.load(path) as z:
        d = {k: z[k] for k in z.files}
    d["bones"] = [str(b) for b in d["bones"]]
    return Surface(**d)


def split(v, f, uv, more, most, rounds: int = 12):
    """Halves every edge longer than `most` until none is left. `more` holds values of the points that are halved too.

    `most` is a length in metres, or a function that gives the length allowed at some places."""
    old = np.arange(len(f))
    for _ in range(rounds):
        e = np.sort(np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1), 2)          # triangles x 3 x 2
        code = e[..., 0].astype(np.int64) * len(v) + e[..., 1]
        u, first, back = np.unique(code.ravel(), return_index=True, return_inverse=True)
        ends = e.reshape(-1, 2)[first]
        size = np.linalg.norm(v[ends[:, 0]] - v[ends[:, 1]], axis=1)
        cut = size > (most(v[ends].mean(1)) if callable(most) else most)
        if not cut.any():
            break
        # A triangle's longest edge is always cut before the others, so no thin slivers appear.
        back = back.reshape(-1, 3)
        while True:
            some = cut[back].any(1)
            longest = back[np.arange(len(f)), size[back].argmax(1)]
            new = np.unique(longest[some & ~cut[longest]])
            if not len(new):
                break
            cut[new] = True
        number = np.full(len(u), -1)
        number[cut] = len(v) + np.arange(cut.sum())
        v = np.concatenate([v, v[ends[cut]].mean(1)])
        more = [np.concatenate([m, m[ends[cut]].mean(1)]) for m in more]
        m = number[back]
        # Each triangle is turned so that its longest edge comes first.
        k = size[back].argmax(1)
        turn = (k[:, None] + np.arange(3)) % 3
        row = np.arange(len(f))[:, None]
        p, t, m = f[row, turn], uv[row, turn], m[row, turn]
        mid = lambda i, j: 0.5 * (t[:, i] + t[:, j])  # noqa: E731
        t01, t12, t20 = mid(0, 1), mid(1, 2), mid(2, 0)
        a, b, c = m[:, 0], m[:, 1], m[:, 2]
        out_f, out_t, out_o = [], [], []

        def add(on, *corners):
            out_f.append(np.stack([x[0][on] for x in corners], 1))
            out_t.append(np.stack([x[1][on] for x in corners], 1))
            out_o.append(old[on])

        P, T = [p[:, i] for i in range(3)], [t[:, i] for i in range(3)]
        A, B, C, AB, BC, CA = (P[0], T[0]), (P[1], T[1]), (P[2], T[2]), (a, t01), (b, t12), (c, t20)
        none = a < 0
        add(none, A, B, C)
        only = (a >= 0) & (b < 0) & (c < 0)
        add(only, A, AB, C); add(only, AB, B, C)
        two = (a >= 0) & (b >= 0) & (c < 0)
        add(two, AB, B, BC); add(two, AB, BC, C); add(two, A, AB, C)
        two = (a >= 0) & (b < 0) & (c >= 0)
        add(two, A, AB, CA); add(two, AB, B, C); add(two, AB, C, CA)
        all_ = (a >= 0) & (b >= 0) & (c >= 0)
        add(all_, A, AB, CA); add(all_, AB, B, C); add(all_, AB, C, CA)
        # Three cuts give four triangles: the last one above is cut once more at the middle of the second edge.
        f, uv, old = np.concatenate(out_f), np.concatenate(out_t), np.concatenate(out_o)
        last = np.zeros(len(f), bool)
        n = all_.sum()
        last[len(f) - 2 * n : len(f) - n] = True            # AB, B, C
        bc = np.full(len(f), -1)
        bc[last] = b[all_]
        tbc = np.zeros((len(f), 2))
        tbc[last] = t12[all_]
        third = np.zeros(len(f), bool)
        third[len(f) - n :] = True                          # AB, C, CA stays, but shares no cut edge
        q, r, s = f[last], uv[last], old[last]
        f = np.concatenate([f[~last], np.stack([q[:, 0], q[:, 1], bc[last]], 1), np.stack([q[:, 0], bc[last], q[:, 2]], 1)])
        uv = np.concatenate([uv[~last], np.stack([r[:, 0], r[:, 1], tbc[last]], 1), np.stack([r[:, 0], tbc[last], r[:, 2]], 1)])
        old = np.concatenate([old[~last], s, s])
    return v, f, uv, more, old


def bent(g, most: float):
    """New points on the curve that the directions of the corners describe, on the game's own coarse triangles."""
    n = core.normals(g.v, g.f)
    v, f, uv, (who,), old = split(g.v, g.f, g.uv[g.fuv], [np.eye(len(g.v), dtype=np.float32)] if len(g.v) < 1500 else [np.eye(len(g.v), dtype=np.float32)], most)
    who = sp.csr_matrix(who)
    # Each point is a mix of the corners of one triangle. The planes of these corners tell how far the surface bends out.
    away = who.multiply(v @ n.T - (g.v * n).sum(1)[None]).tocsr() if False else None
    coo = who.tocoo()
    d = ((v[coo.row] - g.v[coo.col]) * n[coo.col]).sum(1) * coo.data
    pull = np.zeros_like(v)
    np.add.at(pull, coo.row, d[:, None] * n[coo.col])
    w = np.asarray(who @ g.w) if g.w is not None else np.zeros((len(v), 0))
    return v - 0.75 * pull, f, uv, old, w


def fair(x, f, reach: float, hold=None, v=None) -> np.ndarray:
    """Takes bends out that are smaller than `reach` metres. Open edges are only smoothed along themselves.

    `x` holds the points, or other values that lie on the points `v`. `hold` tells how much each old value counts.
    """
    v = x if v is None else v
    n = len(v)
    e, rim = core.B.edges(f), core.open_edges(f)
    on = np.zeros(n, bool)
    on[rim.ravel()] = True
    inner = e[~(on[e].any(1))]
    half = e[on[e].any(1)]
    long = float(np.median(np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1)))
    rows, cols = [inner[:, 0], inner[:, 1], rim[:, 0], rim[:, 1]], [inner[:, 1], inner[:, 0], rim[:, 1], rim[:, 0]]
    # A point inside looks at the rim, but the rim does not look back.
    for a, b in ((0, 1), (1, 0)):
        k = half[~on[half[:, a]]]
        rows.append(k[:, a]); cols.append(k[:, b])
    rows, cols = np.concatenate(rows), np.concatenate(cols)
    a = sp.coo_matrix((np.ones(len(rows)), (rows, cols)), (n, n)).tocsr()
    deg = np.asarray(a.sum(1)).ravel()
    lap = sp.diags(np.where(deg > 0, 1.0, 0)) - sp.diags(1 / np.maximum(deg, 1)) @ a
    k = (reach / long) ** 4 / 16
    h = np.ones(n) if hold is None else hold
    m = sp.diags(h) + k * lap.T @ lap
    return solver(m).solve(h[:, None] * x)


def make(game: str, name: str, side: str, most: float = 0.013, reach: float = 0.014) -> Surface:
    g = originals.garment(game, name)
    v, f, uv, old, w = bent(g, most)
    v = fair(v, f, reach)
    x = onto_body.carry(side, v)
    s = Surface(v, x, f, uv.astype(np.float32), old, core.pieces(f, len(v)), w.astype(np.float32), g.bones)
    say(f"{name}: {len(g.f)} triangles became {len(f)}, in {s.piece.max() + 1} pieces")
    return s


def load(game: str, name: str, side: str) -> Surface:
    path = BUILD / f"{game}_{name}" / "fine.npz"
    if not path.is_file():
        make(game, name, side).write(path)
    return read(path)


def at_points(s: Surface, picture: np.ndarray) -> np.ndarray:
    """The colours of a texture at the points of the surface. A point on a texture seam gets the mean of both sides."""
    from scipy.ndimage import map_coordinates

    h, w = picture.shape[:2]
    # A little toward the middle of its triangle, so that no colour from beyond a seam comes in.
    t = 0.9 * s.uv + 0.1 * s.uv.mean(1, keepdims=True)
    u, q = (t[..., 0] % 1) * w - 0.5, ((1 - t[..., 1]) % 1) * h - 0.5
    got = np.stack([map_coordinates(picture[..., k], [q.ravel(), u.ravel()], order=1, mode="grid-wrap") for k in range(picture.shape[2])], 1)
    many = np.bincount(s.f.ravel(), minlength=len(s.v))
    return np.stack([np.bincount(s.f.ravel(), got[:, k], len(s.v)) for k in range(got.shape[1])], 1) / np.maximum(many, 1)[:, None]


if __name__ == "__main__":
    import sys
    import time

    from render import Mesh, renderer, sheet

    game, name, side, tex, out = sys.argv[1:6]
    t = time.time()
    s = make(game, name, side)
    s.write(BUILD / f"{game}_{name}" / "fine.npz")
    say(f"{time.time() - t:.0f} s;", "pieces:", np.bincount(s.piece).tolist())
    pic = originals.picture(game, tex)[..., :3]
    c = at_points(s, pic)
    r = renderer()
    sk = onto_body.skin(side)
    views = ((0, 0), (40, 8), (90, 0), (180, 0))
    rows = []
    for m in ([Mesh(s.v, s.f, colour=(0.62, 0.62, 0.62), rough=0.45, two=True)], [Mesh(s.v, s.f, colour=c, two=True)]):
        rows.append([r.look(m, yaw, pitch, (0, 0.85, 0), 1.8, (900, 900)) for yaw, pitch in views])
    sheet(rows, out)
