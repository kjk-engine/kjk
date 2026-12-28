"""Packs simulated frames into the pictures that `explosion_sheets.rs` reads.

`pack.py folder_of_npz crates/game_effects/textures`
"""
import pathlib
import sys

import numpy as np
from PIL import Image

FIRE_PEAK = 24.0  # explosion_volumetric.wesl holds the same number.
LAYERS = [("fireball", "fire"), ("fireball", "smoke"), ("burst", "smoke"), ("puff", "smoke")]


def tiles(frames):
    n, h, w, c = frames.shape
    assert n == 64
    return frames.reshape(8, 8, h, w, c).swapaxes(1, 2).reshape(8 * h, 8 * w, c)


def main():
    source, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    for sheet, kind in LAYERS:
        path = source / f"{sheet}.npz"
        if not path.exists():
            continue
        data = np.load(path)
        smoke = data["smoke"].astype(np.float32)
        colour, alpha = smoke[..., :3], smoke[..., 3:]
        if kind == "fire":
            colour = np.sqrt(np.clip(data["fire"].astype(np.float32) / FIRE_PEAK, 0, 1))
            if sheet == "fireball":
                alpha = data["front"].astype(np.float32)[..., None]
        for name, picture in (("colour", colour), ("alpha", alpha)):
            texels = (np.clip(tiles(picture), 0, 1) * 255 + 0.5).astype(np.uint8)
            image = Image.fromarray(texels if name == "colour" else texels[..., 0])
            file = out / f"{sheet}_{kind}_{name}.jpg"
            image.save(file, quality=92, subsampling=0, optimize=True)
            print(f"{file.name}: {file.stat().st_size / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
