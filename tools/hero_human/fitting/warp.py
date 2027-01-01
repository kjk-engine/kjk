"""Carries a garment from one body to another with a smooth warp.

Two bodies have the same points in the same order. Some of those points are the warp's anchors. The warp takes every
anchor from the first body to the second, and bends the space between them as little as possible. A garment that is moved
this way keeps its folds, seams and buckles, because close points move almost alike.
"""
from __future__ import annotations

import numpy as np

import core as c


class Warp:
    """Radial basis functions with the kernel r, and a straight part (move, turn, stretch) for places far from the body."""

    def __init__(self, anchors: np.ndarray, soft: float = 2e-3) -> None:
        self.a = a = np.asarray(anchors, np.float64)
        n = len(a)
        self.middle = a.mean(0)
        k = -np.linalg.norm(a[:, None] - a[None], axis=2)
        p = np.c_[np.ones(n), a - self.middle]
        m = np.zeros((n + 4, n + 4))
        # A little softness evens out anchors that lie almost on top of each other.
        m[:n, :n] = k + soft * np.eye(n)
        m[:n, n:], m[n:, :n] = p, p.T
        self.inv = np.linalg.inv(m)[:, :n]

    def matrix(self, x: np.ndarray) -> np.ndarray:
        """The matrix that turns the moves of the anchors into the moves of the points `x`."""
        out = np.empty((len(x), len(self.a)))
        for i in range(0, len(x), 2000):
            q = x[i : i + 2000]
            k = -np.linalg.norm(q[:, None] - self.a[None], axis=2)
            out[i : i + 2000] = np.c_[k, np.ones(len(q)), q - self.middle] @ self.inv
        return out

    def move(self, x: np.ndarray, by: np.ndarray) -> np.ndarray:
        """The points `x` after the anchors have moved `by`."""
        return x + self.matrix(x) @ by


def anchors_near(body_v: np.ndarray, garment_v: np.ndarray, count: int = 1500, reach: float = 0.22, use=None) -> np.ndarray:
    """Body points spread evenly over the part of the body near the garment, and a few over the rest of it."""
    ok = np.arange(len(body_v)) if use is None else np.nonzero(use)[0]
    d = c.B.cKDTree(garment_v).query(body_v[ok], distance_upper_bound=reach)[0]
    near, far = ok[np.isfinite(d)], ok[~np.isfinite(d)]
    out = [near[c.sample_far(body_v[near], count - min(count // 8, len(far)))]]
    if len(far):
        out.append(far[c.sample_far(body_v[far], min(count // 8, len(far)))])
    return np.concatenate(out)
