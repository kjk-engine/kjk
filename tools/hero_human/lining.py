"""Keeps the lining of the mouth behind the cheeks: `python lining.py`.

GNM's lining lies so close behind the mouth corners that it comes through the skin in a wide smile.
This script measures how close it gets in many faces and expressions, and stores a move for each of its points.
`common.Gnm` adds the moves to the template, so every head gets them.
"""
from __future__ import annotations

import numpy as np
from scipy.spatial import cKDTree

import check_mouth
import common as c

# The distance in mm that each row of the lining must keep, counted from the lips.
KEEP = (0.0, 0.4, 0.9, 1.3)


def faces():
    import build_head as bh
    from base_faces import symmetric

    g = c.gnm()
    rng = np.random.default_rng(5)
    for gender in c.GENDERS:
        h = bh.Head(gender)
        yield h
        for _ in range(3):
            z = np.load(c.HERO / f"base_{gender}.npz")["identity"] + 0.9 * rng.normal(size=len(g.identity))
            yield bh.Head(gender, identity=symmetric(z))


def main() -> None:
    out = c.LINING
    out.unlink(missing_ok=True)
    c.gnm.cache_clear()
    g = c.gnm()
    k = check_mouth.Check()
    skin = g.group("skin_exterior") & ~k.sock & ~g.group("eye_sockets")
    row = np.full(len(skin), 99)
    row[skin] = 0
    for i in range(1, 9):
        near = np.zeros(len(skin), bool)
        near[g.quads[np.any(row[g.quads] == i - 1, axis=1)]] = True
        row[near & k.sock & (row == 99)] = i
    k.inner = np.nonzero(k.sock & (row >= 2) & (g.template[:, 2] > 0.06))[0]
    want = np.array(KEEP)[np.minimum(row[k.inner] - 1, len(KEEP) - 1)]
    need = np.zeros(len(k.inner))
    for h in faces():
        r, rest, eyes = h.rig, h.unplace(h.placed), h.unplace(h.eyes)
        units = np.stack([r.pose(rest, eyes, h.matrices, w) - rest for w in np.eye(len(r.names))]).reshape(len(r.names), -1)
        for label, w in check_mouth.poses(r.names).items():
            if label.startswith(("eyes", "brow", "inner", "outer", "tongue", "lips_toward")):
                continue
            for v in (r.pose(rest, eyes, h.matrices, w), rest + (w @ units).reshape(rest.shape)):
                need = np.maximum(need, want - k.depth(v))
        print(h.gender, "largest move so far", round(float(need.max()), 2), "mm for", int((need > 0.05).sum()), "points", flush=True)
    move = np.zeros((len(skin), 3))
    outer = np.nonzero(skin)[0]
    q = g.quads[np.all(skin[g.quads], axis=1)]
    n = c.smooth_normals(g.template, np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]]))
    near = outer[cKDTree(g.template[outer]).query(g.template[k.inner])[1]]
    amount = np.zeros(len(skin))
    amount[k.inner] = np.clip(need, 0, 4.0)
    amount = np.maximum(amount, amount[g.mirror])
    # Neighbours follow, so that the lining stays smooth. No point moves less than it must.
    e = np.concatenate([q4[:, [a, b]] for q4 in [g.quads[np.all((k.sock | skin)[g.quads], axis=1)]] for a, b in ((0, 1), (1, 2), (2, 3), (3, 0))])
    least = amount.copy()
    for _ in range(12):
        total, count = np.zeros(len(skin)), np.zeros(len(skin))
        for a, b in ((0, 1), (1, 0)):
            np.add.at(total, e[:, a], amount[e[:, b]])
            np.add.at(count, e[:, a], 1)
        amount = np.maximum(least, total / np.maximum(count, 1))
        amount[~k.sock | (row <= 1)] = 0
    direction = np.zeros((len(skin), 3))
    direction[k.inner] = -n[near]
    direction = 0.5 * (direction + direction[g.mirror] * [-1, 1, 1])
    direction /= np.maximum(np.linalg.norm(direction, axis=1, keepdims=True), 1e-9)
    move = direction * amount[:, None] * 1e-3
    np.save(out, move.astype(np.float32))
    print("stored", int((amount > 0.05).sum()), "moves, up to", round(float(np.linalg.norm(move, axis=1).max() * 1000), 2), "mm")


if __name__ == "__main__":
    main()
