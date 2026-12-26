"""Reads garments from .obj, .mhclo, .glb and .gltf files, with their materials and textures.

A file is only read here. Nothing in it is changed, and its own scale and axes are kept. `source_body.py` turns it.
"""
from __future__ import annotations

import base64
import io
import json
import re
import struct
from pathlib import Path

import numpy as np
from PIL import Image

from core import Garment, Material, weld

FREE = ("cc0", "cc by", "cc-by", "public domain", "creative commons zero", "creative commons attribution")


class FileProblem(ValueError):
    """The file cannot be used. The message says why and what to do."""


def read(path: Path, meshes=None, more=()) -> Garment:
    """`meshes` names the meshes of a .glb file that belong to the garment, and `more` the ones that are needed besides."""
    path = Path(path)
    kind = path.suffix.lower()
    if kind == ".mhclo":
        return read_mhclo(path)[0]
    if kind == ".obj":
        return read_obj(path)
    if kind in (".glb", ".gltf"):
        return read_gltf(path, [*meshes, *more] if meshes else None)
    raise FileProblem(f"{path.name}: only .glb, .gltf, .obj and .mhclo files can be read. Export an .fbx or .blend file as .glb first.")


def without(g: Garment, drop: np.ndarray) -> Garment:
    """The garment without some of its triangles, and without the points that only they had."""
    used, new = np.unique(g.f[~drop], return_inverse=True)
    out = g.copy(v=g.v[used], f=new.reshape(-1, 3), fuv=g.fuv[~drop], mat=g.mat[~drop], w=None if g.w is None else g.w[used], quads=None, quad_uv=None, quad_mat=None,
                 mesh=None if g.mesh is None else g.mesh[~drop])
    kinds, out.mat = np.unique(out.mat, return_inverse=True)
    out.materials = [g.materials[i] for i in kinds]
    return out


# The bones that end a sleeve, a collar or a trouser leg. The names are those of KOTOR, Mixamo, Unreal and Rigify.
ENDS = {"hands": r"hand|fngr|finger|thumb|index|middle|ring|pinky|wrist", "head": r"head|eye|jaw|^f_|teeth", "feet": r"foot|toe|ball"}


def clean(g: Garment, settings: dict, path: Path) -> Garment:
    """Leaves out what the outfit file does not want, and gives materials the pictures that it names."""
    drop = np.zeros(len(g.f), bool)
    if "pelvis_g" in g.meshes:
        # A stock KOTOR model draws no picture on the boxes around its bones.
        drop |= np.isin(g.mat, [i for i, m in enumerate(g.materials) if m.name.startswith("mat_")])
    for part in settings.get("without", []):
        if part in ENDS and g.w is not None:
            on = [i for i, b in enumerate(g.bones) if re.search(ENDS[part], b.lower())]
            drop |= (g.w[:, on].sum(1) > 0.5)[g.f].any(1)
        else:
            drop |= np.isin(g.mat, [i for i, m in enumerate(g.materials) if m.name == part])
    # Some games draw thin cloth with a second face on the same points. One is enough here, because linings are added later.
    twin = np.sort(g.f, 1)
    _, first = np.unique(twin, axis=0, return_index=True)
    again = np.ones(len(g.f), bool)
    again[first] = False
    drop |= again
    if drop.all():
        raise FileProblem(f"{path.name}: nothing is left of the garment. Its materials are: {', '.join(m.name for m in g.materials)}.")
    g = without(g, drop) if drop.any() else g
    for m in g.materials:
        for key, file in settings.get("pictures", {}).get(m.name, {}).items():
            p = Path(file) if Path(file).is_absolute() else path.parent / file
            if key not in ("color", "normal", "rough", "ao") or not p.is_file():
                raise FileProblem(f"The picture {file} for {m.name} was not found, or \"{key}\" is not color, normal, rough or ao.")
            setattr(m, key, p)
    return g


# ---------------------------------------------------------------- .obj and .mhclo


def read_obj(path: Path, material: Material | None = None) -> Garment:
    v, vt, polys, polys_uv, mats, names = [], [], [], [], [], []
    libs, now = [], 0
    for line in path.open(encoding="utf-8", errors="replace"):
        a = line.split()
        if not a:
            continue
        if a[0] == "v":
            v.append([float(x) for x in a[1:4]])
        elif a[0] == "vt":
            vt.append([float(x) for x in a[1:3]])
        elif a[0] == "f":
            c = [q.split("/") for q in a[1:]]
            p = [int(q[0]) - 1 if int(q[0]) > 0 else len(v) + int(q[0]) for q in c]
            u = [(int(q[1]) - 1 if int(q[1]) > 0 else len(vt) + int(q[1])) if len(q) > 1 and q[1] else -1 for q in c]
            for k in range(1, len(p) - 2, 2) if len(p) > 4 else ():
                polys.append([p[0], p[k], p[k + 1], p[k + 2]])
                polys_uv.append([u[0], u[k], u[k + 1], u[k + 2]])
                mats.append(now)
            if len(p) > 4:
                if len(p) % 2:
                    polys.append([p[0], p[-2], p[-1], -1])
                    polys_uv.append([u[0], u[-2], u[-1], -1])
                    mats.append(now)
                continue
            polys.append(p + [-1] * (4 - len(p)))
            polys_uv.append(u + [-1] * (4 - len(u)))
            mats.append(now)
        elif a[0] == "usemtl":
            n = " ".join(a[1:])
            if n not in names:
                names.append(n)
            now = names.index(n)
        elif a[0] == "mtllib":
            libs.append(path.parent / line.split(None, 1)[1].strip())
    if not polys:
        raise FileProblem(f"{path.name} holds no faces.")
    v = np.array(v, np.float64)
    uv = np.array(vt, np.float64).reshape(-1, 2) if vt else np.zeros((1, 2))
    q, qu = np.array(polys), np.array(polys_uv)
    qu = np.where((qu < 0) & (q >= 0), 0, qu)
    known = {}
    for p in libs:
        if p.is_file():
            known.update(read_mtl(p))
    if material is not None:
        materials, mats = [material], [0] * len(mats)
    else:
        materials = [known.get(n, Material(n)) for n in names] or [Material(path.stem)]
    g = from_polygons(path.stem, v, uv, q, qu, np.array(mats), materials)
    return g


def from_polygons(name, v, uv, q, qu, mat, materials, **more) -> Garment:
    """Cuts four-sided faces into triangles along the shorter diagonal."""
    three = q[:, 3] < 0
    a = np.where(three, q[:, 2], q[:, 3])
    short = np.linalg.norm(v[q[:, 0]] - v[q[:, 2]], axis=1) <= np.linalg.norm(v[q[:, 1]] - v[a], axis=1)
    f, fu, fm = [], [], []
    for pick, corners in ((three, [(0, 1, 2)]), (~three & short, [(0, 1, 2), (0, 2, 3)]), (~three & ~short, [(0, 1, 3), (1, 2, 3)])):
        for c in corners:
            f.append(q[pick][:, c])
            fu.append(qu[pick][:, c])
            fm.append(mat[pick])
    f, fu, fm = np.concatenate(f), np.concatenate(fu), np.concatenate(fm)
    ok = (f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])
    return Garment(name, v, f[ok], uv, fu[ok], fm[ok], materials, quads=q, quad_uv=qu, quad_mat=mat, **more)


def read_mtl(path: Path) -> dict:
    out, m = {}, None
    for line in path.open(encoding="utf-8", errors="replace"):
        a = line.split()
        if not a:
            continue
        if a[0] == "newmtl":
            m = out[" ".join(a[1:])] = Material(" ".join(a[1:]))
        elif m is None:
            continue
        elif a[0] == "Kd":
            m.tint = tuple(float(x) for x in a[1:4])
        elif a[0] == "Pr":
            m.roughness = float(a[1])
        elif a[0] == "Pm":
            m.metal = float(a[1])
        elif a[0].lower() in ("map_kd", "norm", "map_bump", "bump", "map_pr", "map_d"):
            p = path.parent / a[-1]
            if p.is_file():
                key = {"map_kd": "color", "map_pr": "rough", "map_d": None}.get(a[0].lower(), "normal")
                if key:
                    setattr(m, key, p)
                else:
                    m.see_through = True
    for m in out.values():
        if m.color is not None:
            m.tint = (1.0, 1.0, 1.0)
    return out


def read_mhclo(path: Path):
    """A MakeHuman garment, and how its points hang on the MakeHuman body: three body points, their shares and an offset."""
    info, ids, shares, offsets = {}, [], [], []
    on = False
    for line in path.open(encoding="utf-8", errors="replace"):
        a = line.split()
        if not a or a[0].startswith("#"):
            continue
        if a[0] == "verts":
            on = True
        elif a[0] == "delete_verts":
            break
        elif re.fullmatch(r"-?\d+", a[0]) and on:
            if len(a) >= 9:
                ids.append([int(x) for x in a[:3]])
                shares.append([float(x) for x in a[3:6]])
                offsets.append([float(x) for x in a[6:9]])
            else:
                ids.append([int(a[0])] * 3)
                shares.append([1.0, 0.0, 0.0])
                offsets.append([0.0, 0.0, 0.0])
        else:
            info[a[0]] = " ".join(a[1:])
    obj = path.parent / info.get("obj_file", path.stem + ".obj")
    m = Material(path.stem)
    mh = path.parent / info.get("material", path.stem + ".mhmat")
    if mh.is_file():
        m = read_mhmat(mh)
    g = read_obj(obj, m)
    g.name = path.stem
    if len(ids) != len(g.v):
        raise FileProblem(f"{path.name} has {len(ids)} hanging points, but {obj.name} has {len(g.v)} points.")
    return g, np.array(ids), np.array(shares), np.array(offsets)


def read_mhmat(path: Path) -> Material:
    m = Material(path.stem)
    for line in path.open(encoding="utf-8", errors="replace"):
        a = line.split()
        if len(a) < 2:
            continue
        p = path.parent / a[1]
        if a[0] == "diffuseTexture" and p.is_file():
            m.color = p
        elif a[0] == "normalmapTexture" and p.is_file():
            m.normal = p
        elif a[0] == "aomapTexture" and p.is_file():
            m.ao = p
        elif a[0] == "diffuseColor":
            m.tint = tuple(float(x) for x in a[1:4])
        elif a[0] == "shininess":
            m.roughness = float(np.clip(1.0 - 0.75 * float(a[1]), 0.3, 0.95))
    if m.color is not None:
        m.tint = (1.0, 1.0, 1.0)
    return m


def licence(path: Path) -> str:
    """The licence that a MakeHuman file states in its header, or an empty text."""
    if path.suffix.lower() not in (".mhclo", ".obj"):
        return ""
    head = "".join(l for _, l in zip(range(40), path.open(encoding="utf-8", errors="replace"))).lower()
    for k, n in (("cc0", "CC0"), ("cc-by", "CC BY"), ("cc by", "CC BY"), ("agpl", "AGPL"), ("gpl", "GPL")):
        if k in head:
            return n
    return ""


def author(path: Path) -> str:
    """The people that a MakeHuman file names as its copyright holders, or an empty text."""
    if path.suffix.lower() not in (".mhclo", ".obj"):
        return ""
    lines = [l for _, l in zip(range(40), path.open(encoding="utf-8", errors="replace"))]
    found = [re.search(r"copyright \(c\)\s*(?:\d{4}(?:-\d{4})?)?\s*([^,\n]+)", l, re.I) for l in lines]
    return ", ".join(dict.fromkeys(m[1].strip() for m in found if m))


# ---------------------------------------------------------------- .glb and .gltf

TYPES = {5120: "<i1", 5121: "<u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class Gltf:
    def __init__(self, path: Path) -> None:
        self.path = path
        raw = path.read_bytes()
        chunk = b""
        if raw[:4] == b"glTF":
            n = struct.unpack_from("<I", raw, 12)[0]
            self.g = json.loads(raw[20 : 20 + n])
            if len(raw) > 28 + n:
                size = struct.unpack_from("<I", raw, 20 + n)[0]
                chunk = raw[28 + n : 28 + n + size]
        else:
            self.g = json.loads(raw)
        need = set(self.g.get("extensionsRequired", [])) - {"KHR_materials_unlit", "KHR_texture_transform", "KHR_mesh_quantization"}
        if need:
            raise FileProblem(f"{path.name} needs {', '.join(sorted(need))}, which this reader does not know. Export it again without compression.")
        self.buffers = [chunk if "uri" not in b else self._uri(b["uri"]) for b in self.g.get("buffers", [])]

    def _uri(self, uri: str) -> bytes:
        if uri.startswith("data:"):
            return base64.b64decode(uri.split(",", 1)[1])
        from urllib.parse import unquote

        p = (self.path.parent / unquote(uri)).resolve()
        if self.path.parent.resolve() not in p.parents:
            raise FileProblem(f"{self.path.name} points to a file outside its own folder: {uri}")
        return p.read_bytes()

    def view(self, i: int) -> tuple[bytes, int, int]:
        b = self.g["bufferViews"][i]
        return self.buffers[b["buffer"]], b.get("byteOffset", 0), b.get("byteStride", 0)

    def array(self, i: int) -> np.ndarray:
        a = self.g["accessors"][i]
        kind, n = np.dtype(TYPES[a["componentType"]]), WIDTH[a["type"]]
        out = np.zeros((a["count"], n), kind)
        if "bufferView" in a:
            buf, at, stride = self.view(a["bufferView"])
            at += a.get("byteOffset", 0)
            size = kind.itemsize * n
            stride = stride or size
            # The last element may end before a full stride.
            flat = np.frombuffer(buf, np.uint8, stride * (a["count"] - 1) + size, at)
            pick = np.arange(a["count"])[:, None] * stride + np.arange(size)[None]
            out = np.frombuffer(flat[pick].tobytes(), kind).reshape(a["count"], n).copy()
        if "sparse" in a:
            s = a["sparse"]
            buf, at, _ = self.view(s["indices"]["bufferView"])
            ids = np.frombuffer(buf, TYPES[s["indices"]["componentType"]], s["count"], at + s["indices"].get("byteOffset", 0))
            buf, at, _ = self.view(s["values"]["bufferView"])
            out[ids] = np.frombuffer(buf, kind, s["count"] * n, at + s["values"].get("byteOffset", 0)).reshape(-1, n)
        if a.get("normalized") and kind.kind in "iu":
            out = np.maximum(out / float(np.iinfo(kind).max), -1.0)
        return out

    def picture(self, i: int | None):
        """The picture of a texture, or None."""
        if i is None:
            return None
        t = self.g["textures"][i]
        src = t.get("source", t.get("extensions", {}).get("EXT_texture_webp", {}).get("source"))
        if src is None:
            return None
        im = self.g["images"][src]
        if "bufferView" in im:
            buf, at, _ = self.view(im["bufferView"])
            raw = buf[at : at + self.g["bufferViews"][im["bufferView"]]["byteLength"]]
        else:
            raw = self._uri(im["uri"])
        return Image.open(io.BytesIO(raw))

    def worlds(self) -> list:
        nodes = self.g.get("nodes", [])
        up = {c: i for i, n in enumerate(nodes) for c in n.get("children", [])}
        out: list = [None] * len(nodes)

        def world(i):
            if out[i] is None:
                n = nodes[i]
                if "matrix" in n:
                    m = np.array(n["matrix"], np.float64).reshape(4, 4).T
                else:
                    m = np.eye(4)
                    x, y, z, w = n.get("rotation", (0, 0, 0, 1))
                    m[:3, :3] = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                                          [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                                          [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]) * np.array(n.get("scale", (1, 1, 1)), np.float64)
                    m[:3, 3] = n.get("translation", (0, 0, 0))
                out[i] = world(up[i]) @ m if i in up else m
            return out[i]

        return [world(i) for i in range(len(nodes))]


def gltf_material(d: Gltf, i: int | None) -> Material:
    if i is None:
        return Material("plain")
    m = d.g["materials"][i]
    p = m.get("pbrMetallicRoughness", {})
    out = Material(m.get("name", f"material_{i}"))
    out.color = d.picture(p.get("baseColorTexture", {}).get("index"))
    out.tint = tuple(p.get("baseColorFactor", (1, 1, 1, 1))[:3])
    out.normal = d.picture(m.get("normalTexture", {}).get("index"))
    out.roughness, out.metal = float(p.get("roughnessFactor", 1.0)), float(p.get("metallicFactor", 1.0))
    mr = d.picture(p.get("metallicRoughnessTexture", {}).get("index"))
    if mr is not None:
        out.rough = mr.convert("RGB").split()[1]
        # The game's surface maps hold no metal channel, so a picture of metal only counts by its middle value.
        out.metal *= float(np.asarray(mr.convert("RGB").split()[2]).mean() / 255)
    ao = d.picture(m.get("occlusionTexture", {}).get("index"))
    out.ao = ao.convert("RGB").split()[0] if ao is not None else None
    out.see_through = m.get("alphaMode", "OPAQUE") != "OPAQUE"
    return out


def read_gltf(path: Path, nodes: list | None = None) -> Garment:
    """All meshes of the file as one garment, in the pose in which its skin was bound."""
    d = Gltf(path)
    worlds = d.worlds()
    materials, index = [], {}
    bones: list[str] = []
    joints: dict[str, np.ndarray] = {}
    vs, uvs, fs, ms, hs, ws, pieces_ = [], [], [], [], [], [], []
    at = 0
    for i, n in enumerate(d.g.get("nodes", [])):
        if "mesh" not in n or (nodes and n.get("name") not in nodes):
            continue
        m = worlds[i]
        skin = d.g["skins"][n["skin"]] if "skin" in n else None
        names = [d.g["nodes"][j].get("name", f"bone_{j}") for j in skin["joints"]] if skin else []
        if skin and "inverseBindMatrices" in skin:
            inv = d.array(skin["inverseBindMatrices"]).astype(np.float64).reshape(-1, 4, 4).transpose(0, 2, 1)
            # The bones say where the skin was bound. The first joint brings the mesh to the skeleton's resting pose.
            k = int(np.argmin([len(str(x)) for x in names])) if names else 0
            root = worlds[skin["joints"][k]] @ inv[k]
            if np.isfinite(root).all():
                m = root
            for j, x in zip(names, inv):
                joints[j] = (m @ np.linalg.inv(x))[:3, 3]
        elif skin:
            for j, k in zip(names, skin["joints"]):
                joints[j] = worlds[k][:3, 3]
        for b in names:
            if b not in bones:
                bones.append(b)
        for p in d.g["meshes"][n["mesh"]]["primitives"]:
            if p.get("mode", 4) != 4 or "POSITION" not in p["attributes"]:
                continue
            a = p["attributes"]
            v = d.array(a["POSITION"]).astype(np.float64) @ m[:3, :3].T + m[:3, 3]
            f = d.array(p["indices"]).ravel().astype(int) if "indices" in p else np.arange(len(v))
            f = f[: len(f) // 3 * 3].reshape(-1, 3)
            if np.linalg.det(m[:3, :3]) < 0:
                f = f[:, ::-1]
            uv = d.array(a["TEXCOORD_0"]).astype(np.float64) if "TEXCOORD_0" in a else np.zeros((len(v), 2))
            key = p.get("material")
            if key not in index:
                index[key] = len(materials)
                materials.append(gltf_material(d, key))
            vs.append(v)
            # Our texture places count from the bottom, as in an .obj file.
            uvs.append(np.c_[uv[:, 0], 1 - uv[:, 1]])
            fs.append(f + at)
            ms.append(np.full(len(f), index[key]))
            hs.append(np.full(len(f), len(pieces_)))
            w = None
            if skin and "JOINTS_0" in a:
                w = (d.array(a["JOINTS_0"]).astype(int), d.array(a["WEIGHTS_0"]).astype(np.float64), names)
            ws.append((at, len(v), w))
            pieces_.append(n.get("name", f"mesh_{i}"))
            at += len(v)
    if not vs:
        raise FileProblem(f"{path.name} holds no triangle meshes.")
    v = np.concatenate(vs)
    size = np.ptp(v, axis=0).max()
    vw, new, _ = weld(v, max(size, 1e-9) * 1e-6)
    f_uv = np.concatenate(fs)
    f = new[f_uv]
    ok = (f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])
    w = None
    if bones:
        full = np.zeros((len(v), len(bones)))
        for start, n, x in ws:
            if x is None:
                continue
            col = np.array([bones.index(b) for b in x[2]])
            for k in range(4):
                np.add.at(full, (np.arange(start, start + n), col[x[0][:, k]]), x[1][:, k])
        w = np.zeros((len(vw), len(bones)))
        np.add.at(w, new, full)
        w /= np.maximum(w.sum(1, keepdims=True), 1e-9)
    # The tint names a colour in linear light. The game multiplies a picture made for the screen.
    for m in materials:
        m.tint = tuple(float(np.clip(x, 0, 1)) ** (1 / 2.2) for x in m.tint)
    j = np.array([joints[b] for b in bones]) if bones else None
    return Garment(path.stem, vw, f[ok], np.concatenate(uvs), f_uv[ok], np.concatenate(ms)[ok], materials, w=w, bones=bones, joints=j,
                   mesh=np.concatenate(hs)[ok], meshes=pieces_)
