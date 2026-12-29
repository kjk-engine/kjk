"""Chooses the bones of the skin on the chin, along the jaw and on the neck, so that this skin stays smooth when the face moves.

Every point of a model follows at most four bones. When each point chooses its bones alone, neighbours choose different ones, and
the small errors of each choice show as corners and lines under the chin. Here a point's choice also counts how much its error
differs from the errors of its neighbours. An error that changes slowly over the skin cannot be seen.
"""
from __future__ import annotations

from itertools import combinations

import numpy as np
from scipy.sparse import coo_matrix, diags

import expressions as ex

# How much an uneven error counts beside the error itself, for two points that are `APART` metres from each other.
EVEN, APART = 8.0, 0.004
# The mouth opens in every spoken word, so an error of the jaw counts this much more than one of another control.
JAW = 2.0
SWEEPS = 28
# A point chooses among this many bones that it or its neighbours follow most.
CHOICES = 8
# Most rounds try only this many of the sets of bones that were best before.
GOOD = 9


def smooth(rest: np.ndarray, eyes: np.ndarray, rig, matrices: np.ndarray, finer, low_skin: np.ndarray, w: np.ndarray, even=EVEN, sweeps=SWEEPS, jaw=JAW) -> np.ndarray:
    """`w` with new shares below the mouth and on the neck: the head model's points, the new points of `finer`, and one row that stays.

    The first two columns are the bones of the neck. Their shares stay exact.
    """
    w, n = w.copy(), len(rest)
    x = finer.add(rest)
    neck = w[:-1, 0] + w[:-1, 1]
    link = finer.links()
    gap = np.linalg.norm(x[link[:, 0]] - x[link[:, 1]], axis=1)
    pull = even * np.clip((APART / np.maximum(gap, 1e-5)) ** 2, 0.25, 16)
    a = coo_matrix((np.r_[pull, pull], (np.r_[link[:, 0], link[:, 1]], np.r_[link[:, 1], link[:, 0]])), (len(x), len(x))).tocsr()
    inside = np.r_[low_skin, np.ones(finer.count, bool)] | (neck > 1e-4)
    ids = np.nonzero(inside & (neck < 1 - 1e-4) & (np.diff(a.indptr) > 0))[0]

    pivots = rig.pivots(rest, eyes)
    m = np.moveaxis(matrices, 2, 0)
    turns = np.stack([ex.rotation(k[:, 3:]) for k in m], 1) - np.eye(3)
    slide = np.swapaxes(m[:, :, :3], 0, 1)

    def alone(b: int, p: np.ndarray) -> np.ndarray:
        """How far face bone `b` alone moves the points `p` in each control."""
        return (np.einsum("kij,pj->pki", turns[b], p - pivots[b]) + slide[b]).reshape(len(p), -1)

    def together(share: np.ndarray, p: np.ndarray) -> np.ndarray:
        out = np.zeros((len(p), 3 * len(m)))
        for b in range(1, len(pivots)):
            k = np.nonzero(share[:, b] > 1e-6)[0]
            if len(k):
                out[k] += share[k, b, None] * alone(b, p[k])
        return out

    # The wanted move is the one of the source shapes. What the bones do on purpose besides it stays, as far as it is smooth.
    face = ex.Face(rest, eyes)
    source = np.stack([face.pose({k: 1.0}) - rest if k in face.at else np.zeros((n, 3)) for k in rig.names], 1).reshape(n, -1)
    extra = finer.add(together(rig.w, rest) - source)
    plain = a.copy()
    plain.data[:] = 1
    mean = diags(1 / np.maximum(np.asarray(plain.sum(1)).ravel(), 1)) @ plain
    for _ in range(24):
        extra[ids] = 0.5 * extra[ids] + 0.5 * (mean[ids] @ extra)
    want = finer.add(source) + extra
    del source, extra
    more = np.repeat(np.where(np.array(rig.names) == "jaw_drop", jaw, 1.0), 3)
    want *= more

    # Column 0 is the head bone, which stands still. Then come the face bones.
    columns = np.r_[2, np.arange(5, w.shape[1])]
    share = w[:-1][:, columns].copy()
    left = together(share, x) * more - want
    soft = share.copy()
    for _ in range(4):
        soft[ids] = 0.5 * soft[ids] + 0.5 * (mean[ids] @ soft)
    soft[:, 0] += 1.0
    pick = np.argsort(-soft[ids], axis=1)[:, :CHOICES]
    may = np.take_along_axis(soft[ids], pick, 1) > 1e-4
    move = np.zeros((*pick.shape, want.shape[1]))
    for b in range(1, len(pivots)):
        k, c = np.nonzero(pick == b)
        if len(k):
            move[k, c] = alone(b, x[ids[k]]) * more

    pull = np.asarray(a.sum(1)).ravel()
    most = np.where(neck[ids] > 1e-4, 3, 4)
    parts = []
    for g in groups(a, ids):
        for size in (3, 4):
            k = g[most[g] == size]
            if len(k):
                t = move[k]
                sets = np.array(list(combinations(range(CHOICES), size)))
                parts.append([ids[k], t, np.einsum("pik,pjk->pij", t, t), may[k], np.repeat(sets[:, None], len(k), 1), 1 - neck[ids[k]], pick[k], None])
    for sweep in range(sweeps):
        for part in parts:
            p, t, gram, ok, sets, whole, bones, good = part
            # The error itself counts once, and its difference from each neighbour's error by the pull between the two.
            goal = want[p] + (a[p] @ left) / (1 + pull[p])[:, None]
            every = sweep % 7 == 0 or good is None
            y, cost = best(gram, np.einsum("pik,pk->pi", t, goal), ok, sets if every else good, whole)
            if every:
                order = np.argsort(cost, axis=0)[:GOOD]
                part[7] = np.take_along_axis(sets, order[:, :, None], 0)
            share[p] = 0
            row = np.zeros((len(p), share.shape[1]))
            np.put_along_axis(row, bones, y, 1)
            share[p] = row
            left[p] = np.einsum("pi,pik->pk", y, t) - want[p]
    w[ids[:, None], columns[None]] = share[ids]
    w[ids, 3:5] = 0
    return w


def groups(a, ids: np.ndarray) -> list[np.ndarray]:
    """Places in `ids`, in groups without neighbours, so that all points of a group can choose at once."""
    colour = np.full(a.shape[0], -1)
    for i in ids:
        near = set(colour[a.indices[a.indptr[i] : a.indptr[i + 1]]].tolist())
        colour[i] = next(k for k in range(64) if k not in near)
    mine = colour[ids]
    return [np.nonzero(mine == k)[0] for k in range(mine.max() + 1)]


def best(gram, to, ok, sets, whole):
    """The best shares for each point: not negative, with a fixed sum. `sets` are the choices as (sets, points, bones). Also the cost of each set."""
    n, size = len(gram), sets.shape[2]
    out, least, costs, at = np.zeros((n, gram.shape[1])), np.full(n, np.inf), [], np.arange(n)[:, None]
    for s in sets:
        a = np.zeros((n, size + 1, size + 1))
        g = gram[at[:, :, None], s[:, :, None], s[:, None, :]]
        a[:, :size, :size] = g + 1e-9 * np.eye(size)
        a[:, size, :size] = a[:, :size, size] = 1.0
        t = to[at, s]
        y = np.concatenate([t, whole[:, None]], 1)
        # Bones that would get a negative share leave the set, one after the other.
        out_of = ~ok[at, s]
        for _ in range(size):
            b, v = a.copy(), y.copy()
            i, j = np.nonzero(out_of)
            b[i, j, :] = 0
            b[i, :, j] = 0
            b[i, j, j] = 1
            v[i, j] = 0
            b[out_of.all(1), size, size] = 1
            x = np.linalg.solve(b, v[..., None])[:, :size, 0]
            low = np.where(out_of, 0, x)
            bad = low.min(1) < -1e-9
            if not bad.any():
                break
            out_of[np.nonzero(bad)[0], low[bad].argmin(1)] = True
        x = np.maximum(np.where(out_of, 0, x), 0)
        x *= (whole / np.maximum(x.sum(1), 1e-12))[:, None]
        cost = np.where(out_of.all(1), np.inf, np.einsum("pi,pij,pj->p", x, g, x) - 2 * (x * t).sum(1))
        costs.append(cost)
        k = np.nonzero(cost < least)[0]
        least[k] = cost[k]
        out[k] = 0
        out[k[:, None], s[k]] = x[k]
    return out, np.array(costs)
