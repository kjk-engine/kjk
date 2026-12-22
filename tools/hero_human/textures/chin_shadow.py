"""Takes a baked shadow out from under the chin of a finished skin: `python chin_shadow.py <folder of the skin> <female|male> [--from 0.72] [--to 0.5]`.

Photographs of dark skin often have a black shadow below the jaw, which no light in the engine can brighten again. Where the
soft colour below the jaw is much darker than the colour around it, this puts the colour from around it in its place and lays
the fine grain of the neck on top. The first picture stays beside the new one as `face_color_before_chin.png`.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402

SIZE, SMALL = 4096, 1024
LIGHT = np.float32([0.3, 0.59, 0.11])


def below_jaw(gender: str) -> np.ndarray:
    """How much each texel belongs to the underside of the jaw and the front of the neck, at the small size."""
    g = c.gnm()
    v = np.load(c.HERO / f"base_{gender}.npz")["placed"]
    skin = np.nonzero(g.group("skin_exterior")[g.quads].all(1))[0]
    q, uv = g.quads[skin], g.quad_uvs[skin]
    f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
    n = c.smooth_normals(v, f)
    chin = v[g.group("lower_lip"), 1].min() - 0.012
    down = c.smoothstep(0.05, 0.45, -n[:, 1])
    low = 1 - c.smoothstep(chin - 0.030, chin + 0.004, v[:, 1])
    side = 1 - c.smoothstep(0.075, 0.105, np.abs(v[:, 0]))
    # The jaw's underside rises toward the ears, and the front of the neck starts below it.
    under = down * (1 - c.smoothstep(chin + 0.020, chin + 0.045, v[:, 1])) * (1 - c.smoothstep(chin - 0.002, chin + 0.006, v[:, 1]) * (np.abs(v[:, 0]) < 0.030))
    amount = np.maximum(under, low) * side
    out = np.zeros((SMALL, SMALL), np.float32)
    for poly, a in zip(np.int32(np.rint((uv * [SMALL, -SMALL] + [-0.5, SMALL - 0.5]) * 16)), amount[q].mean(1)):
        cv2.fillConvexPoly(out, poly, float(a), shift=4)
    return cv2.GaussianBlur(out, (0, 0), 5)


def filled(a: np.ndarray, keep: np.ndarray) -> np.ndarray:
    """The picture with its empty parts filled softly from around them. `keep` is 1 where the picture counts."""
    out, weight = a * keep[..., None], keep
    levels = [(out, weight)]
    while levels[-1][1].shape[0] > 4:
        p, w = levels[-1]
        half = (w.shape[1] // 2, w.shape[0] // 2)
        levels.append((cv2.resize(p, half, interpolation=cv2.INTER_AREA), cv2.resize(w, half, interpolation=cv2.INTER_AREA)))
    whole = levels[-1][0] / np.maximum(levels[-1][1], 1e-6)[..., None]
    for p, w in reversed(levels[:-1]):
        up = cv2.GaussianBlur(cv2.resize(whole, w.shape[::-1], interpolation=cv2.INTER_LINEAR), (0, 0), 1)
        share = np.clip(w * 1.5, 0, 1)[..., None]
        whole = p / np.maximum(w, 1e-6)[..., None] * share + up * (1 - share)
    return whole


def without_shadow(a: np.ndarray, normal: np.ndarray, gender: str, start: float = 0.72, end: float = 0.5) -> np.ndarray:
    """The colour picture without the shadow. `normal` only helps to find a clean part of the neck."""
    from neck_band import Grain, places

    region = below_jaw(gender)
    small = cv2.GaussianBlur(cv2.resize(a, (SMALL, SMALL), interpolation=cv2.INTER_AREA), (0, 0), 6)
    # The colour of the neck's front and sides is what the skin below the jaw should have.
    light = small @ LIGHT
    height, _ = places(gender)
    neck = np.median((a @ LIGHT)[(height > 36) & (height < 52)])
    dark = 1 - c.smoothstep(end, start, light / neck)
    dark = np.clip(cv2.GaussianBlur((dark * region).astype(np.float32), (0, 0), 4) * 1.15, 0, 1)
    dim = (1 - c.smoothstep(start, 0.98, light / neck)) * region
    soft = filled(small, np.clip(1 - 2.5 * cv2.dilate(dim.astype(np.float32), np.ones((15, 15), np.uint8)), 0, 1).astype(np.float32))
    # Skin that is only a little dark keeps its detail and gets lighter.
    lift = np.clip(soft / np.maximum(small, 4), 1, 2.6)
    lift = 1 + (cv2.GaussianBlur(lift.astype(np.float32), (0, 0), 4) - 1) * cv2.GaussianBlur(region, (0, 0), 6)[..., None]
    up = lambda x: cv2.resize(x, (SIZE, SIZE), interpolation=cv2.INTER_CUBIC)  # noqa: E731
    # The grain comes in small pieces from a clean part of the neck. Here the pieces have to cover the jaw as well.
    everywhere = height.copy()
    grain = Grain(everywhere, normal[..., 0])
    grain.top, grain.low = 0, SIZE
    fine = grain.detail(a, 8)
    w = np.clip(up(dark), 0, 1)[..., None]
    new = a * up(lift) * (1 - w) + (up(soft) + fine) * w
    print(f"{float((dark > 0.5).mean()):.2%} of the picture was a shadow, neck brightness {neck:.0f}")
    return new


def clean(folder: Path, gender: str, start: float, end: float) -> None:
    f, first = folder / "face_color.png", folder / "face_color_before_chin.png"
    if not first.is_file():
        first.write_bytes(f.read_bytes())
    normal = np.asarray(Image.open(folder / "face_normal.png")).astype(np.float32)
    normal = normal / (257.0 if normal.max() > 255 else 1.0)
    new = without_shadow(np.asarray(Image.open(first).convert("RGB")).astype(np.float32), normal, gender, start, end)
    f.unlink()
    Image.fromarray(np.clip(new + 0.5, 0, 255).astype(np.uint8)).save(f, compress_level=4)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder", type=Path)
    p.add_argument("gender", choices=c.GENDERS)
    p.add_argument("--from", dest="start", type=float, default=0.72, help="below this share of the neck's brightness the skin starts to change")
    p.add_argument("--to", dest="end", type=float, default=0.5, help="below this share it is new altogether")
    a = p.parse_args()
    clean(a.folder.resolve(), a.gender, a.start, a.end)
