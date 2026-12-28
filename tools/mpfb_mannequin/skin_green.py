"""The green of the body's normal map, turned to the direction that the engine reads.

The engine wants green to point up the picture (`docs/TEXTURE-MAPS.md`). The painted skin (`*_normal_4k.png`) has it so.
The working maps `*_normal_dx_rgba_4k.png` do not. The bakers of the back, of the buttocks and of the knees write green
down the picture there, and `bake_torso_anatomy.py` turns the painted skin round before it adds the relief of the chest
and the belly. Only that relief points up.

`turned` gives the finished map: all green turned round, but not the relief of the chest and the belly.
"""

from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

import bake_torso_anatomy as torso

Image.MAX_IMAGE_PIXELS = None


def green(path):
    """The green of a normal map, from -1 to 1."""
    return np.asarray(Image.open(path).convert("RGB"))[..., 1].astype(np.float32) / 127.5 - 1


def torso_share(gender, size, data):
    """How much of each texel is the relief of the chest and the belly (0 to 1), as `bake_torso_anatomy.main` mixes it."""
    bind, uv = np.load(data / f"{gender}_torso_v3_bind.npz"), np.load(data.parents[1] / "mhr_v122/lod1.npz")
    box = (0.11, 0.39, 0.46, 0.86) if gender == "female" else (0.12, 0.38, 0.52, 0.90)
    x0, x1, y0, y1 = (int(b * size) for b in box)
    places = [bind["bind1_v"].astype(np.float64), bind["bind1_n"].astype(np.float64), bind["faces1"].astype(np.int32)]
    maps = [uv["texcoords"].astype(np.float64), uv["texcoord_faces"].astype(np.int32)]
    tri, at, _ = torso.rasterize_torso_uv_box(*places, *maps, size, x0, x1, y0, y1)
    x, y, z = np.abs(at[..., 0]), at[..., 1], at[..., 2]
    low, high, side, front = (
        ((0.955, 0.982), (1.398, 1.430), (0.125, 0.168), (0.010, 0.042))
        if gender == "female"
        else ((0.940, 0.972), (1.370, 1.408), (0.148, 0.192), (0.018, 0.055))
    )
    step = torso.smoothstep
    share = step(*low, y) * (1 - step(*high, y)) * (1 - step(*side, x)) * step(*front, z)
    out = np.zeros((size, size), np.float32)
    out[y0:y1, x0:x1] = np.where(tri >= 0, share, 0)
    return out


def turned(gender, finished: Path):
    """The map `finished` (`*_normal_dx_rgba_4k.png`) as RGBA with green up the picture."""
    skins = Path(finished).resolve().parents[1]
    out = np.asarray(Image.open(finished).convert("RGBA")).copy()
    share = torso_share(gender, len(out), skins.parent)
    painted = -green(skins / f"{gender}_v2" / f"{gender}_normal_4k.png")
    pores = 0.65 * (painted - gaussian_filter(painted, 3.5))
    # What `bake_torso_anatomy.py` wrote, without the painted skin and its pores.
    relief = green(skins / f"{gender}_v3" / f"{gender}_normal_dx_rgba_4k.png") - (1 - share) * painted - share * pores
    relief[share <= 1e-4] = 0
    was = out[..., 1].astype(np.float32) / 127.5 - 1
    now = np.where(share > 1e-4, 2 * relief - was, -was)
    out[..., 1] = np.clip(np.rint((now + 1) * 127.5), 0, 255)
    return Image.fromarray(out)
