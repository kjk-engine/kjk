"""Writes a file for clay.py that shows how much every slider stretches the skin, and so the texture.

  python stretch_map.py <female|male> <out.npz>

The colour is the largest stretch in any direction, compared with the base body. Grey is 1.0, yellow is 1.3 and red is 1.6 or
more. Blue skin has become smaller, down to 0.7 or less.
"""
import sys

import numpy as np

import bank
from checks import STACKS, Bodies

STOPS = (0.7, 1.0, 1.3, 1.6)
RAMP = np.array([(0.05, 0.15, 0.75), (0.42, 0.42, 0.42), (0.95, 0.75, 0.05), (0.85, 0.03, 0.03)])


def stretch(w: Bodies, d: np.ndarray) -> np.ndarray:
    """The largest stretch around every point of the skin."""
    v, f = w.b["v"] + d, w.b["f"]
    m = np.stack([v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]], 2) @ w.flat
    s = np.linalg.svd(m, compute_uv=False)
    # Skin that shrinks in both directions shows its larger side, skin that grows in any direction shows that one.
    s, k = np.where(w.good, s[:, 0], 1.0), np.where(w.good, np.linalg.norm(w.fn, axis=1), 0.0)
    total, weight = np.zeros(len(v)), np.full(len(v), 1e-12)
    for c in range(3):
        np.add.at(total, f[:, c], s * k)
        np.add.at(weight, f[:, c], k)
    return total / weight


def main():
    g = sys.argv[1]
    w = Bodies(g)
    rows = {}
    for sid, label, *_ in bank.BODY:
        for end, sign in (("neg", "-"), ("pos", "+"), ("min", "-"), ("max", "+")):
            for kind in ("macro", "bipolar"):
                if f"{kind}:{sid}:{end}" in w.d:
                    rows[f"{label} {sign}"] = [(f"{kind}:{sid}:{end}", 1.0)]
    for n, c in STACKS.items():
        rows[n] = [(x, 1.0) for x in c]
    v, u, tint = [], [], []
    for n, parts in rows.items():
        d, du = w.add(parts)
        s = stretch(w, d)
        v.append(w.b["v"] + d)
        u.append(w.cloth.u + du)
        tint.append(np.stack([np.interp(s, STOPS, RAMP[:, i]) for i in range(3)], 1))
    np.savez(sys.argv[2], V=np.array(v, np.float32), F=w.b["f"][w.b["undw"]["keep_body_faces"].astype(bool)], U=np.array(u, np.float32),
             UF=w.b["undw"]["T"], C=np.array(tint, np.float32), names=list(rows))


if __name__ == "__main__":
    main()
