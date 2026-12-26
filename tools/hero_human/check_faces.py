"""Tests random faces that are made with many sliders at once: `python check_faces.py [female male] [--count 300]`.

It adds the sliders the way Studio does, as a plain sum, and counts what would look broken: triangles that show their back
(`turned.py`), triangles that turned by more than 90 degrees (flipped) or stretched, eyeballs that come through the lids, lids that float, and lips that cross.
"""
from __future__ import annotations

import argparse

import numpy as np

import common as c
import expressions as ex
import face_measures as ms
import guards
import turned
from face_sliders import SLIDERS, LidLay, SliderBuilder, stretch


class Mixer:
    def __init__(self, gender: str) -> None:
        b = self.b = SliderBuilder(gender)
        d = np.load(c.HERO / f"face_sliders_{gender}.npz")
        back = b.turn / b.scale
        self.moves = d["moves"].astype(np.float64) @ back
        self.eyes = d["eyes"] @ back
        self.names = [str(n) for n in d["names"]]
        self.at = {n: i for i, n in enumerate(self.names)}
        g = c.gnm()
        skin = g.group("skin")
        q = g.quads[np.all(skin[g.quads], axis=1)]
        f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
        big = np.linalg.norm(np.cross(b.v0[f[:, 1]] - b.v0[f[:, 0]], b.v0[f[:, 2]] - b.v0[f[:, 0]]), axis=1) > 2e-8
        hidden = np.ones(len(b.v0), bool)
        hidden[b.even.ids] = b.even.keep.diagonal() < 0.5
        self.f = f[big & ~np.any(hidden[f], axis=1)]
        self.lift = sum(k * self.moves[self.at[n]] for n, k in guards.LIFT.items())
        self.lift_eyes = sum(k * self.eyes[self.at[n]] for n, k in guards.LIFT.items())
        self.brow = guards.Brow(b.v0, self.lift)
        self.rows = np.array([self.brow.of(x) for x in self.moves])
        # Studio also makes the teeth and the lining of the mouth smaller on a narrow face. That guard counts in metres.
        self.teeth = guards.Teeth(b.v0 * b.scale)
        self.teeth_rows = np.array([self.teeth.of(x * b.scale) for x in self.moves])
        self.teeth_by_lift = self.teeth.of(self.lift * b.scale)

    def mix(self, values: dict):
        d, e = np.zeros_like(self.b.v0), np.zeros((2, 3))
        total, narrow = 0.0, 0.0
        for k, x in values.items():
            i = self.at[f"face:{k}:{'pos' if x > 0 else 'neg'}"]
            d += abs(x) * self.moves[i]
            e += abs(x) * self.eyes[i]
            total = total + abs(x) * self.rows[i]
            narrow = narrow + abs(x) * self.teeth_rows[i]
        w = guards.weight(self.brow.base, total + np.zeros_like(self.brow.base))
        self.guard = w
        k = guards.weight(self.teeth.base, narrow + w * self.teeth_by_lift + np.zeros_like(self.teeth.base))
        return d + w * self.lift + k * self.teeth.lift / self.b.scale, e + w * self.lift_eyes

    def look(self, d, e) -> dict:
        b = self.b
        v = b.v0 + d
        hi, lo, flip = stretch(b.v0, v, self.f)
        # The size of the eyeball may follow the head's size.
        size = np.linalg.norm((v - (b.j0[2] + e[0]))[ex.lid_ring("l")], axis=1).mean() / np.linalg.norm((b.v0 - b.j0[2])[ex.lid_ring("l")], axis=1).mean()
        ball = c.gnm().group("left_eye") & c.gnm().group("eye_exteriors")
        size = np.linalg.norm(v[ball] - b.j0[2] - e[0], axis=1).mean() / np.linalg.norm(b.v0[ball] - b.j0[2], axis=1).mean()
        off = []
        for w, r0, j, m in zip(b.lids.near, b.lids.radius, b.j0[2:4], e):
            k = np.nonzero(w > 0.9)[0]
            off.append(np.linalg.norm(v[k] - j - m, axis=1) - r0[k] * size)
        off = np.concatenate(off) * 1000
        p, names = ms.place_matrix(v), self.names_of()
        lips = min(float(p[names[a]][1] - p[names[z]][1]) for a, z in (("l61", "l67"), ("l62", "l66"), ("l63", "l65"))) * 1000
        return {"turned": int(turned.turned(v, b.v0).sum()), "flipped": int(flip.sum()), "stretch": float(hi.max()), "squeeze": float(lo.min()), "lid_in": float(off.min()), "lid_out": float(off.max()), "lips": lips, "hang": float(self.brow.gap(v).min()), "guard": self.guard}

    def names_of(self):
        if not hasattr(self, "_names"):
            names, _, _ = ms.places()
            self._names = {n: i for i, n in enumerate(names)}
        return self._names


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("genders", nargs="*", default=list(c.GENDERS))
    p.add_argument("--count", type=int, default=300)
    a = p.parse_args()
    ids = [s.id for s in SLIDERS]
    for gender in a.genders:
        m = Mixer(gender)
        print(gender, "at rest", m.look(*m.mix({})))
        for label, draw in (("likely faces", lambda r: np.clip(r.normal(0, 0.35, len(ids)), -0.9, 0.9)), ("every slider anywhere", lambda r: r.uniform(-1, 1, len(ids)))):
            rows = []
            for k in range(a.count):
                r = np.random.default_rng(k)
                x = dict(zip(ids, draw(r)))
                rows.append((m.look(*m.mix(x)), k, x))
            print(f"  {label}, {a.count} faces")
            for key, worst in (("turned", max), ("flipped", max), ("stretch", max), ("squeeze", min), ("lid_in", min), ("lid_out", max), ("lips", min), ("hang", min), ("guard", max)):
                v = np.array([r[0][key] for r in rows])
                i = int(v.argmax() if worst is max else v.argmin())
                print(f"    {key:8s} median {np.median(v):7.2f}   worst {v[i]:7.2f} (face {rows[i][1]})   95 of 100 within {np.percentile(v, 95 if worst is max else 5):7.2f}", flush=True)


if __name__ == "__main__":
    main()
