"""Pictures of a bound outfit on other bodies and in poses.

    python bound.py h_m bodies out.png [level]
    python bound.py h_m poses out.png [level]

Without a level it draws the fine parts. With a level from 0 to 2 it draws that light mesh.
"""
from __future__ import annotations

import sys

import numpy as np

import bind
import build
import onto_body
import joints
import parts as pt
from common import BUILD, GENDER, core
from render import Mesh, renderer, sheet


class Bound:
    def __init__(self, name: str, level=None) -> None:
        self.name, self.side = name, pt.load(name)["side"]
        self.low = 0
        if level is None:
            with np.load(BUILD / name / "parts.npz") as z:
                m = {k: z[k] for k in z.files}
            with np.load(BUILD / name / "bind.npz") as z:
                m.update({k: z[k] for k in z.files})
            self.n = core.normals(m["v"], m["f"])
            self.f, at = m["f"], slice(None)
        else:
            with np.load(BUILD / name / "light.npz") as z:
                m = {k: z[k] for k in z.files}
            self.f, at = m[f"f{level}"], m[f"k{level}"]
            self.n = m["n"][at].astype(float)
            self.low = m["low2"][:, None] if level == 2 else 0
        self.v = m["v"][at] - self.n * self.low
        self.move, self.weight, self.deep_by = m["move"][:, at], m["weight"][at], m["deep_by"][at]
        self.names, self.parts, self.growth = [str(x) for x in m["channels"]], [str(x) for x in m["names"]], m["growth"]
        self.at_channel = {n: i for i, n in enumerate(self.names)}
        self.point = m["point_part"][at]
        c = [build.COLOURS.get(str(k), build.COLOURS["cloth"])[0] for k in m["material"]] + [build.COLOURS["suit"][0]]
        self.paint = np.array(c)[self.point]
        z = m["zone"][at]
        self.paint[z >= 0] = np.array(c)[z[z >= 0]]
        self.skin = onto_body.skin(self.side)
        import motion as mo

        self.mo = mo.motion(GENDER[self.side])
        self.bones = [str(x) for x in m["bones"]]

    def place(self, bones) -> np.ndarray:
        """What the bones and the helper joints of the garment do: ... x bones x 3 x 4. `bones` holds all bones of the body."""
        return joints.place(bones, self.mo.names, self.bones)

    def table(self, bodies) -> np.ndarray:
        """Lists of (channel, weight) as a matrix: bodies x channels."""
        w = np.zeros((len(bodies), len(self.names)))
        for row, parts in zip(w, bodies):
            for n, a in parts:
                row[self.at_channel[n]] += a
        return w

    def shape(self, parts):
        """The points of the garment and the skin of a body. `parts` is a list of (channel, weight)."""
        x, body, moves = self.v.astype(float), self.skin.v.copy(), self.skin.moves()
        for n, w in parts:
            x += w * self.move[self.at_channel[n]]
            body += w * moves[n]
        return x, body

    def pose(self, v, body, bones):
        import motion as mo

        own = self.place(bones)
        x = mo.skin(v, self.weight, own[None])[0].cpu().numpy().astype(float)
        y = mo.skin(body, self.mo.w, bones[None])[0].cpu().numpy().astype(float)
        self.turned = np.einsum("pj,jxy,py->px", self.weight, own[:, :, :3], self.n)
        return x, y

    def meshes(self, v, body, all_skin=False, posed=False):
        """The meshes for a picture. A light mesh keeps the normals of the fine mesh, turned with the bones."""
        n = core.unit(self.turned) if posed else self.n
        head = self.skin.v[:, 1] > 1.44
        f = self.skin.f if all_skin else self.skin.f[head[self.skin.f].all(1)]
        return [Mesh(v, self.f, n if not np.any(self.low) else None, colour=self.paint, rough=0.45), Mesh(body, f, colour=(0.62, 0.45, 0.36), rough=0.55)]


def some_bodies(side, few=("heavy", "random 1", "random 2", "random 3")):
    got = bind.bodies(side, 12)
    return [(n, p) for n, p in got if n == "base body" or n.startswith("heavy: ") or n in few]


def main() -> None:
    name, what, out = sys.argv[1:4]
    b = Bound(name, int(sys.argv[4]) if len(sys.argv) > 4 else None)
    r = renderer()
    rows = []
    if what == "bodies":
        from PIL import Image, ImageDraw

        cells = []
        for n, p in some_bodies(b.side):
            v, body = b.shape(p)
            q = b.meshes(v, body)
            pic = [r.look(q, yaw, 5, (0, 0.92, 0), 1.35, (560, 800)) for yaw in (25, 155)]
            im = Image.fromarray(np.concatenate(pic, 1))
            ImageDraw.Draw(im).text((8, 8), n, fill=(255, 255, 0))
            cells.append(np.asarray(im))
        rows = [cells[i : i + 3] for i in range(0, len(cells), 3)]
    else:
        v, body = b.shape([])
        cells = []
        for p in range(len(b.mo.poses)):
            x, y = b.pose(v, body, b.mo.bones(p))
            mid = (x.min(0) + x.max(0)) / 2
            wide = max(np.ptp(x, 0).max() * 1.05, 1.3)
            cells.append(np.concatenate([r.look(b.meshes(x, y, posed=True), yaw, 5, mid, wide, (560, 560)) for yaw in (35, 160)], 1))
        rows = [cells[i : i + 3] for i in range(0, len(cells), 3)]
    sheet(rows, out)


if __name__ == "__main__":
    main()
