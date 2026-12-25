"""The fine relief of real skin: small grains that lie in rows, with narrow slits between them.

Scans of faces show no net of flat cells. They show grains that are about 0.4 millimetres wide and longer than they are wide. The rows
follow the pull of the skin. On the forehead they lie level, on the cheeks they rise toward the nose, and on the tip of the nose the
grains are round. The relief also has soft unevenness of 1 to 6 millimetres, which breaks up the shine of a cheek.
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
from gpu import row, xp  # noqa: E402

# For each area of `skin_colour.areas`: how many degrees the rows rise toward the middle of the face, how clear the rows are, from 0
# for round grains to 1, and how deep the relief is.
ROWS = {
    "forehead": (0, 0.8, 0.95),
    "between_brows": (60, 0.6, 0.9),
    "temple": (35, 0.9, 1.0),
    "lid": (0, 0.9, 1.0),
    "below_eye": (25, 0.9, 1.05),
    "inner_eye": (50, 0.8, 0.9),
    "nose_bridge": (0, 0.5, 0.75),
    "nose_tip": (0, 0.0, 0.7),
    "nose_wing": (60, 0.4, 0.8),
    "cheek_apple": (40, 0.9, 1.0),
    "cheek": (45, 1.0, 1.0),
    "outer_cheek": (60, 1.0, 1.0),
    "low_cheek": (50, 1.0, 1.05),
    "above_mouth": (85, 0.7, 0.9),
    "beside_mouth": (30, 0.9, 1.05),
    "chin": (15, 0.3, 1.25),
    "jaw": (40, 0.9, 1.05),
}
# Soft unevenness: its size and its height in millimetres.
SWELLS = ((1.5, 0.014), (2.8, 0.022), (5.5, 0.046))


def rows(skin, parts: dict[str, xp.ndarray], noise) -> tuple[xp.ndarray, xp.ndarray, xp.ndarray]:
    """The direction of the rows on the surface, how clear the rows are, and how deep the relief is, for each texel."""
    p = skin.p
    # Two directions that are half a turn apart are the same row, so the angles are mixed at twice their size.
    a, b, deep, total = (xp.full(len(p), x, "f4") for x in (0.12, 0.0, 0.15, 0.15))
    for name, w in parts.items():
        angle, clear, much = ROWS[name]
        angle = 2 * float(np.radians(angle))
        a += w * clear * float(np.cos(angle))
        b += w * clear * float(np.sin(angle))
        deep += w * much
        total += w
    a, b, deep = a / total, b / total, deep / total
    del total, w
    clear = np.minimum(np.hypot(a, b), 1)
    turn = 0.5 * np.arctan2(b, a) + 0.14 * noise(p, 9.0, 1) + 0.05 * noise(p, 3.5, 2)
    del a, b
    n = c.smooth_normals(skin.v, skin.f)
    n = xp.stack([skin.value(n[:, k]) for k in range(3)], 1)
    n /= xp.linalg.norm(n, axis=1, keepdims=True) + 1e-6
    # On the surface, `rise` points up and `mid` points toward the middle of the face.
    rise = row(0, 1, 0) - n[:, 1:2] * n
    rise /= xp.linalg.norm(rise, axis=1, keepdims=True) + 1e-3
    mid = xp.cross(rise, n) * np.where(p[:, 0] > 0, 1, -1)[:, None].astype("f4")
    mid *= -np.sign(mid[:, 0] * p[:, 0] + 1e-9)[:, None]
    return (np.cos(turn)[:, None] * mid + np.sin(turn)[:, None] * rise).astype("f4"), clear, deep


def grains(skin, way: xp.ndarray, clear: xp.ndarray, noise) -> tuple[xp.ndarray, xp.ndarray]:
    """The height of the grains, about 1 from the slits to the tops, and how much each texel lies in a slit, from 0 to 1."""
    p = skin.p
    # The random numbers repeat every 48 steps. This bend keeps the repeats from showing.
    p = p + 0.5 * xp.stack([noise(p, 7.0, k) for k in range(3)], 1)

    def drawn(size: float, reach: float, k: int, count: int = 9) -> xp.ndarray:
        """Random numbers that are averaged along the rows, so that round spots become long ones."""
        out = xp.zeros(len(p), "f4")
        for t in np.linspace(-1, 1, count):
            out += float(np.cos(t * 1.45) ** 2) * noise(p + way * float(t * reach), size, k)
        return out / out.std()

    def mixed(size: float, reach: float, k: int) -> xp.ndarray:
        plain = noise(p, size * 1.25, k + 1)
        return clear * drawn(size, reach, k) + np.sqrt(1 - clear**2) * plain / plain.std()

    g = 0.85 * mixed(0.30, 0.65, 2) + 0.52 * mixed(0.62, 1.1, 4)
    # The tops are flat and the slits are narrow.
    height = -np.log1p(np.exp(-1.7 * g)) / 1.7
    return height - height.mean(), 1 / (1 + np.exp((g + 1.15) / 0.28))


def swells(p: xp.ndarray, noise) -> xp.ndarray:
    """The soft unevenness between the size of a grain and the size of a cheek, in millimetres."""
    return sum(high * noise(p, size, k + 1) for k, (size, high) in enumerate(SWELLS))
