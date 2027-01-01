"""Writes fitted outfits for the character creator, so that a character can change clothes while the program runs.

    python wardrobe.py <mod folder> [outfit ...] [--hats hat ...] [--no-pairs]

The mod folder has to hold the body models already. Without names, every outfit that has a fit and an outfit file is written.
The command writes these files, and `docs/CLOTHES.md` in the engine describes them:

    mpfb_gear/body_<gender>.kjkgear    which triangle of the packed body is which triangle of our body, at every detail level
    mpfb_gear/<outfit>.kjkgear         facts about an outfit, the triangles that it hides, and the same map for its own triangles
    mpfb_gear/<outfit>.mpfbm           how the outfit moves with every slider
    override/<model>.mdl               the outfit as a model with the skeleton of the body, and its two smaller models
    mpfb_gear/slots_<gender>.json      the places for equipment, written by slots.py
    mpfb_gear/<hat>.json               the numbers of a hat, written by gear.py
    mpfb_gear/presets.json             full sets of clothes

Run the command again after a body model was packed again. The engine compares a checksum of the triangles and refuses a map
that belongs to another body.
"""
from __future__ import annotations

import argparse
import json
import os
import struct
import time
import zlib
from pathlib import Path
from types import SimpleNamespace

import numpy as np

import core as c
import export as ex
import in_motion
import rays
import textures
from bank_file import BankFile, pack_row
from model_space import BANK, BODIES, UV, mhr, numbers, places, short, to_body, to_mesh
from outfit import FOLDER, Result, load, result
from underwear import underwear

MAGIC, VERSION = b"KJKGEAR1", 1
LEVELS = 3
# Outfits of these slots hold the chest, so their chest fit counts.
ON_CHEST = ("torso", "whole body")
# When more than this part of the covered cloth comes out of the upper outfit, the two are not worn together.
CROSSED = 0.02
CACHE = c.HERO / "h12" / "cache"

# Which connected pieces of a garment (`part` in its fit) belong to which tint. An outfit file may bring the same table as
# "tint_parts". Pieces that no tint names belong to the first one.
TINT_PARTS = {
    "female_casualsuit01": {"top": [0], "trousers": [1]},
    "female_elegantsuit01": {"blouse": [1], "skirt": [0]},
    "female_sportsuit01": {"top": [0], "trousers": [1]},
    "female_shoes01": {"leather": [0, 1], "socks": [2, 3]},
    "male_casualsuit02": {"shirt": [1], "trousers": [0]},
    "male_casualsuit05": {"jacket": [0, 1], "shirt": [2], "trousers": [3]},
    "male_shoes02": {"leather": [0, 1], "socks": [2, 3]},
    "male_shoes03": {"leather": [], "socks": [0, 6]},
    "male_worksuit01": {"shirt": [0, 1], "dungarees": [2, 3, 4, 5]},
}

PRESETS = [
    {"name": "female_casual", "label": "Casual", "gender": "female", "outfits": ["female_shoes01", "female_casualsuit01"]},
    {"name": "female_sport", "label": "Training", "gender": "female", "outfits": ["female_shoes01", "female_sportsuit01"]},
    {"name": "female_elegant", "label": "Evening", "gender": "female", "outfits": ["female_shoes01", "female_elegantsuit01"]},
    {"name": "female_hat", "label": "Traveller", "gender": "female", "outfits": ["female_shoes01", "female_casualsuit01"], "hat": "female_hat01",
     "tints": {"female_casualsuit01": {"trousers": "#3a4048"}, "female_hat01": {"felt": "#b59a76"}}},
    {"name": "male_casual", "label": "Casual", "gender": "male", "outfits": ["male_shoes02", "male_casualsuit02"]},
    {"name": "male_field", "label": "Field jacket", "gender": "male", "outfits": ["male_shoes03", "male_casualsuit05"]},
    {"name": "male_suit", "label": "Suit and tie", "gender": "male", "outfits": ["male_shoes02", "male_elegantsuit01"]},
    {"name": "male_work", "label": "Dungarees", "gender": "male", "outfits": ["male_shoes03", "male_worksuit01"]},
    {"name": "male_hat", "label": "Detective", "gender": "male", "outfits": ["male_shoes02", "male_elegantsuit01"], "hat": "male_hat01"},
]


# ------------------------------------------------ the file


class GearFile:
    """A text block and number arrays in one file. The text names the place of each array."""

    def __init__(self) -> None:
        self.raw, self.at = [], 0

    def add(self, a, kind: str) -> dict:
        a = np.ascontiguousarray(a, dtype=kind)
        entry = {"at": self.at, "type": kind[1:], "shape": list(a.shape)}
        raw = a.tobytes()
        raw += b"\0" * (-len(raw) % 4)
        self.raw.append(raw)
        self.at += len(raw)
        return entry

    def write(self, path: Path, head: dict) -> None:
        text = json.dumps(head, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
        text += b" " * (-(len(text) + 12) % 16)
        replace_bytes(path, MAGIC + struct.pack("<I", len(text)) + text + b"".join(self.raw))


def replace_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    new = path.with_name(path.name + ".new")
    new.write_bytes(data)
    os.replace(new, path)


# ------------------------------------------------ which triangle is which


class Source:
    """The triangles of one mesh before it was packed. `of` tells which triangle of our own surface each of them is, or -1."""

    def __init__(self, name: str, v, uv, f, of, surface: str) -> None:
        self.name, self.v, self.uv, self.f, self.of, self.surface = name, v, uv, f, of, surface
        # Points with the same place and the same place in the texture count as one.
        tree = c.B.cKDTree(np.c_[v, UV * uv])
        near = tree.query(np.c_[v, UV * uv], k=min(12, len(v)), distance_upper_bound=2e-6)[1]
        self.one = np.where(near < len(v), near, len(v)).min(1)
        self.tree = tree
        self.number: dict = {}
        for i, t in enumerate(np.sort(self.one[f], 1).tolist()):
            self.number.setdefault(tuple(t), []).append(i)
        self.shape = c.B.Surface(v, f, 24)

    def exact(self, v, uv, f, used: np.ndarray) -> np.ndarray:
        """The triangle that each packed triangle was. Every triangle is given out once, and `used` counts them."""
        d, i = self.tree.query(np.c_[v, UV * uv])
        if d.max() > 3e-4:
            raise SystemExit(f"{self.name}: the packed model has another form than its source ({1000 * d.max():.2f} mm). Pack it again.")
        out = np.empty(len(f), int)
        for k, t in enumerate(np.sort(self.one[i][f], 1).tolist()):
            for q in self.number.get(tuple(t), ()):
                if not used[q]:
                    used[q] += 1
                    out[k] = q
                    break
            else:
                raise SystemExit(f"{self.name}: triangle {k} of the packed model is not in its source")
        return out

    def below(self, v, f) -> list[np.ndarray]:
        """For each triangle of a smaller model, the triangles of the source that lie at 21 places on it."""
        n = 5
        share = np.array([(a, b, n - a - b) for a in range(n + 1) for b in range(n + 1 - a)], float) / n
        # The places lie a little inside the edge, so that they do not name the neighbours.
        share = 0.94 * share + 0.02
        p = np.einsum("sk,tkx->tsx", share, v[f])
        t = self.shape.closest(p.reshape(-1, 3))[1].reshape(len(f), len(share))
        return [np.unique(x) for x in t]


def owner(name: str, sources: dict) -> Source:
    return sources[ex.owner(name, sources)]


def faces(glb: Path) -> dict:
    """The triangles of every mesh of a model, in the order of the game."""
    g, _, nodes, _, _, _, acc = mhr.load_glb(glb)
    return {nd["name"]: acc(g["meshes"][nd["mesh"]]["primitives"][0]["indices"]).reshape(-1, 3).astype(int) for nd in nodes if "mesh" in nd}


def unpacked(mdl: Path, folder: Path) -> Path:
    mhr.run_kjk(["mdl", "unpack", str(mdl), "--out", str(folder)])
    return folder / f"{mdl.stem}.glb"


def triangle_maps(gear: GearFile, folder: Path, stem: str, sources: dict, work: Path) -> list:
    """The map of every detail level. The proof for the full model: each triangle of the source is there exactly once."""
    levels = []
    for level in range(LEVELS):
        name = stem + (f"_lod{level}" if level else "")
        glb = unpacked(folder / f"{name}.mdl", work / f"level{level}")
        at, tri = places(glb), faces(glb)
        used = {k: np.zeros(len(s.f), int) for k, s in sources.items()}
        rows = []
        for mesh, (v, uv) in at.items():
            s, f = owner(mesh, sources), tri[mesh]
            if level == 0:
                start, of = np.arange(len(f) + 1), s.of[s.exact(v, uv, f, used[s.name])]
            else:
                lists = [np.unique(s.of[x]) for x in s.below(v, f)]
                start, of = np.cumsum([0] + [len(x) for x in lists]), np.concatenate(lists)
            # 0xffffffff stands for a triangle that is not in our surface. It is never hidden.
            rows.append({"mesh": mesh, "surface": s.surface, "triangles": len(f), "points": len(v), "check": zlib.crc32(f.astype("<u4").tobytes()),
                         "start": gear.add(start, "<u4"), "of": gear.add(np.where(of < 0, 0xFFFFFFFF, of), "<u4")})
        if level == 0:
            for k, u in used.items():
                if (u != 1).any():
                    raise SystemExit(f"{k}: {(u != 1).sum()} triangles of the source are missing in the packed model")
        levels.append(rows)
    return levels


# ------------------------------------------------ the body


def body_file(gender: str, mod: Path) -> dict:
    """Ties the packed body of a mod to our own body and its underwear."""
    b, stem = c.body(gender), c.BODY_MODEL[gender]
    g, _, nodes, _, _, _, acc = mhr.load_glb(BODIES / "mod2_tmp" / gender / c.PREFIX[gender] / f"{stem}_mhr.glb")
    worn, under = b["v"] + b["held"], underwear(gender)
    one = c.weld(worn)[1]
    number = {tuple(sorted(t)): k for k, t in enumerate(one[b["f"]].tolist())}
    sources, lost = {}, {}

    def points(nd: dict) -> tuple[np.ndarray, np.ndarray]:
        p = g["meshes"][nd["mesh"]]["primitives"][0]["attributes"]
        return to_body(acc(p["POSITION"]).astype(float)), acc(p["TEXCOORD_0"]).astype(float)

    bare = next((points(nd) for nd in nodes if "mesh" in nd and "bare" in nd["name"]), None)
    for nd in nodes:
        if "mesh" not in nd:
            continue
        p = g["meshes"][nd["mesh"]]["primitives"][0]
        v, uv = points(nd)
        f = acc(p["indices"]).reshape(-1, 3).astype(int)
        if "underwear" in nd["name"]:
            part = under.at[nd["name"]]
            of, surface = np.arange(part.start, part.stop), "underwear"
        else:
            # The body without underwear has the natural chest, so its triangles are found by their numbers alone.
            i = c.B.cKDTree(worn).query(v)[1] if "bare" in nd["name"] else numbers(nd["name"], v, uv, b, bare)
            of, surface = np.array([number.get(tuple(sorted(t)), -1) for t in one[i[f]].tolist()]), "skin"
        lost[nd["name"]] = int((of < 0).sum())
        sources[nd["name"]] = Source(nd["name"], v, uv, f, of, surface)
    gear = GearFile()
    levels = triangle_maps(gear, mod / "override", stem, sources, CACHE / "body" / gender)
    gear.write(mod / "mpfb_gear" / f"body_{gender}.kjkgear",
               {"version": VERSION, "kind": "body", "gender": gender, "model": stem, "surfaces": {"skin": len(b["f"]), "underwear": len(under.f)}, "levels": levels})
    return {"triangles": {r["mesh"]: r["triangles"] for r in levels[0]}, "not in our body": lost}


# ------------------------------------------------ the tints


def tints_of(r: Result) -> tuple[list[str], np.ndarray]:
    """The names of the tints, and for each triangle the number of its tint."""
    table = r.settings.get("tint_parts") or TINT_PARTS.get(r.name)
    part = r.part[r.f[:, 0]]
    if r.name == "male_elegantsuit01":
        return ["suit", "shirt", "tie"], suit_and_tie(r)
    if not table:
        return (r.settings["tints"][:1] or ["cloth"]), np.zeros(len(r.f), int)
    out = np.zeros(len(r.f), int)
    for k, pieces in enumerate(table.values()):
        out[np.isin(part, pieces)] = k
    return list(table), out


def suit_and_tie(r: Result) -> np.ndarray:
    """The shirt and the tie of this suit are one piece, so the colour of the picture tells them apart."""
    from PIL import Image

    island = c.pieces(r.fuv, len(r.uv))[r.fuv[:, 0]]
    out = np.zeros(len(r.f), int)
    cloth = r.part[r.f[:, 0]] == 1
    out[cloth & np.isin(island, (6, 17, 18, 19, 20))] = 1
    front = np.nonzero(cloth & (island == 3))[0]
    img = np.asarray(Image.open(ex.r_materials(r)[0].color).convert("RGB")).astype(float) / 255
    uv = r.uv[r.fuv[front]]
    light = np.zeros(len(front))
    for share in ((1 / 3, 1 / 3, 1 / 3), (0.6, 0.2, 0.2), (0.2, 0.6, 0.2), (0.2, 0.2, 0.6)):
        p = np.einsum("k,tkx->tx", share, uv)
        y, x = ((1 - p[:, 1]) % 1 * (img.shape[0] - 1)).astype(int), (p[:, 0] % 1 * (img.shape[1] - 1)).astype(int)
        light += img[y, x].mean(1) / 4
    dark = np.zeros(len(r.f), bool)
    dark[front] = light < 0.42
    # A lone triangle of the other kind is a fold or a stripe, so it goes with its neighbours.
    near = [np.nonzero((np.isin(r.f[front], t)).sum(1) >= 2)[0] for t in r.f[front]]
    for _ in range(3):
        d = dark[front]
        dark[front] = [np.mean(d[k]) > 0.5 for k in near]
    out[front] = np.where(dark[front], 2, 1)
    return out


def middle_colour(r: Result, chosen: np.ndarray) -> list[float]:
    """The middle colour of some triangles in the picture, as the panel shows it (0 to 1, not linear)."""
    from PIL import Image

    m = ex.r_materials(r)[int(r.mat[chosen][0])]
    tint = np.asarray(m.tint, float)[:3]
    if m.color is None:
        return np.round(tint, 3).tolist()
    img = np.asarray((Image.open(m.color) if isinstance(m.color, (str, Path)) else m.color).convert("RGB")).astype(float) / 255
    p = r.uv[r.fuv[chosen]].mean(1)
    y, x = ((1 - p[:, 1]) % 1 * (img.shape[0] - 1)).astype(int), (p[:, 0] % 1 * (img.shape[1] - 1)).astype(int)
    size = np.linalg.norm(np.cross(r.v[r.f[chosen][:, 1]] - r.v[r.f[chosen][:, 0]], r.v[r.f[chosen][:, 2]] - r.v[r.f[chosen][:, 0]]), axis=1)
    return np.round((img[y, x] ** 2.2 * size[:, None]).sum(0) / size.sum() * tint**2.2, 5).__pow__(1 / 2.2).round(3).tolist()


# ------------------------------------------------ outfits over outfits


def pair(upper: Result, lower: Result) -> dict | None:
    """The triangles of `lower` that `upper` always covers, or None when the two cross each other.

    A fit that names the other outfit in "over" has this list already. For the others it is measured here, on the bodies and
    poses that the fit itself uses. The result is kept, because it takes about a minute.
    """
    if lower.name in upper.hide_lower:
        return {"hide": upper.hide_lower[lower.name], "crossed": 0.0, "from": "fit"}
    key = zlib.crc32(b"rule 3" + b"".join(x.tobytes() for r in (upper, lower) for x in (r.v, r.f, r.moves, r.hide_body)))
    path = CACHE / "pairs" / f"{upper.name}__{lower.name}.npz"
    if path.is_file():
        with np.load(path) as z:
            if int(z["key"]) == key:
                return {"hide": z["hide"], "crossed": float(z["crossed"]), "from": "measured"}
    import cover
    import motion as mo
    from below import Below
    from contact import tensor
    from proof import Proof

    c.say(f"  {upper.name} over {lower.name}: looking for covered triangles")
    p, below = Proof(upper), Below([lower])
    fit = SimpleNamespace(x=upper.v, skin=p.skin, below=below, part=upper.part, hard=upper.hard, g=SimpleNamespace(f=upper.f), settings=upper.settings)

    def state(parts):
        x, b, _ = p.shape(parts)
        return x, tensor(b)

    look = cover.Cover(below.v, below.f, upper.v, cloth=True)
    # Cloth far away from the lower outfit covers nothing of it. Leaving it out can only show more of the lower outfit.
    close = np.isfinite(c.B.cKDTree(below.v).query(upper.v, distance_upper_bound=0.25)[0])[upper.f].any(1)
    near = upper.f[close]
    outer = np.nonzero(~upper.hide_own & close)[0]
    views, start = [], time.time()
    for x, _, _, low, m in cover.test_views(fit, SimpleNamespace(state=state), p.motion):
        out = below.out
        if m is not None:
            x = mo.skin(x, upper.w, m[None])[0].cpu().numpy().astype(float)
            low, out = below.posed(low, m)
        look.look(low, x, near)
        t, n = low[below.f].mean(1), c.unit(out[below.f].sum(1))
        over = np.isfinite(rays.first_hit(t, n, x, upper.f[outer], 0.10, 1e-5)[0])
        # Cloth that lies just below a triangle faces the same way as it does. Such a triangle has come through.
        deep, tri = rays.first_hit(t, -n, x, upper.f[outer], 0.02, 1e-5)
        i = np.nonzero(~over & np.isfinite(deep))[0]
        c3 = x[upper.f[outer[tri[i]]]]
        face = c.unit(np.cross(c3[:, 1] - c3[:, 0], c3[:, 2] - c3[:, 0]))
        through = np.zeros(len(t), bool)
        through[i[(face * n[i]).sum(1) > 0.2]] = True
        views.append((through, over))
        if len(views) % 5 == 0:
            c.say(f"    {len(views)} views in {time.time() - start:.0f} s")
    # Cloth on skin that the upper outfit always covers is covered too, also where the shaft of a shoe is wider than the trousers.
    on_skin = c.B.Surface(p.skin.v, p.skin.f, 16).closest(below.v)[1]
    hide = look.hidden() | upper.hide_body[on_skin][below.f].all(1)
    crossed = [float((a & ~hide).sum() / max((a & ~hide).sum() + b.sum(), 1)) for a, b in views]
    c.say(f"    crossed at rest {100 * crossed[0]:.2f} %, middle {100 * float(np.median(crossed)):.2f} %, worst {100 * max(crossed):.2f} %")
    path.parent.mkdir(parents=True, exist_ok=True)
    np.savez(path, key=key, hide=hide, crossed=max(crossed))
    return {"hide": hide, "crossed": float(max(crossed)), "from": "measured"}


def apart(a: Result, b: Result) -> bool:
    """Whether two outfits cover different places of the body, so that they never meet."""
    d = c.B.cKDTree(a.v).query(b.v, distance_upper_bound=0.02)[0]
    return not np.isfinite(d).any()


def neighbours(r: Result, others: list[Result], pairs: bool) -> dict:
    """For each outfit that may be worn below `r`, the triangles that `r` hides, and how the two were tied together."""
    out = {}
    for o in others:
        if o.gender != r.gender or o.name == r.name:
            continue
        if o.name in r.hide_lower:
            out[o.name] = pair(r, o)
        elif o.settings["slot"] == "feet" and r.settings["slot"] != "feet" and pairs:
            # Shoes go below everything else. Two outfits for the whole body are only worn together when one was fitted over the other.
            got = {"hide": np.zeros(len(o.f), bool), "crossed": 0.0, "from": "apart"} if apart(r, o) else pair(r, o)
            c.say(f"  {r.name} over {o.name}: {100 * got['crossed']:.2f} % of the covered cloth comes through, {got['hide'].sum()} of {len(o.f)} triangles are hidden")
            if got["crossed"] <= CROSSED:
                out[o.name] = got
    return out


# ------------------------------------------------ an outfit


def meshes_of(r: Result, joints: dict) -> tuple[list, list, list]:
    """The meshes of an outfit, one for each tint, with their sources, and the names of the tints.

    Triangles that another outfit covers stay in the model, because that outfit can be taken off.
    """
    names, tint = tints_of(r)
    shell = SimpleNamespace(**r.__dict__)
    shell.hide_lower = {}
    parts, sources, used = [], [], []
    many = len(np.unique(r.mat)) > 1
    mesh = f"of_{short(r.name, 16)}"
    for k, name in enumerate(names):
        for m in np.unique(r.mat):
            mine = (tint == k) & (r.mat == m) & ~r.hide_own
            if not mine.any():
                continue
            p, tri = one_mesh(r, joints, mine)
            p.name, p.bitmap, p.tint = f"{mesh}_{len(parts)}", short(r.name) + (str(m) if many else ""), len(used)
            parts.append(p)
            sources.append(Source(p.name, p.v, p.uv, p.f, tri, "own"))
        if any(p.tint == len(used) for p in parts):
            used.append({"name": name, "color": middle_colour(r, (tint == k) & ~r.hide_own)})
    return parts, sources, used


def one_mesh(r: Result, joints: dict, keep: np.ndarray):
    """Some triangles of a garment as a mesh, as `export.garment_parts` makes it, and the number of the garment's triangle for each one."""
    n = r.n if hasattr(r, "n") else c.normals(r.v, r.f)
    order = np.argsort(-r.w, axis=1)[:, :4]
    w4 = np.take_along_axis(r.w, order, 1)
    j4 = np.array([joints.get(b, -1) for b in r.bones])[order]
    if (j4[w4 > 0] < 0).any():
        raise SystemExit(f"{r.name}: a bone of its weights is missing in the body model")
    j4[w4 <= 0] = 0
    if not hasattr(r, "lined"):
        r.lined = r.lining & ~rays.backed(r.v, r.f)
    pair_, of = np.unique(np.c_[r.f[keep].ravel(), r.fuv[keep].ravel()], axis=0, return_inverse=True)
    f, tri = of.reshape(-1, 3), np.nonzero(keep)[0]
    v, uv, nn, src = r.v[pair_[:, 0]], r.uv[pair_[:, 1]] * [1, -1] + [0, 1], n[pair_[:, 0]], pair_[:, 0]
    inner, outer = f[r.lined[keep]], len(v)
    if len(inner):
        used, new = np.unique(inner, return_inverse=True)
        f, tri = np.concatenate([f, len(v) + new.reshape(-1, 3)[:, ::-1]]), np.concatenate([tri, tri[r.lined[keep]]])
        v, nn = np.concatenate([v, v[used] - 0.0012 * nn[used]]), np.concatenate([nn, -nn[used]])
        uv, src = np.concatenate([uv, uv[used]]), np.concatenate([src, src[used]])
    p = ex.Part("", "", v, nn, uv, f, j4[src], w4[src], src)
    p.side = np.where(np.arange(len(v)) < outer, 1.0, -1.0)
    return p, tri


def outfit_model(r: Result, mod: Path) -> dict:
    """Packs an outfit as a model of its own with the skeleton of the body."""
    stem, prefix = c.BODY_MODEL[r.gender], c.PREFIX[r.gender]
    tmp = BODIES / "mod2_tmp" / r.gender / prefix
    g, buf, nodes, *_ = mhr.load_glb(tmp / f"{stem}_mhr.glb")
    skin = next(nd["skin"] for nd in nodes if "mesh" in nd)
    joints = {nodes[k]["name"]: q for q, k in enumerate(g["skins"][skin]["joints"])}
    parts, sources, tints = meshes_of(r, joints)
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
    model = short(r.name, 11)
    entries = []
    for p in parts:
        mi = gb.add_mesh(p.name, p.bitmap, to_body(p.v), to_body(p.n), p.uv, p.f, p.j, p.w)
        gb.g["nodes"].append({"name": p.name, "mesh": mi, "skin": skin})
        gb.g["nodes"][0].setdefault("children", []).append(len(gb.g["nodes"]) - 1)
        entries.append({"node": p.name, "kind": "skin", "bitmap": p.bitmap})
    build = c.HERO / "h12" / "build" / model
    build.mkdir(parents=True, exist_ok=True)
    glb, meta = build / f"{model}.glb", build / f"{model}.kjkmdl.toml"
    gb.write(glb)
    mhr.write_custom_sidecar(tmp / f"{stem}_mhr.kjkmdl.toml", meta, entries)
    meta.write_text(meta.read_text(encoding="utf-8").replace(f'name = "{stem}"', f'name = "{model}"', 1), encoding="utf-8")
    mhr.run_kjk(["mdl", "pack", str(glb), "--meta", str(meta), "--reference", str(mhr.REF_TMP / prefix / f"{stem}.mdl"), "--auto-split-skin",
                 "--optimize-cache", "--allow-bone-drift", "--lods", "--out", str(build / "packed"), "--json"], capture=True)
    (mod / "override").mkdir(parents=True, exist_ok=True)
    for f in (build / "packed").glob(f"{model}*.md?"):
        ex.replace(f, mod / "override" / f.name)
    return {"model": model, "parts": parts, "sources": sources, "tints": tints, "build": build}


def outfit_bank(r: Result, made: dict, mod: Path) -> dict:
    """The sliders of an outfit: a bank with only its own meshes, and channels with the names of the body's bank."""
    now = places(unpacked(mod / "override" / f"{made['model']}.mdl", made["build"] / "bank") if not (made["build"] / "level0").is_dir()
                 else made["build"] / "level0" / f"{made['model']}.glb")
    parts = {p.name: p for p in made["parts"]}
    base = BankFile.read(BODIES / "mod2/mpfb_morphs" / f"{BANK[r.gender]}.mpfbm")
    bank = BankFile()
    bank.version, bank.prefix, bank.head, bank.offsets, bank.extra = 2, base.prefix, base.head, [], {}
    bank.meshes, bank.channels, at = [], {}, []
    for name, (v, uv) in now.items():
        p = parts[ex.owner(name, parts)]
        i = ex.match(v, uv, p.v, p.uv, name)
        at.append((len(bank.meshes), p.source[i], p.side[i]))
        bank.meshes.append((0, name, len(v)))
    n0 = c.normals(r.v, r.f)
    for k, name in enumerate(r.channels):
        turn = c.normals(r.v + r.moves[k], r.f) - n0
        if hasattr(r, "much"):
            # Points in tight folds keep the direction that is right in the poses.
            turn *= 1 - r.much[:, None]
        rows = [pack_row(mesh, to_mesh(r.moves[k][src]), to_mesh(turn[src] * side[:, None])) for mesh, src, side in at]
        if rows := [x for x in rows if x is not None]:
            bank.channels[name] = rows
    bank.write(mod / "mpfb_gear" / f"{r.name}.mpfbm")
    return {"channels": len(bank.channels), "points": sum(m[2] for m in bank.meshes)}


def outfit_file(r: Result, others: list[Result], mod: Path, pairs: bool, tex: bool) -> dict:
    """Writes one outfit: its model, its bank, its pictures and its gear file."""
    in_motion.prepare(r)
    made = outfit_model(r, mod)
    gear = GearFile()
    levels = triangle_maps(gear, mod / "override", made["model"], {s.name: s for s in made["sources"]}, made["build"])
    bank = outfit_bank(r, made, mod)
    below = neighbours(r, others, pairs)
    info = json.loads(result(r.name).with_name("info.json").read_text(encoding="utf-8"))
    marked = lambda x: gear.add(np.nonzero(x)[0], "<u4")  # noqa: E731
    s = r.settings
    head = {
        "version": VERSION, "kind": "outfit", "name": r.name, "label": s["label"], "gender": r.gender, "layer": s["layer"], "place": s["slot"],
        "chest_fit": s["chest_fit"] if s["slot"] in ON_CHEST else None, "model": made["model"], "bank": f"{r.name}.mpfbm",
        "tints": made["tints"], "meshes": [{"name": p.name, "tint": p.tint} for p in made["parts"]], "triangles": len(r.f),
        "hide": {"skin": marked(r.hide_body), "underwear": marked(r.hide_under),
                 "outfits": {n: {"triangles": len(b["hide"]), "hide": marked(b["hide"])} for n, b in below.items()}},
        "lift": info.get("slot lift", {}), "author": s["author"], "licence": s["licence"], "levels": levels,
    }
    gear.write(mod / "mpfb_gear" / f"{r.name}.kjkgear", head)
    if tex:
        mats = ex.r_materials(r)
        for m in np.unique(r.mat):
            textures.compile_material(mats[m], short(r.name) + (str(m) if len(np.unique(r.mat)) > 1 else ""), mod / "override", s.get("roughness"))
    return {"model": made["model"], "meshes": len(levels[0]), "triangles": [sum(x["triangles"] for x in rows) for rows in levels], **bank,
            "over": sorted(below), "tints": [t["name"] for t in made["tints"]]}


# ------------------------------------------------ hats and the rest


def hats(names: list[str], mod: Path) -> None:
    import gear
    import hair_bank
    import headwear
    import stage

    for n in names:
        h = headwear.fit(n)
        c.say(f"  {n}: {gear.hat(h, mod)}")
        table = json.loads((mod / "mpfb_gear" / f"{n}.json").read_text(encoding="utf-8"))
        table["tints"] = [{"name": (h.settings["tints"] or ["cloth"])[0], "color": hat_colour(h)}]
        # Hair that the hat does not know becomes the shortest style that it does know: the one whose lowest points hang highest.
        low = {s: float(np.percentile(np.load(c.OUTFITS / "hair" / s / "hair.npz")["v"][:, 1], 5)) for s in table["hair"].values()}
        if low:
            table["short"] = max(low, key=low.get)
        replace_bytes(mod / "mpfb_gear" / f"{n}.json", json.dumps(table, indent=1).encode("utf-8"))
        for style in table["hair"].values():
            folder = c.OUTFITS / "hair" / style
            hair_bank.write(folder, mod / "mpfb_hair" / f"{style}.kjkhair")
            for args, more in stage.hair_textures(folder, hair_bank.name_of(style), mod / "override"):
                stage.compile_texture(*args, **more)
            c.say(f"    {style}")


def hat_colour(h) -> list[float]:
    m = h.g.materials[0]
    r = SimpleNamespace(name="", mat=h.g.mat, uv=h.g.uv, fuv=h.g.fuv, v=h.v, f=h.g.f, settings=h.settings)
    old, ex._materials[""] = ex._materials.get(""), h.g.materials
    try:
        return middle_colour(r, np.ones(len(h.g.f), bool)) if m is not None else [1, 1, 1]
    finally:
        ex._materials.pop("", None)
        if old:
            ex._materials[""] = old


def presets(mod: Path) -> None:
    """Keeps the presets whose clothes are all in the mod."""
    have = {f.stem for f in (mod / "mpfb_gear").iterdir()}
    good = [p for p in PRESETS if {*p["outfits"], p.get("hat", p["outfits"][0])} <= have]
    replace_bytes(mod / "mpfb_gear" / "presets.json", json.dumps({"version": 1, "presets": good}, indent=1).encode("utf-8"))


def ready() -> list[str]:
    """The outfits that have a fit and an outfit file, without hats."""
    names = [f.stem for f in sorted(FOLDER.glob("*.json"))]
    return [n for n in names if result(n).is_file() and load(n)["slot"] != "head"]


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("outfits", nargs="*")
    p.add_argument("--hats", nargs="*", default=None, help="only these hats; without names, no hat")
    p.add_argument("--no-pairs", action="store_true", help="do not look for more outfits that may be worn together")
    p.add_argument("--no-textures", action="store_true")
    p.add_argument("--only-pairs", action="store_true", help="only look for outfits that may be worn together, and keep the results for the next call")
    p.add_argument("--only", choices=("body", "outfits", "hats", "slots", "presets"), nargs="*", default=("body", "outfits", "hats", "slots", "presets"))
    a = p.parse_args()
    mod = a.mod.resolve()
    if any(mod == f.resolve() or f.resolve() in mod.parents for f in ex.FORBIDDEN):
        raise SystemExit(f"{mod} belongs to another tool. Choose another folder.")
    others = [Result(n) for n in ready()] if "outfits" in a.only else []
    genders = [g for g in c.GENDERS if (mod / "override" / f"{c.BODY_MODEL[g]}.mdl").is_file()]
    if "body" in a.only:
        for g in genders:
            c.say(f"{g} body: {body_file(g, mod)}")
    if "outfits" in a.only:
        for r in others:
            if a.only_pairs and (not a.outfits or r.name in a.outfits):
                neighbours(r, others, True)
            elif (not a.outfits or r.name in a.outfits) and r.gender in genders:
                c.say(f"{r.name}: {outfit_file(r, others, mod, not a.no_pairs, not a.no_textures)}")
    if "slots" in a.only:
        import slots

        for g in genders:
            slots.write(g, mod / "mpfb_gear" / f"slots_{g}.json")
    if "hats" in a.only:
        have = [f.parent.name for f in sorted(c.OUTFITS.glob("*/gear.json"))]
        hats(have if a.hats is None else a.hats, mod)
    if "presets" in a.only:
        presets(mod)


if __name__ == "__main__":
    main()
