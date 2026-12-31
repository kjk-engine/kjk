"""Lays strand cards over a hair surface: locks, thin pieces, the fine hairs of the hairline, and flyaways.

A `Sheet` is the surface of a hairstyle, cut from the MakeHuman mesh and bent to the head. Its first direction runs across
the strands (`a`, in rows of the mesh) and its second from the root to the tip (`t`, from 0 to 1).
All lengths are in millimetres.
"""
from __future__ import annotations

import numpy as np
from scipy.ndimage import gaussian_filter1d, map_coordinates

import strands
from mesh import c, project, quads, tris, unit

ALWAYS = 1000.0  # how much a layer counts that `fewer` never takes out


def ramp(a, b, x):
    return c.smoothstep(a, b, np.asarray(x, float))


def even(row: np.ndarray, n: int) -> np.ndarray:
    """`n` points at even distances along a curve."""
    from scipy.interpolate import CubicSpline

    d = np.r_[0, np.cumsum(np.maximum(np.linalg.norm(np.diff(row, axis=0), axis=1), 1e-6))]
    fine = CubicSpline(d, row)(np.linspace(0, d[-1], 400))
    d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(fine, axis=0), axis=1))]
    return np.stack([np.interp(np.linspace(0, d[-1], n), d, x) for x in fine.T], 1)


def blend(n: int, knots: int, rng, reach=1.0) -> np.ndarray:
    """A smooth random curve around zero with `n` places."""
    x = np.linspace(0, 1, n)
    return sum(rng.normal() / (k + 1) * np.sin(np.pi * (k + 1) * x + rng.uniform(0, 6.3)) for k in range(knots)) * reach


class Sheet:
    def __init__(self, grid: np.ndarray, first: float, outward, step=1.0) -> None:
        """`grid` has rows x places x 3 numbers. `first` is the number of its first row, and `step` is the difference between two rows.
        `outward` points away from the head."""
        self.p, self.first, self.step = grid, first, step
        n = unit(np.cross(np.gradient(grid, axis=0), np.gradient(grid, axis=1)))
        n *= np.sign(np.median(project(n, outward(grid))) or 1)
        # A fold or a pinched end has no clear normal of its own.
        self.n = unit(0.8 * n + 0.2 * outward(grid))
        self.long = np.linalg.norm(np.diff(grid, axis=1), axis=2).sum(1)
        self.wide = np.linalg.norm(np.gradient(grid, axis=0), axis=2) / step

    def _read(self, q, a, t):
        at = [(np.asarray(a, float) - self.first) / self.step, np.asarray(t, float) * (self.p.shape[1] - 1)]
        at = np.broadcast_arrays(*np.atleast_1d(*at))
        q = q[..., None] if q.ndim == 2 else q
        return np.stack([map_coordinates(x, at, order=1 if q.shape[-1] == 1 else 3, mode="nearest") for x in np.moveaxis(q, -1, 0)], -1)

    def at(self, a, t):
        return self._read(self.p, a, t)

    def normal(self, a, t):
        return unit(self._read(self.n, a, t))

    def trimmed(self, start: np.ndarray) -> "Sheet":
        """The same surface with rows that start farther back. `start` holds one place from 0 to 1 for each row."""
        rows, m = self.p.shape[:2]
        k = np.linspace(0, 1, m)[None]
        t = start[:, None] + (1 - start[:, None]) * k
        a = np.broadcast_to(self.first + self.step * np.arange(rows)[:, None], t.shape)
        new = Sheet(self.at(a, t), self.first, lambda g: self.normal(a, t), self.step)
        return new

    def part(self, lo: float, hi: float) -> "Sheet":
        """The rows from `lo` to `hi` as a sheet of their own."""
        i, j = round((lo - self.first) / self.step), round((hi - self.first) / self.step) + 1
        n = self.n[i:j]
        return Sheet(self.p[i:j], lo, lambda g: n, self.step)

    def spacing(self, a, t) -> float:
        """The distance between two rows in millimetres."""
        return float(np.maximum(self._read(self.wide, a, t), 0.5).mean())

    def length(self, a) -> float:
        return float(np.interp(a, self.first + self.step * np.arange(len(self.long)), self.long))


def flat_edge(hair, s: Sheet, outward, *, start=0.25, slope=0.08, bend=11.0, steep=0.36, most=10.0, rows=None, fade=(0.55, 0.8)) -> Sheet:
    """Lets the hair start on the skin. It lies flat for the first centimetre, `slope` high for each millimetre, and then rises with the slope `steep`
    until it is `most` millimetres high.

    `rows` gives the share of the change for each row, and `fade` the places along the hair between which the old form comes back.
    """
    p = s.p.copy()
    count, m = p.shape[:2]
    share = np.ones(count) if rows is None else rows
    t = np.linspace(0, 1, m)
    d, q, n = hair.closest(p)
    along = np.concatenate([np.zeros((count, 1)), np.cumsum(np.linalg.norm(np.diff(p, axis=1), axis=2), axis=1)], 1)
    limit = start + slope * along + (steep - slope) * 3.0 * np.logaddexp(0, (along - bend) / 3.0)
    limit = -1.5 * np.logaddexp(-limit / 1.5, -most / 1.5)
    high = np.minimum(np.maximum(d, 0.2), limit)
    high = high + 0.15 * np.maximum(d - high, 0) * ramp(8, 28, along)  # A little of the old form stays.
    w = (share[:, None] * ramp(fade[1], fade[0], t)[None])[..., None]
    w = w * (d < 40)[..., None]
    # The skin's folds would show in the hair, so its height is taken along a smooth normal.
    n = np.stack([gaussian_filter1d(gaussian_filter1d(x, 1.5, axis=1, mode="nearest"), 1.0, axis=0, mode="nearest") for x in np.moveaxis(n, -1, 0)], -1)
    p = p + (q + unit(n) * high[..., None] - p) * w
    return Sheet(p, s.first, outward, s.step)


def normals(p: np.ndarray, like: np.ndarray, share=0.8) -> np.ndarray:
    n = unit(np.cross(np.gradient(p, axis=0), np.gradient(p, axis=1)))
    n *= np.where(project(n, like) < 0, -1, 1)[..., None]
    return unit(share * n + (1 - share) * like)


def add(hair, p, n, uv, strand, *, swing=0.0, part=0, depth=0.9) -> None:
    f = tris(quads(np.arange(p.shape[0] * p.shape[1]).reshape(p.shape[:2])))
    hair.add(p, f, uv, n, depth, strand, swing, part)
    hair.items[-1]["grid"] = p.shape[:2]


def shell(hair, s: Sheet, lo: float, hi: float, card: str, *, across: int, along: int, drop=1.0, sink=0.09, flip=False, start=0.0, end=1.0, bunch=1.3) -> None:
    """The closed lowest layer. It lies `drop` under the surface from the part `sink` of its length on."""
    a, t = np.meshgrid(np.linspace(lo, hi, across + 1), start + (end - start) * np.linspace(0, 1, along + 1) ** bunch, indexing="ij")
    n = s.normal(a, t)
    # At the hairline the layer lies on the skin, so it may not sink.
    p = s.at(a, t) - n * (drop * ramp(0, sink, t))[..., None]
    u = (a - lo) / (hi - lo)
    add(hair, p, n, strands.place(card, 1 - u if flip else u, t), t, depth=0.45)
    # `fewer` keeps this layer whole. Without it, skin shows between the locks as soon as they move.
    hair.items[-1]["care"] = ALWAYS


def lock(hair, s: Sheet, a: float, width: float, t0: float, t1: float, card: str, rng, *, across=2, along=12, lift=2.0, dome=1.2,
         tilt=0.0, drift=0.0, wave=0.0, rise=0.18, fall=0.15, end_lift=0.2, narrow=1.0, root_lift=0.0, part=0, swing=0.0, span=None, bunch=1.0,
         shape=0.75, skip=0.0, uneven=1.0) -> None:
    """One lock on the surface. Its middle stands `lift` above the surface and its edges `dome` lower.

    `width` is in millimetres at a third of its length. `drift` moves its tip sideways, in rows. `shape` says how much its own
    form changes the light. With 0 the light falls on it as on the surface below.
    `uneven` says how much its height changes along the way.
    `skip` leaves out the first part of the card, where its hairs start one after another. It makes the root of a long lock full.
    """
    k = np.linspace(0, 1, along + 1) ** bunch  # more points near the root, where the hair bends the most
    t = t0 + (t1 - t0) * k
    half = 0.5 * width / s.spacing(a, t0 + 0.35 * (t1 - t0))
    if span:
        half = min(half, span)
    centre = a + drift * k**1.3 + wave * (blend(along + 1, 3, rng)) * ramp(0, 0.3, k) * half
    u = np.linspace(-1, 1, across + 1)[:, None]
    w = half * (1 - (1 - narrow) * k)
    aa, tt = centre[None] + u * w[None], np.broadcast_to(t, (across + 1, along + 1))
    n0 = s.normal(aa, tt)
    env = (root_lift + (1 - root_lift) * ramp(0, rise, k)) * (end_lift + (1 - end_lift) * ramp(0, fall, 1 - k))
    high = 0.35 + (lift + 0.35 * lift * uneven * blend(along + 1, 3, rng, 0.4)) * env
    high = high[None] + (dome * (1 - u**2) - dome * 0.5 + tilt * u) * env[None]
    p = s.at(aa, tt) + n0 * np.maximum(high, 0.25)[..., None]
    n = normals(p, n0, shape)
    side = (u + 1) / 2
    uv = strands.place(card, 1 - side if rng.random() < 0.5 else side, skip + (1 - skip) * k[None])
    add(hair, p, n, uv, tt, swing=np.broadcast_to(np.asarray(swing)(tt) if callable(swing) else swing, tt.shape), part=part)


def thatch(hair, s: Sheet, rng, count: int, where, long, width, lift, *, rows=(1.5, 42.5, 24), places=(0.0, 0.95, 40), drift=0.6, along=9,
           cards=(0, 2, 3, 4, 5, 6, 3, 4), shorter=0.35) -> None:
    """Pieces that lie over one another like straw on a roof. `where` gives the share of pieces to keep at each place.

    Each piece starts low and ends high, so its tip lies over the roots of the pieces behind it and none cuts through another.
    `long`, `width` and `lift` are ranges in millimetres. The pieces near the tips are shorter by the share `shorter`.
    """
    made = 0
    # The pieces are spread evenly, and each is moved a little at random.
    grid = np.meshgrid(np.linspace(*rows[:2], rows[2]), np.linspace(*places[:2], places[2]), indexing="ij")
    for a, t in rng.permutation(np.stack(grid, -1).reshape(-1, 2)):
        if made == count:
            break
        a, t = a + rng.normal(0, 0.7), np.clip(t + rng.normal(0, 0.012), 0.004, 0.95)
        if rng.random() > where(a, t):
            continue
        made += 1
        size = s.length(a)
        reach = rng.uniform(*long) * (1 - shorter * c.smoothstep(0.6, 1, t))
        lock(hair, s, a, rng.uniform(*width), t, min(1, t + reach / size), f"free{rng.choice(cards)}", rng, across=2, along=along,
             lift=rng.uniform(*lift), dome=0.5, tilt=rng.normal(0, 0.25), drift=rng.normal(0, drift), wave=0.6, rise=1.0, fall=0.01, end_lift=1, shape=0.3)


def stack(hair, s: Sheet, rng, count: int, where, long, width, *, base=2.3, gap=0.27, rows=(1.5, 42.5, 24), places=(0.0, 0.95, 40), drift=0.6, along=12,
          cards=(0, 2, 3, 4, 5, 6, 3, 4), shorter=0.35, foot=26.0) -> None:
    """Long pieces like those of `thatch`, but each has a height of its own. Pieces that overlap never share a height, so none cuts through another.

    Two pieces that cross in a very flat angle would show the edges of their triangles. `base` is the lowest height and `gap` the distance between two heights.
    A piece starts at its own height, where its hairs begin one after another. Near the start of the hair it rises to it within `foot` millimetres.
    """
    grid = np.meshgrid(np.linspace(*rows[:2], rows[2]), np.linspace(*places[:2], places[2]), indexing="ij")
    placed: list[tuple] = []
    for a, t in rng.permutation(np.stack(grid, -1).reshape(-1, 2)):
        if len(placed) == count:
            break
        a, t = a + rng.normal(0, 0.7), np.clip(t + rng.normal(0, 0.012), 0.004, 0.95)
        if rng.random() > where(a, t):
            continue
        size, wide, turn = s.length(a), rng.uniform(*width), rng.normal(0, drift)
        t1 = min(1, t + rng.uniform(*long) * (1 - shorter * c.smoothstep(0.6, 1, t)) / size)
        half = 0.62 * wide / s.spacing(a, t + 0.35 * (t1 - t))
        lo, hi = min(a, a + turn) - half, max(a, a + turn) + half
        used = {q[4] for q in placed if q[0] < hi and q[1] > lo and q[2] < t1 and q[3] > t}
        level = next(k for k in range(count) if k not in used)
        placed.append((lo, hi, t, t1, level))
        lock(hair, s, a, wide, t, t1, f"free{rng.choice(cards)}", rng, across=2, along=along, lift=base + gap * level, dome=0, drift=turn, wave=0.3,
             rise=min(0.5, foot / ((t1 - t) * size)), root_lift=float(ramp(0.05, 0.16, t)), fall=0.01, end_lift=1, shape=0, uneven=0)


def ribbon(hair, path: np.ndarray, side: np.ndarray, face: np.ndarray, width, card: str, *, across=1, part=1, strand=(0.0, 1.0), swing=0.0,
           curl=0.0, flip=False, span=(0.0, 1.0)) -> None:
    """A card along any curve. `side` is the direction of its width and `face` the normal for the light."""
    m = len(path)
    u = np.linspace(-1, 1, across + 1)[:, None, None]
    w = np.broadcast_to(np.asarray(width, float), (m,))[None, :, None]
    side = unit(np.broadcast_to(side, path.shape))
    out = unit(np.cross(side, np.gradient(path, axis=0)))
    p = path[None] + u * 0.5 * w * side[None] + (1 - u**2) * curl * w * out[None]
    k = np.linspace(0, 1, m)
    x = (u[..., 0] + 1) / 2
    uv = strands.place(card, 1 - x if flip else x, span[0] + (span[1] - span[0]) * k[None])
    s = np.broadcast_to(strand[0] + (strand[1] - strand[0]) * k, p.shape[:2])
    add(hair, p, np.broadcast_to(face, p.shape), uv, s, swing=np.broadcast_to(swing, p.shape[:2]), part=part)


class Hairline:
    """A part of the edge of the hair on the skin.

    `into` points along the skin from the edge into the hair, and `way` is the direction in which the hair grows there.
    At the forehead both are the same. Beside the ears and at the nape the hair runs along the edge or out over it.
    """

    def __init__(self, hair, s: Sheet, a, t0=0.0, inside=(0.0, 1.0), grow=(0.0, 1.0), toward=None) -> None:
        """The edge runs through the places `a`, `t0` of the sheet. `inside` is the step from there into the hair, in rows and in
        parts of the length. `grow` says how much of the strands' direction and how much of `into` make up `way`.
        `toward` is a direction that is added to it."""
        a, t = np.broadcast_arrays(np.asarray(a, float), np.asarray(t0, float))
        self.a, self.t, self.s, self.t0 = a, t, s, float(t[0])
        root = s.at(a, t)
        _, self.p, self.n = hair.closest(root)

        def flat(v):
            v = unit(v - self.n * project(v, self.n)[:, None])
            return unit(gaussian_filter1d(v, 2.0, axis=0, mode="nearest"))

        step = np.array(inside, float)
        self.into = flat(s.at(a + 0.07 * step[0] * 10, t + 0.07 * step[1]) - root)
        near = np.clip(t, 0.02, 0.93)
        flow = flat(s.at(a, near + 0.05) - s.at(a, near - 0.02))
        self.way = unit(grow[0] * flow + grow[1] * self.into)
        if toward is not None:
            self.way = flat(self.way + toward)

    def down(self, a: float) -> np.ndarray:
        """The direction along the line towards the nape."""
        k = int(np.clip(np.searchsorted(self.a, a), 1, len(self.a) - 1))
        return unit(self.p[k] - self.p[k - 1]) * np.sign(a or 1)


def hairline(hair, line: Hairline, rng, *, slant=15.0, over=True, thin=1.0, keep=None) -> None:
    """The fading edge of the hair in three rows: a few thin hairs far in front, short fine hairs, and longer ones that run into the hair.
    `keep` gives the share of hairs to keep for each row."""
    fringe(hair, line, rng, gap=2.0, width=7, before=(1, 10), reach=(3, 9), height=0.7, slant=1.6 * slant, turn=22, points=5, cards=("baby",), thin=thin, keep=keep)
    fringe(hair, line, rng, gap=1.5, width=5, before=(-3, 4), reach=(5, 13), height=0.8 if over else 0.45, slant=slant, turn=17, points=5, thin=thin, keep=keep)
    if over:
        fringe(hair, line, rng, gap=2.6, width=9, before=(-4, 3), reach=(28, 50), height=2.6, slant=0.4 * slant, turn=6, points=8, over=True,
               cards=("lock1",), span=(0.0, 0.5), keep=keep)


def rim(hair, line: Hairline, rng, *, gap=2.0, inside=(5.0, 11.0), beyond=(2.0, 8.0), lift=(0.4, 1.4), width=8.0, points=5, turn=12.0) -> None:
    """Fine hairs that come out from under the edge of the hair and end on the skin outside it."""
    step = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line.p, axis=0), axis=1))]
    d = np.arange(gap * rng.random(), step[-1], gap)
    d = d + rng.uniform(-0.4, 0.4, len(d)) * gap
    get = lambda q: unit(np.stack([np.interp(d, step, x) for x in q.T], 1))  # noqa: E731
    p0 = np.stack([np.interp(d, step, x) for x in line.p.T], 1)
    n, into, way = get(line.n), get(line.into), get(line.way)
    angle = np.radians(rng.normal(0, turn, len(d)))[:, None]
    way = unit(way * np.cos(angle) + np.cross(way, n) * np.sin(angle))
    # The hairs start inside and leave the hair at the edge.
    out = np.maximum(-project(way, into), 0.25)
    first, last = rng.uniform(*inside, len(d)), rng.uniform(*beyond, len(d))
    x = -first[:, None] + (first + last)[:, None] * np.linspace(0, 1, points)[None]
    path = p0[:, None] + way[:, None] * (x / out[:, None])[..., None]
    _, q, qn = hair.closest(path)
    high = 0.18 + rng.uniform(*lift, len(d))[:, None] * np.sin(np.pi * np.linspace(0.05, 0.92, points))[None]
    for p, nn in zip(q + qn * high[..., None], qn):
        ribbon(hair, p, np.cross(np.gradient(p, axis=0), nn), nn, width * rng.uniform(0.8, 1.25), f"edge{rng.integers(2)}", flip=rng.random() < 0.5, strand=(0.6, 1))


def fringe(hair, line: Hairline, rng, *, gap=2.6, before=(2.0, 7.0), reach=(20.0, 32.0), height=3.0, width=9.0, points=6, turn=9.0, slant=0.0, keep=None, over=False,
           cards=("edge0", "edge1"), span=(0.0, 1.0), thin=1.0) -> None:
    """Fine single hairs that start on the skin in front of the hairline and run into the hair.

    `slant` turns their first centimetre down towards the ear and the nape, in degrees. `before` says how far in front they start.
    With `thin` above 1 most hairs start close to the hair, and only a few fine ones start far in front.
    With `over` the hairs stay on top of the hair behind them. Without it they go under it after a few millimetres.
    """
    rough = blend(len(line.p), 9, rng, 0.9)
    step = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line.p, axis=0), axis=1))]
    for d in np.arange(gap * rng.random(), step[-1], gap):
        d = d + rng.uniform(-0.4, 0.4) * gap
        get = lambda q: np.array([np.interp(d, step, x) for x in q.T])  # noqa: E731, B023
        a = float(np.interp(d, step, line.a))
        if keep is not None and rng.random() > keep(a):
            continue
        p0, n, way = get(line.p), unit(get(line.n)), unit(get(line.way))
        side = np.cross(way, n)
        angle = np.radians(rng.normal(0, turn))
        way = unit(way * np.cos(angle) + side * np.sin(angle))
        far = ((rng.uniform(*before) - before[0]) / (before[1] - before[0])) ** thin
        back, long = before[0] + (before[1] - before[0]) * far + float(np.interp(d, step, rough)), rng.uniform(*reach)
        x = np.linspace(-back, long, points)
        length = line.s.length(a)
        # In front of the hairline the hairs lie on the skin. Behind it they ride on the hair.
        t = float(np.interp(d, step, line.t)) + np.maximum(x, 0) / length
        # In the middle of the forehead the hairs of both sides stand straight. Otherwise they would cross there.
        down = np.tan(np.radians(slant * float(ramp(0, 16, abs(p0[0]))) * rng.uniform(0.4, 1.4))) * 9 * (np.exp(-back / 9) - np.exp(-(x + back) / 9))
        down = side * (np.sign(project(side, line.down(a))) or 1) * down[:, None]
        on_hair = line.s.at(np.full(points, a), t) + side * (np.maximum(x, 0) * np.tan(angle))[:, None] + down
        on_skin = p0 + way * x[:, None] + down
        _, q, qn = hair.closest(on_skin)
        w = ramp(0, 7, x)[:, None]
        nn = unit(qn * (1 - w) + line.s.normal(np.full(points, a), t) * w)
        lift = 0.18 + height * rng.uniform(0.75, 1.25) * (ramp(-1, 14, x) if over else ramp(-1, 5, x)) - (0 if over else height + 1.6) * ramp(5, 12, x)
        p = q * (1 - w) + on_hair * w + nn * lift[:, None]
        ribbon(hair, p, np.cross(np.gradient(p, axis=0), nn), nn, width * rng.uniform(0.8, 1.25), ("baby", cards[rng.integers(len(cards))])[thin == 1 or far < 0.35],
               flip=rng.random() < 0.5, strand=(0, min(1, long / length)), span=span)


def flyaways(hair, s: Sheet, rng, count: int, a_range, t_range, *, reach=(28, 75), lift=(1.5, 4.0), arc=(1.0, 7.0), width=(4, 7), points=9,
             where=None, swing=None, wild=0.4) -> None:
    """Thin hairs that grow out of the surface in low arcs. Their cards stand on edge, so they show against the light at the outline.
    `wild` is the share of hairs with a free tip. The tips of the others go back into the hair."""
    made = 0
    for _ in range(count * 6):
        if made == count:
            break
        a, t = rng.uniform(*a_range), rng.uniform(*t_range)
        if where is not None and rng.random() > where(a, t):
            continue
        made += 1
        long = rng.uniform(*reach)
        t1 = min(t + long / s.length(a), 1.0 if swing is None else 1.0)
        k = np.linspace(0, 1, points)
        tt = t + (t1 - t) * k
        aa = a + rng.normal(0, 14 * wild) / s.spacing(a, t) * k**1.4
        n = s.normal(aa, tt)
        low, bow = rng.uniform(*lift), rng.uniform(*arc)
        if rng.random() < wild:
            high = low * ramp(0, 0.35, k) + bow * 1.5 * k**1.7
        else:
            high = (low + bow) * np.sin(np.pi * k ** rng.uniform(0.7, 1.4)) ** 0.9
        high = high - 0.8 * ramp(0.12, 0, k)
        p = s.at(aa, tt) + n * high[:, None]
        along = unit(np.gradient(p, axis=0))
        across = unit(np.cross(along, n))
        angle = rng.uniform(0.35, np.pi - 0.35)
        side = across * np.cos(angle) + n * np.sin(angle)
        ribbon(hair, p, side, n, rng.uniform(*width), f"fly{rng.choice(4, p=[.35, .35, .2, .1])}", flip=rng.random() < 0.5, strand=(t, t1),
               swing=0.0 if swing is None else swing(tt))
