"""Writes a file for clay.py with stacked sliders in hard poses, drawn as a version 2 bank moves them.

  python posed_clay.py <female|male> <mod folder> <out.npz>

Studio cannot show moved joints until it reads version 2 banks. This uses the bones and skin weights of the exported
model instead. The head is a model of its own, so it is not drawn.
"""
import sys

import numpy as np

import bank
from checks import STACKS
from posed import CLIPS, Check

POSES = ("run@0.5", "walk", "g2r1", "g5r1", "CROUCH1IDLE", "FLIP_B")


def back(v: np.ndarray) -> np.ndarray:
    """The game's axes to MHR axes, with the hips over the middle of the floor."""
    x = np.stack([-v[:, 0], v[:, 2], v[:, 1]], 1)
    m = x.mean(0)
    return (x - [m[0], m[1] - 0.95, m[2]]).astype(np.float32)


def main():
    g, mod, out = sys.argv[1:4]
    c = Check(g, mod)
    p = c.p
    ok = p.body[0]
    f = p.b["f"][p.b["undw"]["keep_body_faces"].astype(bool)]
    f = f[ok[f].all(1)]
    v, u, names = [], [], []
    for n, parts in {"base": [], **STACKS}.items():
        parts = bank.with_corrections([(k, 1.0) for k in parts if k in c.d], c.d)
        d = sum((w * c.d[k] for k, w in parts), c.zero) + p.b["held"]
        du = sum((w * c.u[k] for k, w in parts), np.zeros_like(p.cloth.u))
        joints = {}
        for k, w in parts:
            for j, x in c.bones.get(k, {}).items():
                joints[j] = joints.get(j, 0) + w * np.asarray(x)
        for want in POSES:
            i = next(i for i, q in enumerate(CLIPS[g]) if want in q)
            both = back(np.concatenate([p.skin(p.body, i, d, joints), p.skin(p.under, i, du, joints)]))
            v.append(both[:len(c.v)])
            u.append(both[len(c.v):])
            names.append(f"{n}, {want}")
    used = np.unique(f)
    v = np.array(v)
    v[:, np.setdiff1d(np.arange(v.shape[1]), used)] = v[:, used[:1]]
    np.savez(out, V=v, F=f, U=np.array(u), UF=p.b["undw"]["T"], names=names)


if __name__ == "__main__":
    main()
