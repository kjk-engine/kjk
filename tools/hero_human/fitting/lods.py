"""Keeps clothes on top of the skin in the two smaller models for the distance.

The packer simplifies skin, underwear and clothes one by one. Their large triangles then cut through each other, most of all
in a pose. Skin and underwear that lie below cloth are therefore tucked inward a little, where nobody can see it.
"""
from __future__ import annotations

import struct
from pathlib import Path

import numpy as np

import core as c
import motion as mo
import rays
from model_space import mhr, to_body

# How far skin and underwear below cloth are tucked inward in each smaller model, in metres.
TUCK = {1: (0.003, 0.0015), 2: (0.009, 0.0045)}
# Skin below underwear alone gives way by this much.
BAND = {1: 0.0015, 2: 0.005}
COVER, POKE = 0.08, 0.012


class Small:
    """A smaller model that the packer made: all its meshes as one, in the axes of our bodies."""

    def __init__(self, glb: Path, gender: str) -> None:
        bones = mo.motion(gender).names
        self.glb = glb
        self.g, self.buf, nodes, _, world, _, acc = mhr.load_glb(glb)
        v, f, w, kind, self.where, number = [], [], [], [], [], {b: i for i, b in enumerate(bones)}
        n = 0
        for i, nd in enumerate(nodes):
            if "mesh" not in nd:
                continue
            p = self.g["meshes"][nd["mesh"]]["primitives"][0]
            a = p["attributes"]
            x = to_body(acc(a["POSITION"]).astype(np.float64) @ world[i][:3, :3].T + world[i][:3, 3])
            full = np.zeros((len(x), len(bones)))
            mine = np.array([number.get(nodes[j]["name"], 0) for j in self.g["skins"][nd["skin"]]["joints"]])
            np.add.at(full, (np.arange(len(x))[:, None], mine[acc(a["JOINTS_0"]).astype(int)]), acc(a["WEIGHTS_0"]))
            f.append(acc(p["indices"]).reshape(-1, 3).astype(int) + n)
            v.append(x)
            w.append(full)
            kind.append(np.full(len(x), 2 if nd["name"].startswith("of_") else 1 if "underwear" in nd["name"] else 0))
            self.where.append((a["POSITION"], n, n + len(x), np.linalg.inv(world[i])))
            n += len(x)
        self.v, self.f, self.w, self.kind = np.concatenate(v), np.concatenate(f), np.concatenate(w), np.concatenate(kind)
        # The way outward comes from the body, because the inner side of a strap or a lining faces inward.
        b = c.body(gender)
        self.out = c.unit(c.normals(b["v"] + b["held"], b["f"])[c.B.cKDTree(b["v"] + b["held"]).query(self.v)[1]])

    def below(self, least: int) -> np.ndarray:
        """Which points lie below a mesh of the kind `least` or higher, or have just come through it."""
        over, out = self.f[self.kind[self.f[:, 0]] >= least], np.zeros(len(self.v), bool)
        i = np.nonzero(self.kind < least)[0]
        p, n = self.v[i], self.out[i]
        out[i] = np.isfinite(rays.first_hit(p, n, self.v, over, COVER, 1e-5)[0]) | np.isfinite(rays.first_hit(p, -n, self.v, over, POKE, 1e-5)[0])
        return out

    def tuck(self, level: int) -> None:
        """Moves skin and underwear that lie below something inward."""
        skin, thin = TUCK[level]
        cloth, band = self.below(2), self.below(1)
        deep = np.zeros(len(self.v))
        deep[band & (self.kind == 0)] = BAND[level]
        deep[cloth & (self.kind == 0)] = skin
        deep[cloth & (self.kind == 1)] = thin
        self.v = self.v - deep[:, None] * self.out

    def through(self, bones=None) -> float:
        """The part of the covered triangles of skin and underwear that show through the cloth."""
        v, out = self.v, self.out
        if not hasattr(self, "test"):
            t = self.f[self.kind[self.f[:, 0]] < 2]
            self.test = t[self.below(2)[t].all(1)]
        if bones is not None:
            go = lambda x: mo.skin(x, self.w, bones[None])[0].cpu().numpy().astype(float)  # noqa: E731
            v, out = go(v), go(v + 1e-3 * out) - go(v)
        cloth = self.f[self.kind[self.f[:, 0]] == 2]
        p, n = v[self.test].mean(1), c.unit(out[self.test].mean(1))
        on = np.isfinite(rays.first_hit(p, -n, v, cloth, POKE, 1e-5)[0]) & ~np.isfinite(rays.first_hit(p, n, v, cloth, 0.10, 1e-5)[0])
        return 100 * float(on.mean())

    def write(self) -> None:
        """Puts the new places back into the file."""
        raw, buf = self.glb.read_bytes(), bytearray(self.buf)
        for a, start, end, back in self.where:
            acc = self.g["accessors"][a]
            view = self.g["bufferViews"][acc["bufferView"]]
            x = (to_body(self.v[start:end]) @ back[:3, :3].T + back[:3, 3]).astype("<f4")
            step, at = view.get("byteStride", 12), view.get("byteOffset", 0) + acc.get("byteOffset", 0)
            for k, row in enumerate(x):
                struct.pack_into("<3f", buf, at + k * step, *row)
        size = struct.unpack_from("<I", raw, 12)[0]
        new = self.glb.with_name(self.glb.name + ".new")
        new.write_bytes(raw[: 28 + size] + bytes(buf) + raw[28 + size + len(buf) :])
        new.replace(self.glb)


def tuck_in(folder: Path, stem: str, gender: str, reference: Path) -> None:
    """Repairs `<stem>_lod1.mdl` and `<stem>_lod2.mdl` in `folder`, a folder that the packer wrote."""
    motion = mo.motion(gender)
    poses = [motion.bones(p) for p in range(len(motion.poses))]
    for level in TUCK:
        name, work = f"{stem}_lod{level}", folder / f"lod{level}"
        mhr.run_kjk(["mdl", "unpack", str(folder / f"{name}.mdl"), "--out", str(work)])
        m = Small(work / f"{name}.glb", gender)
        before = [m.through(), max(m.through(p) for p in poses)]
        m.tuck(level)
        after = [m.through(), max(m.through(p) for p in poses)]
        m.write()
        mhr.run_kjk(["mdl", "pack", str(work / f"{name}.glb"), "--meta", str(work / f"{name}.kjkmdl.toml"), "--reference", str(reference),
                     "--optimize-cache", "--allow-bone-drift", "--out", str(folder), "--json"], capture=True)
        c.say(f"  model {level + 1} of 3 has {len(m.f)} triangles. Skin through the clothes: {before[0]:.2f} % at rest and {before[1]:.2f} % in the worst pose "
              f"before, {after[0]:.2f} % and {after[1]:.2f} % now")
