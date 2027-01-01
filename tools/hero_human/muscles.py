"""The movements of the muscles that make a smile, wrinkle the nose and move the brows, measured on scans of real faces.

The set of controls that comes with GNM is a drawing by hand. Its smile lifts the chin by 7 mm and leaves the eyes still. On a real
face the corners of the mouth go up while the skin of the chin goes down, the cheeks swell, the nostrils widen and the eyes narrow.

Its brows stretch, because the skin above a raised brow moves the most. On a real face the brow moves as one piece.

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
# The upper lids and the brows sink a little in the scanned smiles. A game character with straight brows looks angry then. So
# the upper lids keep this share of their way, and the brows keep these shares in a smile and when only the ring muscle works.
UPPER_LID, SMILE_BROW, SQUINT_BROW = 0.35, 0.3, 0.25
# How far the inner and the outer end of the brow go at full strength, in millimetres.
BROWS = {"inner_brow_raiser": (6.5, 0.0), "outer_brow_raiser": (0.7, 5.7)}
# How far the inner end goes down when the brows are lowered. The rest of the brow follows as in the scans.
FROWN = 5.0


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


def _seal(pull: np.ndarray, part: np.ndarray, basis: np.ndarray) -> float:
    """How often `part`, one millimetre of parted lips, has to come off a pull at the corners so that closed lips stay closed.

    The places that measure the parting lie on the red of the lips. A pull flattens the lips there, which looks like a parting.
    """
    names, _, _ = ms.places()
    y = ms.place_matrix(c.gnm().template)[names.index("l54"), 1] * 1000
    x = np.arange(-20, 20.1, 4.0)

    def shut(k: float) -> bool:
        move = np.tensordot(pull + k * part, basis, 1)
        seen = [ms.lips().seen((c.gnm().template + a * move) * 1000, x, y - 14, y + 22) for a in (0.5, 1.0)]
        return all(np.nanmax(np.append(e[:, 1] - e[:, 0], 0)) < 0.15 for e in seen)

    open_, closed = 0.0, -16.0
    assert shut(closed), "the lips do not close in a smile"
    while open_ - closed > 0.05:
        k = 0.5 * (open_ + closed)
        open_, closed = (open_, k) if shut(k) else (k, closed)
    return closed


def _brows(basis: np.ndarray, patch) -> dict[str, np.ndarray]:
    """The two muscles that raise the brows, and the ones that lower them and pull them together."""
    g = c.gnm()
    t = g.template
    inner, outer, side, upper, lower, corner = patch("l22"), patch("l25"), patch("l24"), patch("l43", "l44"), patch("l46", "l47"), patch("l54")

    def cause(e: np.ndarray) -> np.ndarray:
        """In metres: both ends of the brow up, the brow inwards, and what other muscles do at the lids and at the mouth."""
        return np.stack([e @ inner[:, 1], e @ outer[:, 1], e @ side[:, 0], e @ upper[:, 1], e @ lower[:, 1], e @ corner[:, 0], e @ corner[:, 1]], 1) * 100

    up = np.concatenate(_scans(("SURPRISE", "STRETCH_FACE")))
    of = _causes(up, cause(up)) * 100
    # A raised brow goes sideways as much as it does in the scans.
    a = cause(up)
    aside = np.linalg.lstsq(a[:, :2], a[:, 2], rcond=None)[0]
    out = {n: (np.array([i, o, aside @ [i, o]]) / 1000) @ of[:3] for n, (i, o) in BROWS.items()}
    down = np.concatenate(_scans(("SNARL", "COMPRESS_FACE", "DISGUST")))
    a = cause(down)[:, :3].mean(0)
    out["brow_lowerer"] = (a / -a[0] * FROWN / 1000) @ (_causes(down, cause(down)) * 100)[:3]
    # The rims of the lids keep still, because the muscles of the lids move them. The movement also ends below the eyes and on the skull.
    from expressions import lid_ring

    rim = t[np.concatenate([lid_ring("l"), lid_ring("r")])]
    d = np.min(np.linalg.norm(t[:, None] - rim[None], axis=2), 1)
    eye_y = g.joints[2, 1]
    names, _, _ = ms.places()
    brow = ms.place_matrix(t)[[names.index(k) for k in ("l18", "l20", "l23", "l25")]]
    far = np.min(np.linalg.norm(t[:, None] - brow[None], axis=2), 1)
    share = c.smoothstep(0.0005, 0.007, d) * c.smoothstep(eye_y - 0.012, eye_y + 0.004, t[:, 1]) * (1 - c.smoothstep(0.035, 0.075, far))
    return {n: np.tensordot(x, basis, 1) * share[:, None] for n, x in out.items()}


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

    of = _causes(smiles, cause(smiles)) * 100
    pull = of[0] * FULL_SMILE
    pull += _seal(pull, of[1] / 1000, basis) * of[1] / 1000
    every = np.concatenate([smiles, squint])
    ring = _causes(every, cause(every))[3] * 100 * FULL_LID
    # The scanned snarl parts the lips and moves the jaw. Those belong to other muscles.
    c_snarl = cause(snarl)
    nose = snarl.mean(0) - _causes(smiles, cause(smiles))[1:3].T @ c_snarl[:, 1:3].mean(0) * [1.0]

    out = {n: np.tensordot(x, basis, 1) for n, x in (("lip_corner_puller", pull), ("cheek_raiser", ring), ("nose_wrinkler", nose))}
    out |= _brows(basis, patch)
    # Teeth, gums, tongue and eyes sit on bones, not in the skin.
    hard = ~g.group("skin")
    eye_y = g.joints[2, 1]
    r = np.minimum(np.linalg.norm(t - g.joints[2], axis=1), np.linalg.norm(t - g.joints[3], axis=1))
    above = c.smoothstep(eye_y - 0.001, eye_y + 0.003, t[:, 1])
    lids = above * (1 - c.smoothstep(0.018, 0.024, r))
    brows = np.maximum(above - lids, 0)
    out["lip_corner_puller"] *= (1 - (1 - UPPER_LID) * lids - (1 - SMILE_BROW) * brows)[:, None]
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
