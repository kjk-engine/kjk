"""Tests that the light falls on the right side of every relief: the game has to read the normal maps in the way in which maps.py means them.

    python relief_test.py

Four flat squares with one round bump each go through `maps.make` and `to_game.textures`. The squares lie differently in the texture: upright, a
quarter turned, upside down and mirrored. The test then reads the game file with the rules of the shader and compares the directions with the
real slopes of the bump. A file whose green is turned round fails, also when only one square would look wrong.

The rules of the game stand in `compute_shading_normal` (odyssey_material_maps.wesl) and at the top of crates/asset_odyssey/src/texture.rs. The
first row of a .tpc is the bottom row of the picture and has v = 0. Red goes along growing u and green along growing v, so green points up the picture.
"""
from __future__ import annotations

import io
import os
import struct
import sys
import tempfile
from pathlib import Path

import numpy as np

SIDE, HIGH, WIDE = 0.10, 0.006, 0.018               # the side of a square, and the height and the radius of its bump, in metres
#         how the axes u and v of the texture lie on the square, in the axes right and up of the square
SQUARES = {"upright": ((1, 0), (0, 1)), "a quarter turned": ((0, 1), (-1, 0)), "upside down": ((-1, 0), (0, -1)), "mirrored": ((-1, 0), (0, 1))}
CORNERS = np.array([[-1, -1], [1, -1], [1, 1], [-1, 1]]) / 2


def tile(k: int) -> np.ndarray:
    """The middle of a square in the texture."""
    return np.array([0.25 + 0.5 * (k % 2), 0.25 + 0.5 * (k // 2)])


def garment(folder: Path) -> None:
    """Writes the four squares as a garment. They hang beside each other and face the front."""
    v, uv, f = [], [], []
    for k, (u_way, v_way) in enumerate(SQUARES.values()):
        f += [[4 * k, 4 * k + 1, 4 * k + 2], [4 * k, 4 * k + 2, 4 * k + 3]]
        v += [[0.2 * k + SIDE * x, SIDE * y, 0] for x, y in CORNERS]
        uv += [tile(k) + 0.4 * np.array([np.dot(c, u_way), np.dot(c, v_way)]) for c in CORNERS]
    level = {f"{a}{i}": x for i in range(3) for a, x in (("k", np.arange(16)), ("f", np.array(f)), ("uv", np.array(uv, "f4")))}
    folder.mkdir(parents=True)
    np.savez(folder / "light.npz", v=np.array(v, "f4"), n=np.tile(np.array([0, 0, 1], "f4"), (16, 1)), point_part=np.full(16, -1), names=np.array([], str), material=np.array([], str), **level)


def slopes(x, y):
    """The direction of the surface at places on a square, in metres to the right of its middle and above it."""
    h = HIGH * np.exp(-(x * x + y * y) / WIDE**2)
    n = np.stack([2 * x / WIDE**2 * h, 2 * y / WIDE**2 * h, np.ones_like(h)], -1)
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


def stored(path: Path) -> np.ndarray:
    """Red and green of the largest picture in a .tpc of the format bc5, from -1 to 1, with the rows in the order of the file."""
    from PIL import Image

    b = path.read_bytes()
    w, h = struct.unpack("<HH", b[8:12])
    size = w * h
    head = struct.pack("<4s7I44x8I5I", b"DDS ", 124, 0x81007, h, w, size, 0, 1, 32, 4, int.from_bytes(b"DX10", "little"), 0, 0, 0, 0, 0, 0x1000, 0, 0, 0, 0)
    a = np.asarray(Image.open(io.BytesIO(head + struct.pack("<5I", 83, 3, 0, 1, 0) + b[128 : 128 + size])).convert("RGB"))
    return a[..., :2] / 127.5 - 1


def look_at(a: np.ndarray) -> dict:
    """For each square the mean angle in degrees between what the game sees and the real surface, and the mean green on the half of the bump
    that lies higher in the picture."""
    out, size = {}, len(a)
    row, col = np.mgrid[0:size, 0:size]
    at = np.stack([(col + 0.5) / size, (row + 0.5) / size], -1)            # u and v of each dot: row 0 has v = 0
    for k, (name, ways) in enumerate(SQUARES.items()):
        ways = np.array(ways, float)
        d = (at - tile(k)) / 0.4
        on = (np.abs(d) < 0.45).all(-1)
        place = SIDE * d[on] @ ways                                        # u and v back to right and up
        want = slopes(place[:, 0], place[:, 1])
        x, y = a[on].T
        seen = np.c_[x[:, None] * ways[0] + y[:, None] * ways[1], np.sqrt(np.clip(1 - x * x - y * y, 0, 1))]
        bump = np.hypot(*place.T) < 1.5 * WIDE
        out[name] = np.degrees(np.arccos(np.clip((seen * want).sum(1), -1, 1)))[bump].mean(), y[bump & (d[on][:, 1] > 0.05)].mean() * 127.5 + 127.5
    return out


def main() -> int:
    with tempfile.TemporaryDirectory() as t:
        os.environ["EQUIPMENT_BUILD"] = str(Path(t) / "build")
        import torch

        import maps
        import overpaint
        import to_game
        from canvas import DEV, Dots, T
        from common import BUILD

        assert BUILD.is_relative_to(t), "the test has to write into its own folder"

        class Plain(Dots):
            """The canvas without its paint. Only the relief is there."""

            def __init__(self, name, level, size):
                super().__init__(name, level, size)
                self.o, one = None, torch.ones(self.n, device=DEV)
                self.base, self.glow = 0.5 * one[:, None].expand(-1, 3), 0 * one[:, None].expand(-1, 3)
                self.line, self.gap, self.rough, self.metal, self.near, self.shade, self.family = 0 * one, one, 0.5 * one, 0 * one, one, one, 0 * one

            def wanted(self):
                p = self.pos.cpu().numpy()
                return T(slopes(p[:, 0] - 0.2 * np.round(p[:, 0] / 0.2), p[:, 1]))

            def normals(self):
                return self.turned(self.wanted())

        garment(Path(t) / "build/bump_m")
        look = {"name": "k1_01", "materials": {}}
        maps.Canvas, maps.paint, maps.look_of, maps.SIZES = Plain, lambda *a: None, lambda *a: look, {0: (512, 256), 1: (256, 128), 2: (128, 0)}
        overpaint.painted, overpaint.lay_on = lambda *a: False, lambda *a: None
        maps.make("bump_m", "k1_01")
        mod, n = Path(t) / "mod", to_game.names({"name": "bump", "side": "m"})
        (mod / "override").mkdir(parents=True)
        to_game.textures("bump_m", [look], n, mod)
        bad = 0
        for level in (0, 1):
            a = stored(mod / "override" / f"{n.picture('k1_01', level)}_n.tpc")
            other = look_at(a * (1, -1))
            for name, (off, green) in look_at(a).items():
                assert max(off, other[name][0]) > 8, "the bump is too flat for this test"
                wrong = off > 3 or green < 134
                bad += wrong
                print(f"  level {level}, {name}: {off:.1f} degrees off, green {green:.0f} on the upper half of the bump{'  WRONG' if wrong else ''}")
    print("The game would light the relief from the wrong side." if bad else "The game reads the relief as maps.py means it.")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
