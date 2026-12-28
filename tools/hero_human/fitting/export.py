"""Puts fitted outfits on a body in a mod folder that Studio opens.

The body model gets the garments as new meshes next to the underwear. Skin, underwear and lower layers that are always
covered are left out. The slider bank gets the movement of the garments for every channel.
"""
from __future__ import annotations

import json
import os
import shutil
from pathlib import Path

import numpy as np

import core as c
import lods
import motion as mo
import rays
import textures
from bank_file import BankFile, carry_row, pack_row
from outfit import Result, source_path
from place import Skin
from model_space import BANK, BODIES, UV, mhr, numbers, places, short, to_body, to_mesh
from underwear import underwear

FORBIDDEN = [c.WORK / "mod_mhr_character", c.WORK / "h4_body", c.WORK / "checkpoints", c.HERO / "stage", c.HERO / "cast"]


class Part:
    """One mesh for the model, in the axes of our bodies. `source` tells which point of the garment or the old mesh each point is."""

    def __init__(self, name, bitmap, v, n, uv, f, j, w, source) -> None:
        self.name, self.bitmap, self.v, self.n, self.uv, self.f, self.j, self.w, self.source = name, bitmap, v, n, uv, f, j, w, source


def garment_parts(r: Result, joints: dict, covered: np.ndarray) -> list[Part]:
    """The meshes of a fitted garment, one for each material. Places with a lining get a second, inner sheet.

    `covered` marks the triangles that another outfit always covers.
    """
    out = []
    n = c.normals(r.v, r.f)
    col = [joints.get(b, -1) for b in r.bones]
    order = np.argsort(-r.w, axis=1)[:, :4]
    w4 = np.take_along_axis(r.w, order, 1)
    j4 = np.array(col)[order]
    if (j4[w4 > 0] < 0).any():
        raise ValueError(f"{r.name}: a bone of its weights is missing in the body model")
    j4[w4 <= 0] = 0
    keep = ~(r.hide_own | covered)
    lined = r.lining & ~rays.backed(r.v, r.f)
    for m in np.unique(r.mat[keep]):
        t = keep & (r.mat == m)
        corner = np.c_[r.f[t].ravel(), r.fuv[t].ravel()]
        pair, of = np.unique(corner, axis=0, return_inverse=True)
        f = of.reshape(-1, 3)
        # Garments count texture rows from the bottom, and the model file counts them from the top.
        v, uv, nn, src = r.v[pair[:, 0]], r.uv[pair[:, 1]] * [1, -1] + [0, 1], n[pair[:, 0]], pair[:, 0]
        inner = f[lined[t]]
        if len(inner):
            used, new = np.unique(inner, return_inverse=True)
            f = np.concatenate([f, len(v) + new.reshape(-1, 3)[:, ::-1]])
            v, nn = np.concatenate([v, v[used] - 0.0012 * nn[used]]), np.concatenate([nn, -nn[used]])
            uv, src = np.concatenate([uv, uv[used]]), np.concatenate([src, src[used]])
        name = f"of_{r.name}" + (f"_{m}" if len(r_materials(r)) > 1 else "")
        out.append(Part(name, short(r.name) + (str(m) if len(r_materials(r)) > 1 else ""), v, nn, uv, f, j4[src], w4[src], src))
        out[-1].inside = len(nn) - len(pair) if len(inner) else 0
    return out


_materials: dict = {}


def r_materials(r: Result) -> list:
    if r.name not in _materials:
        from source_body import find

        _materials[r.name] = find(source_path(r.settings), r.gender, r.settings).garment.materials
    return _materials[r.name]


def cut(v, n, uv, f, j, w, drop):
    """A mesh without the triangles `drop` and the points that only they had. Also tells the old number of each point."""
    f = f[~drop]
    used, new = np.unique(f, return_inverse=True)
    return v[used], n[used], uv[used], new.reshape(-1, 3), j[used], w[used], used


def add_bones(gb, skin_id: int, nodes: list, parents: dict, world, acc, used: set, gender: str) -> dict:
    """The number of each bone in the skin of the body model. Bones that only a garment needs are added, such as the neck for a high collar."""
    skin = gb.g["skins"][skin_id]
    number = {k: q for q, k in enumerate(skin["joints"])}
    at = {nd.get("name"): i for i, nd in enumerate(nodes)}
    more = sorted(at[n] for n in used if n in at and at[n] not in number)
    if more:
        if at.get("neck_g") in more:
            # The body and the head each have a neck bone. A collar follows the neck only when both turn around the same place.
            k = at["neck_g"]
            local = np.linalg.inv(world[parents[k]]) @ world[k]
            local[:3, 3] = to_body(mo.head_neck(gender)[0][None])[0]
            world[k] = world[parents[k]] @ local
            gb.g["nodes"][k]["translation"] = local[:3, 3].tolist()
        binds = list(acc(skin["inverseBindMatrices"]).astype(np.float64).reshape(-1, 4, 4).transpose(0, 2, 1))
        for k in more:
            # The nodes stand in another pose than the skin was bound in. A new bone keeps its place on the closest bone above it.
            up = parents[k]
            while up not in number:
                up = parents[up]
            binds.append(np.linalg.inv(world[k]) @ world[up] @ binds[number[up]])
        skin["joints"] = skin["joints"] + more
        gb.set_skin_binds(skin_id, np.stack(binds))
    return {nodes[k]["name"]: q for q, k in enumerate(skin["joints"])}


class Dressed:
    """The body model of one gender with outfits on."""

    def __init__(self, gender: str, outfits: list[Result], mod: Path, base: Path = BODIES / "mod2") -> None:
        self.gender, self.outfits, self.mod, self.base = gender, outfits, mod, base
        self.stem, self.prefix = c.BODY_MODEL[gender], c.PREFIX[gender]
        chest = {o.settings["chest_fit"] for o in outfits}
        if len(chest) > 1:
            raise SystemExit("These outfits hold the chest in different ways: " + ", ".join(f"{o.name} {o.settings['chest_fit']}" for o in outfits))
        self.skin = Skin(gender, chest.pop()) if chest else Skin(gender)
        b = c.body(gender)
        self.hide = np.any([o.hide_body for o in outfits], 0) if outfits else np.zeros(len(b["f"]), bool)
        self.tmp = BODIES / "mod2_tmp" / gender / self.prefix
        self.build = c.OUTFITS / "build" / mod.name / gender

    # ------------------------------------------------ the model

    def model(self, small_models=True) -> dict:
        g, buf, nodes, parents, world, at, acc = mhr.load_glb(self.tmp / f"{self.stem}_mhr.glb")
        gb = mhr.GlbBuilder(g, buf)
        self.old, entries, report = {}, [], {}
        skin_id = None
        parts = []
        bare = [g["meshes"][nd["mesh"]]["primitives"][0]["attributes"] for nd in nodes if "mesh" in nd and "bare" in nd["name"]]
        bare = (to_body(acc(bare[0]["POSITION"]).astype(np.float64)), acc(bare[0]["TEXCOORD_0"]).astype(np.float64)) if bare else None
        for i, nd in enumerate(nodes):
            if "mesh" not in nd:
                continue
            p = g["meshes"][nd["mesh"]]["primitives"][0]
            v, n, uv, j, w = (acc(p["attributes"][k]) for k in ("POSITION", "NORMAL", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"))
            f = acc(p["indices"]).reshape(-1, 3).astype(int)
            skin_id = nd["skin"] if skin_id is None else skin_id
            if "bare" in nd["name"]:
                # The body without underwear has no place below clothes. It is drawn in the smaller models, so it would show through.
                gb.g["nodes"][i].pop("mesh")
                gb.g["nodes"][i].pop("skin")
                continue
            mine = to_body(v.astype(np.float64))
            bitmap = g["materials"][p["material"]]["name"]
            drop, moved, n = self.change(nd["name"], mine, uv, bare, f, n)
            got = cut(moved, to_body(n), uv, f, j, w, drop)
            self.old[nd["name"]] = (mine, uv, got[-1])
            parts.append(Part(nd["name"], bitmap, *got))
            report[nd["name"]] = f"{len(got[3])} of {len(f)} triangles"
            gb.g["nodes"][i].pop("mesh")
            gb.g["nodes"][i].pop("skin")
        joints = add_bones(gb, skin_id, nodes, parents, world, acc, {n for o in self.outfits for n, on in zip(o.bones, (o.w > 0).any(0)) if on}, self.gender)
        for o in self.outfits:
            covered = np.any([np.zeros(len(o.f), bool)] + [x.hide_lower[o.name] for x in self.outfits if o.name in x.hide_lower], 0)
            for p in garment_parts(o, joints, covered):
                p.outfit = o
                parts.append(p)
                report[p.name] = f"{len(p.f)} triangles, {len(p.v)} points"
        names = {nd.get("name"): i for i, nd in enumerate(gb.g["nodes"])}
        for p in parts:
            if not len(p.f):
                continue
            mi = gb.add_mesh(p.name, p.bitmap, to_body(p.v), to_body(p.n), p.uv, p.f, p.j, p.w)
            if p.name in names:
                gb.g["nodes"][names[p.name]].update(mesh=mi, skin=skin_id)
            else:
                gb.g["nodes"].append({"name": p.name, "mesh": mi, "skin": skin_id})
                gb.g["nodes"][0].setdefault("children", []).append(len(gb.g["nodes"]) - 1)
            entries.append({"node": p.name, "kind": "skin", "bitmap": p.bitmap})
        self.parts = {p.name: p for p in parts}
        self.build.mkdir(parents=True, exist_ok=True)
        glb, meta = self.build / f"{self.stem}.glb", self.build / f"{self.stem}.kjkmdl.toml"
        gb.write(glb)
        mhr.write_custom_sidecar(self.tmp / f"{self.stem}_mhr.kjkmdl.toml", meta, entries)
        args = ["mdl", "pack", str(glb), "--meta", str(meta), "--reference", str(mhr.REF_TMP / self.prefix / f"{self.stem}.mdl"), "--auto-split-skin",
                "--optimize-cache", "--allow-bone-drift", "--out", str(self.build / "packed"), "--json"]
        if small_models:
            args.insert(-3, "--lods")
        text = mhr.run_kjk(args, capture=True)
        if small_models:
            lods.tuck_in(self.build / "packed", self.stem, self.gender, mhr.REF_TMP / self.prefix / f"{self.stem}.mdl")
        shutil.rmtree(self.build / "unpacked", ignore_errors=True)
        mhr.run_kjk(["mdl", "unpack", str(self.build / "packed" / f"{self.stem}.mdl"), "--out", str(self.build / "unpacked")])
        for f in (self.build / "packed").glob(f"{self.stem}*.md?"):
            replace(f, self.mod / "override" / f.name)
        report["pack"] = json.loads(text) if text and text.lstrip().startswith("{") else text
        return report

    def change(self, name, v, uv, bare, f, n):
        """What a mesh of the body loses below the clothes, and its new form when the clothes hold the chest in another way."""
        b = c.body(self.gender)
        if "underwear" in name:
            part = underwear(self.gender).at[name]
            return np.any([np.zeros(len(f), bool)] + [o.hide_under[part] for o in self.outfits], 0), v, n
        i = numbers(name, v, uv, b, bare)
        key = {tuple(sorted(t)): k for k, t in enumerate(b["f"].tolist())}
        # Points on the same place may have several numbers, so triangles that are not found are kept.
        tri = np.array([key.get(tuple(sorted(t)), -1) for t in i[f].tolist()])
        drop = np.where(tri >= 0, self.hide[tri], False)
        move = (self.skin.held - b["held"])[i]
        if np.abs(move).max() > 1e-5:
            n = to_body(self.skin.n)[i]
        return drop, v + move, n

    # ------------------------------------------------ the sliders

    def bank(self) -> BankFile:
        """The bank of the base mod, with its points in the new order and the garments added."""
        old = BankFile.read(self.base / "mpfb_morphs" / f"{BANK[self.gender]}.mpfbm")
        was = {n: x for n, x in places(self.tmp / "packed_body_unp" / f"{self.stem}.glb").items() if "bare" not in n}
        now = places(self.build / "unpacked" / f"{self.stem}.glb")
        number = {n: i for i, (_, n, _) in enumerate(old.meshes)}
        for n, (v, _) in was.items():
            if old.meshes[number[n]][2] != len(v):
                raise ValueError(f"{n}: the bank of the base mod does not belong to its model")
        meshes = [m for m in old.meshes if m[0]]
        again = {number[m[1]]: k for k, m in enumerate(meshes)}
        rows = {n: [(again[r[0]], *r[1:]) for r in part if r[0] in again] for n, part in old.channels.items()}
        cloth = []
        for name, (v, uv) in now.items():
            mesh = len(meshes)
            meshes.append((0, name, len(v)))
            p = self.parts[owner(name, self.parts)]
            at = match(v, uv, p.v, p.uv, name)
            if hasattr(p, "outfit"):
                cloth.append((mesh, p, at))
                continue
            self.carry(rows, old, was, number, mesh, p, at)
        for o in self.outfits:
            mine = [(mesh, p, at) for mesh, p, at in cloth if p.outfit is o]
            n0 = c.normals(o.v, o.f)
            for k, name in enumerate(o.channels):
                d = o.moves[k]
                turn = c.normals(o.v + d, o.f) - n0
                for mesh, p, at in mine:
                    side = np.ones(len(p.v))
                    side[len(p.v) - p.inside:] = -1 if p.inside else 1
                    row = pack_row(mesh, to_mesh(d[p.source[at]]), to_mesh(turn[p.source[at]] * side[at, None]))
                    if row is not None:
                        rows.setdefault(name, []).append(row)
        new = BankFile()
        new.__dict__.update(old.__dict__, meshes=meshes, channels=rows)
        if new.version == 2:
            new.extra = {**old.extra, "outfits": [o.name for o in self.outfits]}
        return new

    def carry(self, rows, old, was, number, mesh, p, at) -> None:
        """The movement of a body mesh for its points in the new order."""
        v, uv, _ = self.old[p.name]
        ids = p.source[at]
        family = {n: x for n, x in was.items() if owner(n, self.parts) == p.name}
        names = list(family)
        allv, alluv = (np.concatenate([family[n][k] for n in names]) for k in (0, 1))
        start = np.cumsum([0] + [len(family[n][0]) for n in names])
        k = match(v[ids], uv[ids], allv, alluv, p.name)
        for q, n in enumerate(names):
            mine = (k >= start[q]) & (k < start[q + 1])
            if not mine.any():
                continue
            where = np.nonzero(mine)[0]
            for channel, part in old.channels.items():
                for r in part:
                    if r[0] == number[n]:
                        got = carry_row(r, mesh, k[where] - start[q])
                        if got is not None:
                            rows[channel].append((mesh, got[1], where[got[2]].astype("<u4"), got[3], got[4]))

    # ------------------------------------------------ the folder

    def write(self, small_models=True, tex=True) -> dict:
        report = self.model(small_models)
        b = self.bank()
        b.write(self.mod / "mpfb_morphs" / f"{BANK[self.gender]}.mpfbm")
        if tex:
            for o in self.outfits:
                mats = r_materials(o)
                for p in self.parts.values():
                    if getattr(p, "outfit", None) is o:
                        m = mats[int(p.name.rsplit("_", 1)[1])] if len(mats) > 1 else mats[0]
                        textures.compile_material(m, p.bitmap, self.mod / "override", o.settings.get("roughness"))
        return report


def owner(name: str, parts: dict) -> str:
    """The mesh that a split mesh came from. The packer adds _p1, _p2 and so on."""
    if name in parts:
        return name
    head, _, tail = name.rpartition("_p")
    if head in parts and tail.isdigit():
        return head
    raise ValueError(f"{name} belongs to no mesh that was packed")


def match(v, uv, old_v, old_uv, label) -> np.ndarray:
    """For each new point, the old point with the same place and texture place."""
    d, i = c.B.cKDTree(np.c_[old_v, UV * old_uv]).query(np.c_[v, UV * uv])
    if d.max() > 3e-4:
        raise ValueError(f"{label}: points were not found again ({1000 * d.max():.2f} mm)")
    return i


def replace(src: Path, dst: Path) -> None:
    new = dst.with_name(dst.name + ".new")
    shutil.copyfile(src, new)
    os.replace(new, dst)


def base_folder(mod: Path, base: Path) -> None:
    """Links the files of the base mod into the new folder. Model and slider files are copied, so the base mod never changes."""
    mod = mod.resolve()
    if any(mod == f.resolve() or f.resolve() in mod.parents for f in FORBIDDEN):
        raise SystemExit(f"{mod} belongs to another tool. Choose a folder in work_mpfb/hero/outfits.")
    for f in base.rglob("*"):
        t = mod / f.relative_to(base)
        if f.is_dir():
            t.mkdir(parents=True, exist_ok=True)
        elif f.suffix == ".kjkphys":
            # The shaking of the chest names points of the old meshes, and the clothes do not take part in it yet.
            continue
        elif f.suffix == ".tpc":
            t.parent.mkdir(parents=True, exist_ok=True)
            if not t.exists():
                os.link(f, t)
        elif not t.exists():
            t.parent.mkdir(parents=True, exist_ok=True)
            replace(f, t)


def all_light(mod: Path) -> None:
    """Lets every model of the mod take all of the light, also the heads that were copied from the base mod."""
    import common

    for folder in (mod, mod.with_name(mod.name + "_v1")):
        for f in (folder / "override").glob("*.mdl"):
            common.take_all_light(f)


def pictures_bank(mod: Path, gender: str) -> None:
    """A second folder with a version 1 bank for the Studio of today. Heavy stacks sit on face sliders there, see body_shape/pictures.py."""
    import pictures

    other = mod.with_name(mod.name + "_v1")
    base_folder(other, mod)
    for f in (mod / "override").iterdir():
        t = other / "override" / f.name
        if f.suffix != ".tpc" or not t.exists() or not os.path.samefile(f, t):
            t.unlink(missing_ok=True)
            os.link(f, t)
    name = f"{BANK[gender]}.mpfbm"
    tmp = other / "mpfb_morphs" / f"{name}.new"
    pictures.convert(mod / "mpfb_morphs" / name, tmp, gender)
    os.replace(tmp, other / "mpfb_morphs" / name)
