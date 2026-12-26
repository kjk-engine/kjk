"""Packs hard equipment, such as hats, holsters and backpacks, as game models of its own.

A hat hangs on `head_g` and belt, back and thigh equipment hangs on a slot (see `slots.py`). The model's origin is the place
it hangs from. `mpfb_gear/<name>.json` tells the engine how each slider channel moves and scales it.
"""
from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import numpy as np

import core as c
import rays
import textures
from export import replace
from model_space import mhr, short, to_body

LODS = (0.5, 0.25)
# The games' own characters take all of the light. The packer's own values are 0.8 for lamps and 0.2 for the surroundings.
ALL_LIGHT = ("diffuse = [1.0, 1.0, 1.0]", "ambient = [1.0, 1.0, 1.0]")


def head_place(gender: str) -> np.ndarray:
    """The place of `head_g` in the bind pose of our body."""
    import common

    return np.asarray(common.body(gender)["bones"]["head_g"], float)


def pack(name: str, g: c.Garment, v: np.ndarray, origin: np.ndarray, mod: Path, rough=None, lined: np.ndarray | None = None) -> dict:
    """Writes `override/<name>.mdl`, a name of at most 11 letters, with its textures. `v` are places in the axes of our bodies, and `lined` marks triangles that are seen from both sides."""
    gb = mhr.GlbBuilder({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"name": name, "children": []}],
                         "meshes": [], "materials": [], "accessors": [], "bufferViews": [], "buffers": [{"byteLength": 0}]}, b"")
    n = c.normals(v, g.f)
    lines = ["[model]", f'name = "{name}"', 'classification = "other"', "affected_by_fog = true", 'game = "k1"', "anim_scale = 1.0", ""]
    count = 0
    (mod / "override").mkdir(parents=True, exist_ok=True)
    many = len(np.unique(g.mat)) > 1
    for m in np.unique(g.mat):
        t = g.mat == m
        pair, of = np.unique(np.c_[g.f[t].ravel(), g.fuv[t].ravel()], axis=0, return_inverse=True)
        f = of.reshape(-1, 3)
        p, uv, nn = v[pair[:, 0]] - origin, g.uv[pair[:, 1]] * [1, -1] + [0, 1], n[pair[:, 0]]
        back = f if lined is None else f[lined[t]]
        if len(back):
            used, new = np.unique(back, return_inverse=True)
            f = np.concatenate([f, len(p) + new.reshape(-1, 3)[:, ::-1]])
            p, uv, nn = np.concatenate([p, p[used] - 0.0008 * nn[used]]), np.concatenate([uv, uv[used]]), np.concatenate([nn, -nn[used]])
        bitmap = short(name) + (str(m) if many else "")
        node = f"{name}_{m}" if many else f"{name}_mesh"
        mesh = gb.add_mesh(node, bitmap, to_body(p), to_body(nn), uv, f)
        gb.g["nodes"].append({"name": node, "mesh": mesh})
        gb.g["nodes"][0]["children"].append(len(gb.g["nodes"]) - 1)
        lines += ["[[meshes]]", f'node = "{node}"', 'kind = "trimesh"', f'bitmap = "{bitmap}"', "shadow = true", "transparency_hint = 0", *ALL_LIGHT, ""]
        textures.compile_material(g.materials[m], bitmap, mod / "override", rough)
        count += len(f)
    build = c.OUTFITS / "build" / mod.name / "gear"
    build.mkdir(parents=True, exist_ok=True)
    gb.write(build / f"{name}.glb")
    (build / f"{name}.kjkmdl.toml").write_text("\n".join(lines), encoding="utf-8")
    mhr.run_kjk(["mdl", "pack", str(build / f"{name}.glb"), "--meta", str(build / f"{name}.kjkmdl.toml"), "--optimize-cache", "--lods",
                 "--lod1-ratio", str(LODS[0]), "--lod2-ratio", str(LODS[1]), "--out", str(build / "packed"), "--json"], capture=True)
    for x in (build / "packed").glob(f"{name}*.md?"):
        replace(x, mod / "override" / x.name)
    return {"triangles": count, "models": sorted(x.name for x in (build / "packed").glob(f"{name}*.mdl"))}


def hat(h, mod: Path) -> dict:
    """The model of a hat, its slider table, and the hair styles that fit below it."""
    name, gender = h.settings["name"], h.settings["gender"]
    origin = head_place(gender)
    model = short(name, 11)
    r = pack(model, h.g, h.v, origin, mod, h.settings.get("roughness"), ~rays.backed(h.v, h.g.f))
    table = json.loads((c.OUTFITS / name / "gear.json").read_text(encoding="utf-8"))
    # The engine works from the bone, so the middle of the scaling is given from there too.
    table |= {"model": model, "origin": [round(float(x), 6) for x in origin], "hair": {}}
    for f in sorted((c.OUTFITS / "hair").glob(f"*_{name}/hair.json")):
        meta = json.loads(f.read_text(encoding="utf-8"))
        table["hair"][meta["style"]] = meta["name"]
    out = mod / "mpfb_gear" / f"{name}.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    new = out.with_name(out.name + ".new")
    new.write_text(json.dumps(table, indent=1), encoding="utf-8")
    os.replace(new, out)
    return r


def head_with(h, mod: Path, stem: str, style: Path | None = None) -> dict:
    """For pictures in the Studio of today: a head model that holds the hair and the hat as meshes of its own."""
    if str(c.HERE.parent) not in sys.path:
        sys.path.append(str(c.HERE.parent))
    import build_head
    import stage
    from head_parts import Part

    gender = h.settings["gender"]
    old = build_head.hair_parts
    n, thick = c.normals(h.v, h.g.f), rays.backed(h.v, h.g.f)
    many = len(np.unique(h.g.mat)) > 1

    def with_hat(head, folder, texture, level=0):
        out = old(head, folder, stem, level) if folder.name != "none" else []
        for m in np.unique(h.g.mat):
            t = h.g.mat == m
            pair, of = np.unique(np.c_[h.g.f[t].ravel(), h.g.fuv[t].ravel()], axis=0, return_inverse=True)
            f, v, nn, uv = of.reshape(-1, 3), h.v[pair[:, 0]], n[pair[:, 0]], h.g.uv[pair[:, 1]]
            k = len(v)
            v, nn, uv, f = np.r_[v, v - 0.0008 * nn], np.r_[nn, -nn], np.r_[uv, uv], np.r_[f, k + f[~thick[t]][:, ::-1]]
            part = Part(f"hat_{m}", short(h.settings["name"]) + (str(m) if many else ""), v, uv, f, np.arange(len(v)), nn, shadow=True, clear=False)
            out.append((part, np.tile([0.0, 0.0, 1.0], (len(v), 1))))
        return out

    build_head.hair_parts = with_hat
    try:
        r = build_head.build(gender, mod, stem=stem, hair=style or Path("none"))
    finally:
        build_head.hair_parts = old
    prefix = c.PREFIX[gender]
    stage.textures(gender, prefix, mod / "override")
    if style:
        for args, more in stage.hair_textures(style, f"{stem}_hr", mod / "override"):
            stage.compile_texture(*args, **more)
    for m in np.unique(h.g.mat):
        textures.compile_material(h.g.materials[m], short(h.settings["name"]) + (str(m) if many else ""), mod / "override", h.settings.get("roughness"))
    return r
