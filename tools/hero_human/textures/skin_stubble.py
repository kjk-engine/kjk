"""Draws the stubble of a man, hair by hair: `python skin_stubble.py <folder of the plain skin>`.

The hairs are 1 to 2 millimetres long and stand about a millimetre apart, as in a real beard of a few days. They are dense on the
upper lip, the chin and the jaw, and sparse on the cheeks. They point down and a little to the back.
The result is the mask `layers/stubble.png`. The mask that was there before says where a beard can grow, and stays in `first`.
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import gpu  # noqa: E402
import skin_marks as marks  # noqa: E402
import skin_structure as st  # noqa: E402
from gpu import down, half, nearest, up, xp  # noqa: E402

GAP = 0.80  # millimetres between two hairs where the beard is dense
LONG, WIDE = (0.9, 2.1), (0.050, 0.085)  # length and half the width of a hair in millimetres


def growth(skin, noise, region: xp.ndarray, ny: xp.ndarray) -> xp.ndarray:
    """How dense the beard is at each texel, from 0 to 1."""
    p, at = skin.p, marks.places(skin)
    x, y = np.abs(p[:, 0]), p[:, 1]
    mouth, top, low = at["mouth"][0], at["lip_top"], at["lip_low"]
    front = c.smoothstep(at["mouth"][2] - 40, at["mouth"][2] - 14, p[:, 2])
    lip = c.smoothstep(mouth + 9, mouth + 1, x) * c.smoothstep(top - 7, top + 1, y) * front
    beside = np.exp(-(((x - mouth - 5) / 5) ** 2)) * c.smoothstep(top + 4, top - 4, y) * front
    chin = c.smoothstep(mouth + 8, mouth - 6, x) * c.smoothstep(low - 5, low - 11, y) * front
    jaw = np.exp(-(((ny + 0.18) / 0.34) ** 2)) * c.smoothstep(top, low, y)
    much = np.maximum(np.maximum(np.maximum(0.95 * lip, 0.80 * beside), np.maximum(chin, 0.95 * jaw)), 0.30)
    # The skin just below the lower lip has hair only in the middle.
    much *= 1 - 0.85 * np.exp(-(((x - 11) / 6.5) ** 2) - ((y - low + 5) / 4.5) ** 2) * front
    neck = c.smoothstep(low - 62, low - 38, y)
    return np.clip(region * much * neck * (1 + 0.16 * noise(p, 7.0, 1) + 0.10 * noise(p, 3.0, 2)), 0, 1.1).astype("f4")


def draw(skin, noise, region: xp.ndarray, seed: int = 5) -> xp.ndarray:
    rng = np.random.default_rng(seed)
    n = c.smooth_normals(skin.v, skin.f)
    normal = xp.stack([skin.value(n[:, k]) for k in range(3)], 1)
    much = growth(skin, noise, region, normal[:, 1])
    on = xp.nonzero(much > 0.01)[0]
    sample = on[up(rng.choice(len(on), min(400_000, len(on)), replace=False), "i4")]
    # Only the part of the head where a beard grows gets hairs.
    area, skin.area = skin.area, np.where(np.isin(np.arange(len(skin.area)), down(xp.unique(skin.k[on]))), skin.area, 0.0)
    roots = st.spread(skin, lambda q: np.full(len(q), GAP, np.float32), rng)
    skin.area = area
    d, i = nearest(skin.p[sample], roots, 1)
    here = sample[i[:, 0]]
    stays = (d[:, 0] < 0.6) & (up(rng.random(len(roots))) < much[here])
    roots, here = roots[stays], here[stays]
    count = len(roots)
    # The hairs lie flat on the skin, in the direction in which they grow.
    side = np.sign(roots[:, 0])
    # They point down on the face, and from the chin to the throat below the jaw.
    way = xp.stack([0.25 * side, -1 + 0 * side, -0.6 + 0 * side], 1) + up(rng.normal(0, 0.16, (count, 3))) + 0.25 * xp.stack([noise(roots, 9.0, k) for k in range(3)], 1)
    way -= normal[here] * (way * normal[here]).sum(1)[:, None]
    way /= np.linalg.norm(way, axis=1, keepdims=True)
    long = up(rng.uniform(*LONG, count)) * np.clip(0.55 + 0.55 * much[here], 0.5, 1.1)
    wide, strong = up(rng.uniform(*WIDE, count)), up(rng.uniform(0.55, 1.0, count))
    middle = roots + way * long[:, None] * 0.5
    hair = xp.zeros(len(skin.p), "f4")
    for s in range(0, len(on), 1_500_000):
        k = on[s : s + 1_500_000]
        d, i = nearest(middle, skin.p[k], 8, 1.6)
        i = np.minimum(i, count - 1)
        v = skin.p[k][:, None] - roots[i]
        t = (v * way[i]).sum(2) / long[i]
        off = np.linalg.norm(v - way[i] * (t * long[i])[..., None], axis=2)
        # A texel is wider than a hair, so a hair covers only a part of it.
        part = np.exp(-((off / (0.045 + wide[i] * (1 - 0.6 * np.clip(t, 0, 1)))) ** 2)) * c.smoothstep(-0.04, 0.05, t) * c.smoothstep(1.03, 0.85, t) * strong[i] * np.isfinite(d)
        hair[k] = part.max(1)
    print(f"{len(roots)} hairs", flush=True)
    return np.clip(0.20 * much + hair, 0, 1)


def main() -> None:
    folder = Path(sys.argv[1]).resolve()
    first, now = folder / "first/stubble.png", folder / "layers/stubble.png"
    if not first.is_file():
        first.write_bytes(now.read_bytes())
    skin = st.Skin("male")
    old = np.asarray(Image.open(first).convert("L")).astype(np.float32) / 255
    region = np.clip(cv2.GaussianBlur(old, (0, 0), 14 * old.shape[0] / 2048) / 0.20, 0, 1)
    region = up(cv2.resize(region, (st.SIZE, st.SIZE), interpolation=cv2.INTER_LINEAR)).ravel()[skin.at]
    region = region * (1 - st.w_full(skin.lips()[0]))
    gpu.save(now, half(skin.picture(draw(skin, st.Noise(5), region))) * 255)
    gpu.finish()


if __name__ == "__main__":
    main()
