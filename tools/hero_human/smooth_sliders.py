"""Changes the face sliders a little where a mix of them folds the resting face: `python smooth_sliders.py [female male]`.

Studio adds the sliders up. On some mixes a few triangles beside the corners of the mouth and the eyes then lie on their backs. This
tool makes 4000 random faces, and most of them have every slider anywhere. Where a triangle shows its back, it moves the points
around it in every slider, as little as it can, until no triangle there turns over on any of the faces.
Run it after `face_sliders.py`. It writes `face_sliders_*.npz` again.
"""
from __future__ import annotations

import argparse
import multiprocessing

import check_emotions  # noqa: F401  First, because it limits the threads of each process.
import numpy as np
from scipy.optimize import minimize

import common as c
import turned
from check_faces import Mixer
from face_sliders import SLIDERS

# `check_faces.py` tests the faces from 0 on, so the practice faces have other numbers.
FIRST = 5000
# The share of the practice faces that are likely ones. The others have every slider anywhere.
LIKELY = 0.2
# How much room (`turned.Room`) each triangle keeps, and how dear one millimetre of change of one slider is.
KEEP, DEAR = 0.1, 0.03
# Some triangles turn far on many faces and hardly ever show their back, such as those of a hooded eyelid. A triangle has to keep its
# direction on all faces only when at least this share of its far turns are folds.
FOLDS = 0.03


def mix(k: int, count: int) -> dict:
    """Practice face `k`."""
    ids, r = [s.id for s in SLIDERS], np.random.default_rng(FIRST + k)
    return dict(zip(ids, np.clip(r.normal(0, 0.35, len(ids)), -0.9, 0.9) if k < LIKELY * count else r.uniform(-1, 1, len(ids))))


_mixer: Mixer | None = None


def _begin(gender: str, moves: np.ndarray) -> None:
    global _mixer
    _mixer = Mixer(gender)
    _mixer.moves = moves


def _look(job: tuple[int, int, np.ndarray | None]) -> np.ndarray:
    """The triangles that lie on their backs on one practice face, or where the points `some` of it are."""
    k, count, some = job
    v = _mixer.b.v0 + _mixer.mix(mix(k, count))[0]
    return np.nonzero(turned.turned(v, _mixer.b.v0))[0] if some is None else v[some]


class Patches:
    """The skin around the triangles that folded. `hits` says which triangle did on which practice face.

    `v` are its points in millimetres on every practice face, and `x` are the sliders.
    """

    def __init__(self, rest: np.ndarray, hits: np.ndarray) -> None:
        f = turned.triangles()[1]
        inner = np.unique(f[hits.any(0)])
        self.free = np.unique(f[np.isin(f, inner).any(1)])
        self.f = f[np.isin(f, self.free).any(1)]
        self.points = np.unique(self.f)
        at = np.full(len(rest), -1)
        at[self.points] = np.arange(len(self.points))
        self.t, self.own = at[self.f], at[self.free]
        self.hits = hits[:, np.isin(f, self.free).any(1)]
        self.room = turned.Room(rest[self.points], self.t)

    def look(self, v: np.ndarray, strict: np.ndarray) -> np.ndarray:
        """How much room each triangle has on each face."""
        return np.concatenate([self.room.left(*self.room.corners(a), b)[0] for a, b in zip(np.array_split(v, 40), np.array_split(strict, 40))])

    def solve(self, v: np.ndarray, x: np.ndarray, change: np.ndarray) -> np.ndarray:
        """The change of each slider at the points `free` (sliders x points x 3). `v` already holds the change so far."""
        s, q = x.shape[1], len(self.free)
        change = change.copy()
        far = (self.look(v, np.ones_like(self.hits)) < 0).sum(0)
        strict = self.hits | (self.hits.sum(0) > FOLDS * far)
        # A triangle that was already small on a face without a fold only has to stay as it was.
        first = v.copy()
        first[:, self.own] -= (x @ change.reshape(s, -1)).reshape(-1, q, 3)
        want = np.where(strict, KEEP, np.minimum(KEEP, self.look(first, strict)))
        for _ in range(5):
            face, tri = np.nonzero(self.look(v, strict) < want + 0.15)
            faces, row = np.unique(face, return_inverse=True)
            t, some, before, lean, need = self.t[tri], v[faces], change.copy(), strict[face, tri], want[face, tri]
            corner = [(row * v.shape[1] + t[:, k])[:, None] * 3 + np.arange(3) for k in range(3)]

            def cost(z):
                d = z.reshape(s, q, 3)
                w = some.copy()
                w[:, self.own] += (x[faces] @ (d - before).reshape(s, -1)).reshape(-1, q, 3)
                three = [w.reshape(-1)[k] for k in corner]
                room, slope = self.room.left(*three, lean, tri)
                lack = np.maximum(need - room, 0)
                parts = self.room.pull(*three, slope * (-2 * lack)[:, None])
                g = sum(np.bincount(k.ravel(), y.ravel(), w.size) for k, y in zip(corner, parts))
                g = x[faces].T @ g.reshape(w.shape)[:, self.own].reshape(len(faces), -1)
                return (lack**2).sum() + DEAR * (d**2).sum(), (g.reshape(s, q, 3) + 2 * DEAR * d).ravel()

            found = minimize(cost, change.ravel(), jac=True, method="L-BFGS-B", options={"maxiter": 200})
            change = found.x.reshape(s, q, 3)
            v = v.copy()
            v[:, self.own] += (x @ (change - before).reshape(s, -1)).reshape(-1, q, 3)
            if np.abs(change - before).max() < 0.005:
                break
        print(f"    {q} points, {len(self.f)} triangles, {len(face)} of them small on {len(faces)} faces, cost {cost(before.ravel())[0]:.2f} to {found.fun:.2f}", flush=True)
        return change


def mend(gender: str, count: int, rounds: int, jobs: int) -> tuple[Mixer, np.ndarray]:
    """The sliders' movements of all points, changed until no practice face has a triangle that turns over."""
    m = Mixer(gender)
    unit = m.b.scale * 1000
    start = moves = m.moves
    x = np.zeros((count, len(start)))
    for k in range(count):
        for n, a in mix(k, count).items():
            x[k, m.at[f"face:{n}:{'pos' if a > 0 else 'neg'}"]] = abs(a)
    hits, best = np.zeros((count, len(turned.triangles()[1])), bool), (count + 1, moves)
    for r in range(rounds + 1):
        with multiprocessing.Pool(jobs, _begin, (gender, moves)) as pool:
            found = pool.map(_look, [(k, count, None) for k in range(count)], 10)
            n = sum(len(k) > 0 for k in found)
            most = np.linalg.norm(moves - start, axis=2).max() * unit
            print(f"{gender} round {r}: triangles turn over on {n} of {count} faces, largest change of a slider {most:.2f} mm", flush=True)
            if n < best[0]:
                best = n, moves
            if r == rounds or not n:
                break
            for k, tris in enumerate(found):
                hits[k, tris] = True
            p = Patches(m.b.v0 * unit, hits)
            v = np.stack(pool.map(_look, [(k, count, p.points) for k in range(count)], 10)) * unit
        change = p.solve(v, x, (moves - start)[:, p.free] * unit)
        moves = moves.copy()
        moves[:, p.free] = start[:, p.free] + change / unit
    return m, best[1]


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("genders", nargs="*", default=list(c.GENDERS))
    p.add_argument("--rounds", type=int, default=12)
    p.add_argument("--count", type=int, default=4000)
    p.add_argument("--jobs", type=int, default=4)
    a = p.parse_args()
    for gender in a.genders:
        m, moves = mend(gender, a.count, a.rounds, a.jobs)
        file = c.HERO / f"face_sliders_{gender}.npz"
        d = dict(np.load(file))
        # The file holds the moves in the body's space.
        change = (moves - m.moves) @ np.linalg.inv(m.b.turn / m.b.scale)
        d["moves"] = (d["moves"] + change).astype(d["moves"].dtype)
        np.savez(file, **d)


if __name__ == "__main__":
    main()
