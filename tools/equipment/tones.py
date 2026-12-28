"""Compares the colours of a finished garment with the original, and corrects them in the outfit file.

    python tones.py i2_m                     shows how far each layer is off, for all looks
    python tones.py i2_m tsl_01 tsl_04       only these looks
    python tones.py i2_m --write             also writes the corrected colours into outfits/i2_m.json
    python tones.py i2_m --pictures          compares the pictures of `finish.py` instead of the textures

No step of `rebuild.py` needs this tool. Run it after a garment has been built, and build the garment again after `--write`.

The tool draws our garment and the original with the eight cameras of `finish.py`, so it knows for each pixel which layer and which material it
shows. A place of the original belongs to the outermost layer that we have there. Pixels at a border are left out, and so are pixels of the
original whose colour belongs to something else, such as a strap on a sleeve. Then it compares our colour map with the texture of the original
at these places. In the same light a surface looks like the original when both have the same paint, so this needs no pictures from Studio.

With `--pictures` it reads `finished/<row>/sheet.png` instead. The numbers of a picture are not the light of the scene, because the game puts a
curve over them (`agx` in `rolloff.wesl`). `scene` takes this curve away. What is left is a straight line: light = lamp x (paint + shine). The
lamp is another one for each layer and each view, and it is known from our own picture and our own map. This way is only right when the
pictures belong to the maps in the build folder. Some originals get less light than others (`DIMMED`), and there the picture decides.

The shine is what a black surface still sends back. Our cloth has the same shine as the original. Leather has about four times as much, and
gloves have eight times as much, so no paint makes them as dark as a nearly black original. Their paint gets a little darker than that of the
original for this reason (`HELP`). The strongest channel of a colour never gets darker than `LOW`, the
two others never darker than `DEEP`, and none of them gets darker than these numbers if it already is. The table marks such a colour with "shine".

The colour of the first look stands in its `materials`, and those of the others go into its field `by_hand` (see `looks.py`). All parts that have the
same material and nearly the same colour now get one colour together, unless a big part clearly has another hue in the original, such as the
cuffs of a coat. A thing that is too small or too narrow to be measured, such as a lace, gets darker by half as much as the big things around
it. A cloth that would get more than `FAR` times brighter keeps its colour, because the original has something else at that place. Steel has no
colour of its own and stays. A plate with a plain colour changes by a quarter at most.

A plate with a painted look takes its colour from the painting, and the colour in the outfit file hardly matters there. For such a look the
tool writes the field `tones`, which `overpaint.py` reads. It makes dark places of the painting darker by another factor than bright ones.

`labels` needs the graphics card and about a minute for a garment that is new here, so start the tool through the queue. It keeps the answer
in `tmp/tones`, and the next run needs about half a minute for each look.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re

import numpy as np
from PIL import Image

import onto_body
import originals
import outfit_file
import render_cpu
from common import BUILD, EQ, read_json, say

CELL, HEAD, LINE = 620, 56, 40          # the sheet of `finish.py`
FOV, PITCH = 26.0, 3.0
SIDES = {"front": 0, "left": 90, "back": 180, "right": -90}
CLOSE = {"chest": (1.30, 1.5, -20), "hips": (0.95, 1.5, 25), "legs": (0.42, 1.7, -25), "back": (1.22, 1.6, 160)}
KEEP = EQ / "tmp" / "tones"
LOW, DEEP = 0.07, 0.02                  # the darkest numbers that this tool writes down: for the strongest channel of a colour, and for the two others
SHINE = {"leather": 0.015, "worn_leather": 0.015, "hide": 0.015, "glove": 0.035, "rubber": 0.015}          # measured on robe I2; cloth has 0.004
OWN = 0.45, 5000                        # a part gets a colour of its own when its hue is off by this logarithm and it shows at least so many pixels
FEW = 2500                              # a group with fewer pixels cannot be measured. It changes as much as the big ones do
WIDE = 0.50, 0.60                       # A part counts as narrow when less than this is left without its border. The second number is for a part that gets another hue
SHARES = 4, 12, 25, 40, 55, 70, 85, 96   # the shares of the places of a painting, from dark to bright, that `toned` compares
AS_FAR = 0.8                            # So much of a difference goes away there. The original has painted shadows, so its dark places are not copied fully
PART = 0.75, 1.15                       # the limits for the factor of one plate
Y = np.array([0.2126, 0.7152, 0.0722])
INSET = np.array([[0.842479062253094, 0.0423282422610123, 0.0423756549057051], [0.0784335999999992, 0.878468636469772, 0.0784336], [0.0792237451477643, 0.0791661274605434, 0.879142973793104]])
OUTSET = np.array([[1.19687900512017, -0.0528968517574562, -0.0529716355144438], [-0.0980208811401368, 1.15190312990417, -0.0980434501171241], [-0.0990297440797205, -0.0989611768448433, 1.15107367264116]])
SHINES = 0.004                          # what the paint of an original sends back as shine
HELP = 0.6                              # So dark, as a share of the original, may a paint get at most because our leather has more shine
GLOW = 1.0                              # the lamp of Studio on a usual place, if there is no picture
DIMMED = {"pfbnm": 0.59}                # originals whose model takes less light than others (`diffuse` in its file)
FAR = 3.0                               # a cloth that would get so many times brighter has something else at its place in the original. It keeps its colour


def step(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def shown(light: np.ndarray) -> np.ndarray:
    """What the screen shows of the light of a scene, from 0 to 1. It is `agx` of `rolloff.wesl`, and a change there needs the same change here."""
    x = np.maximum(light, 0)
    most = x.max(-1, keepdims=True)
    w = 0.06 + 0.42 * step(2.4, 10, most)
    v = x + (x @ INSET - x) * w
    m = np.clip(v * (2.38 * v + 0.095) / (v * (2.34 * v + 0.63) + 0.155), 0, 1)
    m = np.clip(m + (m @ OUTSET - m) * w * (1 - 0.55 * step(1.6, 6.5, most)), 0, 1)
    out = m ** (1 / 2.2)
    out = np.clip(out + (out * out * (3 - 2 * out) - out) * 0.28 * step(0.08, 0.26, (out @ Y)[..., None]), 0, 1)
    grey = (out @ Y)[..., None]
    return np.clip(grey + (out - grey) * (1 + 0.07 * step(0.06, 0.24, grey) * (1 - 0.60 * step(0.84, 0.99, grey))), 0, 1)


def scene(screen: np.ndarray) -> np.ndarray:
    """The light that the screen shows like this. Each step brings the picture of the answer closer to `screen`."""
    want = np.maximum(np.asarray(screen, float), 0.5 / 255)
    x = want**2.2 * 1.2 + 1e-4
    for _ in range(40):
        x = np.clip(x * (want / np.maximum(shown(x), 1e-5)) ** 1.6, 1e-6, 50)
    return x


def cameras(side):
    k = 0.0 if side == "f" else 0.05
    return [(0.90 + k, 4.3, y) for y in SIDES.values()] + [(h + k, d, y) for h, d, y in CLOSE.values()]


def draw(meshes, cam, size=CELL):
    """Which triangle each pixel shows, and its place in it. The answer has the numbers of the triangles, counted over all meshes."""
    high, far, yaw = cam
    a, b = np.radians(yaw), np.radians(PITCH)
    back = np.array([np.sin(a) * np.cos(b), np.sin(b), np.cos(a) * np.cos(b)])
    right = np.array([np.cos(a), 0, -np.sin(a)])
    up, eye, k = np.cross(back, right), np.array([0, high, 0]) + far * back, 1 / np.tan(np.radians(FOV / 2))
    deep, ids, first, all_ = np.full((size, size), render_cpu.FAR, np.float32), np.zeros((size, size), np.int64), 0, []
    for v, f in meshes:
        q = np.asarray(v, float) - eye
        z = -(q @ back)
        x, y = k * (q @ right) / z, k * (q @ up) / z
        px, py = (np.floor((c + 1) * size * render_cpu.STEPS / 2 + 0.5).astype(np.int64) for c in (x, y))
        render_cpu.draw(px, py, -1 / z, np.asarray(f, np.int64), np.arange(len(f)), first, size, deep, ids)
        all_.append(np.c_[(x + 1) * size / 2, (y + 1) * size / 2, 1 / z][f])
        first += len(f)
    c = np.concatenate(all_)
    yy, xx = np.nonzero(ids)
    t = ids[yy, xx] // 2 - 1
    p = np.c_[xx + 0.5, yy + 0.5]
    A, B, C = (c[t, i, :2] for i in range(3))
    cross = lambda u, v: u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0]  # noqa: E731
    area = cross(B - A, C - A)
    w = np.c_[cross(B - p, C - p), cross(C - p, A - p), cross(A - p, B - p)] / area[:, None]
    w = w * c[t, :, 2]
    return size - 1 - yy, xx, t, w / w.sum(1, keepdims=True)


def turn_to(a, b):
    a, b = a / np.linalg.norm(a), b / np.linalg.norm(b)
    v, c = np.cross(a, b), a @ b
    k = np.array([[0, -v[2], v[1]], [v[2], 0, -v[0]], [-v[1], v[0], 0]])
    return np.eye(3) + k + k @ k / (1 + c)


def hang(side, v, weight, bones, out=0.0):
    """Puts the arms as in the game's rest clip. Our body stands with its arms a little higher. The original was built in that pose."""
    j, want = onto_body.skin(side).joints, onto_body.base(side)[0].joints
    v0, v = np.asarray(v, float), np.asarray(v, float).copy()
    for e, first in (("_l", "l"), ("_r", "r")):
        s, el, h = (j[k + e] for k in ("upperarm", "forearm", "hand"))
        a = turn_to(el - s, want["forearm" + e] - want["upperarm" + e])
        o = np.radians(out) * (1 if e == "_l" else -1)
        a = np.array([[np.cos(o), -np.sin(o), 0], [np.sin(o), np.cos(o), 0], [0, 0, 1]]) @ a
        b = turn_to(h - el, want["hand" + e] - want["forearm" + e])
        el2 = s + a @ (el - s)
        # The skin of the newer bodies hangs mostly on helper bones, such as lhlp_upper0_g.
        up = [k for k, n in enumerate(bones) if n.startswith((first + "bicep", first + "hlp_upper", first + "hlp_shoulder", first + "hlp_meshu"))]
        low = [k for k, n in enumerate(bones) if n[0] == first and any(x in n for x in ("forearm", "hand_g", "fngr", "thumb", "elbow", "hlp_fore", "hlp_wrist", "hlp_finger", "hlp_meshf", "hlp_meshh"))]
        wu, wl = weight[:, up].sum(1, keepdims=True), weight[:, low].sum(1, keepdims=True)
        v += wu * ((v0 - s) @ a.T + s - v0) + wl * ((v0 - el) @ b.T + el2 - v0)
    return v


def skin_weight(side, v):
    """Weights of our naked body for `hang`. Only the arms matter."""
    j = onto_body.skin(side).joints
    out = np.zeros((len(v), 4))
    for c, e, s in ((0, "_l", 1), (2, "_r", -1)):
        a, b, h = (j[k + e] for k in ("upperarm", "forearm", "hand"))
        d = (b - a) / np.linalg.norm(b - a)
        d2 = (h - b) / np.linalg.norm(h - b)
        far = np.minimum(*(np.linalg.norm(v - p - np.clip((v - p) @ x, 0, long)[:, None] * x, axis=1) for p, x, long in ((a, d, np.linalg.norm(b - a)), (b, d2, 0.5))))
        t = np.clip(((v - a) @ d + 0.02) / 0.06, 0, 1) * (v[:, 0] * s > 0.12) * (far < 0.12)
        l = np.clip(((v - b) @ d2 + 0.02) / 0.04, 0, 1) * t
        out[:, c], out[:, c + 1] = t - l, l
    return out, ["lbicep", "lforearm", "rbicep", "rforearm"]


def labels(name):
    """The layer and the material of each dot of the texture, and the place of the dots on our body. Only the details of the first look count."""
    path = BUILD / name / "light.npz"
    o = outfit_file.load(name)
    first = o["looks"][0]
    details = [d for d in first.get("details", []) if first["name"] in d.get("looks", [first["name"]])]
    key = hashlib.md5(json.dumps([path.stat().st_mtime, path.stat().st_size, str(path), details, o["parts"]]).encode()).hexdigest()[:12]
    kept = KEEP / f"{name}_{key}.npz"
    if not kept.is_file():
        import looks
        import maps
        from canvas import Canvas

        c = Canvas(name, 0, 1024)
        maps.relief(c, details)
        names = [looks.shared(n) for n in c.names] + ["suit"]
        both = c.part.cpu().numpy() * 1000 + c.kind.cpu().numpy()
        own = np.unique(both)
        keys = [f"{names[k // 1000]}/{c.kinds[k % 1000]}" for k in own]
        some = sorted(set(keys))
        number = np.array([some.index(k) for k in keys])[np.searchsorted(own, both)]
        for n, i in c.stripes():
            for k in np.unique(c.kind[i].cpu().numpy()):
                q = f"{looks.shared(n)}/{c.kinds[k]}"
                if q not in some:
                    some.append(q)
                number[i[c.kind[i] == int(k)].cpu().numpy()] = some.index(q)
        index = c.index.cpu().numpy()
        img = np.where(index >= 0, number[index], -1).astype(np.int16)
        near = c.uncovered().cpu().numpy() > 0.5
        KEEP.mkdir(parents=True, exist_ok=True)
        for old in KEEP.glob(f"{name}_*.npz"):
            old.unlink()
        tmp = kept.with_suffix(".tmp.npz")
        np.savez_compressed(tmp, keys=np.array(some), img=img, pos=c.pos.cpu().numpy().astype(np.float32), nor=c.fine.cpu().numpy().astype(np.float32), number=number.astype(np.int16), near=near)
        os.replace(tmp, kept)
    with np.load(kept) as z:
        return {k: z[k] for k in z.files}


def inner(on: np.ndarray, away: int) -> np.ndarray:
    from scipy.ndimage import binary_erosion

    return binary_erosion(on, iterations=away)


def look_at(img, uv):
    h, w = img.shape[:2]
    x, y = np.floor(uv[:, 0] % 1 * w).astype(int).clip(0, w - 1), np.floor((1 - uv[:, 1] % 1) * h).astype(int).clip(0, h - 1)
    return img[y, x]


class Side:
    """What the eight pictures of one body show. It is the same for all looks, except for the model of the original."""

    def __init__(self, name, model):
        self.name, self.side = name, name[-1]
        o, l = outfit_file.load(name), labels(name)
        self.keys = [str(k) for k in l["keys"]]
        with np.load(BUILD / name / "light.npz") as z:
            v, at, f, uv, w, bones = z["v"], z["k0"], z["f0"], z["uv0"], z["weight"], [str(b) for b in z["bones"]]
        body = onto_body.skin(self.side)
        v = hang(self.side, v, w, bones, o.get("arms_out", 0))[at]
        skin = hang(self.side, body.v, *skin_weight(self.side, body.v), o.get("arms_out", 0))
        g = originals.garment(*model)
        carried = onto_body.carry(self.side, g.v)
        if o.get("centre_legs"):
            carried = onto_body.centre_legs(self.side, carried, g.f)
        fn = np.cross(carried[g.f[:, 1]] - carried[g.f[:, 0]], carried[g.f[:, 2]] - carried[g.f[:, 0]])
        fn /= np.maximum(np.linalg.norm(fn, axis=1, keepdims=True), 1e-12)
        number_of = outer(carried, g.f, fn, l)
        self.ours, self.uv, self.theirs, self.their_uv = [], [], [], []
        for cam in cameras(self.side):
            y, x, t, b = draw([(v, f), (skin, body.f)], cam)
            pic, tex = np.full((CELL, CELL), -1, np.int16), np.zeros((CELL, CELL, 2))
            m = t < len(f)
            q = (uv[f[t[m]]] * b[m][..., None]).sum(1)
            pic[y[m], x[m]], tex[y[m], x[m]] = look_at(l["img"], q), q
            self.ours.append(pic), self.uv.append(tex)
            y, x, t, b = draw([(g.v * [-1, 1, -1], g.f)], cam)
            pic, tex = np.full((CELL, CELL), -1, np.int16), np.zeros((CELL, CELL, 2))
            pic[y, x] = number_of((carried[g.f[t]] * b[..., None]).sum(1), t)
            tex[y, x] = (g.uv[g.fuv[t]] * b[..., None]).sum(1)
            self.theirs.append(pic), self.their_uv.append(tex)
        self._masks()

    def _masks(self):
        """For each picture and each label: the pixels of our picture, and those of the original. Pixels at a border are left out. Where both
        pictures show the same label at the same place, only these places count."""
        self.masks = []
        kinds = [k.split("/")[1] for k in self.keys]
        number = np.array([kinds.index(k) for k in kinds] + [-1])          # the last one is for pixels without a label (-1)
        for i, (a, b) in enumerate(zip(self.ours, self.theirs)):
            # Two parts of the same cloth have no border between them.
            whole = {k: (inner(number[a] == k, 2), inner(number[b] == k, 2)) for k in set(number.tolist()) - {-1}}
            for k, key in enumerate(self.keys):
                m, q = a == k, b == k
                if m.sum() < 60 or q.sum() < 60:
                    continue
                before = m.sum(), q.sum()
                m, q = m & whole[number[k]][0], q & whole[number[k]][1]
                wide = min(m.sum() / before[0], q.sum() / before[1])
                both = m & q
                if both.sum() > max(60, 0.3 * min(m.sum(), q.sum())):
                    m = q = both
                if m.sum() >= 40 and q.sum() >= 40:
                    self.masks.append((i, key, np.nonzero(m), np.nonzero(q), wide))


def outer(x, f, n, l, count=60000, wide=0.008, reach=0.06):
    """Tells for places of the original on our body which label our outermost layer has there. One sheet of the original often stands for
    several of our layers, such as a skirt over trousers, and it always shows the outer one."""
    from scipy.spatial import cKDTree
    rng = np.random.default_rng(1)
    size = np.linalg.norm(np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]]), axis=1)
    t, w = rng.choice(len(f), count, p=size / size.sum()), rng.random((count, 2))
    w = np.where(w.sum(1, keepdims=True) > 1, 1 - w, w)
    p, m = (x[f[t]] * np.c_[1 - w.sum(1), w][..., None]).sum(1), n[t]
    some = np.random.default_rng(2).permutation(len(l["pos"]))[:200000]
    q, qn, num = l["pos"][some].astype(float), l["nor"][some].astype(float), l["number"][some]
    tree = cKDTree(q)
    best, high = np.full(count, -1, np.int16), np.full(count, -np.inf)
    for step in np.arange(-0.03, reach + 1e-9, 0.01):          # along the normal, from the inside to the outside
        far, near = tree.query(p + step * m, k=4, distance_upper_bound=wide + 0.003)
        for c in range(4):
            ok = np.isfinite(far[:, c])
            j = near[ok, c]
            i = np.nonzero(ok)[0]
            up = ((q[j] - p[i]) * m[i]).sum(1)
            good = ((qn[j] * m[i]).sum(1) > 0.3) & (up > high[i])
            best[i[good]], high[i[good]] = num[j[good]], up[good]
    ask = cKDTree(np.c_[p, 0.05 * m])
    return lambda at, tri: best[ask.query(np.c_[at, 0.05 * n[tri]])[1]]


def tiles(row: dict, side: str) -> list:
    """The eight pairs of pictures of one body: the original and ours."""
    with Image.open(EQ / "finished" / row["row"] / "sheet.png") as p:
        a = np.asarray(p.convert("RGB"))
    half = "mf".index(side) if len(row["models"]) == 2 else 0
    top = lambda i, e: HEAD + (half * 4 + i // 4 * 2 + e) * (CELL + LINE) + LINE  # noqa: E731
    return [[a[top(i, e) :][:CELL, i % 4 * CELL :][:, :CELL] / 255 for e in (0, 1)] for i in range(8)]


def usual(a: np.ndarray, reach: float = 0.16) -> np.ndarray:
    """Which places show the usual colour. Shades of one cloth lie close together, from its shadows to its bright folds, so they form one
    chain of colours. Another thing that only looks through has colours of its own with a gap in between. Hue counts fully and brightness at a third."""
    from scipy.sparse.csgraph import connected_components
    from scipy.spatial import cKDTree

    d = np.log(a + 0.006)
    x = np.c_[d - d.mean(-1, keepdims=True), d.mean(-1) / 3]
    some = x[np.unique(np.linspace(0, len(x) - 1, min(900, len(x))).astype(int))]
    near = np.sqrt(((some[:, None] - some[None]) ** 2).sum(-1)) < reach
    core = some[near.sum(1) >= max(3, 0.03 * len(some))]
    if not len(core):
        return np.ones(len(x), bool)
    _, group = connected_components(np.sqrt(((core[:, None] - core[None]) ** 2).sum(-1)) < reach)
    main = core[group == np.bincount(group).argmax()]
    return cKDTree(main).query(x)[0] < 1.5 * reach


def thin(places: tuple, most: int = 1500) -> tuple:
    """At most so many of the places, spread evenly."""
    k = np.unique(np.linspace(0, len(places[0]) - 1, min(most, len(places[0]))).astype(int))
    return tuple(p[k] for p in places)


def numbers(o: dict, look: dict) -> dict:
    """The colour that each part has in this look now."""
    own, out = look.get("colours", {}), dict(look.get("colours", {}))
    for p in o["keys"]:
        c = own.get(p) or look["materials"].get(p.split("/")[1], {}).get("colour")
        if c:
            out[p] = c
    return out


def measured(s: "Side", row: dict, look: dict) -> list:
    """For each layer in each picture: our paint, our light and the lights of the original."""
    with Image.open(BUILD / s.name / "maps" / look["name"] / "0_colour.png") as p:
        a = np.asarray(p.convert("RGBA").resize((1024, 1024 * p.size[1] // p.size[0]), Image.BOX), float)[..., :3]
    paint, out = (a / 255) ** 2.2, []
    pics = tiles(row, s.side)
    for i, key, m, q, wide in s.masks:
        mine, his = thin(m), thin(q)
        out.append((key, i, look_at(paint, s.uv[i][mine]).mean(0), scene(pics[i][1][mine]).mean(0), scene(pics[i][0][his]), min(len(m[0]), len(q[0])), wide))
    return out


def by_texture(s: "Side", look: dict, model: tuple) -> list:
    """Like `measured`, but without pictures of Studio: the paint of the original comes from its texture. `GLOW` stands for the lamp."""
    with Image.open(BUILD / s.name / "maps" / look["name"] / "0_colour.png") as p:
        a = np.asarray(p.convert("RGBA").resize((1024, 1024 * p.size[1] // p.size[0]), Image.BOX), float)[..., :3]
    paint, out = (a / 255) ** 2.2, []
    his_paint = np.asarray(originals.picture(look["game"] if "game" in look else model[0], look["texture"])[..., :3], float) ** 2.2 * DIMMED.get(model[1], 1.0) ** 2.2
    shine = {key: shine_of(look, key) for key in s.keys}
    for i, key, m, q, wide in s.masks:
        mine, his = thin(m), thin(q)
        ours = look_at(paint, s.uv[i][mine]).mean(0)
        out.append((key, i, ours, GLOW * (ours + shine[key]), GLOW * (look_at(his_paint, s.their_uv[i][his]) + SHINES), min(len(m[0]), len(q[0])), wide))
    return out


def shine_of(look: dict, key: str) -> float:
    kinds, kind = look["materials"], key.split("/")[1]
    while kind not in SHINE and kinds.get(kind, {}).get("like", kind) != kind:
        kind = kinds[kind]["like"]
    return SHINE.get(kind, SHINES)


def repainted(name: str, look: dict) -> bool:
    """Whether the plates of this look take their whole colour from painted pictures (`lay_whole` in `overpaint.py`)."""
    return "colours" in look and bool(look.get("painted", 1.0)) and (BUILD / name / f"detail_{look['name']}.npz").is_file()


def toned(s: "Side", look: dict, model: tuple) -> dict:
    """What `tones` in the outfit file says about the painted plates of a look: a curve for all of them, and a factor for each part that is
    still too bright or too dark after it. Each part of the original is compared with ours by the shares of its dark and bright places. So it
    does not matter that a line of the painting lies at another place."""
    import looks

    with Image.open(BUILD / s.name / "maps" / look["name"] / "0_colour.png") as p:
        a = np.asarray(p.convert("RGBA").resize((1024, 1024 * p.size[1] // p.size[0]), Image.BOX), float)[..., :3]
    his = np.asarray(originals.picture(look.get("game", model[0]), look["texture"])[..., :3], float) ** 2.2 * DIMMED.get(model[1], 1.0) ** 2.2
    bright, both = (lambda x: 255 * (x @ Y) ** (1 / 2.2)), {}
    for i, key, m, q, _ in s.masks:
        if looks.hard(look["materials"], key.split("/")[1]):
            x = both.setdefault(key, ([], []))
            x[0].append(bright(look_at(his, s.their_uv[i][q]))), x[1].append(bright(look_at((a / 255) ** 2.2, s.uv[i][m])))
    if not both:
        return {}
    both = {k: tuple(np.concatenate(v) for v in x) for k, x in both.items()}
    if before := look.get("tones", {}).get(look["name"]):
        # The maps already hold the tones of the outfit file. The new ones start from the painting itself, so the old ones are taken out first.
        x, y = np.array(before[""], float).T
        grid = np.arange(256.0)
        after = np.maximum.accumulate(grid * np.interp(grid, x, y / x))
        both = {k: (h, np.interp(u / before.get(k, 1.0), after, grid)) for k, (h, u) in both.items()}
    h, u = (np.percentile(np.concatenate([x[k] for x in both.values()]), SHARES) for k in (0, 1))
    f = np.exp(AS_FAR * np.log(np.maximum(h, 1) / np.maximum(u, 1))).clip(0.42, 1.1)
    out = {"": [[round(float(x)), round(float(x * y))] for x, y in zip(u, f)]}
    for key, (h, x) in both.items():
        if len(x) >= FEW:
            h, x = (np.maximum(np.percentile(v, (25, 50, 75, 90)), 8) for v in (h, x * np.interp(x, u, f)))
            off_by = np.log(h / x)
            much = float(np.exp(AS_FAR * off_by.mean()).clip(*PART))
            # A plate that is black and white in the original and grey in ours would lose its white places through a factor below one.
            if abs(much - 1) > 0.04 and off_by[:2].mean() * off_by[2:].mean() > 0:
                out[key] = round(much, 2)
    return out


def grouped(now: dict, look: dict) -> list:
    """The parts whose colour belongs together: the same material, and nearly the same colour now. All plates of one material are one group."""
    import looks

    out = []
    for key, c in now.items():
        kind, d = key.split("/")[1], np.log(np.asarray(c, float) ** 2.2 + 0.004)
        same = next((g for g in out if g[0] == kind and (looks.hard(look["materials"], kind) or np.abs(g[1] - d).max() < 0.35)), None)
        same[2].append(key) if same else out.append((kind, d, [key]))
    return [(kind, keys) for kind, _, keys in out]


def corrected(s: "Side", o: dict, look: dict, found: list) -> list:
    """A row of the table for each group of parts. `factor` says how much the paint of a part changes, in linear numbers."""
    import looks

    now, out, small = numbers(o, look), [], []
    lin = lambda k: np.asarray(now[k], float) ** 2.2  # noqa: E731
    pic = lambda a, lamp, shine: shown(np.maximum(lamp * (a + shine), 0))  # noqa: E731
    for kind, keys in grouped(now, look):
        plate = looks.hard(look["materials"], kind)
        if look["materials"].get(kind, {}).get("like", kind) not in looks.DYED and not plate and kind != "suit" or plate and repainted(s.name, look):
            continue
        paints, lamps, whose, weight, mine, wide = [], [], [], [], [], []
        shine = shine_of(look, keys[0])
        for key, _, paint, ours, his, n, w in found:
            if key in keys:
                wide.append((w, n))
                lamp = ours / (paint + shine)
                paints.append(his / lamp - shine), lamps.append(np.tile(lamp, (len(his), 1))), whose.append(np.full(len(his), keys.index(key)))
                weight.append(np.full(len(his), n / len(his))), mine.append(np.tile(paint, (len(his), 1)))
        wide = np.average([w for w, _ in wide], weights=[n for _, n in wide]) if wide else 0
        if sum(w.sum() for w in weight) < FEW or wide < WIDE[0]:
            small.append((kind, keys))
            continue
        paints, lamps, whose, weight, mine = (np.concatenate(x) for x in (paints, lamps, whose, weight, mine))

        def one(on, names):
            w = (weight * on)[:, None] / (weight * on).sum()
            want, old, lamp = ((x * w).sum(0) for x in (paints, mine, lamps))
            if shine > SHINES:
                # The paint keeps the hue of the original and only gets darker. The grey shine lies over it and makes it paler, so the strongest
                # channel gets more, until it has the same share in the light as in the original.
                his = np.maximum(want + shine - SHINES, 1e-4)
                want, top = his * np.clip(want @ Y / (his @ Y), HELP, 1), int(np.argmax(his))
                want[top] = max(want[top], (his[top] + SHINES) / (his @ Y + SHINES) * (want @ Y + shine) - shine)
            size = np.bincount(whose, weight * on, len(keys))
            was = sum(size[keys.index(k)] * lin(k) for k in names) / sum(size[keys.index(k)] for k in names)
            new = was * np.maximum(want, 1e-4) / np.maximum(old, 1e-4)          # a painting and the weave multiply the colour
            if plate:
                new = np.clip(new, was / 1.25, was * 1.25)
            # The strongest channel stays at `LOW`, so black cloth still shows its weave. The two others may go down to `DEEP`. A dark brown or
            # a dark red gets a tinge of violet otherwise.
            low = np.minimum(DEEP**2.2, was)
            held = new < low
            new = np.maximum(new, low)
            top = min(LOW**2.2, was.max())
            if new.max() < top:
                new, held = new * top / new.max(), held | True
            new *= min(1.0, 0.72 / new.max())
            # Plates keep the small differences between them. The parts of one cloth get one colour.
            parts = {k: lin(k) * new / was if plate else new for k in names}
            out.append({"parts": names, "kind": kind, "pixels": int((weight * on).sum()), "was": now[names[0]], "new": {k: written(c) for k, c in parts.items()}, "shine": bool(held.any()),
                        "ours": pic(old, lamp, shine), "original": pic(want, lamp, shine), "after": pic(old * new / was, lamp, shine), "plate": plate, "factor": new / was, "mean": new})
            return want

        whole = one(usual(np.maximum(paints, 0) + shine), keys)
        if not plate and (out[-1]["mean"] @ Y + 0.004) / (lin(keys[0]) @ Y + 0.004) > FAR:
            print(f"  {keys[0]} (with {len(keys) - 1} more) keeps its colour, because the original seems to show something else there: {written(out[-1]['mean'])}")
            out.pop()
            continue
        hue = np.log(out[-1]["factor"])
        if wide < WIDE[1] and np.abs(hue - hue.mean()).max() > 0.35:
            # A piping, a lace or a rib is so narrow that the original often shows its neighbour at this place.
            out.pop()
            small.append((kind, keys))
            continue
        if "colours" in look and len(keys) > 1 and not plate:
            row = out[-1]
            for k, key in enumerate(keys):
                on = (whose == k) & usual_of(paints, whose == k, shine)
                if (weight * on).sum() < OWN[1]:
                    continue
                w = (weight * on)[:, None] / (weight * on).sum()
                away = np.log(np.maximum((paints * w).sum(0), 0) + 0.004) - np.log(np.maximum(whole, 0) + 0.004)
                if np.abs(away - away.mean()).max() > OWN[0]:          # A shadow in the original is no other colour, so only the hue counts.
                    one(on, [key])
                    del row["new"][key]
    # What is too small or too narrow to be measured gets darker or brighter as the measured things of its kind do, and keeps its hue.
    for kind, keys in small:
        plate = looks.hard(look["materials"], kind)
        big = [r for r in out if r["pixels"] >= FEW and r["plate"] == plate]
        if not big:
            continue
        # Only by half as much, because the average of a big thing in the original also holds the shadows that are painted on it.
        factor = np.exp(0.5 * np.average([np.log(r["factor"] @ Y) for r in big], weights=[r["pixels"] for r in big]))
        factor = float(np.clip(factor, *((0.8, 1.25) if plate else (0.55, 1.2))))
        out.append({"parts": keys, "kind": kind, "pixels": 0, "was": now[keys[0]], "new": {k: written(np.maximum(lin(k) * factor, np.minimum(DEEP**2.2, lin(k)))) for k in keys}, "factor": factor})
    return out


def written(c: np.ndarray) -> list:
    return [round(float(x), 3) for x in np.asarray(c) ** (1 / 2.2)]


def usual_of(paints: np.ndarray, on: np.ndarray, shine: float) -> np.ndarray:
    out = np.zeros(len(on), bool)
    if on.any():
        out[on] = usual(np.maximum(paints[on], 0) + shine)
    return out


def off(a: np.ndarray, b: np.ndarray) -> str:
    """How much brighter a colour is on the screen than another one, and how far its hue is off."""
    light = (a @ Y + 0.004) / (b @ Y + 0.004) - 1
    x, y = (np.log(c + 0.02) - np.log(c + 0.02).mean() for c in (a, b))
    return f"{100 * light:+4.0f} % {100 * np.abs(x - y).max():3.0f}"


# ------------------------------------------------------------------ the outfit file


def spans(text: str) -> dict:
    """Where each value of a .json text begins and ends, by its path."""
    out, blank, read = {}, re.compile(r"[\s,:]*"), json.JSONDecoder()

    def value(at, path):
        at = blank.match(text, at).end()
        if text[at] in "{[":
            end, n = "}" if text[at] == "{" else "]", 0
            i = blank.match(text, at + 1).end()
            while text[i] != end:
                key = n
                if end == "}":
                    key, i = read.raw_decode(text, i)
                i = blank.match(text, value(i, (*path, key))).end()
                n += 1
            stop = i + 1
        else:
            stop = read.raw_decode(text, at)[1]
        out[path] = at, stop
        return stop

    value(0, ())
    return out


def write(name: str, first: dict, others: dict, tones: dict | None = None) -> None:
    """Puts the colours of the first look (by material) and of the other looks (by part) into the outfit file, and the tones of painted looks.
    Nothing else in it changes."""
    path = outfit_file.FOLDER / f"{name}.json"
    text = path.read_text(encoding="utf-8")
    old, at = json.loads(text), spans(text)
    look, new, change = old["looks"][0], json.loads(text), []
    for kind, c in first.items():
        change.append((*at["looks", 0, "materials", kind, "colour"], json.dumps(c)))
        new["looks"][0]["materials"][kind]["colour"] = c
    by = {k: dict(v) for k, v in look.get("by_hand", {}).items()}
    for n, colours in others.items():
        by.setdefault(n, {}).update(colours)
    for field, value in ("by_hand", by), ("tones", look.get("tones", {}) | (tones or {})):
        if not value or value == look.get(field):
            continue
        lines = "{\n    " + ",\n    ".join(f"{json.dumps(n)}: {json.dumps(v)}" for n, v in value.items()) + "}"
        new["looks"][0][field] = value
        if field in look:
            change.append((*at["looks", 0, field], lines))
        else:
            end = at["looks", 0][1] - 1
            change.append((end, end, f',\n    "{field}": {lines}'))
    done = text
    for a, b, c in sorted(change, reverse=True):
        done = done[:a] + c + done[b:]
    if json.loads(done) != new:
        raise SystemExit(f"{name}: the new text of the outfit file says something else than it should. Nothing was written")
    if path.read_text(encoding="utf-8") != text:
        raise SystemExit(f"{name}: somebody has changed the outfit file in the meantime. Nothing was written")
    tmp = path.with_suffix(".new")
    tmp.write_text(done, encoding="utf-8", newline="\n")
    os.replace(tmp, path)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("name")
    p.add_argument("looks", nargs="*")
    p.add_argument("--write", action="store_true")
    p.add_argument("--pictures", action="store_true", help="compare the pictures of Studio, not our colour map with the texture of the original")
    a = p.parse_args()
    o, side = outfit_file.load(a.name, more=True), a.name[-1]
    rows, sides, first, others, tones = read_json(EQ / "list.json"), {}, {}, {}, {}
    screen = lambda c: "/".join(f"{255 * x:.0f}" for x in c)  # noqa: E731
    for look in o["looks"]:
        row = next((r for r in rows if r["kind"] == "garment" and r["design"] == o["name"] and r["places"][0] in look["items"]), None)
        if row is None or (a.looks and look["name"] not in a.looks) or not (not a.pictures or (EQ / "finished" / row["row"] / "sheet.png").is_file()):
            continue
        model = row["places"][0][0], row["models"][min("mf".index(side), len(row["models"]) - 1)]
        s = sides[model] = sides.get(model) or Side(a.name, model)
        o["keys"] = s.keys
        table = corrected(s, o, look, measured(s, row, look) if a.pictures else by_texture(s, look, model))
        say(f"{a.name} {look['name']} ({row['row']}): red/green/blue in the picture, then how much brighter ours is and how far its hue is off, now and after the change")
        if repainted(a.name, look):
            tones[look["name"]] = toned(s, look, model)
            print(f"  the painted plates: {json.dumps(tones[look['name']])}")
        for r in sorted(table, key=lambda r: -r["pixels"]):
            name = r["parts"][0] if len(r["parts"]) == 1 else f"{r['kind']} ({len(r['parts'])} parts)"
            if r["pixels"]:
                print(f"  {name:28} {r['pixels']:7} pixels  original {screen(r['original']):>11}  ours {screen(r['ours']):>11}  now {off(r['ours'], r['original'])}  after {off(r['after'], r['original'])}"
                      f"  {r['was']} -> {next(iter(r['new'].values()), None)}{'  shine' if r['shine'] else ''}")
            else:
                print(f"  {name:28} too small or too narrow to be measured, gets {r['factor']:.2f} times its light  {r['was']} -> {next(iter(r['new'].values()))}")
            if look is o["looks"][0]:
                first[r["kind"]] = next(iter(r["new"].values()))
            else:
                others.setdefault(look["name"], {}).update({k: c for k, c in r["new"].items() if k in look["colours"]})
    if a.write:
        write(a.name, first, others, tones)
        say(f"{a.name}: wrote {len(first)} colours of the first look and those of {len(others)} other looks")


if __name__ == "__main__":
    main()
