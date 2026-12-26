"""Moves the teeth, the gums and the tongue of a face down until the upper teeth show, and back until no expression pushes them through the skin.

A picture of a closed mouth does not show where the teeth of a face sit. A face from a picture may have them too close to its lips
or its chin, or hidden behind a long upper lip, and then its mouth looks toothless when it speaks.
`settle.settle` uses this for every head. `python teeth_fit.py [female male]` prints how far the base heads need it.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import check_mouth
import common as c
import crowns
import face_measures as ms

# The skin over the gums must be at least this thick, in mm, and the teeth never move back further than the second number.
KEEP, MOST = 0.45, 4.0
# Only teeth and gums this close (metres) behind the front teeth count. What lies further back shows in no face, and moving all
# teeth back does not help there.
FRONT = 0.035
# When the jaw opens a little and the lips are loose, at least this much (mm) of the upper middle teeth shows. Real women show about
# 3.4 mm and real men about 1.9 mm, and people over fifty show less than 1 mm (Vig and Brundo 1978). The teeth never move down further than the second number.
SHOWS, DOWN_MOST = 1.2, 2.5


@lru_cache(maxsize=1)
def check() -> check_mouth.Check:
    """Only the front of the mouth can come through the skin of the lips and the chin. The tongue moves with the lower teeth."""
    k = check_mouth.Check()
    g = c.gnm()
    part = [g.group(n) for n in ("upper_teeth_and_gums", "lower_teeth_and_gums", "tongue")]
    k.inner = np.nonzero(np.any(part, axis=0) & (g.template[:, 2] > g.template[part[0]][:, 2].max() - FRONT))[0]
    k.lower = (part[1] | part[2])[k.inner]
    k.tongue = part[2][k.inner]
    return k


def faces(names: list[str]) -> dict[str, np.ndarray]:
    """The expressions that press on the teeth. The engine never lets `lips_toward` go further than half with a closed jaw."""
    out = {n: w for n, w in check_mouth.poses(names).items() if not n.startswith(("eyes", "brow", "inner", "outer", "tongue", "lips_toward", "upper_lid", "lid"))}
    at = names.index
    for jaw in (0.0, 0.25, 0.5):
        w = np.zeros(len(names))
        w[at("jaw_drop")], w[at("lips_toward")] = jaw, 0.5 + 0.8 * jaw
        out[f"lips shut over jaw {jaw}"] = w
    for both in ("lip_corner_puller", "lip_stretcher", "lip_corner_depressor", "lip_pressor", "lip_tightener", "dimpler"):
        w = np.zeros(len(names))
        w[at(f"{both}_l")] = w[at(f"{both}_r")] = 1.0
        out[both] = w
    return out


def setback(rig, rest: np.ndarray, eyes: np.ndarray, matrices: np.ndarray) -> tuple[float, float]:
    """How far in metres the upper teeth, and the lower teeth with the tongue, must move back."""
    from rig_fit import RIG

    key = (*c.code("teeth_fit", "check_mouth", "expressions", "rig_fit"), RIG, *([c.LINING] if c.LINING.is_file() else []), rest, eyes, matrices)
    return c.kept("setback", key, lambda: _setback(rig, rest, eyes, matrices))


def _setback(rig, rest: np.ndarray, eyes: np.ndarray, matrices: np.ndarray) -> tuple[float, float]:
    k = check()
    need = np.zeros(2)
    for w in faces(rig.names).values():
        out, front = k._rays(rig.pose(rest, eyes, matrices, w))
        # Where the mouth is open, nothing lies in front of a tooth. A point just behind skin needs room only up to `KEEP`.
        short = np.where(out > 0, out + KEEP, np.clip(KEEP - front, 0, None))
        need = np.maximum(need, [short[~k.lower].max(), short[k.lower].max()])
    return tuple(np.clip(need, 0, MOST) * 1e-3)


def lowering(rig, rest: np.ndarray, eyes: np.ndarray, matrices: np.ndarray) -> float:
    """How far in metres the teeth must move down, so that the upper ones show below the lip."""
    k = crowns.crowns()
    t = k.points(rest)[: len(k.near)]
    edge = min(t[k.owner[k.near] == n][:, 1].min() for n in (crowns.FRONT, crowns.FRONT - 1)) * 1000
    w = np.zeros(len(rig.names))
    w[rig.names.index("jaw_drop")] = 0.2
    v = rig.pose(rest, eyes, matrices, w) * 1000
    p, at = ms.place_matrix(v), {n: i for i, n in enumerate(ms.places()[0])}
    middle = 0.5 * (p[at["l48"], 0] + p[at["l54"], 0])
    lip = ms.lips().seen(v, middle + np.array([-4.0, 0.0, 4.0]), p[at["l57"], 1] - 6, p[at["l51"], 1] + 6)[:, 1]
    return float(np.clip(SHOWS - (np.nanmean(lip) - edge), 0, DOWN_MOST)) * 1e-3 if np.isfinite(lip).any() else 0.0


def lowered(rest: np.ndarray, down: float) -> np.ndarray:
    """What the lowering adds to the points of a head. Both rows keep their bite."""
    g = c.gnm()
    out = np.zeros_like(rest)
    out[g.group("upper_teeth_and_gums") | g.group("lower_teeth_and_gums") | g.group("tongue"), 1] = -down
    return out


def moved(rest: np.ndarray, back: tuple[float, float]) -> np.ndarray:
    """What the setback adds to the points of a head. The lining behind the teeth follows, so that it stays behind them."""
    g = c.gnm()
    out = np.zeros_like(rest)
    out[g.group("upper_teeth_and_gums"), 2] = -back[0]
    out[g.group("lower_teeth_and_gums") | g.group("tongue"), 2] = -back[1]
    return out


if __name__ == "__main__":
    import sys

    import build_head

    for gender in sys.argv[1:] or c.GENDERS:
        h = build_head.Head(gender)
        print(gender, "teeth moved back by", [round(1000 * x, 2) for x in h.teeth_back], "mm")
