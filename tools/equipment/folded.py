"""Lists the triangles of plates and other stiff parts that are folded over, on the base body at rest.

    python folded.py e_f            looks at one garment
    python folded.py c_m d_f h_m    one garment after another
    python folded.py                looks at every garment that is built

It needs no graphics card, and it takes a few seconds for a garment.

A plate lies on the clothes below it. Where these clothes have a deep fold, the plate can fold over with them, and `check.py` does not notice it.
This program compares the direction of each triangle with the direction of its surroundings, which is an average over about `WIDE` along the
surface. A triangle counts as turned when the two directions lie more than 90 degrees apart.

The back of a closed plate and the lower edge of its rim are turned as well, and they are right. They lie as deep below the outside as the plate
is thick. So a turned triangle only counts as folded when it lies less than `DEEP` of this thickness below the outside of its part. The program
tells the number of the others too. It also tells how much of a place lies below another part, where nobody sees it. Triangles smaller than
`SMALL` do not count, because nobody can see them.

This is a report and not a test. It has no limit, and `rebuild.py` does not run it. Look at each place that it lists in a picture, for example
with `clay.py`. A fold always shows as a group of triangles. A single one mostly lies at a rim that a coarse level has made simpler, so it is
only in the file `folded.json`, which lies beside the other files of the garment and holds all folded triangles. The numbers after the name of a
part are the place in metres. They count to the character's left, up and forward.
"""
from __future__ import annotations

import json
import sys

import numpy as np
import scipy.sparse as sp
import scipy.sparse.csgraph as cg
import scipy.sparse.linalg as sl
from scipy.spatial import cKDTree

import parts as pt
from common import BUILD, say

WIDE = 0.012             # The surroundings of a triangle reach about this far along the surface, in metres.
DEEP = 0.8               # From this share of the thickness of its part on, a turned triangle belongs to the back.
SMALL = 0.02             # The smallest triangle that counts, in square millimetres.
OVER = 0.03              # A folded triangle is covered when another part lies at most this far above it, in metres.
TOGETHER = 0.01          # Folded triangles that lie closer together than this are listed as one place, in metres.
STIFF = "box", "pad"     # These kinds of parts are stiff even when they are made of leather.


def around(v: np.ndarray, f: np.ndarray) -> np.ndarray:
    """The direction of the surroundings of each triangle. The directions flow over the surface like heat, so the size of the triangles does not matter."""
    p = v[f]
    cross = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    twice = np.maximum(np.linalg.norm(cross, axis=1), 1e-14)
    at, own = np.zeros_like(v), np.zeros(len(v))
    rows, cols, flow = [], [], []
    for k in range(3):
        a, b = p[:, (k + 1) % 3] - p[:, k], p[:, (k + 2) % 3] - p[:, k]
        np.add.at(at, f[:, k], cross / 6)
        np.add.at(own, f[:, k], twice / 6)
        rows.append(f[:, (k + 1) % 3])
        cols.append(f[:, (k + 2) % 3])
        flow.append(((a * b).sum(1) / twice).clip(0.02, 20) / 2)
    i, j, w = (np.concatenate(x) for x in (rows, cols, flow))
    w = sp.coo_matrix((w, (i, j)), (len(v), len(v))).tocsr()
    w = w + w.T
    even = sp.diags(own + 1e-14) + WIDE**2 / 4 * (sp.diags(np.asarray(w.sum(1)).ravel()) - w)
    return sl.splu(even.tocsc()).solve(at)[f].mean(1)


def ahead(q: np.ndarray, way: np.ndarray, p: np.ndarray) -> np.ndarray:
    """How far a line from the point `q` along `way` runs to each of the triangles `p`, and `nan` where it misses the triangle."""
    a, e, g = p[:, 0], p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]
    side, s = np.cross(way, g), q - a
    det, r = (e * side).sum(1), np.cross(s, e)
    with np.errstate(all="ignore"):
        u, w, t = (s * side).sum(1) / det, r @ way / det, (g * r).sum(1) / det
        return np.where((np.abs(det) > 1e-16) & (u >= -1e-6) & (w >= -1e-6) & (u + w <= 1 + 1e-6) & (t > 1e-6), t, np.nan)


def of_level(z: dict, level: int, names: list[str], thick: dict) -> tuple[list[dict], int]:
    """The folded triangles of one detail level, and how many triangles only belong to the back of a closed part."""
    f, at = z[f"f{level}"], z[f"k{level}"]
    part, found, back = z["point_part"][at][f[:, 0]], [], 0
    every = z["v"][at][f].astype(float)
    near = cKDTree(every.mean(1))
    for k, name in enumerate(names):
        if name not in thick or not (part == k).any():
            continue
        # The model has one point more than once along the seams of its texture. Here the parts of the surface have to hang together.
        used, g = np.unique(f[part == k], return_inverse=True)
        v, same = np.unique(np.round(z["v"][at[used]].astype(float), 6), axis=0, return_inverse=True)
        g = same.ravel()[g].reshape(-1, 3)
        g = g[(g[:, 0] != g[:, 1]) & (g[:, 1] != g[:, 2]) & (g[:, 2] != g[:, 0])]
        if not len(g):
            continue
        p = v[g]
        cross, way = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), around(v, g)
        size = np.linalg.norm(cross, axis=1) / 2 * 1e6
        way /= np.linalg.norm(way, axis=1, keepdims=True) + 1e-15
        turned = (cross * way).sum(1) < 0
        i = np.nonzero(turned & (size > SMALL))[0]
        if not len(i):
            continue
        right = p[~turned]
        for m, d, s in zip(p[i].mean(1), way[i], size[i]):
            deep = np.nanmax(np.r_[0.0, ahead(m, d, right)])
            if deep >= DEEP * thick[name]:
                back += 1
                continue
            other = np.array(near.query_ball_point(m, 2 * OVER), int)
            over = ahead(m, d, every[other[part[other] != k]])
            found.append({"part": name, "level": level, "place": [round(float(x), 4) for x in m], "deep": round(1000 * float(deep), 2), "size": round(float(s), 3), "covered": bool((over < OVER).any())})
    return found, back


def report(name: str) -> list[dict]:
    with np.load(BUILD / name / "light.npz") as z:
        z = {k: z[k] for k in ("v", "point_part", "names", "f0", "f1", "f2", "k0", "k1", "k2")}
    with np.load(BUILD / name / "parts.npz") as q:
        hard = {str(n) for n, h in zip(q["names"], q["hard"]) if h}
    names, thick = [str(x) for x in z["names"]], {}
    for p in pt.load(name)["parts"]:
        for n in (p["name"], p["name"] + "_l", p["name"] + "_r"):
            if n in names and (n in hard or p.get("kind") in STIFF):
                thick[n] = p.get("thick", 3) / 1000
    every = []
    for level in range(3):
        found, back = of_level(z, level, names, thick)
        every += found
        seen = [x for x in found if not x["covered"]]
        say(f"{name}, level {level}: {len(found)} folded triangles on {len({x['part'] for x in found})} of {len(thick)} stiff parts, {sum(x['size'] for x in found):.0f} mm2. "
            f"{len(seen)} of them with {sum(x['size'] for x in seen):.0f} mm2 lie open. {back} more belong to the back of a part")
        for n in sorted({x["part"] for x in found}):
            mine = [x for x in found if x["part"] == n]
            x = np.array([q["place"] for q in mine])
            near = cKDTree(x).query_pairs(TOGETHER, output_type="ndarray")
            count, group = cg.connected_components(sp.coo_matrix((np.ones(len(near)), near.T), (len(x), len(x))), directed=False)
            size, deep, covered = (np.array([q[k] for q in mine]) for k in ("size", "deep", "covered"))
            for c in sorted(range(count), key=lambda c: -size[group == c].sum()):
                on = group == c
                if on.sum() < 2:
                    continue
                say(f"    {n:<18} {int(on.sum()):4d} triangles, {size[on].sum():6.1f} mm2, {size[on & ~covered].sum():6.1f} mm2 of them open, at {', '.join(f'{q:.3f}' for q in x[on].mean(0))}, up to {deep[on].max():.1f} mm below the outside")
    (BUILD / name / "folded.json").write_text(json.dumps(every) + "\n", encoding="utf-8", newline="\n")
    return every


if __name__ == "__main__":
    for who in sys.argv[1:] or sorted(x.parent.name for x in BUILD.glob("*/light.npz") if (x.parent / "parts.npz").is_file()):
        report(who)
