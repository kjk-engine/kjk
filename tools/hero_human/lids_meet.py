"""Lets the lids of a closing eye meet along their whole length, in a smile as well as at rest.

A smile and a wrinkled nose push the lower lid up, and they push its two ends up further than its middle. The engine closes the
eye by less then, but by the same share everywhere. The upper lid would go up to 3 mm through the
lower lid near the corners, and its lashes would grow out of the skin below the eye.

So every head gets one more movement for each eye, `lids_meet_l` and `lids_meet_r`. It holds the upper lid back where the lower
lid already stands. The engine sets its strength from how far the eye is closed and from the smile. The bones of the lids carry it,
and this file finds how far each of them turns on one face.
"""
from __future__ import annotations

import numpy as np

import common as c
import expressions as ex

# The muscles that push the lower lid up. The first number says how much of the way each brings the lids, as a share of the size of
# its movement. The second one says how strong the new movement is with it. The face file holds both for its own head (`sides`).
NARROWS = {"lip_corner_puller": (0.145, 0.46), "cheek_raiser": (0.74, 0.35), "nose_wrinkler": (0.55, 0.19)}
# The controls that let go as an eye closes.
LET_GO = ("upper_lid_raiser", "lid_tightener")
NAMES = ["lids_meet_l", "lids_meet_r"]
# How far (metres) the rims press into each other. The fit is not exact, and this much keeps every place shut.
PRESS = 0.00018
# How dear (metres of gap) a turn of one radian is, and how freely the lower lid turns compared with the upper one.
COST, LOWER = 0.002, 0.5


def _size(m: np.ndarray) -> float:
    return float(np.linalg.norm(np.concatenate([m[:, :3] * 20, m[:, 3:]], 1)))


def ways(names: list[str], m: np.ndarray, side: str) -> dict[str, tuple[float, float]]:
    """For every control of `NARROWS` on one side, how much of the way it brings the lids and how strong `lids_meet` is with it."""
    whole = _size(m[..., names.index(f"eyes_closed_{side}")])
    return {f"{n}_{side}": (k * _size(m[..., names.index(f"{n}_{side}")]) / whole, held) for n, (k, held) in NARROWS.items()}


def entry(names: list[str], m: np.ndarray) -> dict:
    """What the face file says under `meet`."""
    by = {n: [round(float(x), 4) for x in v] for s in "lr" for n, v in ways(names, m, s).items()}
    return {"left": NAMES[0], "right": NAMES[1], "by": by}


def closing(names: list[str], m: np.ndarray, w: np.ndarray, blink: float = 1.0) -> tuple[np.ndarray, np.ndarray]:
    """What the engine makes of the weights `w` in a blink that closes the eyes by `blink`: the new weights, and those of `NAMES`."""
    w, meet = np.array(w, float), np.zeros(2)
    for i, s in enumerate("lr"):
        shut = names.index(f"eyes_closed_{s}")
        by, held = np.sum([np.clip(w[names.index(n)], 0, 1) * np.array(k) for n, k in ways(names, m, s).items()], 0)
        closed = 1 - (1 - np.clip(w[shut], 0, 1)) * (1 - blink)
        w[shut], meet[i] = closed * (1 - min(by, 1.0)), closed * min(held, 1.0)
        for n in LET_GO:
            w[names.index(f"{n}_{s}")] *= 1 - closed
        for way in ("up", "down", "left", "right"):
            # The eyes turn the lids only while they are open.
            w[names.index(f"eyes_look_{way}_{s}")] *= 1 - closed
    return w, meet


def _examples(names: list[str]) -> np.ndarray:
    """Faces that push the lower lid up."""
    both = lambda **d: ex.both_sides(d, names)  # noqa: E731
    out = [both(**{n: t}) for n in NARROWS for t in (0.5, 1.0)]
    out += [both(lip_corner_puller=a, cheek_raiser=b) for a, b in ((0.4, 0.0), (0.7, 0.25), (0.7, 0.4), (0.95, 0.5), (0.95, 0.8), (0.75, 0.75))]
    out += [both(lip_corner_puller=0.75, cheek_raiser=0.75, nose_wrinkler=0.12), both(lip_corner_puller=0.33, nose_wrinkler=0.25),
            both(cheek_raiser=0.27, nose_wrinkler=0.5), both(cheek_raiser=0.73, lip_corner_puller=0.27, nose_wrinkler=0.36, brow_lowerer=0.55)]
    return np.array(out)


class _Lids:
    """The points that `Face.lid_gap` looks at, moved by the bones."""

    def __init__(self, rig, rest, eyes) -> None:
        self.face = ex.Face(rest, eyes)
        ids = [ex.lid_ring(s) for s in "lr"] + [ex.lid_line(s, step)[0].ravel() for s in "lr" for step in (1, 2)]
        self.ids = np.unique(np.concatenate(ids))
        self.rest, self.w = rest, rig.w[self.ids]
        self.p = rig.pivots(rest, eyes)

    def gaps(self, m: np.ndarray, w: np.ndarray) -> np.ndarray:
        x = m @ w
        r = ex.rotation(x[:, 3:])
        v, out = self.rest[self.ids], self.rest.copy()
        out[self.ids] = sum(self.w[:, b][:, None] * ((v - self.p[b]) @ r[b].T + self.p[b] + x[b, :3]) for b in np.nonzero(self.w.any(0))[0])
        return np.stack([self.face.lid_gap(out, s) for s in "lr"]) / 1000


def fit(rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """`m` with lids that only just meet at rest, and the movements `NAMES`: `(bones, 6, 2)`."""
    return c.kept("lids_meet", (*c.code("lids_meet", "expressions", "rig_fit"), rig.w, rig.pivot_from, rest, eyes, m), lambda: _fit(rig, rest, eyes, m))


def _fit(rig, rest, eyes, m):
    names, lids = rig.names, _Lids(rig, rest, eyes)
    shut = [names.index(f"eyes_closed_{s}") for s in "lr"]
    # The bones that carry the two edges. The lower lid gives way a little as well.
    bones = []
    for s in "lr":
        ring, (_, upper) = ex.lid_ring(s), ex.lid_halves(s)
        carried = rig.w[ring].sum(0)
        above = rig.w[ring[upper]].sum(0) / np.maximum(carried, 1e-9)
        bones.append([(b, 1.0 if above[b] > 0.5 else LOWER) for b in range(1, len(rig.kind)) if carried[b] > 0.5 and rig.kind[b] == f"lid_{s}"])

    def solve(examples, columns):
        """Turns the bones further or less until the gaps of all examples are `-PRESS`. A turn costs, so the change stays small."""
        x = [np.zeros((len(k), 3)) for k in bones]
        for _ in range(4):
            now = np.stack([lids.gaps(*columns(x, w)) for w in examples])
            for i in range(2):
                slope = []
                for b in range(x[i].size):
                    y = [v.copy() for v in x]
                    y[i].flat[b] += 0.01
                    slope.append((np.stack([lids.gaps(*columns(y, w))[i] for w in examples]) - now[:, i]).ravel() / 0.01)
                a, want = np.stack(slope, 1), -PRESS - now[:, i].ravel()
                # A place that stays open is worse than one where the rims press harder.
                heavy = np.where(want < 0, 2.5, 1.0)
                cost = np.repeat([COST * np.sqrt(len(examples)) / k for _, k in bones[i]], 3)
                x[i] += np.linalg.lstsq(np.concatenate([a * heavy[:, None], np.diag(cost)]), np.concatenate([want * heavy, -cost * x[i].ravel()]), rcond=None)[0].reshape(-1, 3)
        return x

    def held(x):
        out = np.zeros((*m.shape[:2], 2))
        for i in range(2):
            out[[b for b, _ in bones[i]], 3:, i] = x[i]
        return out

    def rest_columns(x, w):
        n = m.copy()
        n[..., shut] += held(x)
        return n, w

    x = solve(np.array([ex.both_sides({"eyes_closed": 1.0}, names)]), rest_columns)
    m = rest_columns(x, None)[0]

    def smile_columns(x, w):
        w, meet = closing(names, m, w)
        return np.concatenate([m, held(x)], 2), np.r_[w, meet]

    x = solve(_examples(names), smile_columns)
    return m, held(x)


if __name__ == "__main__":
    import json
    import sys
    from pathlib import Path

    import character
    import check_smile
    from build_head import Head

    np.set_printoptions(linewidth=220, suppress=True)
    path = sys.argv[1] if len(sys.argv) > 1 else "female"
    h = character.head(json.loads(Path(path).read_text(encoding="utf-8")), Path(path).parent) if path.endswith(".json") else Head(path)
    rest, eyes = h.unplace(h.placed), h.unplace(h.eyes)
    lids, names = _Lids(h.rig, rest, eyes), h.rig.names
    for n, w in {"rest": {}, **check_smile.emotions()}.items():
        w, meet = closing(names, h.matrices, w if isinstance(w, np.ndarray) else ex.both_sides(w, names))
        g = lids.gaps(np.concatenate([h.matrices, h.meet], 2), np.r_[w, meet])[0] * 1000
        print(f"{n:10s} {g.min():+.2f} to {g.max():+.2f} mm ", g.round(1))
    size = lambda x: np.degrees(np.linalg.norm(x[:, 3:], axis=1).max(0)).round(1)  # noqa: E731
    print("largest turn of a bone (degrees): closing", size(h.matrices[..., [names.index("eyes_closed_l"), names.index("eyes_closed_r")]]), "meeting", size(h.meet))
