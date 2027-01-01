"""Gives the upper eyelids their fold: `python lid_fold.py`.

An open eye has a sharp fold above the lashes, where the skin of the lid rolls in. The scans behind GNM are too coarse for it, so a
face without it looks like a doll. This script pushes one line of points into the lid and lets the skin above hang over it.
It stores a move for each point, and `common.Gnm` adds the moves to the template. So every head gets the fold.
"""
from __future__ import annotations

import numpy as np

import common as c
import expressions as ex

# For the lines of points around the opening: how far in mm they move outward and upward. Line 3 holds the lashes.
MOVES = {5: (0.05, 0.0), 6: (0.10, 0.0), 7: (0.02, 0.05), 8: (-0.85, 0.10), 9: (0.28, -0.42), 10: (0.42, -0.42), 11: (0.28, -0.22), 12: (0.10, -0.08)}


def rows(most: int = 16) -> np.ndarray:
    """How many steps each point of the skin lies away from the lid edge, as `expressions.lid_levels` but further."""
    g = c.gnm()
    q = g.quads[np.all(g.group("skin_exterior")[g.quads], axis=1)]
    e = np.concatenate([q[:, [k, (k + 1) % 4]] for k in range(4)])
    out = np.full(len(g.template), most)
    out[np.r_[ex.lid_ring("l"), ex.lid_ring("r")]] = 0
    for step in range(1, most):
        for a, b in ((0, 1), (1, 0)):
            out[e[out[e[:, a]] == step - 1, b]] = np.minimum(out[e[out[e[:, a]] == step - 1, b]], step)
    return out


def share() -> np.ndarray:
    """How strong the fold is at each point: 0 in the corners of the eye and below it, 1 over most of the upper lid."""
    g = c.gnm()
    side = g.template[:, 0] > 0
    s, up = (np.where(side, a, b) for a, b in zip(ex.lid_frame("l"), ex.lid_frame("r")))
    return up * c.smoothstep(-0.02, 0.25, s) * (1 - 0.75 * c.smoothstep(0.85, 1.12, s)) * (s < 1.25)


def main() -> None:
    c.LID_FOLD.unlink(missing_ok=True)
    for f in (c.gnm, ex.lid_ring, ex.lid_levels, ex.lid_frame):
        f.cache_clear()
    g = c.gnm()
    q = g.quads[np.all(g.group("skin_exterior")[g.quads], axis=1)]
    n = c.smooth_normals(g.template, np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]]))
    row, k = rows(), share()
    move = np.zeros_like(g.template)
    for r, (out, up) in MOVES.items():
        m = row == r
        move[m] = k[m, None] * (n[m] * out + np.array([0, up, 0]))
    move = 0.5 * (move + move[g.mirror] * [-1, 1, 1]) * 1e-3
    np.save(c.LID_FOLD, move.astype(np.float32))
    c.gnm.cache_clear()
    print("stored", int((np.abs(move).max(1) > 1e-6).sum()), "moves, up to", round(float(np.linalg.norm(move, axis=1).max() * 1000), 2), "mm")


if __name__ == "__main__":
    main()
