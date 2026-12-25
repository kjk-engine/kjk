"""Lets the lids of a closing eye meet along their whole length, at rest and in every emotion.

A smile, a wrinkled nose and the brows move the skin around the eye, and that moves the lids. An eye that closes by the same turn as
at rest would then stay open in one place, and the upper lid would go through the lower lid in another place.

So every head gets more movements for each eye, one for each muscle of `BY`. The engine adds them while the eye closes. The strength
of a movement is how far the eye is closed times the strength of its muscle. The bones of the lids carry the movements. This file
finds how far each of these bones turns on one face, together with the turn that closes the eye at rest.
"""
from __future__ import annotations

import numpy as np

import common as c
import expressions as ex

# The muscles that move the lids of a closed eye by more than 0.1 mm.
BY = ("lip_corner_puller", "cheek_raiser", "nose_wrinkler", "inner_brow_raiser", "outer_brow_raiser", "brow_lowerer", "lip_pressor")
# The controls that let go as an eye closes.
LET_GO = ("upper_lid_raiser", "lid_tightener")
NAMES = [f"lids_meet_{n}_{s}" for s in "lr" for n in BY]
# How far (metres) the rims press into each other. The fit is not exact, and this much keeps every place shut.
PRESS = 0.00018
# How dear (metres of gap) a turn of one radian is, and how freely the lower lid turns compared with the upper one.
COST, LOWER = 0.0006, 0.5
# How often the fit starts again from what it found, and how far it goes each time after the first two.
ROUNDS, STEP = 24, 0.7
# A place that stays open is worse than one where the rims press harder. A place that comes closer than NEAR (metres) to opening
# counts more in every round, up to MOST times as much, and so does a place where the lids overlap by more than DEEP (metres).
OPEN, NEAR, DEEP, MORE, MOST = 2.5, 0.0001, 0.0004, 1.4, 50.0


def entry() -> dict:
    """What the face file says under `meet`: the muscle that each movement belongs to."""
    return {f"lids_meet_{n}_{s}": f"{n}_{s}" for s in "lr" for n in BY}


def closing(names: list[str], w: np.ndarray, blink: float = 1.0) -> tuple[np.ndarray, np.ndarray]:
    """What the engine makes of the weights `w` in a blink that closes the eyes by `blink`: the new weights, and those of `NAMES`."""
    w, meet = np.array(w, float), []
    for s in "lr":
        shut = names.index(f"eyes_closed_{s}")
        w[shut] = closed = 1 - (1 - np.clip(w[shut], 0, 1)) * (1 - blink)
        meet += [closed * np.clip(w[names.index(f"{n}_{s}")], 0, 1) for n in BY]
        for n in LET_GO:
            w[names.index(f"{n}_{s}")] *= 1 - closed
        for way in ("up", "down", "left", "right"):
            # The eyes turn the lids only while they are open.
            w[names.index(f"eyes_look_{way}_{s}")] *= 1 - closed
    return w, np.array(meet)


def _examples(names: list[str]) -> np.ndarray:
    """The face at rest, the muscles that push the lower lid up, the emotions, and mixes of all the muscles."""
    import check_smile

    both = lambda d: ex.both_sides(d, names)  # noqa: E731
    out = [np.zeros(len(names))] * 3 + [both({n: t}) for n in BY[:3] for t in (0.5, 1.0)]
    out += [both(w) for w in check_smile.emotions().values()]
    r = np.random.default_rng(3)
    out += [both({n: float(x) for n, x in zip(BY, r.uniform(0, 1, len(BY)) * (r.random(len(BY)) < 0.6))}) for _ in range(10)]
    return np.array(out)


def points() -> np.ndarray:
    """The points of the head that the fit looks at."""
    return np.unique(np.concatenate([a.ravel() for s in "lr" for a, _ in ex.rim_lines(s)]))


class _Lids:
    """The points that `Face.lid_gap` looks at, moved by the bones."""

    def __init__(self, rig, rest, eyes) -> None:
        self.eyes = eyes
        self.ids = points()
        at = np.full(len(rest), -1)
        at[self.ids] = np.arange(len(self.ids))
        self.lines = [[(at[a], k) for a, k in ex.rim_lines(s)] for s in "lr"]
        self.w, self.p = rig.w[self.ids], rig.pivots(rest, eyes)
        # From each bone's own place to each point, times how much the bone moves the point.
        self.arm = self.w[..., None] * (rest[self.ids][:, None] - self.p)

    def points(self, x: np.ndarray, some=slice(None)) -> np.ndarray:
        """What the bones `some` add to the points, for the turns and slides `x`: `(..., bones, 6)`."""
        r = np.swapaxes(ex.rotation(x[..., 3:]), -1, -2)
        arm = self.arm[:, some].reshape(len(self.ids), -1)
        return arm @ r.reshape(*x.shape[:-2], -1, 3) + self.w[:, some] @ (self.p[some] + x[..., :3])

    def gap(self, points: np.ndarray, side: int) -> np.ndarray:
        """Metres between the lids of one eye along the opening. Negative values overlap."""
        return ex.lid_gap(points, self.eyes[side], "lr"[side], self.lines[side])

    def gaps(self, m: np.ndarray, w: np.ndarray) -> np.ndarray:
        v = self.points(m @ w)
        return np.stack([self.gap(v, i) for i in range(2)])


def fit(rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """`m` with lids that only just meet at rest, and the movements `NAMES`: `(bones, 6, 14)`."""
    key = (*c.code("lids_meet", "expressions", "rig_fit"), rig.w, rig.pivot_from, rest, eyes, m, _examples(rig.names))
    return c.kept("lids_meet", key, lambda: _fit(rig, rest, eyes, m))


def _fit(rig, rest, eyes, m):
    names, lids = rig.names, _Lids(rig, rest, eyes)
    examples = _examples(names)
    start = np.stack([m @ closing(names, w)[0] for w in examples])
    out, more = m.copy(), np.zeros((*m.shape[:2], len(NAMES)))
    for i, s in enumerate("lr"):
        x, bones = _side(rig, lids, i, start, np.stack([np.ones(len(examples)), *(np.clip(examples[:, names.index(f"{n}_{s}")], 0, 1) for n in BY)], 1))
        out[bones, 3:, names.index(f"eyes_closed_{s}")] += x[0]
        more[bones, 3:, i * len(BY) : (i + 1) * len(BY)] = np.moveaxis(x[1:], 0, 2)
    return out, more


def _side(rig, lids: _Lids, i: int, start: np.ndarray, strong: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """How far the bones of one eye turn further or less, for the closing itself and for each muscle, and which bones they are.

    `start` holds the turns of all bones in each example, and `strong` how strong each movement is in it.
    """
    s = "lr"[i]
    ring, (_, upper) = ex.lid_ring(s), ex.lid_halves(s)
    carried = rig.w[ring].sum(0)
    # The bones that carry the two edges. The lower lid gives way a little as well.
    bones = np.array([b for b in range(1, len(rig.kind)) if carried[b] > 0.5 and rig.kind[b] == f"lid_{s}"])
    free = np.where(rig.w[ring[upper]].sum(0)[bones] > 0.5 * carried[bones], 1.0, LOWER)
    others = np.setdiff1d(np.arange(len(rig.kind)), bones)
    still = lids.points(start[:, others], others)
    count, n = len(start), 3 * len(bones)
    x, weight = np.zeros((strong.shape[1], n)), np.ones((count, 19))
    ridge = np.tile(np.repeat(COST * np.sqrt(count) / free, 3), len(x))
    nudge = 0.01 * np.eye(n).reshape(n, 1, len(bones), 3)
    best, kept = np.inf, x
    for k in range(ROUNDS + 1):
        turns = start[:, bones].copy()
        turns[..., 3:] += (strong @ x).reshape(count, -1, 3)
        now = lids.gap(still + lids.points(turns, bones), i)
        # An open place is four times as bad as an overlap of the same size. Overlaps up to 0.3 mm are free.
        score = 4 * max(now.max() + 0.00003, 0) + max(-now.min() - 0.0003, 0)
        if k > 1 and score < best:
            best, kept = score, x
        if k == ROUNDS:
            break
        tried = np.repeat(turns[None], n, 0)
        tried[..., 3:] += nudge
        slope = (lids.gap(still + lids.points(tried, bones), i) - now) / 0.01
        want = -PRESS - now
        if k > 1:
            weight = np.minimum(weight * np.where((now > -NEAR) | (now < -DEEP), MORE, 1.0), MOST)
        h = np.where(want < 0, OPEN, 1.0) * weight
        a = np.einsum("bep,ep,ec->epcb", slope, h, strong).reshape(want.size, -1)
        found = np.linalg.lstsq(np.concatenate([a, np.diag(ridge)]), np.concatenate([(want * h).ravel(), -ridge * x.ravel()]), rcond=None)[0]
        x = x + (STEP if k > 1 else 1.0) * found.reshape(x.shape)
    return kept.reshape(len(x), -1, 3), bones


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
    lids, names = _Lids(h.rig, h.unplace(h.placed), h.unplace(h.eyes)), h.rig.names
    m = np.concatenate([h.matrices, h.meet], 2)
    for n, w in {"rest": {}, **check_smile.emotions()}.items():
        w = ex.both_sides(w, names)
        half, g = (lids.gaps(m, np.concatenate(closing(names, w, blink)))[0] * 1000 for blink in (0.5, 1.0))
        print(f"{n:10s} half closed {half.min():+.2f} to {half.max():+.2f} mm, closed {g.min():+.2f} to {g.max():+.2f} mm ", g.round(1))
    size = lambda x: np.degrees(np.linalg.norm(x[:, 3:], axis=1).max(0)).round(1)  # noqa: E731
    print("largest turn of a bone (degrees): closing", size(h.matrices[..., [names.index("eyes_closed_l"), names.index("eyes_closed_r")]]), "meeting", size(h.meet))
