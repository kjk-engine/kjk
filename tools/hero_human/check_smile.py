"""Compares the size of the teeth and the smile with real people: `python check_smile.py [character.json ...]`.

The numbers of the photographs are shares of the distance between the pupils. They were measured by hand on six smiling women.
The widths and heights of the crowns in mm are the means of a study of adults from 2015, https://pubmed.ncbi.nlm.nih.gov/25858215/.
"""
from __future__ import annotations

import json
import sys
from functools import lru_cache
from pathlib import Path

import numpy as np

import common as c
import crowns
import expressions as ex
import face_measures as ms

# The controls of `Emotion::Happy` in the engine.
HAPPY = {"lip_corner_puller": 0.95, "dimpler": 0.4, "lip_stretcher": 0.1, "lower_lip_depressor": 0.75, "upper_lip_raiser": 0.08,
         "cheek_raiser": 0.9, "lid_tightener": 0.45, "eyes_closed": 0.08, "inner_brow_raiser": 0.2, "outer_brow_raiser": 0.2}
PHOTOS = {"smile width": (1.01, 1.14), "two middle teeth": (0.24, 0.295), "six front teeth": (0.575, 0.66), "mouth opening": (0.14, 0.23),
          "corners above the upper lip": (-0.02, 0.10), "upper lip": (0.07, 0.15), "lower lip": (0.13, 0.17)}
CROWNS = {"central": (8.71, 10.23), "lateral": (6.75, 8.59), "canine": (7.81, 9.93)}


class Lips:
    """Finds the edges of the lips as a viewer in front of the face sees them.

    The landmarks of the inner lips lie on the red of the lips. A shut mouth measures 6 mm open between them.
    """

    def __init__(self) -> None:
        g = c.gnm()
        t = g.template * 1000
        f = g.quads[:, [0, 1, 2, 0, 2, 3]].reshape(-1, 3)
        middle = t[f].mean(1)
        mouth = t[g.group("teeth")].mean(0)
        f = f[(np.abs(middle[:, 0]) < 45) & (np.abs(middle[:, 1] - mouth[1]) < 32) & (middle[:, 2] > 95)]
        inner = g.group("teeth") | g.group("gums") | g.group("tongue")
        self.ids, f = np.unique(f, return_inverse=True)
        self.f, self.inner = f.reshape(-1, 3), inner[self.ids]

    def seen(self, v: np.ndarray, x: np.ndarray, low: float, high: float, step: float = 0.1):
        """The lower and the upper edge of the opening in the columns `x`, in mm. A shut column gives two equal numbers."""
        p, y, out = v[self.ids], np.arange(low, high, step), []
        t = p[self.f]
        teeth = self.inner[self.f].all(1)
        for column in x:
            # The plane of the column cuts each triangle in a short line.
            side = t[..., 0] - column - 1e-6
            cut = (side.min(1) < 0) & (side.max(1) > 0)
            q, d = t[cut], side[cut]
            # The corner that lies alone on its side of the plane.
            alone = np.where((d > 0).sum(1) == 1, d.argmax(1), d.argmin(1))
            n = np.arange(len(q))
            ends = []
            for k in (1, 2):
                other = (alone + k) % 3
                w = d[n, alone] / (d[n, alone] - d[n, other])
                ends.append(q[n, alone] + (q[n, other] - q[n, alone]) * w[:, None])
            m, r = ends
            w = (y - m[:, 1:2]) / np.where(np.abs(r[:, 1:2] - m[:, 1:2]) < 1e-9, 1e-9, r[:, 1:2] - m[:, 1:2])
            z = np.where((w >= 0) & (w <= 1), m[:, 2:3] + w * (r[:, 2:3] - m[:, 2:3]), -np.inf)
            first = z.argmax(0)
            d = z.max(0)
            a = teeth[cut][first] & np.isfinite(d)
            # The mouth's lining is a hole when it lies far behind the lips around it.
            hole = a | (d < np.maximum.accumulate(d) - 4) & (d < np.maximum.accumulate(d[::-1])[::-1] - 4)
            k = np.nonzero(hole)[0]
            out.append((y[k[0]], y[k[-1]] + step) if len(k) else (np.nan, np.nan))
        return np.array(out)


@lru_cache(maxsize=1)
def lips() -> Lips:
    return Lips()


def visible(v: np.ndarray, apart: float) -> dict:
    """The seen shape of the open mouth as shares of the distance between the pupils. `v` are the points of a head in mm."""
    names, _, _ = ms.places()
    at = {n: i for i, n in enumerate(names)}
    p = ms.place_matrix(v)
    low, high = p[at["l57"], 1] - 4, max(p[at["l51"], 1], p[at["l48"], 1], p[at["l54"], 1]) + 4
    # The middle and the two sides where the corners can lie. The columns between them say nothing new.
    x = np.concatenate([np.arange(-38, -15, 1.0), [0.0], np.arange(16, 38.1, 1.0)])
    e = lips().seen(v, x, low, high)
    open_ = np.nonzero(e[:, 1] - e[:, 0] > 0.35)[0]
    if not len(open_):
        return {}
    a, b = open_[0], open_[-1]
    top, bottom = e[23, 1], e[23, 0]
    corner = 0.5 * (e[a].mean() + e[b].mean())
    return {"smile width": (x[b] - x[a] + 1) / apart, "mouth opening": (top - bottom) / apart, "corners above the upper lip": (corner - top) / apart,
            "upper lip": (p[at["l51"], 1] - top) / apart, "lower lip": (bottom - p[at["l57"], 1]) / apart}


def measure(h) -> dict:
    k = crowns.crowns()
    rest = h.unplace(h.placed)
    eyes = h.unplace(h.eyes)
    v = h.rig.pose(rest, eyes, h.matrices, ex.both_sides(HAPPY, h.rig.names)) * h.scale * 1000
    still = rest * h.scale * 1000
    names, _, _ = ms.places()
    at = {n: i for i, n in enumerate(names)}
    q = ms.place_matrix(still)
    apart = float(np.linalg.norm(eyes[0] - eyes[1])) * h.scale * 1000
    t = k.points(v / 1000) * 1000
    size, front = {}, []
    for i, x in enumerate(k.teeth[: 2 * crowns.FRONT]):
        own = t[: len(k.near)][k.owner[k.near] == i]
        across = own @ x.along
        n = i - crowns.FRONT if i >= crowns.FRONT else crowns.FRONT - 1 - i
        if n < 3:
            size.setdefault(("central", "lateral", "canine")[n], []).append((np.ptp(across), np.ptp(own[:, 1])))
            front.append((n, own[:, 0].min(), own[:, 0].max()))
    reach = lambda n: max(b for m, _, b in front if m <= n) - min(a for m, a, _ in front if m <= n)  # noqa: E731
    return {
        "apart": apart, "crowns": {n: np.mean(x, 0) for n, x in size.items()}, "mouth at rest": float(np.linalg.norm(q[at["l54"]] - q[at["l48"]])),
        "two middle teeth": reach(0) / apart, "six front teeth": reach(2) / apart, **visible(v, apart),
    }


def main() -> None:
    import build_head
    import character

    todo = [(g, lambda g=g: build_head.Head(g)) for g in c.GENDERS] if len(sys.argv) == 1 else []
    for f in map(Path, sys.argv[1:]):
        todo.append((f.stem, lambda f=f: character.head(json.loads(f.read_text(encoding="utf8")), f.parent)))
    for name, make in todo:
        m = measure(make())
        print(f"{name}: pupils {m['apart']:.1f} mm apart, mouth at rest {m['mouth at rest']:.1f} mm")
        for n, (w, high) in m["crowns"].items():
            print(f"  {n:28s} {w:5.1f} x {high:4.1f} mm, real {CROWNS[n][0]:.1f} x {CROWNS[n][1]:.1f}")
        for n, (a, b) in PHOTOS.items():
            print(f"  {n:28s} {m.get(n, 0):.3f} ({m.get(n, 0) * m['apart']:.1f} mm), photographs {a} to {b}{'' if a <= m.get(n, 0) <= b else '   <--'}")


if __name__ == "__main__":
    main()
