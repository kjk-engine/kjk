"""Draws outfits in clay with Blender. It is a quick look at any body and any pose before the real pictures from Studio.

Skin is red, underwear is green, and each piece of cloth has a colour of its own, so everything that comes through is easy to see.
"""
from __future__ import annotations

import subprocess
from pathlib import Path

import numpy as np

import core as c
import motion as mo
import slots
from follow import shapes
from outfit import Result
from place import Skin
from underwear import underwear

BLENDER = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")
COLOURS = np.array([[0.35, 0.42, 0.55], [0.75, 0.62, 0.35], [0.45, 0.65, 0.45], [0.6, 0.45, 0.65], [0.8, 0.8, 0.8], [0.3, 0.3, 0.3]])


# The corners of a box are counted with 4 for left or right, 2 for bottom or top, and 1 for back or front.
SIDES = np.array([[0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6], [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3]])


def boxes(gender: str, v: np.ndarray, lift: dict) -> np.ndarray:
    """A box for the usual object of every slot, on the skin `v`. `lift` is the thickness of the clothes at each slot.

    Each triangle has corners of its own, so that the edges of the boxes look sharp.
    """
    out = []
    for slot, (_, (x, y, z), top) in slots.OBJECTS.items():
        m = slots.on(gender, slot, v, lift.get(slot, 0.0))
        p = np.array([[i, j, k] for i in (-x / 2, x / 2) for j in ((top - 1) * y, top * y) for k in (0, z)])
        out.append((p @ m[:3, :3].T + m[:3, 3])[SIDES.ravel()])
    return np.concatenate(out)


def draw(names: list, out: Path, bodies=("base",), poses=(-1,), yaws="0,180", span="0,1.78", whole=False, objects=False) -> None:
    """`bodies` holds "base" or numbers of the heavy stacks, and `poses` holds numbers of the test poses or -1 for the bind pose.

    `whole` also draws the skin that the model leaves out below the clothes. `objects` hangs a yellow box on every slot.
    """
    rs = [Result(n) for n in names]
    skin, motion, cloth = Skin(rs[0].gender, rs[0].settings["chest_fit"]), mo.motion(rs[0].gender), underwear(rs[0].gender)
    keep = np.ones(len(skin.f), bool) if whole else ~np.any([r.hide_body for r in rs], 0)
    worn = np.ones(len(cloth.f), bool) if whole else ~np.any([r.hide_under for r in rs], 0)
    n0, k = len(skin.v), len(skin.v) + len(cloth.v)
    f, tint = [skin.f[keep], cloth.f[worn] + n0], [np.tile([0.9, 0.15, 0.1], (n0, 1)), np.tile([0.1, 0.9, 0.2], (len(cloth.v), 1))]
    for i, r in enumerate(rs):
        f.append(r.f[~r.hide_own] + k)
        tint.append(COLOURS[(r.part + 2 * i) % len(COLOURS)])
        k += len(r.v)
    lift = {}
    if objects:
        corners = SIDES.size * len(slots.OBJECTS)
        f.append(np.arange(k, k + corners).reshape(-1, 3))
        tint.append(np.tile([0.95, 0.75, 0.1], (corners, 1)))
        for r in rs:
            lift = {n: max(x, lift.get(n, 0.0)) for n, x in {**lift, **slots.lift(r)}.items()}
    moves, stacks = skin.moves(), shapes(skin, 0)
    v, label = [], []
    for b in bodies:
        parts = [] if b == "base" else stacks[int(b)]
        x = skin.v + sum((w * moves[n] for n, w in parts), np.zeros_like(skin.v))
        all_ = [x, cloth.on(parts), *(r.on([(n, w) for n, w in parts if n in r.at]) for r in rs)]
        for p in poses:
            if p < 0:
                v.append(np.concatenate([*all_, boxes(rs[0].gender, x, lift)] if objects else all_))
                label.append(str(b))
                continue
            m = motion.bones(p, mo.joints_of(rs[0].gender, parts))[None]
            y = np.concatenate([mo.skin(a, w, m)[0].cpu().numpy() for a, w in zip(all_, [motion.w, cloth.w, *(r.w for r in rs)])])
            if objects:
                y = np.concatenate([y, boxes(rs[0].gender, y[:n0].astype(float), lift)])
            y[:, [0, 2]] -= y[:n0][:, [0, 2]].mean(0)
            v.append(y)
            label.append(f"{b} {motion.poses[p]}")
    out = Path(out).resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    data = out.with_suffix(".shapes.npz")
    np.savez(data, V=np.stack(v).astype(np.float32), F=np.concatenate(f), U=np.zeros((len(v), 3, 3), np.float32), UF=np.array([[0, 1, 2]]),
             names=label, C=np.stack([np.concatenate(tint)] * len(v)).astype(np.float32))
    clay = c.REPO / "tools/mpfb_mannequin/body_shape/clay.py"
    subprocess.run([str(BLENDER), "-b", "--factory-startup", "-P", str(clay), "--", str(data), str(out), yaws, str(min(len(v), 4)), span],
                   check=True, stdout=subprocess.DEVNULL)
    data.unlink()
