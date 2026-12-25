"""Lines of folds for cloth. The lines tell where a garment folds, and the simulation in `drape.py` gives the folds their form.

A simulation alone puts folds only where the cloth is pressed together, and a tube of cloth that is too wide first grows into
a ring. So a garment starts with the folds that its cut makes: gathers at a belt, lines that a crossing front pulls, folds
that run around the inner side of an elbow. Each fold is a line on a flat map of the garment, with a width and a height.
"""
from __future__ import annotations

import numpy as np

from common import core

STEP = core.smoothstep


class Fold:
    """points n x 2 in metres on the flat map, the width of the ridge and its height in metres, and how the ends run out."""

    def __init__(self, points, wide: float, high: float, start: float = 0.02, end: float = 0.05, grow: float = 0.3) -> None:
        self.points, self.wide, self.high, self.start, self.end, self.grow = np.asarray(points, float), wide, high, start, end, grow

    def lift(self, q: np.ndarray) -> np.ndarray:
        p = self.points
        reach = self.wide * (1 + self.grow) * 2.4
        out = np.zeros(len(q))
        i = np.nonzero(((q > p.min(0) - reach) & (q < p.max(0) + reach)).all(1))[0]
        if not len(i):
            return out
        x = q[i]
        long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
        best, at = np.full(len(x), np.inf), np.zeros(len(x))
        for k in range(len(p) - 1):
            ab = p[k + 1] - p[k]
            t = np.clip(((x - p[k]) @ ab) / (ab @ ab), 0, 1)
            r = np.linalg.norm(x - p[k] - t[:, None] * ab, axis=1)
            on = r < best
            best[on], at[on] = r[on], (long[k] + t * (long[k + 1] - long[k]))[on]
        s = at / long[-1]
        w = self.wide * (1 + self.grow * s)
        d = best / w
        # A ridge with a narrow back and a shallow valley on both sides, so that the cloth is neither added nor taken away on average.
        shape = np.exp(-((d / 0.60) ** 1.5)) - 0.42 * np.exp(-(((d - 1.25) / 0.55) ** 2))
        ends = STEP(0, self.start, at) if self.start else 1.0
        out[i] = self.high * shape * ends * (STEP(0, self.end, long[-1] - at) if self.end else 1.0)
        return out


def bent(a, b, bow: float = 0.0, n: int = 9):
    """A line from a to b that bows sideways by a share of its length."""
    a, b = np.asarray(a, float), np.asarray(b, float)
    t = np.linspace(0, 1, n)[:, None]
    d = b - a
    return a + t * d + 4 * bow * t * (1 - t) * np.array([-d[1], d[0]])


def smooth(x, rounds: int):
    """Numbers along a line without their small steps. The two ends stay."""
    x = np.array(x, float)
    for _ in range(rounds):
        x[1:-1] = 0.5 * x[1:-1] + 0.25 * (x[:-2] + x[2:])
    return x


def curved(points, step: float = 0.008):
    """A soft curve through a few points."""
    p = np.asarray(points, float)
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
    s = np.linspace(0, long[-1], max(int(long[-1] / step), 4) + 1)
    return smooth(np.stack([np.interp(s, long, p[:, k]) for k in range(2)], 1), 12)


def gathers(rng, around, base, lean, space=(0.022, 0.042), long=(0.04, 0.16), wide=(0.0075, 0.012), high=(0.004, 0.0075)):
    """Folds that rise from a belt between two places `around` on the map. `base` gives the height of the belt, and `lean` how far a fold leans sideways for each metre of height."""
    out = []
    x = around[0] + rng.uniform(0, space[1])
    while x < around[1]:
        # Long and short folds take turns, as they do when cloth is pulled together.
        k = rng.uniform(0, 1) ** 1.6
        h = long[0] + (long[1] - long[0]) * k
        w = rng.uniform(*wide) * (0.85 + 0.35 * k)
        y = base(x)
        out.append(Fold(bent([x, y - 0.012], [x + (lean(x) + rng.normal(0, 0.12)) * h, y + h], rng.normal(0, 0.05)), w, rng.uniform(*high) * (0.75 + 0.4 * k), start=0, end=0.55 * h, grow=0.8))
        x += rng.uniform(*space) * (0.8 + 0.5 * k)
    return out


def lifted(q, folds) -> np.ndarray:
    out = np.zeros(len(q))
    for f in folds:
        out += f.lift(q)
    return out
