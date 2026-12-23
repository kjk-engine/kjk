"""How the lower lip of a head reaches the upper teeth for an F or V.

`python lip_tuck.py MOD CHARACTER.json|female|male` measures a head and writes the numbers into the face file of its mod.
The builder of the heads does the same for every new head.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np

import crowns
import face_measures as ms

# The upper lip lifts this far off the teeth (`TUCK_LIFTS` in `face_rig/take.rs`).
LIFTS = 0.28
# How far the lower lip may roll in. The least that reaches the teeth is taken.
SUCKS = (0.12, 0.2, 0.3, 0.4)
# The jaw should be able to stay this far open, and it never needs to be further open.
JAW, JAW_MOST = 0.1, 0.2
# The lip lies this far (mm) behind the edge of the teeth.
BEHIND = 0.3
# A strong smile makes the mouth wider by this share of the distance between the pupils at most. Photographs and films of real
# people reach 0.39 where the camera also sees the lips part, and 0.215 is what the muscle alone does on Bastila's head.
WIDENS = 0.215
# The controls that open the lips in a grin, a little stronger than in `crates/face_act/src/cues.rs`. The middle of the lower lip then hangs at most this far
# (mm) below the edge of the upper middle teeth. Thin lips would show the lower teeth, which real people rarely do in a smile.
GRIN = {"lip_corner_puller": 0.96, "dimpler": 0.28, "lip_stretcher": 0.3, "lower_lip_depressor": 0.56, "upper_lip_raiser": 0.17}
HANGS = 0.9


class Bite:
    """Measures how far (mm) the lower lip lies below the edge of the upper middle teeth."""

    def __init__(self, h) -> None:
        self.h, self.rest, self.eyes = h, h.unplace(h.placed), h.unplace(h.eyes)
        self.names, self.mm = list(h.rig.names), h.scale * 1000
        k = crowns.crowns()
        self.at = {n: i for i, n in enumerate(ms.places()[0])}
        v = self.pose({})
        t = k.points(v / 1000) * 1000
        front = [t[: len(k.near)][k.owner[k.near] == n] for n in (crowns.FRONT, crowns.FRONT - 1)]
        self.edge = min(x[:, 1].min() for x in front)
        self.lips = ms.lips()

    def pose(self, controls: dict) -> np.ndarray:
        w = np.zeros(len(self.names))
        for n, x in controls.items():
            w[self.names.index(n)] = x
        return self.h.rig.pose(self.rest, self.eyes, self.h.matrices, w) * self.mm

    def __call__(self, jaw: float, toward: float, suck: float) -> float:
        v = self.pose({"jaw_drop": jaw, "lips_toward": toward, "lip_suck_lb": suck, "lip_suck_rb": suck, "upper_lip_raiser_l": LIFTS, "upper_lip_raiser_r": LIFTS})
        p, a = ms.place_matrix(v), self.at
        middle = 0.5 * (p[a["l48"], 0] + p[a["l54"], 0])
        low, high = self.lips.seen(v, np.array([middle]), p[a["l57"], 1] - 6, p[a["l51"], 1] + 6)[0]
        top = low if np.isfinite(low) and high - low >= 0.15 else (p[a["l62"], 1] + p[a["l66"], 1]) / 2
        return float(self.edge - top)


def smile_scale(h) -> float:
    """How much weaker the muscle that pulls the corners of the mouth has to be on this head.

    A muscle moves the corners by millimetres. On a narrow head with a wide mouth, the same millimetres look like a wider smile.
    """
    bite = Bite(h)
    apart = np.linalg.norm(bite.eyes[0] - bite.eyes[1]) * bite.mm
    left, right = bite.at["l54"], bite.at["l48"]

    def wide(pull: float) -> float:
        p = ms.place_matrix(bite.pose({"lip_corner_puller_l": pull, "lip_corner_puller_r": pull}))
        return abs(p[left, 0] - p[right, 0])

    k = WIDENS * apart / (wide(0.9) - wide(0.0))
    return float(k) if k < 0.995 else 1.0


def lower_scale(h) -> float:
    """How much weaker the muscle that pulls the lower lip down has to be on this head."""
    bite = Bite(h)

    def hangs(k: float) -> float:
        v = bite.pose({f"{n}_{s}": x * (k if n == "lower_lip_depressor" else 1.0) for n, x in GRIN.items() for s in "lr"})
        p, a = ms.place_matrix(v), bite.at
        return float(bite.edge - np.nanmean(bite.lips.seen(v, np.array([-3.0, 0.0, 3.0]), p[a["l57"], 1] - 4, p[a["l51"], 1] + 4)[:, 0]))

    full, less = hangs(1.0), hangs(0.75)
    if full <= HANGS or full - less < 0.1:
        return 1.0
    return float(np.clip(1.0 - 0.25 * (full - HANGS) / (full - less), 0.5, 1.0))


def tuck(h) -> dict:
    """The entry `tuck` of the head's face file."""
    bite = Bite(h)

    def furthest(suck: float) -> float:
        """The furthest open jaw from which the lip reaches the teeth. The lips stop each other when they meet."""
        jaws = np.arange(0.02, JAW_MOST + 1e-6, 0.02)
        good = [j for j in jaws if min(bite(j, x, suck) for x in np.arange(0, 0.45, 0.05)) <= -BEHIND]
        return float(max(good, default=0.02))

    reach = {s: furthest(s) for s in SUCKS}
    suck = next((s for s in SUCKS if reach[s] >= JAW), max(SUCKS, key=reach.get))
    # Below the point where the lips meet, the lip follows both controls evenly.
    one, two, near = bite(0.1, 0.0, suck), bite(0.2, 0.0, suck), bite(0.2, 0.1, suck)
    by_jaw, by_lip = (two - one) / 0.1, (two - near) / 0.1
    shut = one - 0.1 * by_jaw
    return {"toward": [round((shut + BEHIND) / by_lip, 3), round(by_jaw / by_lip, 3)], "jaw": round(reach[suck], 3), "suck": suck}


def main() -> None:
    import build_head
    import character

    mod, who = Path(sys.argv[1]), sys.argv[2]
    h = build_head.Head(who) if who in ("female", "male") else character.head(json.loads(Path(who).read_text(encoding="utf-8")), Path(who).parent)
    found = tuck(h)
    files = sorted((mod / "models").glob("*.kjkface"))
    for f in files:
        data = json.loads(f.read_text(encoding="utf-8"))
        data["tuck"] = found
        f.write_text(json.dumps(data, separators=(",", ":")), encoding="utf-8")
    print(who, found, [f.name for f in files])


if __name__ == "__main__":
    main()
