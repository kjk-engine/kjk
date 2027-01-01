"""Draws which places the parts of an outfit file cover, before anything is built. It needs no graphics card and takes about half a minute.

    python covers.py f_m out.png 0.17 1.30 0 0.26 0,0 0,-40 180,0 --parts vest,yoke

The four numbers are the middle of the picture in metres (x, y, z) and its width. Each pair after them is one view, as the turn and the tilt
in degrees. `--file <path>` reads a changed copy of the outfit file, and the name then only says which body is meant.

The charts of `build.py` lie on the smoothed original (`plain.npz`), and `transfer.py --draw` shows the raw one. Near the armpits and the hips the same
place can have other numbers on the two. On the thigh of f_m they differ by up to 25 degrees. An outline that joins two charts there, such as an
armhole or a strap from the hip to the thigh, has to be checked here. Black lines are the borders of the parts, also of those that lie below another part.
"""
from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np

import build
import charts
import outfit_file
import parts
from common import core

SIZE = 800


def depths(o: dict, s, only: list) -> tuple:
    """How far each point of the surface lies inside each part, and the parts themselves."""
    every = charts.every(s, o["side"])
    known = [p["name"] for p in o["parts"]]
    if wrong := [n for n in only if n not in known]:
        raise SystemExit(f"There is no part with the name {', '.join(wrong)}")
    # Solid things have no outline, and zones and gloves are not seen as parts. All parts are made first, because `parts.make` has to know
    # which of them lie on each other and which lie beside each other.
    shown = {p["name"] for p in o["parts"] if (p["name"] in only if only else p.get("kind") not in ("solid", "zone")) and p.get("on") != "hand"}
    ps, out = [p for p in parts.make(o, every) if p.p["name"] in shown], []
    for p in ps:
        c = parts.chart_of(p, every)
        d = np.asarray(p.depth(every[p.limb, 1 if p.limb in ("trunk", "top") else p.sign], s.v))
        out.append(np.where(c.on, d, -0.02))
    return np.array(out), ps


def look(s, d, ink, turn: float, tilt: float, at, wide: float) -> np.ndarray:
    a, p = np.radians([turn, tilt])
    to = np.array([np.sin(a) * np.cos(p), np.sin(p), np.cos(a) * np.cos(p)])
    right = np.array([np.cos(a), 0, -np.sin(a)])
    up = np.cross(to, right)
    q = (s.v - at) @ np.stack([right, up, to], 1)
    t = np.c_[(q[:, 0] / wide + 0.5) * SIZE, (0.5 - q[:, 1] / wide) * SIZE, q[:, 2]][s.f]
    low, high = t[:, :, :2].min(1), t[:, :, :2].max(1)
    seen = np.nonzero((high > 0).all(1) & (low < SIZE).all(1))[0]
    light = 0.35 + 0.65 * np.clip(core.unit(np.cross(s.v[s.f[:, 1]] - s.v[s.f[:, 0]], s.v[s.f[:, 2]] - s.v[s.f[:, 0]])) @ core.unit(to + 0.5 * up - 0.4 * right), 0, 1)
    deep, pic = np.full(SIZE * SIZE, -1e9), np.full((SIZE * SIZE, 3), 0.45)
    steps = np.ceil((high - low)[seen].max(1) * 1.6).astype(int) + 1
    for m in np.unique(steps):
        i, j = np.meshgrid(np.arange(m + 1), np.arange(m + 1))
        w = np.stack([i, j, m - i - j], -1)[i + j <= m] / m
        for k in np.array_split(seen[steps == m], 1 + (steps == m).sum() * len(w) // 400000):
            x = np.einsum("wc,tcx->twx", w, t[k]).reshape(-1, 3)
            g = np.floor(x[:, :2]).astype(int)
            e = np.einsum("wc,ptc->ptw", w, d[:, s.f[k]]).reshape(len(d), -1)
            top = np.where((e > 0).any(0), len(d) - 1 - (e[::-1] > 0).argmax(0), -1)
            colour = np.where(top[:, None] >= 0, ink[top], 0.5)
            colour[np.abs(np.where(e > -1, e, 9)).min(0) < wide * 0.0012] = 0
            colour = colour * np.repeat(light[k], len(w))[:, None]
            ok = ((g >= 0) & (g < SIZE)).all(1)
            pixel, far, colour = (g[:, 1] * SIZE + g[:, 0])[ok], x[ok, 2], colour[ok]
            order = np.lexsort((far, pixel))
            pixel, far, colour = pixel[order], far[order], colour[order]
            if len(pixel):
                last = np.r_[pixel[1:] != pixel[:-1], True]
                pixel, far, colour = pixel[last], far[last], colour[last]
                near = far > deep[pixel]
                deep[pixel[near]], pic[pixel[near]] = far[near], colour[near]
    return (pic.clip(0, 1).reshape(SIZE, SIZE, 3) ** 0.7 * 255).astype(np.uint8)


if __name__ == "__main__":
    from PIL import Image

    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("out")
    p.add_argument("middle", type=float, nargs=3)
    p.add_argument("width", type=float)
    p.add_argument("views", nargs="+")
    p.add_argument("--parts", default="")
    p.add_argument("--file")
    a = p.parse_args()
    o = outfit_file.read(Path(a.file) if a.file else outfit_file.FOLDER / f"{a.name}.json")
    s = build.plain(o, a.name)
    d, ps = depths(o, s, [n for n in a.parts.split(",") if n])
    paint, chance = o["looks"][0]["materials"], np.random.default_rng(4)
    ink = np.array([np.array(paint.get(q.p.get("material"), {}).get("colour", (0.4, 0.4, 0.4))) * (0.75 + 0.5 * chance.random()) + 0.1 for q in ps])
    Image.fromarray(np.concatenate([look(s, d, ink, *map(float, v.split(",")), np.array(a.middle), a.width) for v in a.views], 1)).save(a.out)
    print(f"{a.name}: {len(ps)} parts are in {a.out}")
