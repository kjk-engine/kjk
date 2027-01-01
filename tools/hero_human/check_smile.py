"""Compares the size of the teeth and the smile with real people: `python check_smile.py [character.json ...]`.

The numbers of the photographs are shares of the distance between the pupils. They were measured by hand on six smiling women.
The widths and heights of the crowns in mm are the means of a study of adults from 2015, https://pubmed.ncbi.nlm.nih.gov/25858215/.
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

import numpy as np

import common as c
import crowns
import expressions as ex
import face_measures as ms

CUES = c.REPO / "crates/face_act/src/cues.rs"
PHOTOS = {"smile width": (1.01, 1.14), "two middle teeth": (0.24, 0.295), "six front teeth": (0.575, 0.66), "mouth opening": (0.14, 0.23),
          "corners above the upper lip": (-0.02, 0.10), "upper lip": (0.07, 0.15), "lower lip": (0.13, 0.17)}
CROWNS = {"central": (8.71, 10.23), "lateral": (6.75, 8.59), "canine": (7.81, 9.93)}


def emotions() -> dict[str, dict[str, float]]:
    """The controls of each emotion, read from the engine's source."""
    text = CUES.read_text(encoding="utf8")
    text = text[text.index("pub fn controls") : text.index("fn smiles")]
    out = {n: {k: float(v) for k, v in re.findall(r'\("(\w+)", ([\d.]+)\)', rows)} for n, rows in re.findall(r"Emotion::(\w+) => &\[(.*?)\n            \]", text, re.S)}
    assert len(out) == 14, sorted(out)
    return out


def visible(v: np.ndarray, apart: float) -> dict:
    """The seen shape of the open mouth as shares of the distance between the pupils. `v` are the points of a head in mm."""
    names, _, _ = ms.places()
    at = {n: i for i, n in enumerate(names)}
    p = ms.place_matrix(v)
    low, high = p[at["l57"], 1] - 4, max(p[at["l51"], 1], p[at["l48"], 1], p[at["l54"], 1]) + 4
    # The middle and the two sides where the corners can lie. The columns between them say nothing new.
    x = np.concatenate([np.arange(-38, -15, 1.0), [0.0], np.arange(16, 38.1, 1.0)])
    e = ms.lips().seen(v, x, low, high)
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
    v = h.rig.pose(rest, eyes, h.matrices, ex.both_sides(emotions()["Happy"], h.rig.names)) * h.scale * 1000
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
    import lip_tuck

    todo = [(g, lambda g=g: build_head.Head(g)) for g in c.GENDERS] if len(sys.argv) == 1 else []
    for f in map(Path, sys.argv[1:]):
        todo.append((f.stem, lambda f=f: character.head(json.loads(f.read_text(encoding="utf8")), f.parent)))
    for name, make in todo:
        h = make()
        lip_tuck.fit_smile(h)
        m = measure(h)
        print(f"{name}: pupils {m['apart']:.1f} mm apart, mouth at rest {m['mouth at rest']:.1f} mm")
        for n, (w, high) in m["crowns"].items():
            print(f"  {n:28s} {w:5.1f} x {high:4.1f} mm, real {CROWNS[n][0]:.1f} x {CROWNS[n][1]:.1f}")
        for n, (a, b) in PHOTOS.items():
            print(f"  {n:28s} {m.get(n, 0):.3f} ({m.get(n, 0) * m['apart']:.1f} mm), photographs {a} to {b}{'' if a <= m.get(n, 0) <= b else '   <--'}")


if __name__ == "__main__":
    main()
