"""A half-skirt of stiff scales that hangs below a belt, as on the armor M. It is open in front and it moves as cloth.

    python scales.py build m_m                 makes all parts of the garment, as `build.py` does
    python scales.py guide m_m                 writes the guide of the finished garment, as `guides.py` does for a robe
    python scales.py game <mod> m_m            writes the files of the game, as `to_game.py` does
    python scales.py picture m_m out.png       draws the skirt alone

`rebuild.py` starts this program in the place of the other three for an outfit file with the field `scales`. The original has the skirt
as one flat sheet with painted scales. `without` takes this sheet out of the surface of the original. `add` makes a new sheet in the
same form. It has tiers of raised scales like shingles, with gaps between them, staples over the gaps and a dark inner side.

The field `scales` has these keys. An angle goes around the body in degrees: 0 is the front, 90 the left side of the character and 180 the
back. A height is in centimetres above the floor, on the standing body. All lines are drawn for the left side, and the right side
is their mirror image.

    texture    the area of the original's skirt in its texture: left, right, bottom, top, from 0 to 1 and counted from the bottom left
    middle     the axis of the skirt lies this many millimetres in front of the middle of the body
    edge       the front edge as (angle, height)
    gaps       the vertical gaps between the scales from the front to the back as (angle, height). The last gap lies at 180
    tiers      the lower edges of the tiers from the belt down as (angle, height). The last one is the hem
    top        the height at which the sheet begins, hidden below the belt
    tuck       the upper end of the skirt bends inward by this many millimetres, so that it comes out from below the belt and does not
               lie in front of its rounded lower edge. The program measures the lower edge of the belt. Without this key nothing bends
    material   the material of the scales
    staple     the material of the staples
    wide       the width of the staples at each gap in millimetres
    legs       how much the hem follows the thighs when no cloth is simulated, from 0 to 1
    room       the least distance to the clothes below the skirt in millimetres
    guide      the simple sheet that the game simulates, with the keys of `guides.py`: columns, rows, first, ease, slip, soft,
               fold, arm, crease and hilt
               edge says how firmly the hips hold the two front edges, from the second row of points down, with numbers from 0 to 1.
               edge_columns is the number of columns of points at each edge that are held in this way
               stiff says how firmly the bones hold every column, from the second row of points down. It keeps the hem of a
               leather skirt as wide as at rest. A number below 0.5 is a weak hold that gives way in motion. The larger number
               of edge and stiff counts.
    cloth      makes one smooth cloth in the place of the scales and the staples, as in two looks of the armor M. Its keys are
               folds, the height of the soft folds at the hem in millimetres, and patch, a flat piece of leather below the belt as
               (half its width in millimetres, height of its lower edge). patch_material is the material of this piece
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

import fine
import onto_body
import parts as pt
from common import BUILD, core, save, say

HERE = Path(__file__).resolve().parent
STEP = core.smoothstep
GAP = 0.0021             # half of the gap between two scales, in metres
BEVEL = 0.0013           # the slope at the edge of a scale
LOW, HIGH = 0.0008, 0.0046             # how high the upper and the lower end of a scale stand above the middle of the sheet
INNER = 0.0036, 0.0018, 0.0014         # how deep the upper end, the lower end and the gaps lie on the inner side
CELL = 0.009             # the distance between the points of a scale
STAPLE = 0.0045, 0.0015                # the height and the thickness of a staple
BEND = 0.009             # the skirt bends inward over this height below the belt


def sheet_of(s: fine.Surface, p: dict) -> np.ndarray:
    """The triangles of the original that belong to its skirt: the largest piece in this area of the texture."""
    left, right, low, high = p["texture"]
    at = s.uv.mean(1) % 1
    on = np.nonzero((at[:, 0] > left) & (at[:, 0] < right) & (at[:, 1] > low) & (at[:, 1] < high))[0]
    who = core.pieces(s.f[on], len(s.v))[s.f[on, 0]]
    out = np.zeros(len(s.f), bool)
    out[on[who == np.bincount(who).argmax()]] = True
    return out


def without(s: fine.Surface, p: dict) -> fine.Surface:
    """The surface of the original without its skirt."""
    gone = sheet_of(s, p)
    used, new = np.unique(s.f[~gone], return_inverse=True)
    f = new.reshape(-1, 3)
    say(f"  left out the skirt of the original with {int(gone.sum())} triangles")
    return fine.Surface(s.v0[used], s.v[used], f, s.uv[~gone], s.old[~gone], core.pieces(f, len(used)), s.w[used], s.bones)


class Sheet:
    """The smooth sheet that carries the scales. `a` counts the scales from the left front edge around the back, and `b` the tiers from the
    top down."""

    def __init__(self, o: dict, below=None, belt=None) -> None:
        p = self.p = o["scales"]
        self.axis = np.array([0, 0, p.get("middle", -8) / 1000])
        half = [np.array(q, float) for q in [p["edge"], *p["gaps"]]]
        self.gaps = half + [q * [-1, 1] + [360, 0] for q in half[-2::-1]]
        self.tiers = [np.array([[0, p["top"]], [180, p["top"]]], float)] + [np.array(q, float) for q in p["tiers"]]
        self.columns, self.rows = len(self.gaps) - 1, len(self.tiers) - 1
        self.line = None if belt is None or not p.get("tuck") else self.edge_of(belt, p["top"] / 100)
        s = fine.load(o["game"], o["model"], o["side"])
        x = s.v[np.unique(s.f[sheet_of(s, p)])]
        u, r, y = self.polar(x)
        from scipy.interpolate import RBFInterpolator

        # The form of the original without its corners, and the same on both sides.
        at = np.c_[0.2 * np.radians(180 - np.abs(u - 180)), y]
        some = np.random.default_rng(1).permutation(len(at))[:1500]
        form = RBFInterpolator(at[some], r[some], smoothing=3e-3, kernel="thin_plate_spline", neighbors=200)
        self.gu, self.gy = np.arange(40, 321, 2.0), np.arange(y.min() - 0.03, p["top"] / 100 + 0.03, 0.01)
        uu, yy = np.meshgrid(self.gu, self.gy, indexing="ij")
        rr = form(np.c_[0.2 * np.radians(180 - np.abs(uu - 180)).ravel(), yy.ravel()]).reshape(uu.shape)
        if below is not None:
            rr = self.clear(rr, uu, yy, below, p.get("room", 7) / 1000)
        from scipy.interpolate import RegularGridInterpolator

        self.radius = RegularGridInterpolator((self.gu, self.gy), rr, bounds_error=False, fill_value=None, method="cubic")

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[:, 0], q[:, 2])) % 360, np.hypot(q[:, 0], q[:, 2]), x[:, 1]

    def edge_of(self, x, top: float):
        """The lower edge of the belt as (angle, height) from the front to the back, where its outer side begins to turn inward."""
        from scipy.ndimage import gaussian_filter1d

        u, r, y = self.polar(x[np.abs(x[:, 1] - top) < 0.04])
        u, at = 180 - np.abs(180 - u), np.arange(60, 181, 3.0)
        low = np.full(len(at), np.nan)
        for k, a in enumerate(at):
            on = np.abs(u - a) < 2
            if on.any():
                low[k] = y[on][r[on] > r[on].max() - 0.008].min()
        ok = np.isfinite(low)
        low = gaussian_filter1d(np.interp(at, at[ok], low[ok]), 1.5, mode="nearest")
        say("  the skirt bends inward below the edge of the belt, at " + ", ".join(f"{100 * np.interp(a, at, low):.1f} cm" for a in (70, 100, 130, 180)))
        return np.c_[at, 100 * np.minimum(low, top - 0.005)]

    def clear(self, r, uu, yy, x, room: float):
        """The radius with enough room for the clothes below the skirt."""
        from scipy.ndimage import gaussian_filter, maximum_filter

        u, far, y = self.polar(x)
        i, j = np.round((u - self.gu[0]) / 2).astype(int), np.round((y - self.gy[0]) / 0.01).astype(int)
        ok = (i >= 0) & (i < len(self.gu)) & (j >= 0) & (j < len(self.gy)) & (far < r.max() + 0.02)
        most = np.zeros(r.shape)
        np.maximum.at(most, (i[ok], j[ok]), far[ok])
        need = np.maximum(maximum_filter(most, 3) + room - r, 0)
        need = np.maximum(need, need[::-1])                     # both sides keep the same form
        more = gaussian_filter(maximum_filter(need, 5), 2.0, mode="nearest")
        say(f"  the skirt was widened by up to {1000 * more.max():.0f} mm, so that it does not cut through the clothes below it")
        return r + more

    def place(self, a, b):
        """The angle and the height of places on the sheet."""
        a, b = np.asarray(a, float), np.asarray(b, float)
        k, t = np.clip(a.astype(int), 0, self.columns - 1), np.clip(b.astype(int), 0, self.rows - 1)
        u, y = np.full(a.shape, 180.0), np.full(a.shape, 70.0)
        line = lambda lines, n, x, i, j: np.choose(n, [np.interp(x, *q[np.argsort(q[:, i])].T[[i, j]]) for q in lines])  # noqa: E731
        for _ in range(12):
            one, two = line(self.gaps[:-1], k, y, 1, 0), line(self.gaps[1:], k, y, 1, 0)
            u = one + (two - one) * (a - k)
            w = 180 - np.abs(180 - u)
            one, two = line(self.tiers[:-1], t, w, 0, 1), line(self.tiers[1:], t, w, 0, 1)
            y = one + (two - one) * (b - t)
            if self.line is not None:              # the first quarter of the first tier lies above the edge of the belt
                edge = np.interp(w, *self.line.T)
                y = np.where(t > 0, y, np.where(b < 0.25, one + (edge - one) * b / 0.25, edge + (two - edge) * (b - 0.25) / 0.75))
        return u, y / 100

    def angle(self, a, y):
        """The angle of the place `a` across the skirt at the height `y` in metres."""
        a, y = np.asarray(a, float), np.asarray(y, float) * 100
        k = np.clip(a.astype(int), 0, self.columns - 1)
        at = np.stack([np.interp(y, *g[np.argsort(g[:, 1])].T[[1, 0]]) for g in self.gaps])
        one, two = np.take_along_axis(at, k[None], 0)[0], np.take_along_axis(at, k[None] + 1, 0)[0]
        return one + (two - one) * (a - k)

    def point(self, u, y, h=0.0):
        """Places in space, `h` metres above the sheet."""
        def at(u, y):
            r, w = self.radius(np.c_[u.ravel(), y.ravel()]).reshape(u.shape), np.radians(u)
            if self.line is not None:
                edge = np.interp(180 - np.abs(180 - u % 360), *self.line.T) / 100
                r = r - self.p["tuck"] / 1000 * STEP(0, 1, (y - edge) / BEND + 1)
            return self.axis + np.stack([np.sin(w) * r, y, np.cos(w) * r], -1)

        x = at(u, y)
        n = core.unit(np.cross(at(u, y + 0.002) - at(u, y - 0.002), at(u + 0.6, y) - at(u - 0.6, y)).reshape(-1, 3)).reshape(x.shape)
        n *= np.sign((n * (x - self.axis) * [1, 0, 1]).sum(-1, keepdims=True))
        return x + n * np.asarray(h)[..., None], n


def spots(long: float) -> np.ndarray:
    """The points across a scale of this length, without its two edges."""
    n = max(2, int(round((long - 2 * BEVEL) / CELL)))
    return np.linspace(BEVEL, long - BEVEL, n + 1)


def scales(q: Sheet, seed: int = 4) -> dict:
    """The sheet with its scales: an outer side, an inner side and the walls along the open edges."""
    rng = np.random.default_rng(seed)
    n, m = q.columns, q.rows
    # ---- the lines of the grid. Across: the middle of a gap, its floor, the edge of the scale, the face, and the same again
    A, col, kind_a, side_a = [], [], [], []              # place, number of the scale, kind of the line, metres from the nearest side of the scale
    mid = (np.arange(n) + 0.5)
    u0, y0 = q.place(np.arange(n), np.full(n, 0.6 * m)); u1, _ = q.place(np.arange(n) + 0.999, np.full(n, 0.6 * m))
    wide = np.radians(u1 - u0) * q.radius(np.c_[(u0 + u1) / 2, y0])
    for k in range(n):
        first, last = k == 0, k == n - 1
        inner = spots(wide[k] - 2 * GAP)
        rows = ([] if first else [(0, 0, 0.0), (GAP - 1e-4, 1, 0.0)]) + [(GAP, 2, 0.0)] + [(GAP + s, 3, min(s, wide[k] - 2 * GAP - s)) for s in inner] + [(wide[k] - GAP, 2, 0.0)] + ([] if last else [(wide[k] - GAP + 1e-4, 1, 0.0)])
        for s, kind, d in rows:
            A.append(k + s / wide[k]); col.append(k); kind_a.append(kind); side_a.append(d)
    A, col, kind_a, side_a = np.array(A), np.array(col), np.array(kind_a), np.array(side_a)
    B, tier, kind_b, side_b, down = [], [], [], [], []   # kind 0 is the upper end of a scale, 1 its face, 2 its lower edge
    ua, ya = q.place(np.repeat(mid, m + 1), np.tile(np.arange(m + 1) * 0.99999, n))
    tall = np.abs(np.diff(ya.reshape(n, m + 1), axis=1)).mean(0)
    for t in range(m):
        inner = spots(tall[t])[1:]
        if t == 0 and q.line is not None:
            inner = np.linspace(tall[0] / 4, tall[0] - BEVEL, max(3, int(round(0.75 * tall[0] / CELL)) + 1))
        for s, kind in [(0.0, 0)] + [(s, 1) for s in inner] + [(tall[t], 2)]:
            B.append(t + min(s / tall[t], 0.99999)); tier.append(t); kind_b.append(kind); side_b.append(tall[t] - s); down.append(s / tall[t])
    B, tier, kind_b, side_b, down = np.array(B), np.array(tier), np.array(kind_b), np.array(side_b), np.array(down)
    a, b = np.meshgrid(A, B, indexing="ij")
    u, y = q.place(a, b)
    # ---- every scale hangs a little differently
    c, t = np.meshgrid(col, tier, indexing="ij")
    ka, kb = np.meshgrid(kind_a, kind_b, indexing="ij")
    da, db = np.meshgrid(side_a, side_b, indexing="ij")
    dd = np.broadcast_to(down, a.shape)
    across = np.clip((a - c), 0, 1)
    face = ka >= 2
    drop, tilt, up, bow = (rng.uniform(-1, 1, (n, m)) * k for k in (0.0011, 0.0012, 0.0005, 0.0004))
    own = lambda z: z[c, t]  # noqa: E731
    shift = np.where(face, own(drop) + own(tilt) * (2 * across - 1), 0)
    # The upper end of the next tier lies right below the lower edge above it.
    lower = np.zeros_like(y)
    lower[:, tier > 0] = shift[:, np.maximum(np.searchsorted(tier, tier) - 1, 0)][:, tier > 0]
    y = y + shift * dd * (t < m - 1) + lower * (1 - dd) + 0.4 * shift * dd * (t == m - 1)
    y = y - np.where(kb == 0, 2e-4, 0) * (t > 0)
    # The two lower corners are round.
    corner = face & (kb == 2) & (ka == 2)
    y = y + 0.0014 * corner
    h = LOW + (HIGH - LOW) * dd + own(up) + (0.0006 + own(bow)) * 4 * across * (1 - across) * np.sin(np.pi * np.clip(dd, 0, 1) * 0.8)
    h = np.where(kb == 0, LOW, h)
    slope = np.minimum(np.where(ka == 2, 0, 1), np.where(kb == 2, 0, 1))
    h = np.where(face, h - 0.0007 * (1 - slope), 0.0)
    x, way = q.point(u, y, h)
    # ---- the inner side has the same lines. There the upper end of each scale lies over the lower end of the scale above
    hi, lo, floor = INNER
    deep = np.where(face, hi + (lo - hi) * dd, floor)
    low, _ = q.point(u, y, -deep)
    nx, ny = a.shape
    top = np.arange(nx * ny).reshape(nx, ny)
    under = top + nx * ny
    def quads(g, turn):
        p, r, s, w = g[:-1, :-1], g[1:, :-1], g[1:, 1:], g[:-1, 1:]
        f = np.concatenate([np.stack([p, r, s], -1).reshape(-1, 3), np.stack([p, s, w], -1).reshape(-1, 3)])
        return f[:, ::-1] if turn else f

    v = np.concatenate([x.reshape(-1, 3), low.reshape(-1, 3)])
    outer = quads(top, False)
    normal = np.cross(v[outer[:, 1]] - v[outer[:, 0]], v[outer[:, 2]] - v[outer[:, 0]])
    turn = (normal * way.reshape(-1, 3)[outer[:, 0]]).sum() < 0
    outer, inner = quads(top, turn), quads(under, not turn)
    rim = np.concatenate([top[:, 0], top[-1, 1:], top[::-1, -1][1:], top[0, ::-1][1:]])
    p, r = rim[:-1], rim[1:]
    wall = np.concatenate([np.stack([p, p + nx * ny, r + nx * ny], 1), np.stack([p, r + nx * ny, r], 1)])
    # The walls look outward, away from the middle of the sheet.
    k = len(wall) // 2 - 3
    out = np.cross(v[wall[k, 1]] - v[wall[k, 0]], v[wall[k, 2]] - v[wall[k, 0]])
    if ((v[wall[k]].mean(0) - v[top[nx // 2, ny // 2]]) * out).sum() < 0:
        wall = wall[:, ::-1]
    f = np.concatenate([outer, wall, inner])
    side = np.r_[np.zeros(len(outer), int), np.ones(len(wall), int), np.full(len(inner), 2)]
    # ---- what the smaller meshes leave out. The gaps are filled at the second level, and the steps between the tiers at the third
    i, j = np.meshgrid(np.arange(nx), np.arange(ny), indexing="ij")
    edge = np.nonzero(kind_a == 2)[0]
    near = edge[np.abs(edge[:, None] - np.arange(nx)[None]).argmin(0)]
    to_a = np.where(kind_a < 2, near, np.arange(nx))
    ends = np.nonzero((kind_b == 0) & (tier > 0))[0]
    to_b = np.arange(ny)
    to_b[ends] = ends - 1
    foot, flat = top[to_a][:, np.arange(ny)], top[to_a][:, to_b]
    merge = np.where((kb == 0) & (t > 0) & ~face, top[i, np.maximum(j - 1, 0)], top)
    inside = under[to_a][:, to_b]
    distance = np.where(face, np.minimum(da, db), 0.0)
    return {"v": v, "f": f, "face": side, "source": v.copy(), "deep": np.r_[distance.ravel(), np.full(nx * ny, -1e-3)], "merge": np.r_[merge.ravel(), inside.ravel()], "foot": np.r_[foot.ravel(), inside.ravel()],
            "flat": np.r_[flat.ravel(), inside.ravel()], "at": np.tile(np.c_[a.ravel(), y.ravel()], (2, 1))}


def staples(q: Sheet, inner: bool = True) -> dict:
    """The flat metal clips that hold two scales together. They sit at the upper end of each tier, on both sides of the skirt."""
    wide = q.p.get("wide", 16)
    wide = [wide] * (q.columns // 2) if np.isscalar(wide) else list(wide)
    wide = np.array(wide + wide[-2::-1], float) / 1000
    rng, tall, thick = np.random.default_rng(9), *STAPLE
    # Seven points along the clip, three across it, and a ring around them for the slope and the wall.
    gx, gy = np.meshgrid(np.r_[-1, -0.94, np.linspace(-0.62, 0.62, 3), 0.94, 1], np.r_[-1, -0.7, 0, 0.7, 1], indexing="ij")
    nx, ny = gx.shape
    g = np.arange(nx * ny).reshape(nx, ny)
    ring = np.concatenate([g[:, 0], g[-1, 1:], g[::-1, -1][1:], g[0, ::-1][1:-1]])
    p, r, s, w = g[:-1, :-1], g[1:, :-1], g[1:, 1:], g[:-1, 1:]
    skin = np.concatenate([np.stack([p, r, s], -1).reshape(-1, 3), np.stack([p, s, w], -1).reshape(-1, 3)])
    low = nx * ny + np.arange(len(ring))
    a, b = np.arange(len(ring)), np.roll(np.arange(len(ring)), -1)
    wall = np.concatenate([np.stack([ring[a], low[a], low[b]], 1), np.stack([ring[a], low[b], ring[b]], 1)])
    # In the light meshes a clip is a box of ten triangles.
    corner = np.array([[g[0 if x < 0 else -1, 0 if y < 0 else -1] for y in gy[0]] for x in gx[:, 0]])
    rim_corner = low[[int(np.nonzero(ring == k)[0][0]) for k in corner.ravel()[ring]]]
    box = np.r_[corner.ravel(), rim_corner]
    rows = {k: [] for k in ("v", "f", "face", "source", "deep", "merge", "foot", "flat", "at")}
    count = 0
    for side in (1, -1) if inner else (1,):
        for k in range(1, q.columns):
            for t in range(1, q.rows):
                u, y = q.place(np.array([k * 1.0]), np.array([t + 1e-6]))
                y = y - 0.0085 + rng.uniform(-0.001, 0.001)
                radius = float(q.radius(np.c_[u, y])[0])
                turn = rng.uniform(-0.05, 0.05)
                dx, dy = gx * wide[k - 1] / 2, gy * tall / 2
                dx, dy = dx * np.cos(turn) - dy * np.sin(turn), dy * np.cos(turn) + dx * np.sin(turn)
                base = (LOW + 0.0005) if side > 0 else INNER[0]
                slope = np.minimum((1 - np.abs(gx)) / 0.06, (1 - np.abs(gy)) / 0.3).clip(0, 1)
                uu, yy = u + np.degrees(dx / radius), y + dy
                x = q.point(uu, yy, side * (base + thick - 0.0005 * (1 - slope)))[0].reshape(-1, 3)
                foot = q.point(uu, yy, np.full(uu.shape, side * (base - 0.0007)))[0].reshape(-1, 3)[ring]
                f = np.concatenate([skin, wall])
                f = f if side < 0 else f[:, ::-1]
                v = np.concatenate([x, foot])
                n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])[: len(skin)].sum(0)
                if (n * (x.mean(0) - q.axis) * [1, 0, 1]).sum() * side < 0:
                    f = f[:, ::-1]
                rows["v"].append(v); rows["source"].append(v); rows["f"].append(f + count)
                rows["face"].append(np.zeros(len(f), int)); rows["deep"].append(np.r_[slope.ravel() * 0.0007, np.zeros(len(ring))])
                rows["merge"].append(box + count); rows["foot"].append(box + count); rows["flat"].append(np.full(len(v), count))
                rows["at"].append(np.tile([k * 1.0, float(y[0])], (len(v), 1)))
                count += len(v)
    return {k: np.concatenate(v) for k, v in rows.items()}


THICK = 0.0015           # half of the thickness of a cloth skirt, in metres
SEAMS = 0.0065, 0.0135, 0.0205         # the seams above the hem of a cloth skirt, in metres


def grid_part(q: Sheet, a, y, high, low, edge, rim) -> dict:
    """A piece that lies on the sheet: a grid of places with the heights of its outer and its inner side. `edge` is the distance from its rim.

    Both sides have the same triangles, and they share the points of the rim, which lie at the height `rim`. The field `pair` holds the
    number of the place for each point, so a point of the inner side has the same number as the point of the outer side above it.
    `light.py` then takes the same triangles away on both sides. With triangles of their own the inner side came through the outer one
    wherever the cloth bends, because the two are only 3 mm apart."""
    u = np.stack([q.angle(a[:, j], y[:, j]) for j in range(a.shape[1])], 1)
    end = np.zeros(a.shape, bool)
    end[[0, -1]] = end[:, [0, -1]] = True
    high, low = np.where(end, rim, high), np.where(end, rim, low)
    x, way = q.point(u, y, high)
    under, _ = q.point(u, y, low)
    nx, ny = a.shape
    top = np.arange(nx * ny).reshape(nx, ny)
    v = np.concatenate([x.reshape(-1, 3), under.reshape(-1, 3)])
    p, r, s, w = top[:-1, :-1], top[1:, :-1], top[1:, 1:], top[:-1, 1:]
    outer = np.concatenate([np.stack([p, r, s], -1).reshape(-1, 3), np.stack([p, s, w], -1).reshape(-1, 3)])
    normal = np.cross(v[outer[:, 1]] - v[outer[:, 0]], v[outer[:, 2]] - v[outer[:, 0]])
    if (normal * way.reshape(-1, 3)[outer[:, 0]]).sum() < 0:
        outer = outer[:, ::-1]
    back = np.where(end.ravel(), top.ravel(), top.ravel() + nx * ny)
    m = {"v": v, "f": np.concatenate([outer, back[outer[:, ::-1]]]), "face": np.repeat([0, 2], len(outer)), "source": v.copy(), "pair": np.tile(top.ravel(), 2),
         "deep": np.r_[edge.ravel(), np.full(nx * ny, -1e-3)], "at": np.tile(np.c_[a.ravel(), y.ravel()], (2, 1))}
    return only(m, np.ones(len(m["f"]), bool))


def only(m: dict, keep) -> dict:
    """The piece `m` with the triangles `keep` and their points alone."""
    used, f = np.unique(m["f"][keep], return_inverse=True)
    same = np.arange(len(used))
    return {**{k: m[k][used] for k in ("v", "source", "deep", "at", "pair")}, "f": f.reshape(-1, 3), "face": m["face"][keep], "merge": same, "foot": same, "flat": same}


def cloth(q: Sheet, seed: int = 6) -> dict:
    """A skirt of one smooth cloth on the same sheet. It has a hem with three seams and soft folds that grow from the belt down."""
    rng, folds = np.random.default_rng(seed), q.p["cloth"].get("folds", 5) / 1000
    fine_a = np.linspace(0, q.columns, 801)
    u, y = q.place(np.minimum(fine_a, q.columns - 1e-6), np.full(801, 0.6 * q.rows))
    way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q.point(u, y)[0], axis=0), axis=1))]
    side = np.r_[0, 0.0012, 0.003, 0.0065, 0.008, 0.0095]                       # the front edges have one seam
    x = np.r_[side, np.linspace(0.016, way[-1] - 0.016, int(way[-1] / CELL)), way[-1] - side[::-1]]
    A = np.interp(x, way, fine_a).clip(0, q.columns - 1e-6)
    lines = np.r_[0, 0.0012, np.sort(np.r_[[(s - 0.0016, s, s + 0.0016) for s in SEAMS]].ravel()), 0.028]
    y0, y1 = q.place(A, np.full(len(A), 1e-6))[1], q.place(A, np.full(len(A), q.rows - 1e-6))[1]
    share = np.linspace(0, 1, int((y0 - y1).mean() / CELL))
    yy = np.concatenate([y0[:, None] + (y1 + 0.036 - y0)[:, None] * share, y1[:, None] + lines[::-1]], 1)
    a = np.broadcast_to(A[:, None], yy.shape).copy()
    down = ((y0[:, None] - yy) / (y0 - y1)[:, None]).clip(0, 1)
    # Soft folds of different width. They only go outward, so that the clothes below keep their room.
    at, wave = x / way[-1], np.zeros(len(x))
    for k in (5, 7, 11, 16):
        wave += rng.uniform(0.5, 1) / k ** 0.5 * np.sin(2 * np.pi * (k * at + rng.uniform()))
    wave = (wave - wave.min()) / (wave.max() - wave.min())
    lift = folds * wave[:, None] * STEP(0.1, 1.0, down) * STEP(0, 0.03, np.minimum(x, way[-1] - x))[:, None]
    hem, front = yy - y1[:, None], np.minimum(x, way[-1] - x)[:, None]
    edge = np.minimum(np.broadcast_to(front, yy.shape), hem)
    seam = sum(np.exp(-(((hem - s) / 0.0009) ** 2)) for s in SEAMS) * (front > 0.004) + np.exp(-(((front - 0.0065) / 0.0009) ** 2)) * (hem > 0.004)
    thick = THICK * (0.45 + 0.55 * STEP(0, 0.0015, edge)) + 0.0004 * (1 - STEP(0.022, 0.026, np.minimum(hem, front + 0.0125)))
    return grid_part(q, a, yy, lift + thick - 0.0009 * seam.clip(0, 1), lift - thick, edge, lift)


def patch(q: Sheet) -> dict:
    """The flat piece of leather that hangs from the belt over the middle of a cloth skirt."""
    half, low, r = [*q.p["cloth"]["patch"], 22][:3]
    half, low, r, middle = half / 1000, low / 100, r / 1000, q.columns / 2
    top = q.place(np.array([middle]), np.array([1e-6]))[1][0]
    d = np.r_[0, 0.001, 0.0025, 0.005, 0.0065, 0.008]
    x = np.r_[-half + d, np.linspace(-half + 0.014, half - 0.014, int(2 * half / CELL)), half - d[::-1]]
    y = np.r_[np.linspace(top, low + 0.014, int((top - low) / CELL)), low + d[::-1]]
    xx, yy = np.meshgrid(x, y, indexing="ij")
    # The two lower corners are round.
    from_low, from_side = yy - low, half - np.abs(xx)
    cx, cy = np.maximum(r - from_side, 0), np.maximum(r - from_low, 0)
    far = np.hypot(cx, cy)
    pull = np.where(far > 1e-9, np.maximum(np.maximum(cx, cy), 1e-9) / np.maximum(far, 1e-9), 1)
    xx, yy = np.sign(xx) * (half - (r - cx * pull)) * (cx > 0) + xx * (cx <= 0), (low + r - cy * pull) * (cy > 0) + yy * (cy <= 0)
    edge = np.where((cx > 0) & (cy > 0), r - np.maximum(cx, cy), np.minimum(from_low, from_side))
    # The place of a point across the skirt, from its distance to the middle at this height.
    a = np.empty(xx.shape)
    grid = np.linspace(middle - 3, middle + 3, 161)
    for j in range(xx.shape[1]):
        level = np.full(161, float(np.median(yy[:, j])))
        s = np.cumsum(np.r_[0, np.linalg.norm(np.diff(q.point(q.angle(grid, level), level)[0], axis=0), axis=1)])
        a[:, j] = np.interp(xx[:, j], s - s[80], grid)
    seam = np.exp(-(((edge - 0.0065) / 0.0009) ** 2))
    high = THICK + 0.0004 + 0.0032 * (0.35 + 0.65 * STEP(0, 0.002, edge)) - 0.0008 * seam
    return grid_part(q, a, yy, high, np.full(xx.shape, THICK - 0.0004), edge, THICK - 0.0004)


def below(m: dict, piece: dict, inset: float = 0.010) -> dict:
    """The skirt `m` without the place that the flat `piece` covers, more than `inset` metres inside the edge of the piece.

    The two lie only a few millimetres apart. In the light meshes the skirt came through the piece at every step. The inner side has the
    same hole as the outer side, and the piece has an inner side of its own there."""
    top, out = np.unique(piece["f"][piece["face"] == 0]), np.unique(m["f"][m["face"] == 0])
    far, near = core.B.cKDTree(piece["v"][top]).query(m["v"][out])
    hidden = np.zeros(m["pair"].max() + 1, bool)
    hidden[m["pair"][out]] = (far < 0.012) & (piece["deep"][top][near] > inset)
    return only(m, ~hidden[m["pair"][m["f"]]].all(1))


def add(o: dict, out: dict) -> dict:
    """The finished parts of `build.build` with the skirt behind them."""
    from cloth_layers import thigh_share

    p = o["scales"]
    names = [str(n) for n in out["names"]]
    on_top = np.array([k for k, n in enumerate(names) if n.startswith(("belt", "glove"))])
    belt = np.array([k for k, n in enumerate(names) if n.startswith("belt")])
    q = Sheet(o, out["v"][~np.isin(out["point_part"], on_top)], out["v"][np.isin(out["point_part"], belt)])
    if "cloth" in p:
        made = [("skirt", p.get("material", "skirt"), cloth(q))]
        if "patch" in p["cloth"]:
            piece = patch(q)
            made = [(*made[0][:2], below(made[0][2], piece)), ("patch", p["cloth"].get("patch_material", "patch"), piece)]
    else:
        made = [("skirt", p.get("material", "scale"), scales(q)), ("staple", p.get("staple", "staple"), staples(q, p.get("inner", True)))]
    out = {**out, "thighs": np.full((len(out["v"]), 2), np.nan), "sheet": np.full((len(out["v"]), 2), np.nan)}
    if "cloth" in p:
        out["pair"] = np.full(len(out["v"]), -1)
    for name, material, m in made:
        at, k, n = len(out["v"]), len(out["names"]), len(m["v"])
        new = {"v": m["v"], "source": m["source"], "deep": m["deep"], "f": m["f"] + at, "face": m["face"], "part": np.full(len(m["f"]), k), "point_part": np.full(n, k), "sheet": m["at"],
               "merge": m["merge"] + at, "foot": m["foot"] + at, "flat": m["flat"] + at, "zone": np.full(n, -1), "cover": np.full(n, -1.0), "by": np.full(n, -1), "deep_by": np.full(n, -1.0),
               "thighs": thigh_share(o["side"], m["v"], p.get("legs", 0.7), p["top"] / 100, 0.75 * p["top"] / 100)}
        if "cloth" in p:
            new["pair"] = m["pair"]
        last = {"names": name, "material": material, "bone": "", "hard": False, "on": "" if name == "skirt" else "skirt"}
        out = {**out, **{key: np.concatenate([out[key], a]) for key, a in new.items()}, **{key: np.append(out[key], a) for key, a in last.items()}}
        say(f"  {name}: {len(m['f'])} triangles")
    return out


# ------------------------------------------------ the guide


def guide(name: str, o: dict) -> dict:
    """Writes cloth.npz, the simple sheet that the game simulates. It has the same format as the guide of a robe (`guides.py`)."""
    import guides

    q, g = Sheet(o), o["scales"].get("guide", {})
    top = guides.belt_low(o) + 0.004
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("v", "source", "point_part", "names", "sheet", "face", "f")}
    with np.load(BUILD / name / "bind.npz") as z:
        b = {k: z[k] for k in z.files}
    names = [str(n) for n in m["names"]]
    mine = [names.index(x) for x in ("skirt", "staple", "patch") if x in names]
    ids = np.nonzero(m["point_part"] == mine[0])[0]
    if "patch" in names:                       # the skirt has a hole below the flat piece, and the inner side of the piece closes it
        ids = np.union1d(ids, np.unique(m["f"][(m["face"] == 2) & (m["point_part"][m["f"][:, 0]] == names.index("patch"))]))
    columns, rows = g.get("columns", 13), g.get("rows", 8)
    # The columns stand at even distances around the hem.
    fine_a = np.linspace(0, q.columns, 401)
    u, y = q.place(np.minimum(fine_a, q.columns - 1e-6), np.full(401, q.rows * 0.75))
    x, _ = q.point(u, y)
    way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(x, axis=0), axis=1))]
    A = np.interp(np.linspace(0, way[-1], columns), way, fine_a)
    A = (A + (q.columns - A)[::-1]) / 2
    gap = np.r_[g.get("first", 1.3), np.ones(rows - 2)]
    S = np.r_[0, np.cumsum(gap) / gap.sum()]
    hem = lambda a: q.place(np.clip(a, 0, q.columns - 1e-6), np.full(np.shape(a), q.rows - 1e-6))[1]  # noqa: E731
    aa, ss = np.meshgrid(A, S, indexing="ij")
    yy = top - ss * (top - hem(A)[:, None])
    # The middle of the finished cloth: the mean of the outer and the inner side around each point.
    flat = lambda a, y: np.c_[0.07 * a, y]  # noqa: E731
    d, i = core.B.cKDTree(flat(*m["sheet"][ids].T)).query(flat(aa.ravel(), yy.ravel()), k=32)
    w = 1 / (d + 0.004) ** 2
    w /= w.sum(1, keepdims=True)
    uu, r, _ = q.polar(m["source"][ids])
    rr = (r[i] * w).sum(1)
    # The angle comes from the lines of the skirt and not from the mean, because the mean of points at the front edge lies too far behind.
    b_of = np.linspace(0, q.rows - 1e-6, 300)
    angle = np.empty(aa.shape)
    for k, a in enumerate(A):
        ua, ya = q.place(np.full(300, min(a, q.columns - 1e-6)), b_of)
        angle[k] = np.interp(-yy[k], -ya, ua)
    angle = angle.ravel()
    rr = rr + g.get("ease", 0) / 1000 * STEP(0, 0.1, top - yy.ravel())
    e = np.radians(angle)
    v = q.axis * [1, 0, 1] + np.c_[np.sin(e) * rr, yy.ravel(), np.cos(e) * rr]
    grid = np.arange(len(v)).reshape(aa.shape)
    c0, c1, c2, c3 = grid[:-1, :-1], grid[1:, :-1], grid[:-1, 1:], grid[1:, 1:]
    # The two halves have mirrored diagonals, so that the cloth moves in the same way on both sides.
    left = ((A[:-1] + A[1:]) / 2 < q.columns / 2)[:, None] & np.ones_like(c0, bool)
    one = np.where(left[..., None, None], np.stack([np.stack([c0, c2, c3], -1), np.stack([c0, c3, c1], -1)], 2), np.stack([np.stack([c0, c2, c1], -1), np.stack([c1, c2, c3], -1)], 2))
    f = one.reshape(-1, 3)
    if len(v) > guides.MOST:
        raise SystemExit(f"The guide has {len(v)} points, and the game allows {guides.MOST}.")
    n = core.normals(v, f)
    if ((v - q.axis) * n)[:, [0, 2]].sum() < 0:
        f = f[:, ::-1]
    held = np.zeros(len(v), np.float32)
    held[grid[:, 0]] = 1
    if "slip" in g:
        near, far, much = g["slip"]
        away = np.abs((angle.reshape(aa.shape)[:, 0] + 180) % 360 - 180)
        held[grid[(away >= near) & (away <= far), 0]] = much
    # A hand swings past the front edges. Without a hold there, it gets below the edge and throws the whole skirt up.
    for k, much in enumerate(g.get("edge", [])):
        for side in range(g.get("edge_columns", 1)):
            held[grid[[side, columns - 1 - side], k + 1]] = much
    for k, much in enumerate(g.get("stiff", [])):
        held[grid[:, k + 1]] = np.maximum(held[grid[:, k + 1]], much)
    move, weight = np.einsum("pk,cpki->cpi", w, b["move"][:, ids[i]]), np.einsum("pk,pkb->pb", w, b["weight"][ids[i]])
    out = {"name": np.array("skirt"), "kind": np.array("skirt"), "points": v.astype("f4"), "triangles": f.astype("u4"), "held": held, "bones": b["bones"], "weight": weight.astype("f4"), "channels": b["channels"],
           "moves": move.astype("f4"), "thickness": np.array((HIGH + INNER[0]) / 2)}
    out.update(guides.wool(g))
    # ---- the points of the light meshes that follow the guide
    with np.load(BUILD / name / "light.npz") as z:
        x, part = z["source"].astype(float), z["point_part"]
    on = np.isin(part, mine)
    every = np.nonzero(np.isin(m["point_part"], mine))[0]
    at = np.zeros((len(x), 2))
    far, k = core.B.cKDTree(m["source"][every]).query(x[on])
    at[on] = m["sheet"][every[k]]
    a = np.clip(at[:, 0], 0, q.columns)
    k = np.clip(np.searchsorted(A, a) - 1, 0, columns - 2)
    t = np.clip((a - A[k]) / (A[k + 1] - A[k]), 0, 1)
    h = hem(A)
    s = np.clip((top - at[:, 1]) / np.maximum(top - (h[k] * (1 - t) + h[k + 1] * t), 1e-3), 0, 1)
    r = np.clip(np.searchsorted(S, s, side="right") - 1, 0, rows - 2)
    p = (s - S[r]) / (S[r + 1] - S[r])
    links = np.stack([grid[k, r], grid[k + 1, r], grid[k, r + 1], grid[k + 1, r + 1]], 1)
    much = np.stack([(1 - t) * (1 - p), t * (1 - p), (1 - t) * p, t * p], 1)
    share = np.where(on, STEP(0.0, g.get("soft", 30) / 1000, top - at[:, 1]), 0)
    # What lies on the skirt, and the clothes above the belt, are not below the cloth (see `guides.make`).
    above = on | np.array([n.startswith("belt") for n in names] + [False])[part]
    above |= (x[:, 1] > top) & (x[:, 1] < top + 0.15) & (np.hypot(x[:, 0], x[:, 2]) < 0.25)
    share[above & (share <= 0)] = guides.ABOVE
    out.update(links=links.astype("u4"), link_weights=much.astype("f4"), share=share.astype("f4"))
    save(BUILD / name / "cloth.npz", **out)
    e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1) * 100
    say(f"{name}: the guide of the skirt has {len(v)} points and {len(f)} triangles, with {long.min():.1f} to {long.max():.1f} cm between points, and {int((share > 0).sum())} points of the light meshes follow it")
    return out


# ------------------------------------------------ the steps of `rebuild.py`


def build_all(name: str) -> dict:
    """`build.build` on the original without its skirt, and then the new skirt."""
    import build

    o, whole = pt.load(name), fine.load
    fine.load = lambda *a: without(whole(*a), o["scales"])
    try:
        out = build.build(name)
    finally:
        fine.load = whole
    out = add(o, out)
    save(BUILD / name / "parts.npz", **out)
    build.look(out, o["side"], BUILD / name / "parts.png")
    return out


def game(mod: str, name: str) -> None:
    """`to_game.py`, which asks `guides.py` for the guide of a robe. Here it gets the guide of the skirt."""
    import runpy

    import guides

    robe, guides.make = guides.make, lambda n: guide(n, pt.load(n))
    sys.argv = ["to_game.py", mod, name]
    try:
        runpy.run_path(str(HERE / "to_game.py"), run_name="__main__")
    finally:
        guides.make = robe


def picture(name: str, path: str) -> None:
    from render import Mesh, renderer, sheet

    o = pt.load(name)
    q, skin, r = Sheet(o), onto_body.skin(o["side"]), renderer()
    made = ((cloth(q), (0.12, 0.16, 0.35)), (patch(q), (0.2, 0.17, 0.14))) if "cloth" in o["scales"] else ((scales(q), (0.3, 0.25, 0.2)), (staples(q), (0.7, 0.7, 0.7)))
    draw = [Mesh(m["v"], m["f"], colour=c) for m, c in made] + [Mesh(skin.v, skin.f, colour=(0.6, 0.42, 0.33))]
    sheet([[r.look(draw, yaw, 0, (0, 0.72, 0), 0.8, (900, 900)) for yaw in (0, 90, 180)]], path)


if __name__ == "__main__":
    what, *more = sys.argv[1:]
    {"build": build_all, "guide": lambda name: guide(name, pt.load(name)), "game": game, "picture": picture}[what](*more)
