"""Smooths the face sliders where a mix of them folds the resting face: `python smooth_sliders.py [female male] [--rounds 15]`.

Studio adds the sliders up. On some mixes a few triangles at the line between the lips then lie on their backs. This tool makes 500
random faces, and wherever a triangle shows its back, every slider moves the points around it more like it moves their neighbours.
Run it after `face_sliders.py`. It writes `face_sliders_*.npz` again.
"""
from __future__ import annotations

import argparse
import multiprocessing

import check_emotions  # noqa: F401  First, because it limits the threads of each process.
import numpy as np

import common as c
import turned
from check_faces import Mixer
from face_sliders import SLIDERS
from settle import STEP, Smoother

# `check_faces.py` tests the faces from 0 on, so the practice faces have other numbers.
FIRST = 5000


def mix(k: int, count: int) -> dict:
    """Practice face `k`. The first half are likely faces. The others have every slider anywhere."""
    ids, r = [s.id for s in SLIDERS], np.random.default_rng(FIRST + k)
    return dict(zip(ids, np.clip(r.normal(0, 0.35, len(ids)), -0.9, 0.9) if 2 * k < count else r.uniform(-1, 1, len(ids))))


_mixer: Mixer | None = None


def _begin(gender: str, moves: np.ndarray) -> None:
    global _mixer
    _mixer = Mixer(gender)
    _mixer.moves = moves


def _look(job: tuple[int, int]) -> np.ndarray:
    m = _mixer
    over = turned.turned(m.b.v0 + m.mix(mix(*job))[0], m.b.v0)
    return np.bincount(turned.triangles()[1][over].ravel(), minlength=len(m.b.v0))


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("genders", nargs="*", default=list(c.GENDERS))
    p.add_argument("--rounds", type=int, default=15)
    p.add_argument("--count", type=int, default=500)
    p.add_argument("--jobs", type=int, default=4)
    a = p.parse_args()
    for gender in a.genders:
        m = Mixer(gender)
        moves, start = m.moves, m.moves.copy()
        ids = np.nonzero(c.gnm().group("skin"))[0]
        smoother = Smoother(ids, m.b.v0[ids] * m.b.scale * 1000)
        for r in range(a.rounds + 1):
            with multiprocessing.Pool(a.jobs, _begin, (gender, moves)) as pool:
                found = pool.map(_look, [(k, a.count) for k in range(a.count)], 10)
            most = np.linalg.norm(moves - start, axis=2).max() * m.b.scale * 1000
            print(f"{gender} round {r}: triangles turn over on {sum(x.any() for x in found)} of {a.count} faces, largest change of a slider {most:.2f} mm", flush=True)
            hit = sum(found)[ids] > 0
            if r == a.rounds or not hit.any():
                break
            near = hit | (smoother.touches @ hit > 0)
            for x in moves:
                part = x[ids]
                part[near] = (1 - STEP) * part[near] + STEP * (smoother.mean @ part)[near]
                x[ids] = part
        file = c.HERO / f"face_sliders_{gender}.npz"
        d = dict(np.load(file))
        # The file holds the moves in the body's space.
        change = (moves - start) @ np.linalg.inv(m.b.turn / m.b.scale)
        d["moves"] = (d["moves"] + change).astype(d["moves"].dtype)
        np.savez(file, **d)


if __name__ == "__main__":
    main()
