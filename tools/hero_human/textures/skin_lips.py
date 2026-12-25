"""The colour, the creases and the shine of the lips, drawn in millimetres on the surface of the head.

Lips are not a red shape on the skin. Their colour is strongest where the two lips meet. It gets weaker toward the border, fades
into the skin over a millimetre or two, and is almost gone in the corners of the mouth. Their creases branch and break off.
Around the lips the skin forms a low ridge that catches the light. `skin_structure.py` uses all of this.
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
from gpu import nearest, up, xp  # noqa: E402

TEXEL = 0.13  # millimetres of one texel at the mouth
# The long cells between the creases: width in mm, height in mm, strength.
CELLS = ((1.25, 5.0, 1.0), (0.62, 2.4, 0.6))


def net(x: xp.ndarray, y: xp.ndarray, wide: float, high: float, rng) -> tuple[xp.ndarray, xp.ndarray]:
    """Long cells side by side: how close each place is to the border between two cells (1 on it), and a random number for each cell."""
    q = xp.stack([x / wide, y / high], 1).astype("f4")
    low, high_ = np.floor(q.min(0).get()) - 2, np.ceil(q.max(0).get()) + 2
    nx, ny = (high_ - low).astype(int)
    grid = np.stack(np.meshgrid(np.arange(nx), np.arange(ny), indexing="ij"), -1).reshape(-1, 2) + low
    points = grid + rng.uniform(-0.48, 0.48, grid.shape)
    d, i = nearest(points, q, 2)
    return np.exp(-(((d[:, 1] - d[:, 0]) / 0.15) ** 2)), up(rng.normal(size=len(points)))[i[:, 0]]


def lips(skin, noise, seed: int, age: float = 0.0) -> dict:
    """For each texel: `tint` is how much of the lips' own colour it has, `stick` how much lipstick, and `full` whether it is lip at all.

    `tone` makes the colour uneven, `crease` marks the creases, `line` the place where the lips meet, `corner` the moist corners, and `height` is in millimetres.
    Old lips are paler, and their creases are deeper.
    """
    rng = np.random.default_rng(seed + 100)
    g, p = skin.g, skin.p
    upper = skin.value(g.group("upper_lip"))
    much = skin.value(g.group("upper_lip") | g.group("lower_lip"))
    part, along = skin.lips()
    across, up = along.T
    border = p[np.abs(much - 0.76) < 0.12]
    names = ("tint", "stick", "full", "tone", "crease", "line", "height", "wet", "corner")
    out = {n: xp.zeros(len(p), "f4") for n in names}
    d = nearest(border[:: max(1, len(border) // 60_000)], p, 1, 6.0)[0][:, 0]
    m = np.isfinite(d) | (part > 0.5)
    x, d, a, r = p[m], np.where(np.isfinite(d[m]), d[m], 6.0), across[m], np.sinh(up[m]) * skin.far * TEXEL / 1.64
    inside = np.where(much[m] > 0.76, d, -d)
    top = c.smoothstep(0.3, 0.7, upper[m]) if (upper[m] > 0.5).any() else xp.zeros(len(x), "f4")
    # Outside of the lips, the nearest lip decides.
    above = skin.at[m] // 4096 < skin.lip_line
    top = np.where(much[m] > 0.76, top, above).astype(np.float32)

    # From the corner of the mouth inward, in millimetres. The lips' colour does not reach the corners.
    inward = (skin.far - np.abs(skin.at[m] % 4096 - skin.lip_middle)) * TEXEL
    corner = c.smoothstep(-5.0, 2.0, inward + 0.4 * noise(x, 2.0, 1))
    # The border is crisp below the nose and soft toward the sides and on the lower lip.
    middle = c.smoothstep(4.0, 16.0, inward)
    wide = top * (1.9 - 0.8 * middle) + (1 - top) * (2.4 - 0.8 * middle)
    uneven = 0.22 * noise(x, 3.0, 0) + 0.10 * noise(x, 1.0, 2)
    # Toward the corners the coloured part tapers to a point on the line between the lips.
    taper = 8.6 * np.clip((inward + 6.0) / 8.5, 0, 3) ** 0.6 - r
    b = -0.7 * np.logaddexp(-inside / 0.7, -taper / 0.7) + uneven
    rim = c.smoothstep(-0.55, 0.95, b / wide)
    core = c.smoothstep(0.0, 5.0, b)
    tint = (0.66 * rim + 0.26 * core) * (0.30 + 0.70 * corner)
    # A trace of red lies in the skin around the lips.
    tint = np.maximum(tint, 0.10 * np.exp(-np.maximum(-inside, 0) / 1.6) * (0.4 + 0.6 * corner))
    out["tint"][m] = tint * (1 - 0.22 * age)
    out["stick"][m] = c.smoothstep(-0.45, 0.75, (b - 0.4 * uneven) / (0.8 * wide)) * (0.40 + 0.60 * corner)
    full = c.smoothstep(-0.2, 0.9, inside)
    out["full"][m] = full

    # The creases are the borders of long cells. They wander, meet each other, and fade before they reach the border of the lips.
    bent = a + 0.35 * noise(x, 4.0, 3) + 0.10 * noise(x, 1.2, 4)
    away = r * np.where(above, -1, 1) + 0.4 * noise(x, 2.0, 5)
    crease, tone = xp.zeros(len(x), "f4"), xp.zeros(len(x), "f4")
    for k, (w, h, amount) in enumerate(CELLS):
        near, own = net(bent, away, w, h, rng)
        crease += amount * near * np.clip(0.55 + 0.75 * noise(x, 2.2 / (k + 1), k + 1), 0, 1.5)
        tone += amount * 0.014 * own * (1 - near)
    calm = c.smoothstep(0.0, 5.0, inward) * c.smoothstep(0.1, 2.6, inside) * c.smoothstep(0.2, 1.6, r)
    out["crease"][m] = np.clip(crease, 0, 1.4) * calm * (1 + 0.6 * age)
    # The blood shows through in soft patches, and dry places are paler.
    out["tone"][m] = full * (tone * calm + 0.016 * noise(x, 3.2, 4) + 0.011 * noise(x, 1.2, 5) + 0.008 * noise(x, 0.5, 0))
    out["line"][m] = (0.62 * np.exp(-r / 0.9) + 0.38 * np.exp(-r / 2.6)) * full
    out["wet"][m] = np.exp(-r / 2.2) * full
    # Where the lips meet in the corners, the skin is moist, red and dark. A smile pulls this place open.
    out["corner"][m] = np.exp(-((r / 1.7) ** 2)) * c.smoothstep(-3.5, 0.0, inward) * (1 - c.smoothstep(4.0, 12.0, inward))

    swell = 0.016 * noise(x, 2.4, 1) + 0.009 * noise(x, 1.1, 2) + 0.004 * noise(x, 0.5, 3)
    roll = np.exp(-(((inside + 0.75) / 0.60) ** 2)) * (0.30 + 0.70 * top) * c.smoothstep(2.0, 10.0, inward) * (1 + 0.35 * noise(x, 3.0, 5))
    out["height"][m] = full * (swell - 0.012 * out["crease"][m]) + 0.045 * roll
    out["roll"] = xp.zeros(len(p), "f4")
    out["roll"][m] = roll
    return out
