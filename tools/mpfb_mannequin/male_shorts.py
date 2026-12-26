"""Pulls the man's shorts tight over the seat.

The shorts were made as a shell round the skin, and went into every hollow of it. Cloth under tension spans a hollow. At the
seat every point moves towards the middle of its neighbours, but only away from the body, and the hems stay where they are.
"""
from __future__ import annotations

import numpy as np
from scipy import sparse

# How many rounds of pulling. More rounds span wider hollows.
ROUNDS = 60
# Between these heights the cloth is pulled in full, and it is not pulled at all outside of the outer two (metres).
HEIGHTS = (0.80, 0.86, 0.985, 1.0)


def normals(V: np.ndarray, T: np.ndarray, one: np.ndarray) -> np.ndarray:
    n = np.zeros_like(V)
    face = np.cross(V[T[:, 1]] - V[T[:, 0]], V[T[:, 2]] - V[T[:, 0]])
    for k in range(3):
        np.add.at(n, one[T[:, k]], face)
    n = n[one]
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)


def pull_tight(V: np.ndarray, T: np.ndarray, rounds: int = ROUNDS) -> np.ndarray:
    """The points of the shorts (MHR's space, metres) after the pulling."""
    _, first, same = np.unique(np.round(V * 1e5).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    one = first[same.ravel()]  # points on a seam of the texture are one
    e = np.concatenate([T[:, [0, 1]], T[:, [1, 2]], T[:, [2, 0]]])
    e = np.unique(np.sort(one[e], 1), axis=0)
    e = e[e[:, 0] != e[:, 1]]
    near = sparse.csr_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), shape=(len(V),) * 2)
    near = sparse.diags(1.0 / np.maximum(np.asarray(near.sum(1)).ravel(), 1.0)) @ near
    step = lambda x, a, b: np.clip((x - a) / (b - a), 0.0, 1.0)
    low, full, high, top = HEIGHTS
    share = step(V[:, 1], low, full) * (1.0 - step(V[:, 1], high, top)) * step(-V[:, 2], 0.0, 0.04)
    out = normals(V, T, one)
    out[:, 1] *= 0.3
    out /= np.linalg.norm(out, axis=1, keepdims=True)
    X = V.copy()
    for _ in range(rounds):
        move = 0.5 * (near @ X - X)[one] + X - V
        # Only the part away from the body, seen from behind.
        far = np.maximum((move * out).sum(1), 0.0)
        X = V + (share * far)[:, None] * out
    return X
