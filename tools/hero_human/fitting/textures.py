"""Compiles the pictures of a garment into the game's textures."""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np
from PIL import Image

import core as c

if str(c.HERE.parent) not in sys.path:
    sys.path.append(str(c.HERE.parent))
import stage  # noqa: E402  (tools/hero_human/stage.py: the texture cache and the layout of the roughness picture)

LARGEST = 2048


def picture(x, mode: str, size=None) -> Image.Image | None:
    """A map of a material as a picture. Maps are paths or pictures."""
    if x is None:
        return None
    img = Image.open(x) if isinstance(x, (str, Path)) else x
    img = img.convert(mode)
    if max(img.size) > LARGEST:
        k = LARGEST / max(img.size)
        img = img.resize((round(img.width * k), round(img.height * k)), Image.LANCZOS)
    return img.resize(size, Image.BICUBIC) if size and img.size != size else img


def power_of_two(img: Image.Image) -> Image.Image:
    size = tuple(max(4, 2 ** round(np.log2(s))) for s in img.size)
    return img if size == img.size else img.resize(size, Image.LANCZOS)


def compile_material(m: c.Material, name: str, folder: Path, rough: float | None = None) -> None:
    """Writes `name`.tpc, `name`_n.tpc and `name`_rm.tpc."""
    color = picture(m.color, "RGBA") or Image.new("RGBA", (16, 16), (255, 255, 255, 255))
    a = np.asarray(power_of_two(color)).astype(np.float32) / 255
    a = a * [*np.asarray(m.tint, np.float32)[:3], 1.0]
    solid = not m.see_through or a[..., 3].min() > 0.98
    # The colour below clear places would bleed into the edges, so those places take the middle colour.
    if a[..., 3].min() < 0.5 and solid:
        on = a[..., 3] > 0.5
        a[~on, :3] = a[on, :3].mean(0) if on.any() else 0.5
    color = Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")
    stage.compile_texture(color, folder / f"{name}.tpc", "dxt1" if solid else "dxt5")
    n = picture(m.normal, "RGB")
    if n is None:
        n = Image.new("RGB", (16, 16), (128, 128, 255))
    n = np.asarray(power_of_two(n)).copy()
    if m.normal_up:
        n[..., 1] = 255 - n[..., 1]
    stage.compile_texture(Image.fromarray(n, "RGB"), folder / f"{name}_n.tpc", "dxt5", normal=True)
    size = color.size
    r = picture(m.rough, "L", size)
    r = np.full(size[::-1], m.roughness if rough is None else rough, np.float32) if r is None else np.asarray(r).astype(np.float32) / 255 * m.roughness
    ao = picture(m.ao, "L", size)
    ao = np.full(size[::-1], 0.94, np.float32) if ao is None else np.asarray(ao).astype(np.float32) / 255
    stage.compile_texture(stage.rm_picture(np.clip(r, 0.05, 1), 0.0, ao, 0.0), folder / f"{name}_rm.tpc", "dxt5")
