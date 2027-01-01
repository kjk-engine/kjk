"""Pictures of the bare form of a garment, without paint and without the graphics card. They show dents, knobs and hard edges best.

    python clay.py <garment> <out.jpg> x y z width yaw,pitch [yaw,pitch ...] [--frame "kneel 0.0000"] [--level 0]

`x y z` is the middle of the picture in metres and `width` its width. Each pair is a camera: 0,0 looks from the front, -90,0 from the
character's right side and 180,0 from behind. Each part has a colour of its own. Without `--frame` the fine parts are drawn in the base
pose. With it, the light mesh of `--level` is drawn in that frame of the test clips (`clips.py`). There, faults look worse than in the game,
because the game smooths them with a normal map. The chest of the woman:

    python clay.py i_f chest.jpg 0.02 1.22 0.05 0.42 -50,0 -90,0 0,0
"""
from __future__ import annotations

import argparse

import numpy as np
from PIL import Image

import render_cpu as rc
from common import BUILD, core

SIZE = 800


def mesh(name: str, frame: str | None, level: int):
    """The points, the triangles and the part of each point."""
    if not frame:
        with np.load(BUILD / name / "parts.npz") as z:
            return z["v"].astype(float), z["f"].astype(np.int64), z["point_part"]
    import check

    c = check.Check(name, level)
    _, x, _ = next(iter(c.posed(only=[frame])))
    return x, np.asarray(c.f, np.int64), c.b.point


def picture(v, f, n, colour, at, wide: float, yaw: float, pitch: float) -> np.ndarray:
    y, p = np.radians([yaw, pitch])
    way = np.array([np.sin(y) * np.cos(p), np.sin(p), np.cos(y) * np.cos(p)])          # from the body to the camera
    right = core.unit(np.cross([0, 1, 0], way)[None])[0]
    up = np.cross(way, right)
    cam = np.stack([np.append(right, -right @ at) * 2 / wide, np.append(-up, up @ at) * 2 / wide, np.append(-way, way @ at)])
    px, py, pz = np.empty(len(v), np.int64), np.empty(len(v), np.int64), np.empty(len(v))
    rc.place(cam, v, SIZE, px, py, pz)
    deep, ids = np.full((SIZE, SIZE), rc.FAR, np.float32), np.zeros((SIZE, SIZE), np.int64)
    rc.draw(px, py, pz, f, np.arange(len(f)), 0, SIZE, deep, ids)
    rows, columns = np.nonzero(ids)
    t = f[ids[rows, columns] // 2 - 1]
    # The place of each dot in its triangle gives the direction of the surface there.
    q = np.stack([px, py], 1)[t] / rc.STEPS
    a, b, d = q[:, 1] - q[:, 0], q[:, 2] - q[:, 0], np.stack([columns + 0.5, rows + 0.5], 1) - q[:, 0]
    area = a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]
    s, u = (d[:, 0] * b[:, 1] - d[:, 1] * b[:, 0]) / area, (a[:, 0] * d[:, 1] - a[:, 1] * d[:, 0]) / area
    m = core.unit(n[t[:, 0]] * (1 - s - u)[:, None] + n[t[:, 1]] * s[:, None] + n[t[:, 2]] * u[:, None])
    light = core.unit((way + 0.7 * up - 0.7 * right)[None])[0]
    out = np.full((SIZE, SIZE, 3), 0.12)
    out[rows, columns] = (0.15 + 0.85 * np.clip(m @ light, 0, 1))[:, None] * colour[t[:, 0]]
    return np.uint8(np.clip(out, 0, 1) ** (1 / 1.6) * 255)


if __name__ == "__main__":
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("name")
    a.add_argument("out")
    a.add_argument("place", nargs=4, type=float)
    a.add_argument("cameras", nargs="+")
    a.add_argument("--frame")
    a.add_argument("--level", type=int, default=0)
    # A camera such as -50,0 begins with a minus sign, and argparse would take it for the name of an option.
    import sys

    a = a.parse_args([" " + x if x[:1] == "-" and x[1:2].isdigit() else x for x in sys.argv[1:]])
    v, f, part = mesh(a.name, a.frame, a.level)
    colours = 0.45 + 0.35 * np.random.default_rng(1).uniform(size=(int(part.max()) + 1, 3))
    cameras = [[float(x) for x in c.split(",")] for c in a.cameras]
    rows = [picture(v, f, core.normals(v, f), colours[part], np.array(a.place[:3]), a.place[3], *c) for c in cameras]
    Image.fromarray(np.concatenate(rows, 1)).save(a.out, quality=92)
