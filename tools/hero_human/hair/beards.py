"""Beards made of the hair strips of RehmanPolanski's Viking beard and Viking moustache for MakeHuman (CC0 1.0).

    python beards.py <beard_short|goatee|beard_long|horseshoe> ... [--out folder] [--cached]

The two source meshes hold 585 finished strips. Each strip is moved from MakeHuman's face to ours with its own bend and its own
direction, and copies of the strips fill the places where the source is thin. The style decides where a beard grows, how long the
strips stay, and how far they stand away from the skin.

A beard has the files of a hair style (`hair.npz`, `hair_lod1.npz`, `hair.json`, the pictures and `hair_rm.txi`), so `hair_fit.py` and
`stage.hair_textures` read it as they read hair. Two things are new:
- `source` in the `.npz` files is the head point that each beard point follows. All points of a strip follow the skin at its root,
  so a strip keeps its shape when the mouth opens.
- `skin_hair.png` is the painted hair on the skin. It is a mask for the skin layer `stubble`.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import cv2
import networkx as nx
import numpy as np
from PIL import Image
from scipy.interpolate import RBFInterpolator
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import connected_components
from scipy.spatial import cKDTree

import mesh
import strands
from mesh import c, project, unit

ROOT = c.HERO / "beards"
SOURCE = ROOT / "_source"
BASE = c.WORK / "mpfb2/src/mpfb/data/3dobjs/base.obj"  # MakeHuman's own body, CC0
ORIGIN = [0, 1647, 0]
PIECES = ("rehmanpolanski_beard_viking", "rehmanpolanski_moustache_viking")
ramp = c.smoothstep

# The same places on both faces in millimetres, for the right half of the picture. From the front: x and height on MakeHuman's face, then on ours.
FRONT = [(0, 680, 0, -47), (0, 670, 0, -60), (0, 662, 0, -68), (27, 661, 29, -69), (0, 650, 0, -79), (0, 644, 0, -86), (0, 632, 0, -98), (0, 622, 0, -109),
         (18, 690, 18, -41), (15, 668, 15, -62), (15, 651, 16, -79), (20, 632, 22, -98), (35, 650, 38, -82), (45, 680, 47, -50), (32, 676, 34, -53)]
# From the side: depth and height.
SIDE = [(130, 623, 125, -111), (100, 641, 92, -101), (80, 665, 58, -84), (72, 684, 43, -65), (75, 705, 42, -30), (90, 717, 58, -14), (100, 670, 84, -72), (115, 655, 104, -84)]
# From below, in the middle: depth.
BELOW = [(125, 122), (105, 100), (86, 80)]

# The hair cards of a beard. The first row holds short hair and the second row long hair. Columns from 3277 on belong to the loose part.
CARDS: dict[str, tuple] = {}
for _k in range(8):
    # The first five short cards are for the inside of the beard. The last three have few hairs that start at uneven heights, for its edge.
    _rim = _k > 4
    CARDS[f"short{_k}"] = (0, 408 * _k, 408 * _k + 404, 8, 24, dict(singles=34 - 5 * (_k - 5) if _rim else 60 - 3 * _k, start=0.50 if _rim else 0.32, end=0.50, bend=1.2 + 0.12 * _k,
                                                                    width=0.135 if _rim else 0.155, narrow=0.70, tone=(0.92, 0.80, 0.98, 0.86, 0.74, 0.90, 0.80, 0.96)[_k], mix=0.22, seed=300 + _k))
    CARDS[f"long{_k}"] = (1, 408 * _k, 408 * _k + 404, 9, 62, dict(singles=66 - 4 * _k, start=0.22, end=0.55, bend=1.9 + 0.25 * _k, width=0.165, narrow=0.42,
                                                                   tone=(0.92, 0.80, 0.98, 0.86, 0.74, 0.90, 0.80, 0.96)[_k], mix=0.22, seed=320 + _k))
for _k in range(4):
    CARDS[f"edge{_k}"] = (0, 3282 + 200 * _k, 3478 + 200 * _k, 8, 16, dict(singles=12 - 2 * _k, start=0.35, end=0.55, bend=1.3, width=0.11, mix=0.24, seed=340 + _k))
    CARDS[f"wire{_k}"] = (1, 3282 + 200 * _k, 3478 + 200 * _k, 7, 40, dict(singles=4 - _k, start=0.10, end=0.50, bend=2.4, width=0.14, mix=0.24, seed=350 + _k))

LIP_GAP = 2.5

STYLES = {
    "beard_short": dict(label="Short full beard", gap=2.9, long=(10, 18), full=1.0, cheeks=True, cards="short", loose=260, tint=(0.64, 0.565, 0.50)),
    "goatee": dict(label="Goatee with moustache", gap=2.5, long=(9, 20), full=0.9, cheeks=False, cards="short", loose=160, tint=(0.64, 0.565, 0.50)),
    "beard_long": dict(label="Long full beard", gap=3.0, long=(12, 26), full=1.25, cheeks=True, cards="short", loose=260, hang=1.0, tint=(0.64, 0.565, 0.50)),
    "horseshoe": dict(label="Horseshoe moustache with chin strip", gap=1.9, long=(8, 14), full=0.8, cheeks=False, shape="horseshoe", tuft=13, cards="short", wide=4.6, loose=130, tint=(0.64, 0.565, 0.50)),
}


# ---- The source on MakeHuman's face ----

def base_face() -> tuple[np.ndarray, np.ndarray]:
    v, f, body = [], [], False
    for line in BASE.read_text(encoding="utf8").splitlines():
        if line.startswith("v "):
            v.append([float(x) for x in line.split()[1:4]])
        elif line.startswith("g "):
            body = line.split()[1] == "body"
        elif line.startswith("f ") and body:
            q = [int(x.split("/")[0]) - 1 for x in line.split()[1:]]
            f += [q[:3]] + ([[q[0], q[2], q[3]]] if len(q) == 4 else [])
    return np.array(v) * 100, np.array(f)


def worn(folder: Path, body: np.ndarray) -> np.ndarray:
    """The points of a MakeHuman garment on the body, in millimetres. Every point hangs on three points of the body."""
    scale, rows, on = np.ones(3), [], False
    header = next(folder.glob("*.mhclo")).read_text(encoding="utf8").splitlines()
    if not any(x.strip().lower() == "# license cc0" for x in header[:12]):
        raise ValueError(f"Check the licence of {folder.name}.")
    for line in header:
        w = line.split()
        if line[1:7] == "_scale":
            k = "xyz".index(line[0])
            scale[k] = abs(body[int(w[1]), k] - body[int(w[2]), k]) / 100 / float(w[3])
        elif line.startswith("verts"):
            on = True
        elif on and len(w) == 9:
            rows.append([float(x) for x in w])
        elif on and w:
            break
    r = np.array(rows)
    return (body[r[:, :3].astype(int)] * r[:, 3:6, None]).sum(1) + r[:, 6:9] * scale * 100


def strips(folder: Path, body: np.ndarray) -> list[tuple[np.ndarray, np.ndarray]]:
    """The strips of a source mesh: the line along the middle from the root to the tip, and half of the way across at each of its rows."""
    v = worn(folder, body)
    faces = [[int(w.split("/")[0]) - 1 for w in line.split()[1:]] for line in next(folder.glob("*.obj")).read_text(encoding="utf-8-sig").splitlines() if line.startswith("f ")]
    g = nx.Graph()
    for f in faces:
        nx.add_cycle(g, f)
    out = []
    for part in nx.connected_components(g):
        s = g.subgraph(part)
        corners = [k for k in s if s.degree[k] == 2]
        ends = [(a, b) for a in corners for b in corners if a < b and s.has_edge(a, b)]
        if len(corners) != 4 or len(ends) != 2:
            continue  # the closed sheet under the strips
        a, b = max(ends, key=lambda e: v[list(e), 1].mean())
        da, db = (nx.single_source_shortest_path_length(s, k) for k in (a, b))
        left, right = (sorted((k for k in s if near[k] < far[k]), key=near.get) for near, far in ((da, db), (db, da)))
        left, right = v[left], v[right]
        out.append(((left + right) / 2, (right - left) / 2))
    return out


def ray(v: np.ndarray, f: np.ndarray, p, axes: tuple[int, int, int], far=1) -> np.ndarray:
    """The outermost point of a mesh at the place `p` in the plane of the first two axes. The third axis is the way to the eye."""
    a, b, d = (v[f[:, k]] for k in range(3))
    i, j, k = axes
    area = (b[:, i] - a[:, i]) * (d[:, j] - a[:, j]) - (b[:, j] - a[:, j]) * (d[:, i] - a[:, i])
    area = np.where(np.abs(area) < 1e-9, 1e9, area)
    s = ((p[0] - a[:, i]) * (d[:, j] - a[:, j]) - (p[1] - a[:, j]) * (d[:, i] - a[:, i])) / area
    t = ((b[:, i] - a[:, i]) * (p[1] - a[:, j]) - (b[:, j] - a[:, j]) * (p[0] - a[:, i])) / area
    q = a + s[:, None] * (b - a) + t[:, None] * (d - a)
    q = q[(s >= -1e-6) & (t >= -1e-6) & (s + t <= 1 + 1e-6)]
    return q[np.argmax(q[:, k] * far)]


def warp(theirs, ours) -> RBFInterpolator:
    """The smooth move that brings the places on MakeHuman's face to the same places on ours."""
    a, b = [], []
    for x, y, u, w in FRONT:
        for s in (-1, 1) if x else (1,):
            a.append(ray(*theirs, (s * x, y), (0, 1, 2)))
            b.append(ray(*ours, (s * u, w), (0, 1, 2)))
    for z, y, u, w in SIDE:
        for s in (-1, 1):
            a.append(ray(*theirs, (z, y), (2, 1, 0), s))
            b.append(ray(*ours, (u, w), (2, 1, 0), s))
    low = [(v, f[v[f][:, :, 1].max(1) < top]) for (v, f), top in ((theirs, 640), (ours, -90))]
    for z, u in BELOW:
        a.append(ray(*low[0], (0, z), (0, 2, 1)))
        b.append(ray(*low[1], (0, u), (0, 2, 1)))
    return RBFInterpolator(np.array(a), np.array(b), kernel="thin_plate_spline", smoothing=2.0)


class Beard(mesh.Hair):
    """The hair tools for a beard. The head and the body are open at the neck, and a beard lies around these openings."""

    def depth(self, p, body=False):
        d, q, n = super().depth(p, body)
        # A point beyond an open edge has its closest place on the edge, and the way to it does not follow the normal. Such a point is in the air.
        away = p - q
        beside = np.abs(project(away, n)) < 0.6 * np.linalg.norm(away, axis=1)
        return np.where(beside & (np.abs(d) > 3), np.abs(d), d), q, n


# ---- Where a beard grows ----

class Face:
    """Our male head with the places that a beard needs."""

    def __init__(self, hair: mesh.Hair) -> None:
        import build_head

        head = build_head.Head("male")
        self.hair, self.skin = hair, hair.skin
        ids = head.parts.skin_ids
        self.ids = ids
        g = c.gnm()
        lips = np.zeros(ids.max() + 1, bool)  # The last points belong to the body.
        lips[: len(g.group("upper_lip"))] = g.group("upper_lip") | g.group("lower_lip")
        self.v, self.f = self.skin.v, self.skin.f
        self.lips = cKDTree(self.v[lips[ids]])
        self.lip_low = self.v[lips[ids]]
        # No beard grows on the inner side of the lips and in the mouth, which the front view does not show.
        self.hidden = self.in_mouth(self.v)

    def in_mouth(self, p: np.ndarray) -> np.ndarray:
        out = np.zeros(len(p), bool)
        for i in np.nonzero((np.abs(p[:, 0]) < 40) & (p[:, 1] > -92) & (p[:, 1] < -58) & (p[:, 2] > 40))[0]:
            out[i] = ray(self.v, self.f, p[i], (0, 1, 2))[2] > p[i, 2] + 2.5
        return out

    def grows(self, p: np.ndarray, o: dict, wide=0.0) -> np.ndarray:
        """How thick the beard is at places on the skin, from 0 to 1. `wide` moves its outer edge outwards, for the painted hairs."""
        cheeks, horseshoe = o["cheeks"], o.get("shape") == "horseshoe"
        lip, above = self.lips.query(p, workers=4)[0], ramp(-66, -62.5, p[:, 1])
        # A slow wave moves the edge by up to two millimetres, so that it is not a drawn line.
        a = p * 0.21
        p = p + (0.5 if horseshoe else 1.1) * np.stack([np.sin(a[:, 1] * 2.3 + a[:, 2] + 1) + 0.8 * np.sin(a[:, 1] * 5.1 + a[:, 0]), np.sin(a[:, 0] * 2.1 + a[:, 2] * 1.3) + 0.8 * np.sin(a[:, 0] * 4.7 + 2), 0 * a[:, 0]], 1) * (p[:, 1:2] < -52)
        x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
        soft = 7.0
        # The moustache lies between the nose and the lip, and runs down past the corners of the mouth.
        top = np.interp(x, [0, 8, 16, 24, 31, 37], [-50, -49.5, -51, -56, -63, -72])
        moustache = ramp(top + 2 + wide, top - 3 + wide, y) * above * ramp(36 + wide, 29 + wide, x)
        side = ramp(41 + wide, 35 + wide, x) * ramp(23, 28, x) * ramp(-58, -66, y) * ramp(-125, -112, y)
        chin = ramp(-86 + wide * 0.4, -92 + wide * 0.4, y) * ramp(37 + wide, 28 + wide, x + 0.25 * np.maximum(0, -96 - y))
        # A small patch under the lower lip.
        patch = ramp(8.5, 4.5, x) * ramp(-80, -83, y) * ramp(-100, -94, y)
        front = np.maximum.reduce([moustache, side, chin, patch]) * ramp(88 - wide, 97 - wide, z)
        if horseshoe:
            # The two arms run from the moustache past the corners of the mouth to the edge of the jaw. The strip on the chin stands alone.
            wide = wide * 0.45
            arm = ramp(40.5 + wide, 36.5 + wide, x) * ramp(25.5 - wide, 28.5 - wide, x) * ramp(-58, -65, y) * ramp(-108 - wide, -102 - wide, y)
            half = np.interp(y, [-112, -100, -89, -81], [8.5, 8.0, 6.0, 4.6]) + wide
            strip = ramp(half + 1.2, half - 1.2, x) * ramp(-78.5, -81.5, y) * ramp(110.5 - wide, 115 - wide, z)
            front = np.maximum.reduce([moustache, arm, strip]) * ramp(80 - wide, 88 - wide, z)
        full = front
        if cheeks:
            upper = np.interp(z, [36, 44, 50, 58, 70, 85, 100, 112], [-22, -24, -32, -52, -64, -69, -68, -63]) + wide
            cheek = ramp(upper, upper - soft, y) * ramp(36, 41, z)
            cheek = cheek * np.where(y < -78, 1, ramp(27, 33, x))
            full = np.maximum(front, cheek)
        # Under the jaw the beard ends on the throat.
        throat = np.interp(z, [30, 45, 60, 75, 90, 110], [-78, -94, -110, -122, -140, -150]) - wide
        full = full * ramp(throat, throat + soft, y) * (ramp(60 - wide, 72 - wide, z) if not cheeks else 1)
        ear = (x > 73) & (z < 45) & (y > -66)
        return full * ramp(0.4, 2.2, lip) * ramp(-47.5, -49, y - 40 * (z < 100)) * ~ear


def spread(rng, face: Face, dense, gap: float, lip_gap=LIP_GAP) -> tuple[np.ndarray, np.ndarray]:
    """Places on the skin that lie about `gap` apart where the beard is thick, and farther apart where it is thin."""
    v, f = face.v, face.f
    a, b, d = v[f].transpose(1, 0, 2)
    here = (dense(v)[f].max(1) > 0.02) & (v[f][:, :, 2].min(1) > 25) & ~face.hidden[f].any(1)
    area = np.linalg.norm(np.cross(b - a, d - a), axis=1) * here
    n = int(area.sum() / min(gap, lip_gap) ** 2 * 14)
    t = rng.choice(len(f), n, p=area / area.sum())
    s, u = np.sqrt(rng.random(n)), rng.random(n)
    p = (1 - s)[:, None] * a[t] + (s * (1 - u))[:, None] * b[t] + (s * u)[:, None] * d[t]
    k = dense(p)
    # The strips of the moustache are short, so they must lie closer together.
    near = np.where((p[:, 1] > -68) & (np.abs(p[:, 0]) < 36) & (p[:, 2] > 95), min(gap, lip_gap), gap)
    keep: list[int] = []
    taken = np.zeros(n, bool)
    tree = cKDTree(p)
    for i in range(n):
        if taken[i] or k[i] < 0.06:
            continue
        keep.append(i)
        taken[tree.query_ball_point(p[i], near[i] / np.sqrt(max(k[i], 0.2)) * 0.82)] = True
    keep = np.array(keep)[~face.in_mouth(p[keep])]
    return p[keep], k[keep]


# ---- Strips on our face ----

def turn(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """The smallest turn that brings direction `a` to direction `b`."""
    w, k = np.cross(a, b), float(a @ b)
    m = np.array([[0, -w[2], w[1]], [w[2], 0, -w[0]], [-w[1], w[0], 0]])
    return np.eye(3) + m + m @ m / (1 + max(k, -0.99))


class Strands:
    """The source strips with their roots on our face."""

    def __init__(self, hair: mesh.Hair) -> None:
        body, faces = base_face()
        near = (body[faces][:, :, 1].min(1) > 575) & (body[faces][:, :, 1].max(1) < 760) & (np.abs(body[faces][:, :, 0]).max(1) < 95)
        theirs = c.Surface(body, faces[near])
        move = warp((body, faces[near]), (hair.skin.v, hair.skin.f[hair.skin.v[hair.skin.f][:, :, 2].min(1) > 10]))
        self.line, self.across, self.root, self.normal, self.kind = [], [], [], [], []
        for kind, name in enumerate(PIECES):
            for line, across in strips(SOURCE / name, body):
                for s in (1, -1):  # Each strip is also used in the mirror, because MakeHuman's face is even.
                    m = np.array([s, 1, 1])
                    foot, tri, _ = theirs.closest((line * m)[:1])
                    a, b, d = body[theirs.f[tri[0]]]
                    n = unit(np.cross(b - a, d - a))
                    self.line.append(line * m)
                    self.across.append(across * m)
                    self.root.append(foot[0])
                    self.normal.append(n * np.sign(n @ (foot[0] - [0, 660, 70])))
                    self.kind.append(kind)
        self.kind = np.array(self.kind)
        self.placed = move(np.array(self.root))
        self.moved = [move(q) for q in self.line]
        _, self.placed, self.normal_here = hair.closest(self.placed)
        self.trees = [(np.nonzero(self.kind == k)[0], cKDTree(self.placed[self.kind == k])) for k in (0, 1)]

    def near(self, p: np.ndarray, kind: int, rng) -> int:
        ids, tree = self.trees[kind]
        return int(ids[tree.query(p, k=10)[1][rng.integers(10)]])


def resample(q: np.ndarray, n: int) -> np.ndarray:
    d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
    return np.stack([np.interp(np.linspace(0, d[-1], n), d, x) for x in q.T], 1)


def whole(path: np.ndarray, most: np.ndarray) -> np.ndarray:
    """Finds the strips that kept their shape on the skin. In the fold beside the mouth the skin can throw a strip far out."""
    step = np.linalg.norm(np.diff(path, axis=1), axis=2)
    return (step.sum(1) < most) & (step.max(1) < 2.4 * most / step.shape[1])


def lay(hair: mesh.Hair, face: Face, bank: Strands, rng, p: np.ndarray, thick: np.ndarray, o: dict, rows: int, wide: float) -> None:
    """Puts a copy of a nearby source strip at each place `p`. The strip keeps its bend, becomes shorter, and lies over the skin."""
    p, thick = p[thick > 0.18], thick[thick > 0.18]  # The thinnest edge has only single hairs and painted hairs.
    x, y = np.abs(p[:, 0]), p[:, 1]
    lip_row = (y > -66) & (x < 31) & (p[:, 2] > 100)
    chin = ramp(-84, -100, y) * ramp(40, 22, x)
    jaw = ramp(-62, -84, y)
    low, high = o["long"]
    long = low + (high - low) * np.maximum(0.55 * jaw, chin)
    long = np.where(lip_row, np.interp(x, [0, 10, 24, 31], [9.5, 10.5, 14, 17]), long) * (0.42 + 0.58 * thick)
    tall = (1.6 + 2.4 * jaw + 4.0 * chin) * o["full"]
    tall = np.where(lip_row, 2.6, tall) * (0.35 + 0.65 * thick)
    k = np.linspace(0, 1, rows)
    pick = [bank.near(q, int(l), rng) for q, l in zip(p, lip_row)]
    _, foot, n0 = hair.closest(p)
    path = np.zeros((len(p), rows, 3))
    for i, j in enumerate(pick):
        q = resample(bank.line[j], rows)
        way = (q - q[0]) @ turn(bank.normal[j], n0[i]).T
        way /= max(np.linalg.norm(np.diff(way, axis=0), axis=1).sum(), 1e-6)
        if lip_row[i]:
            # The hairs of a moustache part in the middle and lean to the side.
            way += np.outer(k, [np.sign(p[i, 0]) * (0.18 + 0.5 * ramp(0, 26, x[i])), 0, 0])
            down = unit(np.array([np.sign(p[i, 0]) * (0.25 + 0.6 * ramp(0, 26, x[i])), -0.9, 0.1]))
            if unit(way[-1]) @ down < 0.7:
                way = 0.4 * way + 0.6 * np.outer(k, down)
        way += np.outer(k, rng.normal(0, 0.10, 3))
        path[i] = foot[i] + way * long[i] * rng.uniform(0.75, 1.2)
    level = rng.uniform(0.12, 1.0, len(p)) ** 0.8
    rise = 0.15 + (tall * level)[:, None] * np.sin(np.pi / 2 * np.clip(k * 1.15, 0, 1))[None] ** 0.9
    for _ in range(3):
        d, _, n = hair.closest(path)
        path += n * (rise - d)[..., None] * 0.9
    if "tuft" in o:
        # The hairs at the tip of the chin hang down freely.
        free = ramp(-97, -106, p[:, 1]) * ramp(13, 8, np.abs(p[:, 0]))
        fall = np.stack([-0.02 * p[:, 0], np.full(len(p), -1.0), rng.uniform(-0.05, 0.25, len(p))], 1) + rng.normal(0, 0.06, (len(p), 3))
        hanging = path[:, :1] + unit(fall)[:, None] * (k[None, :, None] * (o["tuft"] * rng.uniform(0.7, 1.15, len(p)))[:, None, None])
        path += (hanging - path) * (free[:, None] * np.clip(k * 2.5, 0, 1)[None])[..., None]
        long = np.where(free > 0.05, np.maximum(long, o["tuft"] * 1.2), long)
    good = whole(path, long * 1.25)
    p, thick, path = p[good], thick[good], path[good]
    n = hair.closest(path)[2]
    along = unit(np.gradient(path, axis=1))
    side = unit(np.cross(along, n))
    lean = rng.normal(0, 0.38, len(p))[:, None, None]
    side = unit(side * np.cos(lean) + n * np.sin(lean))
    width = wide * rng.uniform(0.8, 1.25, len(p))[:, None] * (0.55 + 0.45 * thick)[:, None] * (1 - 0.25 * k)[None]
    rim = thick + rng.normal(0, 0.10, len(p)) < 0.80
    card = np.where(rim, rng.integers(5, 8, len(p)), rng.integers(0, 5, len(p)))
    add(hair, face, p, path, side, n, width, [f"{o['cards']}{q}" for q in card], rng, part=0)


def hang(hair: mesh.Hair, face: Face, bank: Strands, rng, o: dict, share: float, rows: int, wide: float) -> None:
    """The source beard as it is, at its full length, on our face. It hangs in front of the throat and the chest."""
    ids = np.nonzero((bank.kind == 0) & (rng.random(len(bank.kind)) < share))[0]
    ids = ids[face.grows(bank.placed[ids], o) > 0.25]
    path = np.stack([resample(bank.moved[j], rows) for j in ids])
    foot = bank.placed[ids]
    k = np.linspace(0, 1, rows)
    # The strips start on the skin. In the source some of them start in the air, on top of the others.
    path += (foot - path[:, 0])[:, None] * ((1 - k)[None, :, None] ** 1.5) + rng.normal(0, 1.4, (len(ids), 1, 3)) * k[None, :, None]
    middle = ramp(48, 12, np.abs(foot[:, 0]))
    path += (path - path[:, :1]) * ((o["hang"] - 1) + 0.22 * middle * rng.uniform(-0.4, 1, len(ids)))[:, None, None]
    path[..., 0] *= 1 - 0.10 * k[None] ** 1.3 * ramp(-95, -160, path[..., 1])  # The tips gather in front of the chest.
    # In the source the beard points forwards, because its body leans back. Here its weight pulls it down.
    ahead = np.maximum(0, path[..., 2] - path[:, :1, 2])
    path[..., 2] -= ahead * 0.72 * ramp(-85, -125, path[..., 1])
    high = 0.3 + rng.uniform(0.3, 1.0, len(ids))[:, None] * 7 * np.clip(k * 1.6, 0, 1)[None]
    for _ in range(3):
        d, _, n = hair.closest(path)
        path += n * np.clip(high - d, 0, None)[..., None] * (path[..., 1:2] > -128)
        d, _, n = hair.closest(path, body=True)
        path += n * np.clip(high + 1.5 - d, 0, 40)[..., None] * (path[..., 1:2] < -110)
    n = unit(hair.closest(path)[2] * 0.5 + np.array([0, 0.15, 0.6]) + path * np.array([0.012, 0, 0]))
    along = unit(np.gradient(path, axis=1))
    side = unit(np.cross(along, n))
    lean = rng.normal(0, 0.35, len(ids))[:, None, None]
    side = unit(side * np.cos(lean) + n * np.sin(lean))
    width = wide * rng.uniform(0.8, 1.3, len(ids))[:, None] * (1 - 0.35 * k)[None]
    swing = ramp(-118, -190, path[..., 1]) * 0.6
    add(hair, face, foot, path, side, n, width, [f"long{q}" for q in rng.integers(0, 8, len(ids))], rng, part=0, swing=swing)


def add(hair, face: Face, root, path, side, n, width, cards, rng, part, swing=None) -> None:
    """Adds strips to the mesh. Every point follows the head point at the root of its strip.

    A strip that is narrower than its card shows only a part of the card, so that all hairs of the beard are equally thick."""
    count, rows = path.shape[:2]
    k = np.linspace(0, 1, rows)
    u = np.array([-1.0, 1.0])
    v = path[:, None] + u[None, :, None, None] * 0.5 * width[:, None, :, None] * side[:, None]
    normal = unit(n[:, None] + 0.35 * u[None, :, None, None] * side[:, None])
    grid = mesh.tris(mesh.quads(np.arange(2 * rows).reshape(2, rows)))
    f = (grid[None] + (np.arange(count) * 2 * rows)[:, None, None]).reshape(-1, 3)
    share = np.minimum(1, width.max(1) / np.array([CARDS[name][3] for name in cards]))
    left = (1 - share) * rng.random(count)
    flip = np.where(rng.random(count) < 0.5, 1, -1)
    uv = np.stack([strands.place(name, a + w * (1 + s * u[:, None]) / 2, k[None], CARDS) for name, a, w, s in zip(cards, left, share, flip)])
    _, tri, bary = face.skin.closest(root)
    source = face.ids[face.f[tri, bary.argmax(1)]]
    # All faces look outwards. The engine draws both sides of hair.
    a, b, d = (v.reshape(-1, 3)[f[:, i]] for i in range(3))
    back = project(np.cross(b - a, d - a), normal.reshape(-1, 3)[f].mean(1)) < 0
    f[back] = f[back][:, ::-1]
    swing = np.zeros((count, rows)) if swing is None else swing
    item = dict(v=v.reshape(-1, 3), uv=uv.reshape(-1, 2), n=normal.reshape(-1, 3), part=np.full(len(f), part, np.uint8), f=f,
                depth=np.full(2 * rows * count, 0.8), strand=np.broadcast_to(k, (count, 2, rows)).ravel().copy(),
                swing=np.broadcast_to(swing[:, None], (count, 2, rows)).ravel().copy(), source=np.repeat(source, 2 * rows))
    hair.items.append(item)


def loose(hair, face: Face, bank: Strands, rng, dense, o: dict, count: int) -> None:
    """Single hairs at the edge of the beard and over it. They are source strips with very few hairs in their picture."""
    p, thick = spread(rng, face, dense, o["gap"] * 0.8)
    edge = np.clip(1.15 - thick, 0.12, 1)
    pick = rng.choice(len(p), min(count, len(p)), replace=False, p=edge / edge.sum())
    p, thick = p[pick], thick[pick]
    rows = 5
    k = np.linspace(0, 1, rows)
    _, foot, n0 = hair.closest(p)
    path = np.zeros((len(p), rows, 3))
    inner = thick > 0.75
    long = np.zeros(len(p))
    for i in range(len(p)):
        j = bank.near(p[i], int(p[i, 1] > -66 and abs(p[i, 0]) < 31 and p[i, 2] > 100), rng)
        q = resample(bank.line[j], rows)
        way = (q - q[0]) @ turn(bank.normal[j], n0[i]).T
        way = way / np.linalg.norm(np.diff(way, axis=0), axis=1).sum() + np.outer(k, rng.normal(0, 0.22, 3))
        long[i] = rng.uniform(10, 16) * (1.2 if inner[i] else 0.6)
        path[i] = foot[i] + way * long[i]
    rise = 0.1 + np.where(inner, rng.uniform(4, 9, len(p)) * o["full"], rng.uniform(0.3, 1.6, len(p)))[:, None] * k[None] ** 0.8
    for _ in range(3):
        d, _, n = hair.closest(path)
        path += n * (rise - d)[..., None] * 0.9
    good = whole(path, long * 1.3 + 1) & (face.lips.query(p)[0] > 4)
    p, path, inner = p[good], path[good], inner[good]
    n = hair.closest(path)[2]
    side = unit(np.cross(unit(np.gradient(path, axis=1)), n))
    lean = rng.normal(0, 0.6, len(p))[:, None, None] * inner[:, None, None]
    side = unit(side * np.cos(lean) + n * np.sin(lean))
    width = np.where(inner, 5.0, 6.0)[:, None] * np.ones((1, rows))
    names = [f"wire{rng.integers(0, 4)}" if q else f"edge{rng.integers(0, 4)}" for q in inner]
    add(hair, face, p, path, side, n, width, names, rng, part=1)


# ---- The painted skin and the files ----

def paint(hair, face: Face, bank: Strands, rng, o: dict, folder: Path, size=4096) -> None:
    """Paints short hairs and dark skin under the beard in the layout of the head's picture. They go a few millimetres past the strips."""
    v, f = face.v, face.f
    uv = (hair.face["uv"] * [1, -1] + [0, 1]) * size - 0.5
    here = (v[f][:, :, 2].min(1) > 25) & ~face.hidden[f].any(1)
    soft = face.grows(v, o, wide=3.0)
    low = size // 4
    mask = np.zeros((low, low), np.float32)
    for t in np.nonzero(here & (soft[f].max(1) > 0.01))[0]:
        cv2.fillConvexPoly(mask, np.round((uv[f[t]] / 4) * 16).astype(np.int32), float(soft[f[t]].mean()), cv2.LINE_8, 4)
    mask = cv2.resize(cv2.GaussianBlur(cv2.dilate(mask, np.ones((3, 3), np.uint8)), (0, 0), 2.0), (size, size), interpolation=cv2.INTER_LINEAR) * 0.62
    dense = lambda q: face.grows(q, o, wide=5.0)  # noqa: E731
    p, thick = spread(rng, face, dense, 1.05)
    ways = np.zeros((len(p), 3))
    _, foot, n0 = hair.closest(p)
    direct = np.array([unit(resample(q, 4)[2] - q[0]) for q in bank.line])
    for kind in (0, 1):
        rows = ((p[:, 1] > -66) & (np.abs(p[:, 0]) < 31) & (p[:, 2] > 100)) == bool(kind)
        ids, tree = bank.trees[kind]
        near = ids[tree.query(p[rows], k=6)[1]]
        ways[rows] = direct[near].mean(1)
    ways = unit(ways + rng.normal(0, 0.28, ways.shape))
    ways = unit(ways - n0 * project(ways, n0)[:, None])
    k = np.linspace(0, 1, 5)
    long = rng.uniform(2.0, 4.5, len(p)) * (0.5 + 0.5 * thick)
    pts = foot[:, None] + ways[:, None] * (long[:, None] * k)[..., None]
    _, tri, bary = hair.skin.closest(pts.reshape(-1, 3))
    q = ((hair.face["uv"][f[tri]] * bary[..., None]).sum(1) * [1, -1] + [0, 1]) * size - 0.5
    q = q.reshape(len(p), len(k), 2)
    joined = np.linalg.norm(np.diff(q, axis=1), axis=2).max(1) < 40
    lines = np.zeros((size, size), np.uint8)
    level = rng.uniform(0.35, 0.95, len(p)) * ramp(0.02, 0.55, thick)
    at = np.round(q * 16).astype(np.int32)
    for i in np.nonzero(joined)[0]:
        for j in range(len(k) - 1):
            cv2.line(lines, tuple(at[i, j]), tuple(at[i, j + 1]), int(255 * level[i] * (1 - 0.6 * (j / 3) ** 2)), 2 if i % 2 and j < 2 else 1, cv2.LINE_AA, 4)
    mask = 1 - (1 - mask) * (1 - lines.astype(np.float32) / 255)
    Image.fromarray(np.round(np.clip(mask, 0, 1) * 255).astype(np.uint8)).save(folder / "skin_hair.png", compress_level=2)


def finish(hair: mesh.Hair) -> dict:
    """Joins the strips, keeps them out of the skin, and changes to metres."""
    m = hair.combine()
    hair.clear(m)
    m["v"] = (m["v"] + hair.origin) * 0.001
    for k in m:
        if k != "part":
            m[k] = m[k].astype(np.int32 if k in ("f", "source") else np.float32)
        assert np.isfinite(m[k]).all()
    # A second round moves the few faces that the first one leaves in the fold beside the mouth.
    hair.clear_faces(m)
    hair.clear_faces(m)
    # The first steps can pull a strip apart in the fold beside the mouth and at the ends of the neck. Such a strip is left out.
    f = m["f"]
    side = np.linalg.norm(m["v"][f] - m["v"][np.roll(f, 1, 1)], axis=2).max(1)
    strip = connected_components(coo_matrix((np.ones(2 * len(f)), (np.r_[f[:, 0], f[:, 1]], np.r_[f[:, 1], f[:, 2]])), shape=(len(m["v"]),) * 2), directed=False)[1]
    torn = np.isin(strip, strip[f[side > 1.7 * np.percentile(side, 97)][:, 0]])
    print("Torn strips", len(np.unique(strip[torn])))
    new = np.cumsum(~torn) - 1
    stay = ~torn[f[:, 0]]
    m = {k: q[stay] if k in ("f", "part") else q[~torn] for k, q in m.items()}
    m["f"] = new[m["f"]].astype(np.int32)
    return m


def build(name: str, out: Path, images=True) -> dict:
    o = STYLES[name]
    folder = out / name
    folder.mkdir(parents=True, exist_ok=True)
    mesh.ROOT = ROOT
    base = mesh.load_head("male", "male", False)
    levels = []
    for level in (0, 1):
        hair = Beard(name, "male", base, ORIGIN)
        if not level:
            face, bank = Face(hair), Strands(hair)
        rng = [np.random.default_rng(900 + k) for k in range(4)]
        dense = lambda q: face.grows(q, o)  # noqa: E731
        # The far version has fewer and wider strips with fewer rows.
        p, thick = spread(rng[0], face, dense, o["gap"] * (1.6 if level else 1.0), LIP_GAP * (1.2 if level else 1.0))
        lay(hair, face, bank, rng[1], p, thick, o, 4 if level else 6, o.get("wide", 5.8) * (1.8 if level else 1.0))
        if "hang" in o:
            hang(hair, face, bank, rng[2], o, 0.35 if level else 1.0, 5 if level else 9, 12.0 if level else 7.5)
        if not level:
            loose(hair, face, bank, rng[3], dense, o, o["loose"])
            paint(hair, face, bank, np.random.default_rng(77), o, folder)
        levels.append(finish(hair))
    np.savez_compressed(folder / "hair.npz", **levels[0])
    np.savez_compressed(folder / "hair_lod1.npz", **levels[1])
    source = [dict(name=n, author=["Rehman Polanski"], licence="CC0 1.0", url="https://creativecommons.org/publicdomain/zero/1.0/") for n in PIECES]
    changes = ("The strips of the two meshes lie on the male base head. Copies of them fill thin places, and most of them are shorter than in the source. "
               "The UVs, the pictures, the painted skin and the bone weights are new.")
    data = dict(name=name, label=o["label"], gender="male", head="male", kind="beard", sources=source, changes=changes, triangles=len(levels[0]["f"]), triangles_lod1=len(levels[1]["f"]),
                parts=["hair", "loose"], source="Each point follows the bones of the head point in `source`.", skin="skin_hair.png is the mask for the skin layer `stubble`.")
    (folder / "hair.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf8")
    (folder / "NOTICE.txt").write_text("The Viking beard and the Viking moustache are MakeHuman assets by Rehman Polanski.\nThe author released them under CC0 1.0.\n"
                                       "https://creativecommons.org/publicdomain/zero/1.0/\n\n" + changes + "\n", encoding="utf8")
    (folder / "hair_rm.txi").write_text("hair_shader 1\nhair_rough 0.50\nhair_shine 0.8\nhair_root 0.25\nhair_inside 1.0\nhair_vary 0.6\nhair_flow 1\n"
                                        f"hair_tint {o['tint'][0]:.2f} {o['tint'][1]:.2f} {o['tint'][2]:.2f}\n", encoding="ascii")
    if images:
        strands.make(folder, cards=CARDS, size=2048)
    return check(name, hair, levels)


def check(name: str, hair: mesh.Hair, levels: list[dict]) -> dict:
    """Makes sure that no strip is inside the skin."""
    report = dict(name=name)
    for level, m in enumerate(levels):
        v = m["v"].astype(float) * 1000 - hair.origin
        middle = v[m["f"]].mean(1)
        points = np.concatenate([v, middle])
        inside = [float(hair.depth(points[k], body)[0].min()) if k.any() else None for body, k in ((False, points[:, 1] > -160), (True, points[:, 1] < -95))]
        longest = np.linalg.norm(v[m["f"]] - v[np.roll(m["f"], 1, 1)], axis=2).max()
        report[f"level {level}"] = dict(triangles=len(m["f"]), longest_side_mm=round(float(longest), 1), loose=int((m["part"] == 1).sum()), head_mm=round(inside[0], 3), body_mm=inside[1] and round(inside[1], 3))
        assert inside[0] >= 0 and (inside[1] is None or inside[1] >= 0) and longest < 45, report
    print(report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("styles", nargs="+", choices=list(STYLES))
    parser.add_argument("--out", type=Path, default=ROOT)
    parser.add_argument("--cached", action="store_true", help="Keep the pictures that are already there.")
    args = parser.parse_args()
    for style in args.styles:
        build(style, args.out, not args.cached)
