"""Makes test outfits for the simulation of loose cloth, before real garments exist.

    python cloth_test.py [mod folder] [--gender female male] [--outfit robe coat]

The mod folder is `work_mpfb/equipment/cloth_test` when none is given. It becomes a copy of `hero/stage` with links to its pictures.

`robe` is a thin suit with boots, a knee-long skirt that is open at the front, a cape to the ankles and two wide sleeves.
`coat` is the same suit with two coat tails to the ankles. All loose parts have a lining, as real garments have.

Every form is worked out from the points of the body alone. The script makes the garment again on the body of each slider, and the
difference to the base body is the movement for this slider. The garments are plain on purpose. They only have the measures, the
number of points and the fields of the real ones. `docs/EQUIPMENT-BUILD.md` describes the fields.
"""
from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np

# This folder has files with the same names as some of the fitting tools, so it must not be searched.
HERE = Path(__file__).resolve().parent
sys.path = [p for p in sys.path if Path(p or ".").resolve() != HERE]
sys.path[:0] = [str(HERE.parent / "hero_human/fitting"), str(HERE.parent / "hero_human")]

import core as c  # noqa: E402
import export as ex  # noqa: E402
import wardrobe as wr  # noqa: E402
from bank_file import BankFile, pack_row  # noqa: E402
from model_space import BANK, BODIES, mhr, places, short, to_body, to_mesh  # noqa: E402

MOD = c.WORK / "equipment/cloth_test"
BUILD = c.WORK / "equipment/cloth_test_build"
ARMS = ("bicep", "forearm", "hand", "thumb", "index", "middle", "ring", "pinky")
LINING = 0.0014
# Half of the thickness of heavy wool, in metres.
THICKNESS = 0.0025


def smooth(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


@dataclass
class Sheet:
    """A loose part. `make(v)` gives the grid of its guide on a body with the points `v`."""

    name: str
    kind: str
    rows: int
    cols: int
    fine: tuple
    round: bool
    make: object
    weights: object
    pleat: float
    color: tuple


class Body:
    """The body of one gender, and which of its points belong to what."""

    def __init__(self, gender: str) -> None:
        b = c.body(gender)
        self.gender, self.b, self.f, self.bones = gender, b, b["f"], b["bones"]
        self.v = b["v"] + b["held"]
        w = b["skin"].toarray()
        of = lambda words: w[:, [i for i, n in enumerate(self.bones) if any(x in n for x in words)]].sum(1)  # noqa: E731
        self.w = w
        self.arm = {s: of([s + a for a in ARMS]) for s in "lr"}
        self.arms = self.arm["l"] + self.arm["r"]
        self.head = of(["neck_g", "neck_tw", "head", "jaw"])
        self.trunk = (self.arms < 0.3) & (self.head < 0.3)
        self.at = b["at"]

    def bone(self, name: str) -> np.ndarray:
        out = np.zeros(len(self.bones))
        out[self.bones.index(name)] = 1
        return out


def outline(p: np.ndarray, y: float, turn: np.ndarray, half: float = 0.03) -> np.ndarray:
    """How far a taut band around the points `p` at the height `y` lies from the middle of the body, for angles from the front."""
    q = p[np.abs(p[:, 1] - y) < half][:, [0, 2]]
    a = np.linspace(0, 2 * np.pi, 120, endpoint=False)
    far = (q @ np.stack([np.sin(a), np.cos(a)])).max(0)
    gap = np.cos(turn[:, None] - a[None])
    return np.where(gap > 0.2, far[None] / np.maximum(gap, 0.2), np.inf).min(1)


def around(body: Body, v: np.ndarray, turn: np.ndarray, heights: np.ndarray, ease: float, flare: float) -> np.ndarray:
    """A skirt around both legs. It never gets narrower on its way down."""
    p, out, wide = v[body.trunk], [], None
    for k, y in enumerate(heights):
        r = outline(p, y, turn) + ease
        if wide is not None:
            r = np.maximum(r, wide + flare * (heights[k - 1] - y))
        wide = r
        out.append(np.stack([r * np.sin(turn), np.full(len(turn), y), r * np.cos(turn)], 1))
    return np.stack(out)


def skirt(body: Body) -> Sheet:
    gap = np.radians(7)
    turn = np.linspace(gap, 2 * np.pi - gap, 14)
    waist, hem = body.at["torso_g"][1] - (0.02 if body.gender == "female" else 0.09), body.at["rshin_g"][1] - 0.03
    heights = waist + (hem - waist) * np.linspace(0, 1, 5)

    def weights(grid):
        return hung(body, grid, "pelvis_g", 0.55)

    return Sheet("skirt", "skirt", 5, 14, (32, 71), False, lambda v: around(body, v, turn, heights, 0.012, 0.16), weights, 0.006, (0.34, 0.24, 0.16))


def tail(body: Body, side: str) -> Sheet:
    """One half of a long coat, open at the back and at the front."""
    s = 1 if side == "l" else -1
    turn = np.radians(np.linspace(38, 177, 7)) * s
    waist, hem = body.at["torso_g"][1] - (0.02 if body.gender == "female" else 0.09), 0.14
    heights = waist + (hem - waist) * np.linspace(0, 1, 10)

    def make(v):
        g = around(body, v, turn, heights, 0.014, 0.10)
        return g if s > 0 else g[:, ::-1]

    return Sheet(f"tail_{side}", "skirt", 10, 7, (62, 49), False, make, lambda grid: hung(body, grid, "pelvis_g", 0.5), 0.004, (0.16, 0.17, 0.20))


def cape(body: Body, below: Sheet) -> Sheet:
    """A cape that lies over the shoulders and over the skirt `below`."""
    rows, cols = 12, 8
    u = np.linspace(-1, 1, cols)
    top, hem = body.at["neck_g"][1] - 0.015, 0.09
    drop = np.r_[0, np.linspace(0.045, 1, rows - 1)]

    def make(v):
        cover = curve(curve(below.make(v), 25, 0, False), 60, 1, below.round).reshape(-1, 3)
        near = np.concatenate([v[body.head < 0.5], cover + [0, 0, -2.5 * below.pleat]])
        out, hang = [], np.full(cols, np.inf)
        for k, t in enumerate(drop):
            wide = 0.155 + 0.02 * min(k, 3) + 0.10 * t
            x = u * wide
            # The upper edge lies on the shoulders, lower at the sides than at the neck.
            y = top + (hem - top) * t - 0.055 * np.abs(u) ** 1.5 * (1 - t)
            back = np.empty(cols)
            for i in range(cols):
                q = near[(np.abs(near[:, 0] - x[i]) < 0.05) & (np.abs(near[:, 1] - y[i]) < 0.035)]
                if k == 0:
                    # On the crest of the shoulder, a little behind it.
                    crest = near[np.abs(near[:, 0] - x[i]) < 0.03]
                    best = crest[crest[:, 1].argmax()] if abs(x[i]) > 0.075 else None
                    back[i] = best[2] - 0.045 if best is not None else q[:, 2].min() - 0.012
                    q2 = near[(np.abs(near[:, 0] - x[i]) < 0.03) & (np.abs(near[:, 2] - back[i]) < 0.02) & (near[:, 1] > 1.2)]
                    y[i] = q2[:, 1].max() + 0.012 if best is not None and len(q2) else y[i]
                else:
                    back[i] = q[:, 2].min() - 0.016 if len(q) else np.inf
            if k == 0:
                hang = back
            else:
                hang = np.minimum(np.minimum(hang, back), hang - 0.02 * (drop[k] - drop[k - 1]))
                # Neighbours pull each other outward, so that the cape bridges the hollow of the back.
                for i in range(1, cols - 1):
                    hang[i] = min(hang[i], 0.5 * (hang[i - 1] + hang[i + 1]))
            out.append(np.stack([x, y, hang], 1))
        # Seen from behind, the left side of the character comes first, so that the front of the triangles faces away from the body.
        return np.stack(out)

    def weights(grid):
        w = near_skin(body, grid[0], (body.head < 0.5))
        return np.stack([w * (1 - t) + t * (0.75 * body.bone("torsoupr_g") + 0.25 * body.bone("torso_g")) for t in smooth(drop * 6)])

    return Sheet("cape", "cape", rows, cols, (64, 41), False, make, weights, 0.008, (0.42, 0.33, 0.22))


def sleeve(body: Body, s: str) -> Sheet:
    rows, cols = 6, 7
    a, e, h = body.at[f"{s}bicep_g"], body.at[f"{s}forearm_g"], body.at[f"{s}hand_g"]
    mine = body.arm[s] > 0.6
    long = np.array([0.55, 0.8, 1.05, 1.35, 1.68, 2.0])
    turn = np.linspace(0, 2 * np.pi, cols, endpoint=False)

    def make(v):
        p, out = v[mine], []
        for t in long:
            m, way = (a + (e - a) * t, c.unit(e - a)) if t < 1 else (e + (h - e) * (t - 1), c.unit(h - e))
            # The bones run beside the middle of the arm. The ring lies around the skin.
            q = p[np.abs((p - m) @ way) < 0.025]
            up = c.unit(np.array([0, 1.0, 0]) - way[1] * way)
            side = np.cross(way, up)
            lo, hi = [(q @ x).min() for x in (up, side)], [(q @ x).max() for x in (up, side)]
            r_arm = np.array([(hi[k] - lo[k]) / 2 for k in range(2)])
            mid = m + up * ((lo[0] + hi[0]) / 2 - m @ up) + side * ((lo[1] + hi[1]) / 2 - m @ side)
            open_ = 0.075 * smooth((t - 0.6) / 1.4)
            r = r_arm + 0.010 + np.array([open_ * 1.25, open_ * 0.45])
            mid = mid - up * (r[0] - r_arm[0] - 0.010)
            out.append(mid + np.cos(turn)[:, None] * up * r[0] + np.sin(turn)[:, None] * side * r[1])
        return np.stack(out)

    def weights(grid):
        w = np.stack([near_skin(body, row.mean(0)[None], mine, 40)[0] for row in grid])
        return np.repeat(w[:, None], cols, 1)

    return Sheet(f"sleeve_{s}", "sleeve", rows, cols, (33, 40), True, make, weights, 0.0, (0.36, 0.26, 0.18))


def near_skin(body: Body, p: np.ndarray, use: np.ndarray, k: int = 24) -> np.ndarray:
    """The mean bone weights of the skin around each point."""
    ids = np.nonzero(use)[0]
    d, i = c.B.cKDTree(body.v[ids]).query(p, k=k)
    s = 1 / (d + 0.01) ** 2
    return np.einsum("pk,pkb->pb", s / s.sum(1, keepdims=True), body.w[ids[i]])


def hung(body: Body, grid: np.ndarray, bone: str, legs: float) -> np.ndarray:
    """Weights for a skirt. The hem follows the legs by the share `legs`."""
    out = []
    for k, row in enumerate(grid):
        t = legs * smooth(k / (len(grid) - 1) * 1.2)
        out.append((1 - t) * body.bone(bone) + t * near_skin(body, row, body.trunk, 60))
    w = near_skin(body, grid[0], body.trunk)
    out[0] = w
    return np.stack(out)


# ------------------------------------------------ from the guide to the fine mesh


def span(count: int, cells: int, periodic: bool):
    """For each of `count` places along a side, its cell and how far it is through the cell."""
    x = np.linspace(0, cells, count, endpoint=not periodic)
    i = np.minimum(x.astype(int), cells - 1)
    return i, x - i


def curve(g: np.ndarray, count: int, axis: int, periodic: bool) -> np.ndarray:
    """Points on smooth curves through the grid along one side."""
    g = np.moveaxis(g, axis, 0)
    n = len(g)
    i, t = span(count, n if periodic else n - 1, periodic)
    if periodic:
        at = lambda k: g[(i + k) % n]  # noqa: E731
    else:
        long = np.concatenate([2 * g[:1] - g[1:2], g, 2 * g[-1:] - g[-2:-1]])
        at = lambda k: long[i + k + 1]  # noqa: E731
    t = t.reshape(-1, *[1] * (g.ndim - 1))
    p = 0.5 * (2 * at(0) + (at(1) - at(-1)) * t + (2 * at(-1) - 5 * at(0) + 4 * at(1) - at(2)) * t**2 + (3 * at(0) - at(-1) - 3 * at(1) + at(2)) * t**3)
    return np.moveaxis(p, 0, axis)


def triangles(rows: int, cols: int, periodic: bool) -> np.ndarray:
    out = []
    for r in range(rows - 1):
        for k in range(cols if periodic else cols - 1):
            a, b = r * cols + k, r * cols + (k + 1) % cols
            d, e = a + cols, b + cols
            out += [(a, d, b), (b, d, e)] if (r + k) % 2 else [(a, d, e), (a, e, b)]
    return np.array(out)


def facing(v: np.ndarray, f: np.ndarray, body: Body, use: np.ndarray) -> np.ndarray:
    """Turns the triangles so that their front faces away from the body."""
    m = v[f].mean(1)
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    skin = body.v[use]
    out = ((m - skin[c.B.cKDTree(skin).query(m)[1]]) * n).sum()
    return f if out > 0 else f[:, ::-1]


class Loose:
    """A loose part on the base body: its guide, its fine mesh and the links between them."""

    def __init__(self, s: Sheet, body: Body) -> None:
        self.s, self.body = s, body
        grid = s.make(body.v)
        self.grid = grid
        use = body.arm[s.name[-1]] > 0.5 if s.kind == "sleeve" else body.trunk
        self.guide_f = facing(grid.reshape(-1, 3), triangles(s.rows, s.cols, s.round), body, use)
        R, C = s.fine
        ri, rt = span(R, s.rows - 1, False)
        ci, ct = span(C, s.cols if s.round else s.cols - 1, s.round)
        cn = (ci + 1) % s.cols
        down, along = rt[:, None], ct[None]
        self.links = np.stack([ri[:, None] * s.cols + ci, ri[:, None] * s.cols + cn, (ri[:, None] + 1) * s.cols + ci, (ri[:, None] + 1) * s.cols + cn], -1).reshape(-1, 4)
        self.w = np.stack([(1 - down) * (1 - along), (1 - down) * along, down * (1 - along), down * along], -1).reshape(-1, 4)
        place = np.linspace(0, 1, R) * (s.rows - 1)
        self.share = np.repeat(smooth(place / 1.0), C)
        f = facing(self.fine(body.v, False), triangles(R, C, s.round), body, use)
        self.outer = len(self.share)
        self.f = np.concatenate([f, f[:, ::-1] + self.outer])
        self.one_f = f
        bones = s.weights(grid).reshape(-1, len(body.bones))
        self.guide_w = bones / bones.sum(1, keepdims=True)
        flat = np.stack([(1 - rt[:, None]) * (1 - ct[None]), (1 - rt[:, None]) * ct[None], rt[:, None] * (1 - ct[None]), rt[:, None] * ct[None]], -1).reshape(-1, 4)
        self.bone_w = np.einsum("pk,pkb->pb", flat, self.guide_w[self.links])
        u, t = np.meshgrid(np.linspace(0, 1, C), np.linspace(0, 1, R))
        self.uv = np.stack([u.ravel(), t.ravel()], 1)

    def fine(self, v: np.ndarray, both: bool = True) -> np.ndarray:
        """The points of the fine mesh on a body, the outer side first and then the lining."""
        s = self.s
        R, C = s.fine
        g = curve(curve(s.make(v), R, 0, False), C, 1, s.round)
        p = g.reshape(-1, 3)
        if not both:
            return p
        n = c.normals(p, self.one_f)
        if s.pleat:
            t = np.linspace(0, 1, R)[:, None]
            wave = np.sin(np.linspace(0, 2 * np.pi * (s.cols - 1) * 1.5, C))[None]
            p = p + n * (s.pleat * smooth(t * 1.5) * (wave + 1)).reshape(-1, 1)
            n = c.normals(p, self.one_f)
        return np.concatenate([p, p - LINING * n])

    def normals(self, p: np.ndarray) -> np.ndarray:
        n = c.normals(p[: self.outer], self.one_f)
        return np.concatenate([n, -n])


def four(w: np.ndarray):
    """The four strongest bones of each point."""
    j = np.argsort(-w, 1)[:, :4]
    x = np.take_along_axis(w, j, 1)
    return j, x / x.sum(1, keepdims=True)


class Suit:
    """A thin suit and boots that lie on the skin. They do not hang loose."""

    def __init__(self, body: Body) -> None:
        v, f = body.v, body.f
        hands = sum(body.w[:, i] for i, n in enumerate(body.bones) if any(x in n for x in ARMS[2:]))
        inside = (body.head < 0.35) & (hands < 0.35) & (v[:, 1] < body.at["neck_g"][1] - 0.01)
        self.tri = np.nonzero(inside[f].all(1))[0]
        self.used, new = np.unique(f[self.tri], return_inverse=True)
        self.f, self.body = new.reshape(-1, 3), body
        self.boot = smooth((0.36 - v[self.used, 1]) / 0.02)
        self.soft = c.edge_laplacian(v[self.used], self.f)
        edge = np.unique(c.open_edges(self.f))
        far = c.B.cKDTree(v[self.used][edge]).query(v[self.used])[0]
        self.thick = np.minimum(0.004 + 0.009 * self.boot, 0.0015 + 0.5 * far)

    def points(self, v: np.ndarray) -> np.ndarray:
        n = c.normals(v, self.body.f)[self.used]
        return v[self.used] + n * self.thick[:, None]


# ------------------------------------------------ the files


def outfit(body: Body, name: str, label: str, sheets: list, mod: Path) -> dict:
    gender = body.gender
    stem, prefix = c.BODY_MODEL[gender], c.PREFIX[gender]
    full = f"cloth_{name}_{gender[0]}"
    loose = [Loose(s, body) for s in sheets]
    count = sum(x.s.rows * x.s.cols for x in loose)
    if count > 250:
        raise SystemExit(f"{full}: the guides have {count} points")
    suit = Suit(body)
    tmp = BODIES / "mod2_tmp" / gender / prefix
    g, buf, nodes, *_ = mhr.load_glb(tmp / f"{stem}_mhr.glb")
    skin = next(nd["skin"] for nd in nodes if "mesh" in nd)
    joints = {nodes[k]["name"]: q for q, k in enumerate(g["skins"][skin]["joints"])}
    # The bones of our body that the skin of the packed model does not have pass their weight on to their parents.
    into = np.zeros((len(body.bones), len(joints)))
    for i in range(len(body.bones)):
        k = i
        while body.bones[k] not in joints:
            k = body.b["parent"][k]
        into[i, joints[body.bones[k]]] = 1
    # Each mesh: how to make its points on a body, its triangles, its weights and its texture.
    made = [("suit", suit.points, suit.f, body.w[suit.used], np.stack([suit.body.v[suit.used, 0] + 0.5, suit.body.v[suit.used, 1] / 2], 1), (0.10, 0.10, 0.12))]
    made += [(x.s.name, x.fine, x.f, np.concatenate([x.bone_w] * 2), np.concatenate([x.uv] * 2), x.s.color) for x in loose]
    parts, sources, tints = [], [], []
    for k, (part, make, f, w, uv, color) in enumerate(made):
        p = make(body.v)
        n = suit_normals(suit, p) if part == "suit" else loose[k - 1].normals(p)
        j, x = four(w @ into)
        # The lining has another place in the picture, or the packer would not tell it from the outer side.
        if part != "suit":
            uv = uv.copy()
            uv[len(uv) // 2:, 0] += 2
        bitmap = short(f"{full}{part}", 11)
        parts.append(ex.Part(f"of_{full}_{part}", bitmap, p, n, uv, f, j, x, np.arange(len(p))))
        first = sum(len(q.f) for q in sources)
        sources.append(wr.Source(parts[-1].name, p, uv, f, np.arange(len(f)) + first, "own"))
        tints.append({"name": part, "color": [float(q) for q in color]})
    model = short(full, 11)
    build = BUILD / model
    build.mkdir(parents=True, exist_ok=True)
    pack(g, buf, nodes, skin, parts, tmp / f"{stem}_mhr.kjkmdl.toml", mhr.REF_TMP / prefix / f"{stem}.mdl", stem, model, build)
    (mod / "override").mkdir(parents=True, exist_ok=True)
    for x in (build / "packed").glob(f"{model}*.md?"):
        ex.replace(x, mod / "override" / x.name)
    gear = wr.GearFile()
    levels = wr.triangle_maps(gear, mod / "override", model, {s.name: s for s in sources}, build)
    now = places(build / "level0" / f"{model}.glb")
    at = {n: (ex.owner(n, {p.name: p for p in parts}), v, uv) for n, (v, uv) in now.items()}
    by = {p.name: p for p in parts}
    at = {n: (own, ex.match(v, uv, by[own].v, by[own].uv, n)) for n, (own, v, uv) in at.items()}
    # The movement for each slider.
    base = {f"of_{full}_{part}": make(body.v) for part, make, *_ in made}
    makes = {f"of_{full}_{part}": make for part, make, *_ in made}
    norm = lambda own, p: suit_normals(suit, p) if own.endswith("_suit") else next(x for x in loose if own.endswith("_" + x.s.name)).normals(p)  # noqa: E731
    n0 = {own: norm(own, p) for own, p in base.items()}
    guide0 = [x.grid.reshape(-1, 3) for x in loose]
    bank = BankFile()
    old = BankFile.read(BODIES.parent / "hero/stage/mpfb_morphs" / f"{BANK[gender]}.mpfbm")
    bank.version, bank.prefix, bank.head, bank.offsets, bank.extra = 2, old.prefix, old.head, [], {}
    order = list(at)
    bank.meshes = [(0, n, len(at[n][1])) for n in order]
    bank.channels, channels, moves = {}, [], [[] for _ in loose]
    for name, d in c.moves(gender).items():
        if np.abs(d[body.head < 0.9]).max() < 2e-4:
            continue
        v = body.v + d
        new = {own: make(v) for own, make in makes.items()}
        turn = {own: norm(own, p) - n0[own] for own, p in new.items()}
        rows = [pack_row(k, to_mesh((new[at[n][0]] - base[at[n][0]])[at[n][1]]), to_mesh(turn[at[n][0]][at[n][1]])) for k, n in enumerate(order)]
        rows = [r for r in rows if r is not None]
        if rows:
            bank.channels[name] = rows
        channels.append(name)
        for k, x in enumerate(loose):
            moves[k].append(x.s.make(v).reshape(-1, 3) - guide0[k])
    bank.write(mod / "mpfb_gear" / f"{full}.mpfbm")
    cloth = []
    for k, x in enumerate(loose):
        j, w = four(x.guide_w @ into)
        rows = []
        for n in order:
            own, i = at[n]
            if own != f"of_{full}_{x.s.name}":
                continue
            i = i % x.outer
            rows.append({"mesh": n, "points": len(i), "links": gear.add(x.links[i], "<u4"), "weights": gear.add(x.w[i], "<f4"), "share": gear.add(x.share[i], "<f4")})
        held = np.zeros(len(guide0[k]))
        held[: x.s.cols] = 1
        cloth.append({
            "name": x.s.name, "kind": x.s.kind, "points": gear.add(guide0[k], "<f4"), "triangles": gear.add(x.guide_f, "<u4"), "held": gear.add(held, "<f4"),
            "bones": sorted(joints, key=joints.get), "joints": gear.add(j, "<u4"), "weights": gear.add(w, "<f4"), "channels": channels,
            "moves": gear.add(np.stack(moves[k]), "<f4"), "thickness": THICKNESS, "meshes": rows,
        })
    hidden = np.zeros(len(body.f), bool)
    hidden[suit.tri] = True
    under = len(wr.underwear(gender).f)
    head = {
        "version": 1, "kind": "outfit", "name": full, "label": label, "gender": gender, "layer": "outer", "place": "whole body",
        "chest_fit": "supported" if gender == "female" else None, "model": model, "bank": f"{full}.mpfbm", "tints": tints,
        "meshes": [{"name": p.name, "tint": k} for k, p in enumerate(parts)], "triangles": sum(len(s.f) for s in sources),
        "hide": {"skin": gear.add(np.nonzero(hidden)[0], "<u4"), "underwear": gear.add(np.arange(under), "<u4"), "outfits": {}},
        "lift": {}, "author": "test", "licence": "test", "levels": levels, "cloth": cloth,
    }
    gear.write(mod / "mpfb_gear" / f"{full}.kjkgear", head)
    for p, t in zip(parts, tints):
        picture(p.bitmap, t["color"], p.name.endswith("suit"), mod / "override", build)
    return {"outfit": full, "model": model, "guide points": count, "fine points": sum(len(x.links) * 2 for x in loose), "channels": len(channels),
            "meshes": {n: len(i) for n, (_, i) in at.items()}}


def suit_normals(suit: Suit, p: np.ndarray) -> np.ndarray:
    return c.normals(p, suit.f)


def pack(g, buf, nodes, skin, parts, sidecar, reference, stem, model, build) -> None:
    """Packs the parts as a model with the skeleton of the body, as `wardrobe.outfit_model` does it for real clothes."""
    gone = {nd["name"] for nd in nodes if "mesh" in nd}
    g = json.loads(json.dumps(g))
    keep = [i for i, nd in enumerate(g["nodes"]) if nd.get("name") not in gone]
    new = {old: k for k, old in enumerate(keep)}
    g["nodes"] = [g["nodes"][i] for i in keep]
    for nd in g["nodes"]:
        if "children" in nd:
            nd["children"] = [new[i] for i in nd["children"] if i in new]
    for s in g["scenes"]:
        s["nodes"] = [new[i] for i in s["nodes"] if i in new]
    for s in g["skins"]:
        s["joints"] = [new[i] for i in s["joints"]]
        if "skeleton" in s:
            s["skeleton"] = new[s["skeleton"]]
    g["meshes"], g["materials"] = [], []
    gb = mhr.GlbBuilder(g, buf)
    entries = []
    for p in parts:
        mi = gb.add_mesh(p.name, p.bitmap, to_body(p.v), to_body(p.n), p.uv, p.f, p.j, p.w)
        gb.g["nodes"].append({"name": p.name, "mesh": mi, "skin": skin})
        gb.g["nodes"][0].setdefault("children", []).append(len(gb.g["nodes"]) - 1)
        entries.append({"node": p.name, "kind": "skin", "bitmap": p.bitmap})
    glb, meta = build / f"{model}.glb", build / f"{model}.kjkmdl.toml"
    gb.write(glb)
    mhr.write_custom_sidecar(sidecar, meta, entries)
    meta.write_text(meta.read_text(encoding="utf-8").replace(f'name = "{stem}"', f'name = "{model}"', 1), encoding="utf-8")
    mhr.run_kjk(["mdl", "pack", str(glb), "--meta", str(meta), "--reference", str(reference), "--auto-split-skin", "--optimize-cache",
                 "--allow-bone-drift", "--lods", "--out", str(build / "packed"), "--json"], capture=True)


def picture(name: str, color, plain: bool, folder: Path, build: Path) -> None:
    """A picture of woven cloth with thin lines, which make stretch and folds visible."""
    from PIL import Image

    n = 512
    rng = np.random.default_rng(1)
    a = np.ones((n, n, 3)) * np.array(color) * (1 + 0.06 * rng.standard_normal((n, n, 1)))
    if not plain:
        y, x = np.mgrid[0:n, 0:n]
        a *= np.where((x % 64 < 3) | (y % 64 < 3), 0.55, 1.0)[..., None]
    png = build / f"{name}.png"
    Image.fromarray((np.clip(a, 0, 1) * 255).astype(np.uint8)).save(png)
    mhr.run_kjk(["mdl", "tex", str(png), "--out", str(folder / f"{name}.tpc"), "--format", "rgb8"])


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path, nargs="?", default=MOD)
    p.add_argument("--gender", nargs="*", choices=c.GENDERS, default=c.GENDERS)
    p.add_argument("--outfit", nargs="*", choices=("robe", "coat"), default=("robe", "coat"))
    a = p.parse_args()
    mod = a.mod.resolve()
    ex.base_folder(mod, c.HERO / "stage")
    for gender in a.gender:
        if not (mod / "mpfb_gear" / f"body_{gender}.kjkgear").is_file():
            c.say(f"{gender} body: {wr.body_file(gender, mod)}")
        body = Body(gender)
        sets = {
            "robe": ("Test robe with a cape", lambda b: [skirt(b), sleeve(b, "l"), sleeve(b, "r"), cape(b, skirt(b))]),
            "coat": ("Test coat with tails", lambda b: [tail(b, "l"), tail(b, "r")]),
        }
        for name in a.outfit:
            label, sheets = sets[name]
            c.say(json.dumps(outfit(body, name, label, sheets(body), mod)))


if __name__ == "__main__":
    main()
