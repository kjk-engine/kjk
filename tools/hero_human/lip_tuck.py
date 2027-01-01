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

# The upper lip lifts this far off the teeth while the lower lip is measured.
LIFTS = 0.28
# This much (mm) of the upper teeth shows in the middle of the mouth. Filmed speakers show between nothing and 2 mm.
SHOWS = 1.5
# How far the lower lip may roll in. The least that reaches the teeth is taken. With 0.45 a fifth of the red of the lip goes out of sight, and with 0.5 a tooth of the average male head comes through it in programs that move the skin in straight lines.
# With 0.12 the lip only touched the teeth, and all judges who looked for an F did not see one.
SUCKS = (0.45, 0.55)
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
# The controls that open the lips in a happy smile, as in `crates/face_act/src/cues.rs`. At most this much (mm) of the gum above the
# six front teeth shows in it.
HAPPY = {"lip_corner_puller": 0.95, "dimpler": 0.28, "lip_stretcher": 0.5, "lower_lip_depressor": 0.61, "upper_lip_raiser": 0.22}
GUMS = 0.2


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


def upper_scale(h) -> float:
    """How much weaker the muscle that lifts the upper lip has to be on this head, so that a smile does not show the gums."""
    bite, k = Bite(h), crowns.crowns()

    def gums(scale: float) -> float:
        v = bite.pose({f"{n}_{s}": x * (scale if n == "upper_lip_raiser" else 1.0) for n, x in HAPPY.items() for s in "lr"})
        t, p, a = k.points(v / 1000) * 1000, ms.place_matrix(v), bite.at
        teeth = [t[: len(k.near)][k.owner[k.near] == n] for n in range(crowns.FRONT - 3, crowns.FRONT + 3)]
        seen = bite.lips.seen(v, np.array([x[:, 0].mean() for x in teeth]), p[a["l57"], 1] - 4, p[a["l51"], 1] + 6)[:, 1]
        return float(np.nanmax(seen - [x[:, 1].max() for x in teeth]))

    full, less = gums(1.0), gums(0.5)
    if full <= GUMS or full - less < 0.05:
        return 1.0
    return float(np.clip(1.0 - 0.5 * (full - GUMS) / (full - less), 0.4, 1.0))


def fit_smile(h) -> None:
    """Weakens the muscles of the mouth that would make the smile of this head too wide, or show its lower teeth or its gums."""
    import lids_meet

    for name, scale in (("lip_corner_puller", smile_scale), ("lower_lip_depressor", lower_scale), ("upper_lip_raiser", upper_scale)):
        k = scale(h)
        if k < 1:
            h.matrices = np.array(h.matrices)
            h.matrices[..., [i for i, n in enumerate(h.rig.names) if n.startswith(name)]] *= k
            if name == "lip_corner_puller":
                h.matrices, h.meet = lids_meet.fit(h.rig, h.unplace(h.placed), h.unplace(h.eyes), h.matrices)


def lift(bite: Bite, t: dict) -> list[float]:
    """How far the upper lip has to rise so that the edge of the teeth shows: for a closed jaw, and how much more for each whole `jaw_drop`."""

    def shows(jaw: float, by: float) -> float:
        toward = max(0.0, t["toward"][0] + t["toward"][1] * jaw)
        v = bite.pose({"jaw_drop": jaw, "lips_toward": toward, "lip_suck_lb": t["suck"], "lip_suck_rb": t["suck"], "upper_lip_raiser_l": by, "upper_lip_raiser_r": by})
        p, a = ms.place_matrix(v), bite.at
        middle = 0.5 * (p[a["l48"], 0] + p[a["l54"], 0])
        seen = bite.lips.seen(v, middle + np.array([-4.0, 0.0, 4.0]), p[a["l57"], 1] - 6, p[a["l51"], 1] + 6)
        return float(np.nan_to_num(seen[:, 1] - np.maximum(seen[:, 0], bite.edge)).mean())

    def needs(jaw: float) -> float:
        at = np.arange(0.0, 0.81, 0.1)
        return float(np.interp(SHOWS, np.maximum.accumulate([shows(jaw, x) + 1e-4 * x for x in at]), at))

    wide = max(t["jaw"], 0.06)
    shut = needs(0.0)
    return [round(shut, 3), round((needs(wide) - shut) / wide, 3)]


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
    found = {"toward": [round((shut + BEHIND) / by_lip, 3), round(by_jaw / by_lip, 3)], "jaw": round(reach[suck], 3), "suck": suck}
    found["lift"] = lift(bite, found)
    while found["jaw"] > 0.06 and comes_through(bite, found):
        found["jaw"] = round(found["jaw"] - 0.02, 3)
    return found


def comes_through(bite: Bite, t: dict) -> bool:
    """Whether a tooth comes through the lip with the jaw as far open as `t` lets it, in a program that adds up straight moves instead of turning bones."""
    import check_mouth

    h, names = bite.h, bite.names
    w = check_mouth.tucks(names, t)[f"F or V with the jaw at {t['jaw']:.2f}"]
    one = np.eye(len(names))
    v = bite.rest + sum(w[i] * (h.rig.pose(bite.rest, bite.eyes, h.matrices, one[i]) - bite.rest) for i in np.nonzero(w)[0])
    return bool((check_mouth.Check().outside(v) > 0.05).any())


def opens(h) -> list[float]:
    """How far (metres) the middle of the lips comes apart for one unit of each control, measured on a mouth that is a little open."""
    bite, half = Bite(h), 0.25

    def gap(controls: dict) -> float:
        v = bite.pose({"jaw_drop": 0.2, **controls})
        p, a = ms.place_matrix(v), bite.at
        middle = 0.5 * (p[a["l48"], 0] + p[a["l54"], 0])
        seen = bite.lips.seen(v, middle + np.array([-3.0, 0.0, 3.0]), p[a["l57"], 1] - 6, p[a["l51"], 1] + 6)
        return float(np.nan_to_num(seen[:, 1] - seen[:, 0]).mean())

    rest = gap({})
    by = [(gap({n: half + (0.2 if n == "jaw_drop" else 0.0)}) - rest) / half / 1000 for n in bite.names]
    # Lips that are pressed together stop at each other, so a control may look weaker than it is.
    return [round(x, 5) if abs(x) > 2e-4 else 0.0 for x in by]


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
