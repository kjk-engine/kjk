"""The colours of real skin: the areas of a face, and the fine uneven pattern in each of them.

A face is never one colour. The forehead is a little yellower than the rest, the cheeks and the nose are redder, the thin skin below the
eyes is bluish, and the jaw and the skin above the mouth are greyer. Inside each area the colour changes again and again, in patches
from about 8 millimetres down to 0.1 millimetres.

The numbers come from measurements of scans and photographs of fair-skinned people. They are differences in L*a*b* from the middle of the
forehead. No part of a scan is copied. Darker skin gets the same differences in proportion to its colour.
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import skin_marks as marks  # noqa: E402
from gpu import down, row, up, xp  # noqa: E402

# How much lighter, redder and yellower each area is than the forehead, and how rough its shine is, from 0 to 1.
AREAS = {
    "forehead": (0.0, 0.0, 0.0, 0.49),
    "between_brows": (-0.5, 1.2, 0.8, 0.50),
    "temple": (-1.4, -0.2, 0.8, 0.49),
    "lid": (-0.6, 0.4, 0.4, 0.51),
    "below_eye": (-2.6, 0.7, -1.2, 0.57),
    "inner_eye": (-4.0, 0.7, -1.6, 0.55),
    "nose_bridge": (0.4, 2.8, -2.0, 0.48),
    "nose_tip": (-1.2, 4.8, -1.0, 0.39),
    "nose_wing": (-2.0, 3.6, 0.2, 0.54),
    "cheek_apple": (0.0, 2.8, -0.2, 0.52),
    "cheek": (0.4, 2.8, 1.0, 0.50),
    "outer_cheek": (-0.4, 1.2, 1.2, 0.50),
    "low_cheek": (0.0, -1.6, 1.2, 0.50),
    "above_mouth": (-1.0, 0.8, 0.4, 0.49),
    "beside_mouth": (-1.4, -0.4, 1.0, 0.55),
    "chin": (-1.0, 0.7, 0.4, 0.48),
    "jaw": (-1.0, -2.6, 1.6, 0.58),
}
# The spread of the colour in patches of each size, from the largest to the smallest: the size in millimetres, then blood and pigment.
PATCHES = ((15.0, 0.022, 0.013), (7.5, 0.024, 0.013), (3.8, 0.028, 0.016), (1.9, 0.032, 0.022), (0.95, 0.038, 0.030), (0.48, 0.045, 0.040))
STEP = 8  # the areas are computed on a picture of this fraction of the size


def areas(skin, noise) -> dict[str, xp.ndarray]:
    """How much each texel belongs to each area, from 0 to 1. The areas overlap and have uneven, soft borders."""
    at = marks.places(skin)
    p = skin.p + 3.0 * xp.stack([noise(skin.p, 19.0, k) for k in range(3)], 1) + 1.3 * xp.stack([noise(skin.p, 7.0, k + 3) for k in range(3)], 1)
    x, y, side = np.abs(p[:, 0]), p[:, 1], np.sign(p[:, 0])
    front = c.smoothstep(-10, 45, skin.p[:, 2])
    inner, outer, wing, mouth = (at[k] for k in ("inner", "outer", "wing", "mouth"))
    eye_x, eye_y = float(0.5 * (inner[0] + outer[0])), float(0.5 * (inner[1] + outer[1]))
    wing_x, wing_y, mouth_x, mouth_y = float(wing[0]), float(wing[1]), float(mouth[0]), float(mouth[1])

    def spot(cx: float, cy: float, wide: float, high: float, turn: float = 0.0) -> xp.ndarray:
        """An oval on both sides of the face. `turn` lifts its outer end, as a slope."""
        dx = x - cx
        dy = y - cy - turn * dx
        return (np.exp(-((((dx / wide) ** 2 + (dy / high) ** 2)) ** 1.3)) * front).astype("f2")

    # The two sides of a face are never the same.
    uneven = 1 + 0.12 * side
    return {
        "forehead": spot(0, at["brow"] + 30, 62, 27),
        "between_brows": spot(0, at["brow"] + 1, 11, 12),
        "temple": spot(66, eye_y + 14, 20, 26),
        "lid": spot(eye_x, eye_y + 8, 16, 6),
        "below_eye": spot(eye_x - 1, eye_y - 13, 16, 7.5, -0.10),
        "inner_eye": spot(float(inner[0]) + 1, eye_y - 7, 6, 8),
        "nose_bridge": spot(0, 0.5 * (eye_y + wing_y) + 4, 9, 18),
        "nose_tip": spot(0, wing_y + 3, 11, 9),
        "nose_wing": spot(wing_x, wing_y - 1, 6, 7),
        "cheek_apple": spot(eye_x + 7, 0.42 * eye_y + 0.58 * wing_y, 19, 13, 0.22) * uneven,
        "cheek": spot(eye_x + 13, wing_y - 5, 25, 21) * uneven,
        "outer_cheek": spot(68, wing_y + 4, 16, 28),
        "low_cheek": spot(47, mouth_y - 5, 20, 20),
        "above_mouth": spot(9, at["lip_top"] + 6, 14, 6),
        "beside_mouth": spot(mouth_x + 5, mouth_y - 2, 8, 9),
        "chin": spot(0, at["lip_low"] - 17, 16, 11),
        "jaw": np.clip(c.smoothstep(at["lip_low"] - 22, at["lip_low"] - 44, y) + spot(50, at["lip_low"] - 30, 26, 16), 0, 1),
    }


def steps(base: np.ndarray) -> xp.ndarray:
    """What the logarithm of red, green and blue changes by when the colour `base` gets 1 lighter, 1 redder or 1 yellower in L*a*b*."""
    def rgb(lab: np.ndarray) -> np.ndarray:
        return cv2.cvtColor(lab.astype(np.float32)[None, None], cv2.COLOR_LAB2RGB)[0, 0]

    lab = cv2.cvtColor(np.asarray(base, np.float32)[None, None], cv2.COLOR_RGB2LAB)[0, 0]
    return up(np.stack([np.log(np.maximum(rgb(lab + d), 1e-3) / np.maximum(rgb(lab - d), 1e-3)) / 2 for d in np.eye(3, dtype=np.float32)]))


def shrunk(skin, a: xp.ndarray) -> xp.ndarray:
    """A number for each texel as a small picture. Places without skin are 0."""
    size, n = skin.valid.shape[0] // STEP, STEP
    few = lambda x: x.reshape(size, n, size, n).mean((1, 3))  # noqa: E731
    return few(skin.picture(a.astype("f4"))) / np.maximum(few(skin.valid.astype("f4")), 1e-3)


def tint(skin, parts: dict[str, xp.ndarray], new: xp.ndarray, strong: float) -> tuple[xp.ndarray, xp.ndarray, xp.ndarray]:
    """The factor for red, green and blue of each texel that gives the areas of the face `new` the colours of `AREAS`, how rough the skin
    is there, and how sure that is, from 0 to 1. `parts` holds small pictures of the areas.

    The picture that the skin is made from has colours of its own. They are measured first, so that each area gets exactly its colour.
    """
    from cupyx.scipy.ndimage import zoom

    have = np.log(np.maximum(xp.stack([shrunk(skin, new[:, k]) for k in range(3)], -1), 0.02))
    mean = {k: (have * w[..., None] ** 2).sum((0, 1)) / (w**2).sum() for k, w in parts.items()}
    middle = mean["forehead"]
    step = steps(down(np.exp(middle))).astype("f4")
    scale = 1 / np.maximum(sum(parts.values()), 1)
    change, rough = xp.zeros(have.shape, "f4"), xp.zeros(scale.shape, "f4")
    for name, w in parts.items():
        *lab, shine = AREAS[name]
        # Where areas overlap, each takes its share, so that no place adds up to more than one area.
        change += (w * scale)[..., None] * (row(*lab) @ step - (mean[name] - middle))
        rough += w * shine
    total = sum(parts.values())
    large = lambda a: zoom(a, STEP, order=1, mode="nearest", grid_mode=True).ravel()[skin.at]  # noqa: E731
    factor = xp.stack([np.exp(strong * large(change[..., k])) for k in range(3)], 1)
    return factor, large(rough / np.maximum(total, 1e-3)), large(np.minimum(total, 1))


def patches(skin, noise) -> tuple[xp.ndarray, xp.ndarray]:
    """Blood and pigment in patches of many sizes. The amounts are those of `BLOOD` and `MELANIN` in `skin_structure.py`."""
    p = skin.p
    bend = 0.35 * xp.stack([noise(p, 2.2, k) for k in range(3)], 1)
    # Some places of a face are more uneven than others.
    more = np.clip(1 + 0.45 * noise(p, 21.0, 5), 0.45, 1.7)
    blood, brown = xp.zeros(len(p), "f4"), xp.zeros(len(p), "f4")
    for i, (size, red, dark) in enumerate(PATCHES):
        blood += red * noise(p + bend * min(size, 2.0), size, i % 6)
        brown += dark * noise(p * row(1.0, 0.8, 1.0) + bend * min(size, 2.0) + 31.0, size, (i + 3) % 6)
    # Small blood vessels make the cheeks and the nose more mottled than the rest.
    at = marks.places(skin)
    x, y = np.abs(p[:, 0]), p[:, 1]
    low = 0.45 * float(0.5 * (at["inner"][1] + at["outer"][1])) + 0.55 * float(at["wing"][1])
    cheek = np.exp(-((((x - 34) / 24) ** 2 + ((y - low) / 17) ** 2) ** 1.2)) + 0.6 * np.exp(-((x / 13) ** 2) - ((y - at["wing"][1] - 6) / 14) ** 2)
    cheek *= c.smoothstep(10, 45, p[:, 2])
    spots = np.maximum(noise(p + 1.5 * bend, 4.2, 1) * 0.6 + noise(p + bend, 2.1, 2) * 0.5 + noise(p, 1.0, 3) * 0.3, -0.4)
    # Large brown patches along the jaw and on the chin look like dirt, so that skin is more even.
    jaw = c.smoothstep(at["wing"][1] - 8, at["lip_low"] - 6, y)
    return blood * more * (1 - 0.25 * jaw) + 0.10 * cheek * spots, brown * more * (1 - 0.50 * jaw)


def shades(skin, noise) -> xp.ndarray:
    """Faint brown shades with a ragged outline on the cheekbones, the forehead and the nose, as the sun leaves them, from 0 to 1."""
    p, at = skin.p, marks.places(skin)
    ragged = sum(a * noise(p, s, k) for k, (s, a) in enumerate(((13.0, 0.9), (6.0, 0.55), (2.8, 0.40), (1.3, 0.28), (0.6, 0.18))))
    x, y = np.abs(p[:, 0]), p[:, 1]
    eye = 0.5 * (at["inner"] + at["outer"])
    low = 0.40 * float(eye[1]) + 0.60 * float(at["wing"][1])
    where = np.exp(-((((x - float(eye[0]) - 10) / 24) ** 2 + ((y - low) / 14) ** 2) ** 1.2))
    where = np.maximum(where, 0.55 * np.exp(-(((x / 45) ** 2 + ((y - at["brow"] - 28) / 18) ** 2) ** 1.5)))
    return c.smoothstep(0.35, 1.6, ragged) * where * c.smoothstep(10, 45, p[:, 2])
