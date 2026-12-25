"""The close-up of the props' cloth, and the entry that lets the area's wind
move it (`crates/game/src/surface_built.rs`, `cloth_wind.rs`)."""
import os
import struct
import zlib

import numpy as np

SIDE, THREADS, TILE_M = 256, 32, 0.16
ENTRY = """# The cloth of the living Refugee Landing Pad: its weave seen from near, and the
# wind that moves it. `tools/living/props/build.py` writes this file.
[[built]]
name = "life cloth"
textures = ["life_cloth"]
fade_m = [1.2, 3.5]

[built.wind]
strength = 1.0

[built.paint]
picture = "cloth/weave.png"
pbr = "cloth/weave_pbr.png"
tile_m = {tile}
colour = 0.6
own_colour = 0.0
relief = 0.7
roughness = 1.0
vary = true
"""


def weave():
    """Threads that go over and under each other: height, normal and shade."""
    y, x = np.mgrid[0:SIDE, 0:SIDE] / SIDE * THREADS
    pick = np.random.default_rng(3)
    # Each thread has its own thickness, and it repeats at the picture's edge.
    thick = pick.uniform(0.80, 1.0, (2, THREADS))
    over = (np.floor(x) + np.floor(y)) % 2

    def thread(across, along, own):
        hump = np.sqrt(np.clip(1 - ((across % 1 - 0.5) * 2 / own) ** 2, 0, 1))
        return hump * (0.55 + 0.45 * np.cos((along % 1 - 0.5) * np.pi))

    warp = thread(x, y, thick[0][np.floor(x).astype(int) % THREADS])
    weft = thread(y, x, thick[1][np.floor(y).astype(int) % THREADS])
    height = np.where(over > 0, np.maximum(warp, 0.45 * weft), np.maximum(weft, 0.45 * warp))
    slope = [(np.roll(height, -1, a) - np.roll(height, 1, a)) * 1.4 for a in (1, 0)]
    length = np.sqrt(slope[0] ** 2 + slope[1] ** 2 + 1)
    return height, -slope[0] / length, -slope[1] / length


def write_png(path, picture):
    """Writes rows of four numbers from 0 to 1, from the top. Blender's Python
    has no picture library, and its own writer changes colours under alpha."""
    rows, columns = picture.shape[:2]
    whole = (np.clip(picture, 0, 1) * 255).round().astype(np.uint8).reshape(rows, -1)
    data = np.concatenate([np.zeros((rows, 1), np.uint8), whole], 1).tobytes()
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        for kind, held in ((b"IHDR", struct.pack(">IIBBBBB", columns, rows, 8, 6, 0, 0, 0)), (b"IDAT", zlib.compress(data, 9)), (b"IEND", b"")):
            out.write(struct.pack(">I", len(held)) + kind + held + struct.pack(">I", zlib.crc32(kind + held)))


def write(folder):
    """`folder` is the mod's `surface` folder."""
    os.makedirs(os.path.join(folder, "cloth"), exist_ok=True)
    height, nx, ny = weave()
    grey = 0.38 + 0.24 * height
    colour = np.dstack([grey, grey, grey, height])
    # The rows of a picture run down, and the normal's Y points up.
    numbers = np.dstack([nx / 2 + 0.5, -ny / 2 + 0.5, 0.80 + 0.12 * (1 - height), 0.55 + 0.45 * height])
    for name, seen in (("weave.png", colour), ("weave_pbr.png", numbers)):
        write_png(os.path.join(folder, "cloth", name), seen)
    with open(os.path.join(folder, "301nar.materials.toml"), "w") as out:
        out.write(ENTRY.format(tile=TILE_M))
