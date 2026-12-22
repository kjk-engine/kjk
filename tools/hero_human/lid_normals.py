"""Normals for the skin of the upper lid that lies hidden in its fold while the eye is open.

When the eye closes, that skin unrolls and lies over the eyeball. The bones are too few to flatten the fold, so a closed lid would
keep a lumpy groove. Nobody sees this skin while the eye is open. So its normals are chosen in a way that makes the closed lid look
smooth, with a faint crease. The engine bends normals as `skin_slopes.rs` says, and `Bend` has the same sums.
"""
from __future__ import annotations

import numpy as np

import common as c
import expressions as ex
from lid_fold import rows as steps, share

# How much of the groove a closed lid still shows, and how much of the way skin takes that an open eye shows.
GROOVE = 0.35
SHARE = 0.6


class Bend:
    """What the bones make of the skin's normals at each point: the matrices that `skin.wesl` works out, for all bones."""

    def __init__(self, rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray, weights: np.ndarray, f: np.ndarray, ids: np.ndarray) -> None:
        x = m @ weights
        r, p = ex.rotation(x[:, 3:]), rig.pivots(rest, eyes)
        w = rig.w / np.maximum(rig.w.sum(1, keepdims=True), 1e-9)
        go = p + x[:, :3] - np.einsum("bij,bj->bi", r, p)
        self.n = c.smooth_normals(rest, f)[ids]
        e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
        e = np.unique(np.concatenate([e, e[:, ::-1]]), axis=0)
        turn = np.einsum("vb,bij->vij", w[ids], r)
        out = []
        for k, (i, n) in enumerate(zip(ids, self.n)):
            j = e[e[:, 0] == i, 1]
            way = rest[j] - rest[i]
            near = 1 / ((way**2).sum(1) + 1e-10)
            way = way - np.outer(way @ n, n)
            # The slope of each bone's share along the skin, a vector for each bone.
            slope = np.linalg.pinv((way * near[:, None]).T @ way, rcond=1e-3) @ (way * near[:, None]).T @ (w[j] - w[i])
            at = r @ rest[i] + go
            full = turn[k] + at.T @ slope.T
            # How the skin moves off its own plane says nothing, so that direction stays as the bones turn it.
            out.append(full @ (np.eye(3) - np.outer(n, n)) + np.outer(turn[k] @ n, n))
        self.full = np.array(out)

    def normals_for(self, want: np.ndarray) -> np.ndarray:
        """The normals at rest that the bones turn into the normals `want`."""
        # A normal goes with the inverse transposed matrix, so the way back is the transposed one.
        back = np.einsum("vji,vj->vi", self.full, want)
        return back / np.maximum(np.linalg.norm(back, axis=1, keepdims=True), 1e-9)


def seen(p: np.ndarray, v: np.ndarray, f: np.ndarray) -> np.ndarray:
    """The share of the places in front of the face from which each point can be seen."""
    a, e1, e2 = v[f[:, 0]], v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]
    out = np.zeros(len(p))
    ways = [(np.radians(az), np.radians(el)) for az in (-50, -25, 0, 25, 50) for el in (-25, 0, 25)]
    for az, el in ways:
        d = np.array([np.sin(az) * np.cos(el), np.sin(el), np.cos(az) * np.cos(el)])
        h = np.cross(d, e2)
        det = (e1 * h).sum(1)
        ok = np.abs(det) > 1e-14
        inv = np.where(ok, 1 / np.where(ok, det, 1), 0)
        for i, o in enumerate(p + d * 0.00025):
            s = o - a
            u = (s * h).sum(1) * inv
            q = np.cross(s, e1)
            w = (q @ d) * inv
            t = (e2 * q).sum(1) * inv
            out[i] += not np.any(ok & (u >= 0) & (w >= 0) & (u + w <= 1) & (t > 0.0002))
    return out / len(ways)


def between(a: np.ndarray, b: np.ndarray, share: np.ndarray) -> np.ndarray:
    """The rotations that turn each direction `a` toward `b` by a share of the way."""
    axis = np.cross(a, b)
    size = np.linalg.norm(axis, axis=1)
    angle = np.arctan2(size, (a * b).sum(1)) * share
    return ex.rotation(axis / np.maximum(size, 1e-9)[:, None] * angle[:, None])


def lid_normals(rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """The points of the lids and the rotations for their normals, in the head model's own space."""
    g = c.gnm()
    skin = g.group("skin")
    q = g.quads[np.all(skin[g.quads], axis=1)]
    f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
    w = np.zeros(len(rig.names))
    w[[rig.names.index("eyes_closed_l"), rig.names.index("eyes_closed_r")]] = 1
    shut = rig.pose(rest, eyes, m, w)
    # The closed lid as it should look, with most of the fold taken out.
    flat = shut - (1 - GROOVE) * np.einsum("vb,bij,vj->vi", rig.w, ex.rotation((m @ w)[:, 3:]), np.load(c.LID_FOLD))
    n0, n1 = c.smooth_normals(rest, f), c.smooth_normals(flat, f)
    # Only the fold itself. The rim and the corners of the eye keep their own normals.
    fold = np.clip(share() * (steps() > 4), 0, 1)
    ids, rows = [], []
    for eye in eyes:
        at = np.nonzero(g.group("skin_exterior") & (np.linalg.norm(rest - eye, axis=1) < 0.027) & (np.linalg.norm(shut - rest, axis=1) > 0.0003))[0]
        near = f[np.any(np.linalg.norm(rest[f] - eye, axis=2) < 0.045, axis=1)]
        want = Bend(rig, rest, eyes, m, w, near, at).normals_for(n1[at])
        hidden = 1 - c.smoothstep(0.15, 0.6, seen(rest[at], rest, near))
        # Skin that hardly moves keeps its normal, so there is no edge around the lids.
        moved = c.smoothstep(0.0003, 0.002, np.linalg.norm(shut[at] - rest[at], axis=1))
        ids.append(at)
        rows.append(between(n0[at], want, moved * (SHARE + (1 - SHARE) * hidden) * fold[at]))
    return np.concatenate(ids), np.concatenate(rows)
