"""The movements of the muscles that make a smile and a wrinkled nose, measured on scans of real faces.

The set of controls that comes with GNM is a drawing by hand. Its smile lifts the chin by 7 mm and leaves the eyes still. On a real
face the corners of the mouth go up while the skin of the chin goes down, the cheeks swell, the nostrils widen and the eyes narrow.

GNM also holds statistics of scanned expressions. This module takes thousands of faces from them and finds, for every point of the
head, how much of its movement belongs to each cause: the pull at the corners, the parting of the lips, the jaw and the lower lid.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import common as c
import face_measures as ms

SAMPLES = 1500
# A full smile pulls the corners of the mouth 16 mm along their way. That is the 95th percentile of the scanned smiles.
FULL_SMILE = 0.016
# A full cheek raiser lifts the lower lid by this much, as in a strong laugh.
FULL_LID = 0.0022
# The upper lid sinks in the scanned smiles by this share too much for a character who should look awake, and so do the brows
# when only the ring muscle of the eye works.
UPPER_LID, SQUINT_BROW = 0.6, 0.5


def _scans(names: tuple[str, ...]) -> list[np.ndarray]:
    """Expression numbers of `SAMPLES` scanned faces for each kind of expression."""
    s = c.gnm_samplers()
    pick = s.ExpressionSampler()
    return [np.asarray(pick.sample_expression(s.Expression[n], SAMPLES, np.random.default_rng(11)), np.float64) for n in names]


def _causes(e: np.ndarray, cause: np.ndarray) -> np.ndarray:
    """The expression numbers that belong to one unit of each cause. A face without any cause does not move."""
    a = cause.T @ cause
    return np.linalg.solve(a + 1e-3 * len(e) * np.eye(len(a)), cause.T @ e)


def side_share(x: np.ndarray, half: float = 0.014) -> np.ndarray:
    """How much of a movement of both sides belongs to the left side. Both shares add up to one."""
    return c.smoothstep(-half, half, x)


def _make() -> dict[str, np.ndarray]:
    g = c.gnm()
    t = g.template
    basis = g.expression.astype(np.float64)
    # Only what both halves of the face share counts.
    basis = 0.5 * (basis + basis[:, g.mirror] * [-1, 1, 1])
    names, _, _ = ms.places()
    at = {n: i for i, n in enumerate(names)}
    place = ms.place_matrix(t)
    skin = np.nonzero(g.group("skin_exterior"))[0]

    def patch(*of: str) -> np.ndarray:
        """How each expression number moves the skin within 4 mm of a place."""
        p = np.mean([place[at[n]] for n in of], 0)
        d = np.linalg.norm(t[skin] - p, axis=1)
        return basis[:, skin[d < max(0.004, d.min() + 0.0015)]].mean(1)

    corner, upper, lower, lid = patch("l54"), patch("l53"), patch("l55"), patch("l46", "l47")
    jaw = basis[:, g.group("lower_teeth_and_gums") & g.group("teeth")].mean(1)
    happy, wide, squint, snarl = _scans(("HAPPY", "SMILE_WIDE", "SQUINT", "SNARL"))

    smiles = np.concatenate([happy, wide])
    way = (smiles @ corner).mean(0)
    way /= np.linalg.norm(way)

    def cause(e: np.ndarray) -> np.ndarray:
        """In metres: the pull at the corners, how far the lips part, how far the jaw opens, and the lift of the lower lid."""
        return np.stack([e @ corner @ way, e @ (upper - lower)[:, 1], -e @ jaw[:, 1], e @ lid[:, 1]], 1) * 100

    pull = _causes(smiles, cause(smiles))[0] * 100 * FULL_SMILE
    every = np.concatenate([smiles, squint])
    ring = _causes(every, cause(every))[3] * 100 * FULL_LID
    # The scanned snarl parts the lips and moves the jaw. Those belong to other muscles.
    c_snarl = cause(snarl)
    nose = snarl.mean(0) - _causes(smiles, cause(smiles))[1:3].T @ c_snarl[:, 1:3].mean(0) * [1.0]

    out = {n: np.tensordot(x, basis, 1) for n, x in (("lip_corner_puller", pull), ("cheek_raiser", ring), ("nose_wrinkler", nose))}
    # Teeth, gums, tongue and eyes sit on bones, not in the skin.
    hard = ~g.group("skin")
    eye_y = g.joints[2, 1]
    r = np.minimum(np.linalg.norm(t - g.joints[2], axis=1), np.linalg.norm(t - g.joints[3], axis=1))
    above = c.smoothstep(eye_y - 0.001, eye_y + 0.003, t[:, 1])
    lids = above * (1 - c.smoothstep(0.018, 0.024, r))
    out["lip_corner_puller"] *= (1 - (1 - UPPER_LID) * lids)[:, None]
    out["cheek_raiser"] *= (1 - (1 - SQUINT_BROW) * above)[:, None]
    # The ring muscle ends above the mouth.
    mouth_y = place[at["l54"], 1]
    out["cheek_raiser"] *= c.smoothstep(mouth_y - 0.004, mouth_y + 0.016, t[:, 1])[:, None]
    out["nose_wrinkler"] *= c.smoothstep(mouth_y - 0.012, mouth_y + 0.008, t[:, 1])[:, None]
    for v in out.values():
        v[hard] = 0
    return out


@lru_cache(maxsize=1)
def fields() -> dict[str, np.ndarray]:
    """How each of these muscles moves every point of the head at full strength, on both sides at once. In metres."""
    model = c.SOURCES / "cache/v4_0/gnm_head.npz"
    return c.kept("muscles", (*c.code("muscles", "face_measures"), model), _make)


if __name__ == "__main__":
    np.set_printoptions(suppress=True, precision=1)
    names, _, _ = ms.places()
    for n, v in fields().items():
        p = ms.place_matrix(v) * 1000
        print(n, {k: p[names.index(k)].round(1).tolist() for k in ("l54", "l51", "l57", "pogonion", "menton", "cheek_f_l", "ala_l", "l46", "l43", "l24")})
