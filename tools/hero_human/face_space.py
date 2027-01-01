"""Turns face measures into directions in the space of scanned heads.

`FaceSpace.solve` finds the most likely face that has the wanted measures. The sliders and the base faces use it.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import common as c
import face_measures as ms

def samples():
    """12,000 plausible faces from the sampler that comes with the head model, with their gender and group."""
    path = c.HERO / "identity_samples.npz"
    if not path.is_file():
        s = c.gnm_samplers()
        sampler, rng = s.IdentitySampler(), np.random.default_rng(3)
        z, label = [], []
        for gender in s.Gender:
            for group in s.Ethnicity:
                z.append(sampler.sample_identity(gender, group, 1500, rng))
                label += [(int(gender), int(group))] * 1500
        np.savez(path, z=np.concatenate(z).astype(np.float32), label=np.array(label))
    return np.load(path)


class FaceSpace:
    def __init__(self) -> None:
        self.g = g = c.gnm()
        d = samples()
        self.z, self.label = d["z"].astype(np.float64), d["label"]
        self.mean = self.z.mean(0)
        within = np.zeros((253, 253))
        for k in np.unique(self.label, axis=0):
            m = np.all(self.label == k, axis=1)
            within += np.cov(self.z[m].T) / len(np.unique(self.label, axis=0))
        # Half of the freedom comes from the sampler's faces, and some from the model's own unit variance.
        self.cov = within + 0.12 * np.diag(np.clip(self.z.var(0), 0.05, 1.0))
        self.prior = np.linalg.inv(self.cov)
        self.places = ms.place_matrix(g.template)
        self.place_basis = ms.place_matrix(g.identity.astype(np.float64))
        self.skin = np.nonzero(g.group("skin"))[0]
        self.names = list(ms.measures(self.places))
        x = self.measure(self.z)
        self.spread = np.array([x[n].std() for n in self.names])

    def measure(self, z: np.ndarray) -> dict:
        return ms.measures(self.places + np.tensordot(z, self.place_basis, 1))

    def slope(self, z: np.ndarray) -> np.ndarray:
        """How much every measure changes for every identity number, at the face `z`."""
        h = 0.05
        e = np.eye(253) * h
        a, b = self.measure(z + e), self.measure(z - e)
        return np.stack([(a[n] - b[n]) / (2 * h) for n in self.names])

    def solve(self, z0, targets: dict, hold=(), hold_weight=1.0, still=None, still_weight=0.0, steps=4):
        """Changes the face `z0` until it has the wanted measures, in the most likely way.

        `hold` lists measures that should keep their value. `still` gives every head point a cost for moving.
        """
        z = z0.copy()
        want = self.measure(z0)
        goal = {n: float(want[n]) for n in hold}
        goal.update({n: float(v) for n, v in targets.items()})
        h = self.prior.copy()
        if still is not None:
            h = h + still_weight * self.gram(still)
        rows = [self.names.index(n) for n in goal]
        for _ in range(steps):
            a = self.slope(z)[rows]
            now = self.measure(z)
            r = np.array([goal[n] - now[n] for n in goal])
            w = np.array([1e4 if n in targets else hold_weight for n in goal]) / self.spread[rows] ** 2
            # Least change from z0 under strong pulls toward the wanted measures.
            lhs = h + (a.T * w) @ a
            rhs = (a.T * w) @ (r + a @ (z - z0))
            z = z0 + np.linalg.solve(lhs, rhs)
        return z

    @lru_cache(maxsize=1)
    def _flat(self):
        v = self.g.identity[:, self.skin].astype(np.float32) * 1000
        return v.reshape(253, -1)

    def gram(self, cost: np.ndarray) -> np.ndarray:
        b = self._flat() * np.repeat(np.sqrt(cost[self.skin]).astype(np.float32), 3)
        return (b @ b.T).astype(np.float64)


@lru_cache(maxsize=1)
def space() -> FaceSpace:
    return FaceSpace()
