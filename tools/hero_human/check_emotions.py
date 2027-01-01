"""Tests the engine's emotions on random faces: `python check_emotions.py [female male] [--count 40] [--jobs 2]`.

It mixes many sliders into one face, fits the rig to that face as the creator does, and shows every emotion of
`crates/face_act/src/cues.rs` on it, and a blink in every emotion. It counts what would look broken: triangles that show their
back (`turned.py`) and their size in square millimetres, skin that stretches far, teeth or gums in front of the lips, lids that
stay open in a blink, lids that cross in a blink, in half a blink or without one, and lower teeth that show in a smile. It prints
the numbers and does not judge them.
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
import lids_meet
import rig_fit
import settle
import turned
from check_faces import Mixer
from face_sliders import SLIDERS, stretch

SMILES = ("Smile", "Polite", "Shy", "Smirk", "Happy", "Grin", "Laughing")
# The smiles that show the upper teeth only.
UPPER = ("Happy", "Grin")


class Faces:
    def __init__(self, gender: str) -> None:
        self.mixer = Mixer(gender)
        self.rig = rig_fit.rig(gender)
        self.mouth = check_mouth.Check()
        self.crowns = crowns.crowns()
        names, _, _ = ms.places()
        self.at = {n: i for i, n in enumerate(names)}
        self.scale = self.mixer.b.scale

    def face(self, sliders: dict):
        d, e = self.mixer.mix(sliders)
        rest, eyes = self.mixer.b.v0 + d, self.mixer.b.j0[2:4] + e
        self.own, rest, m, meet, _, _ = settle.settle(self.rig, rest, eyes)
        return rest, eyes, m, meet

    def blink(self, m: np.ndarray, meet: np.ndarray, w: np.ndarray, closed: float) -> tuple[np.ndarray, np.ndarray]:
        """The matrices and the weights that the engine uses while a blink closes the eyes by `closed`."""
        return np.concatenate([m, meet], 2), np.concatenate(lids_meet.closing(self.rig.names, w, closed))

    def look(self, name: str, w: np.ndarray, rest, eyes, m, meet) -> dict:
        v, half, q = (self.own.pose(rest, eyes, *self.blink(m, meet, w, closed)) for closed in (0.0, 0.5, 1.0))
        hi = stretch(rest, v, self.mixer.f)[0]
        shut = ex.Face(rest, eyes)
        gap = np.array([[shut.lid_gap(x, s) for s in "lr"] for x in (v, half, q)])
        over = [turned.turned(x, rest) for x in (v, half, q)]
        size = max(turned.area(x, k) for x, k in zip((v, half, q), over)) * (self.scale * 1000) ** 2
        out = {"turned over": max(int(k.sum()) for k in over), "turned mm2": size, "stretch": float(np.percentile(hi, 99.9)), "teeth out": float(self.mouth.outside(v).max()), "lids open": float(gap[2].max()), "lids cross": float(-gap.min())}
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
WORST = {"turned over": max, "turned mm2": max, "stretch": max, "teeth out": max, "lids open": max, "lids cross": max, "corners": min, "corner lift": min, "width": min, "below the teeth": max}
# A face with more than this has the fault. The tool counts such faces.
FAULT = {"turned over": 0, "teeth out": 0.02, "lids open": 0.05, "lids cross": 0.5}


_faces: Faces | None = None


def _begin(gender: str) -> None:
    global _faces
    _faces = Faces(gender)
    c.KEEP = False


def _face(job: tuple[int, bool]) -> dict:
    """What every emotion looks like on random face `k`. Face -1 has every slider in the middle."""
    k, anywhere = job
    ids = [s.id for s in SLIDERS]
    r = np.random.default_rng(max(k, 0))
    x = np.zeros(len(ids)) if k < 0 else r.uniform(-1, 1, len(ids)) if anywhere else np.clip(r.normal(0, 0.35, len(ids)), -0.9, 0.9)
    f = _faces
    face = f.face(dict(zip(ids, x)))
    return {n: f.look(n, ex.both_sides(w, f.rig.names), *face) for n, w in check_smile.emotions().items()}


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
                print(f"    {key:16s} no sliders {v[0]:7.2f}   median {np.nanmedian(v[1:]):7.2f}   worst {v[i]:7.2f} (face {i - 1})"
                      + (f"   faces with it {int((v[1:] > FAULT[key]).sum())}" if key in FAULT else ""), flush=True)


if __name__ == "__main__":
    main()
