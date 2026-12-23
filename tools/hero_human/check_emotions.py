"""Tests the engine's emotions on random faces: `python check_emotions.py [female male] [--count 40] [--jobs 2]`.

It mixes many sliders into one face, fits the rig to that face as the creator does, and shows every emotion of
`crates/game/src/face_rig/cues.rs` on it. It counts what would look broken: triangles that turn over, skin that stretches
far, teeth or gums in front of the lips, lids that cross in a blink, and lower teeth that show in a smile.
"""
from __future__ import annotations

import argparse
import multiprocessing
import os

# Each process works on faces of its own. More threads for one face only wait for each other.
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")
os.environ.setdefault("OMP_NUM_THREADS", "1")

import numpy as np

import check_mouth
import check_smile
import common as c
import crowns
import expressions as ex
import face_measures as ms
import rig_fit
import teeth_fit
from check_faces import Mixer
from face_sliders import SLIDERS, stretch

SMILES = ("Smile", "Polite", "Shy", "Smirk", "Happy", "Grin", "Laughing")
# The smiles that show the upper teeth only.
UPPER = ("Happy", "Grin")
# The same numbers as `NARROWS` in `face_rig.rs`.
NARROWS = {"lip_corner_puller": 0.145, "cheek_raiser": 0.56, "nose_wrinkler": 0.455}


class Faces:
    def __init__(self, gender: str) -> None:
        self.mixer = Mixer(gender)
        self.rig = rig_fit.rig()
        self.mouth = check_mouth.Check()
        self.crowns = crowns.crowns()
        names, _, _ = ms.places()
        self.at = {n: i for i, n in enumerate(names)}
        self.scale = self.mixer.b.scale

    def face(self, sliders: dict):
        d, e = self.mixer.mix(sliders)
        rest, eyes = self.mixer.b.v0 + d, self.mixer.b.j0[2:4] + e
        m = self.rig.fit(rest, eyes)
        for _ in range(2):
            back = np.asarray(teeth_fit.setback(self.rig, rest, eyes, m))
            if back.max() < 5e-5:
                break
            rest = rest + teeth_fit.moved(rest, back)
            m = self.rig.fit(rest, eyes)
        return rest, eyes, m

    def blink(self, m: np.ndarray, w: np.ndarray) -> np.ndarray:
        """The engine's blink: it closes only what the emotion has left open."""
        w, names = w.copy(), self.rig.names
        size = lambda i: np.linalg.norm(np.concatenate([m[:, :3, i] * 20, m[:, 3:, i]], 1))  # noqa: E731
        for s in "lr":
            shut = names.index(f"eyes_closed_{s}")
            by = sum(k * w[names.index(f"{n}_{s}")] * size(names.index(f"{n}_{s}")) / size(shut) for n, k in NARROWS.items())
            w[shut] = max(1.0 - by, w[shut])
            for n in ("upper_lid_raiser", "lid_tightener"):
                w[names.index(f"{n}_{s}")] = 0
        return w

    def look(self, name: str, w: np.ndarray, rest, eyes, m) -> dict:
        v = self.rig.pose(rest, eyes, m, w)
        hi, _, flip = stretch(rest, v, self.mixer.f)
        shut = ex.Face(rest, eyes)
        q = self.rig.pose(rest, eyes, m, self.blink(m, w))
        gap = np.concatenate([shut.lid_gap(q, s) for s in "lr"])
        out = {"flipped": int(flip.sum()), "stretch": float(np.percentile(hi, 99.9)), "teeth out": float(self.mouth.outside(v).max()), "lids open": float(gap.max()), "lids cross": float(-gap.min())}
        if name in SMILES:
            mm = v * self.scale * 1000
            p = ms.place_matrix(mm)
            a = self.at
            seen = check_smile.visible(mm, float(np.linalg.norm(eyes[0] - eyes[1])) * self.scale * 1000)
            out["corner lift"] = 0.5 * float(p[a["l48"], 1] + p[a["l54"], 1]) - float(p[a["l51"], 1])
            if seen:
                out["corners"] = seen["corners above the upper lip"]
                out["width"] = seen["smile width"]
            if name in UPPER:
                e = ms.lips().seen(mm, np.array([-3.0, 0.0, 3.0]), p[a["l57"], 1] - 4, p[a["l51"], 1] + 4)
                t = self.crowns.points(v * self.scale) * 1000
                low = [t[: len(self.crowns.near)][self.crowns.owner[self.crowns.near] == i][:, 1].min() for i in (crowns.FRONT - 1, crowns.FRONT)]
                # How far the lower lip hangs below the edge of the two middle upper teeth.
                out["below the teeth"] = float(np.mean(low) - np.nanmean(e[:, 0]))
        return out


# Whether the largest or the smallest number is the worst one.
WORST = {"flipped": max, "stretch": max, "teeth out": max, "lids open": max, "lids cross": max, "corners": min, "corner lift": min, "width": min, "below the teeth": max}


_faces: Faces | None = None


def _begin(gender: str) -> None:
    global _faces
    _faces = Faces(gender)


def _face(job: tuple[int, bool]) -> dict:
    """What every emotion looks like on random face `k`. Face -1 has every slider in the middle."""
    k, anywhere = job
    ids = [s.id for s in SLIDERS]
    r = np.random.default_rng(max(k, 0))
    x = np.zeros(len(ids)) if k < 0 else r.uniform(-1, 1, len(ids)) if anywhere else np.clip(r.normal(0, 0.35, len(ids)), -0.9, 0.9)
    f = _faces
    rest, eyes, m = f.face(dict(zip(ids, x)))
    return {n: f.look(n, ex.both_sides(w, f.rig.names), rest, eyes, m) for n, w in check_smile.emotions().items()}


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("genders", nargs="*", default=list(c.GENDERS))
    p.add_argument("--count", type=int, default=40)
    p.add_argument("--jobs", type=int, default=2, help="how many faces are tested at the same time")
    p.add_argument("--anywhere", action="store_true", help="put every slider anywhere instead of making likely faces")
    a = p.parse_args()
    all_ = check_smile.emotions()
    for gender in a.genders:
        rows: dict = {n: [] for n in all_}
        with multiprocessing.Pool(a.jobs, _begin, (gender,)) as pool:
            for k, found in enumerate(pool.imap(_face, [(k, a.anywhere) for k in range(-1, a.count)])):
                for n, look in found.items():
                    rows[n].append(look)
                if k and k % 20 == 0:
                    print(gender, k, "faces", flush=True)
        print(gender, "every slider anywhere" if a.anywhere else "likely faces", a.count)
        for n, found in rows.items():
            print(f"  {n}")
            for key, worst in WORST.items():
                v = np.array([x.get(key, np.nan) for x in found])
                if np.isnan(v).all():
                    continue
                i = int(np.nanargmax(v) if worst is max else np.nanargmin(v))
                print(f"    {key:16s} no sliders {v[0]:7.2f}   median {np.nanmedian(v[1:]):7.2f}   worst {v[i]:7.2f} (face {i - 1})", flush=True)


if __name__ == "__main__":
    main()
