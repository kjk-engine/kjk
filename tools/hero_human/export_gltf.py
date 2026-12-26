"""Exports a finished character for other tools: `python export_gltf.py <mod folder> <body> <head> <out folder> [--fbx] [--lods]`.

`<mod folder>` is a character mod, and `<body>` and `<head>` are the names of its models, such as `p_bastilaba p_bastilah`.
The result is one skeletal mesh in a `.glb` file with its textures beside it:

- The bones have the names of Unreal's mannequin, so Unreal's retargeting finds them by itself.
- The face has the 52 face shapes of Apple's ARKit as morph targets, and a few more. Face capture apps use these names.
- The eyeballs turn on the bones `eye_l` and `eye_r`.
"""
from __future__ import annotations

import argparse
import io
import json
import re
import struct
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

import common as c
import expressions as ex

mhr = c.exporter()
Image.MAX_IMAGE_PIXELS = None
BLENDER = Path("C:/Program Files/Blender Foundation/Blender 5.2/blender.exe")

HAIR_GAIN = 1.5
SIDES = {
    "collar_g": "clavicle", "bicep_g": "upperarm", "bicepl_g": "upperarm_twist_01", "forearm_g": "lowerarm", "hand_g": "hand", "hand": "weapon",
    "elbowf_g": "elbow_front", "elbowu_g": "elbow_back", "thumbb_g": "thumb_01", "thumbt_g": "thumb_02", "afngrb_g": "pinky_01", "afngrt_g": "pinky_02",
    "bfngrb_g": "ring_01", "bfngrt_g": "ring_02", "cfngrb_g": "middle_01", "cfngrt_g": "middle_02", "dfngrb_g": "index_01", "dfngrt_g": "index_02",
    "thigh_g": "thigh", "shin_g": "calf", "foot_g": "foot", "foott_g": "ball",
}
NAMES = {"pelvis_g": "pelvis", "torso_g": "spine_01", "torsoupr_g": "spine_02", "necklwr_g": "neck_01", "neck_g": "neck_02", "head_g": "head", "eyela": "eye_l", "eyera": "eye_r"}
NAMES |= {s + k: f"{v}_{s}" for s in "lr" for k, v in SIDES.items()}
PARENTS = {"pelvis": "root", "spine_01": "pelvis", "spine_02": "spine_01", "neck_01": "spine_02", "neck_02": "neck_01", "head": "neck_02", "eye_l": "head", "eye_r": "head"}
for _s in "lr":
    PARENTS |= {f"{a}_{_s}": (f"{b}_{_s}" if b not in ("spine_02", "pelvis") else b) for a, b in (
        ("clavicle", "spine_02"), ("upperarm", "clavicle"), ("upperarm_twist_01", "upperarm"), ("lowerarm", "upperarm"), ("hand", "lowerarm"), ("weapon", "hand"),
        ("elbow_front", "lowerarm"), ("elbow_back", "upperarm"), ("thigh", "pelvis"), ("calf", "thigh"), ("foot", "calf"), ("ball", "foot"))}
    for _f in ("thumb", "index", "middle", "ring", "pinky"):
        PARENTS |= {f"{_f}_01_{_s}": f"hand_{_s}", f"{_f}_02_{_s}": f"{_f}_01_{_s}"}


def arkit() -> dict[str, list[str]]:
    """ARKit's face shapes, each as a list of the rig's own controls."""
    out = {
        "browInnerUp": ["inner_brow_raiser_l", "inner_brow_raiser_r"], "cheekPuff": ["cheek_puff_l", "cheek_puff_r"], "jawForward": ["jaw_thrust"],
        "jawLeft": ["jaw_sideways_left"], "jawRight": ["jaw_sideways_right"], "jawOpen": ["jaw_drop"], "mouthClose": ["lips_toward"],
        "mouthFunnel": ["lip_funneler_lb", "lip_funneler_lt", "lip_funneler_rb", "lip_funneler_rt"], "mouthPucker": ["lip_pucker_l", "lip_pucker_r"],
        "mouthLeft": ["mouth_left"], "mouthRight": ["mouth_right"], "mouthRollLower": ["lip_suck_lb", "lip_suck_rb"], "mouthRollUpper": ["lip_suck_lt", "lip_suck_rt"],
        "mouthShrugLower": ["chin_raiser_b"], "mouthShrugUpper": ["chin_raiser_t"], "tongueOut": ["tongue_out"],
        "eyeLookInLeft": ["eyes_look_right_l"], "eyeLookOutLeft": ["eyes_look_left_l"], "eyeLookInRight": ["eyes_look_left_r"], "eyeLookOutRight": ["eyes_look_right_r"],
    }
    both = {
        "browDown": "brow_lowerer", "browOuterUp": "outer_brow_raiser", "cheekSquint": "cheek_raiser", "eyeBlink": "eyes_closed", "eyeLookDown": "eyes_look_down",
        "eyeLookUp": "eyes_look_up", "eyeSquint": "lid_tightener", "eyeWide": "upper_lid_raiser", "mouthDimple": "dimpler", "mouthFrown": "lip_corner_depressor",
        "mouthLowerDown": "lower_lip_depressor", "mouthPress": "lip_pressor", "mouthSmile": "lip_corner_puller", "mouthStretch": "lip_stretcher",
        "mouthUpperUp": "upper_lip_raiser", "noseSneer": "nose_wrinkler",
    }
    for name, control in both.items():
        out |= {f"{name}Left": [f"{control}_l"], f"{name}Right": [f"{control}_r"]}
    if len(out) != 52:
        raise ValueError(f"{len(out)} face shapes instead of 52")
    # Shapes that ARKit does not have.
    more = {"cheekSuckLeft": ["cheek_suck_l"], "cheekSuckRight": ["cheek_suck_r"], "mouthTightenLeft": ["lip_tightener_l"], "mouthTightenRight": ["lip_tightener_r"],
            "tongueLeft": ["tongue_left"], "tongueRight": ["tongue_right"], "tongueUp": ["tongue_up"], "tongueDown": ["tongue_down"]}
    return dict(sorted(out.items())) | more


class Model:
    """One packed model in metres, with +Z in front of the character and +X at its left."""

    TURN = np.diag([-1.0, 1.0, -1.0])

    def __init__(self, path: Path, folder: Path) -> None:
        mhr.run_kjk(["mdl", "unpack", str(path), "--out", str(folder)], capture=True)
        g, _, self.nodes, self.parents, world, self.at, acc = mhr.load_glb(folder / f"{path.stem}.glb")
        self.world = {}
        for i, nd in enumerate(self.nodes):
            m = np.eye(4)
            m[:3, :3], m[:3, 3] = self.TURN @ world[i][:3, :3] @ self.TURN, self.TURN @ world[i][:3, 3]
            self.world[nd["name"].lower()] = m
        self.meshes = []
        for i, nd in enumerate(self.nodes):
            if "mesh" not in nd:
                continue
            p = g["meshes"][nd["mesh"]]["primitives"][0]
            a = p["attributes"]
            m = world[i]
            joints = [self.nodes[j]["name"].lower() for j in g["skins"][nd["skin"]]["joints"]]
            w = acc(a["WEIGHTS_0"]).astype(np.float64)
            w = w / (255.0 if w.max() > 1.5 else 1.0)
            self.meshes.append({
                "name": nd["name"], "material": g["materials"][p["material"]]["name"].lower(),
                "v": (acc(a["POSITION"]) @ m[:3, :3].T + m[:3, 3]) @ self.TURN, "n": acc(a["NORMAL"]) @ m[:3, :3].T @ self.TURN,
                "uv": acc(a["TEXCOORD_0"]).astype(np.float32), "f": acc(p["indices"]).reshape(-1, 3).astype(np.int64),
                "bones": np.array(joints)[acc(a["JOINTS_0"]).astype(int)], "w": w / w.sum(1, keepdims=True),
            })


def merge(meshes: list[dict]) -> dict:
    """Parts of one material become one mesh again. Points that the packer had doubled are joined."""
    first = np.cumsum([0] + [len(m["v"]) for m in meshes])
    a = {k: np.concatenate([m[k] for m in meshes]) for k in ("v", "n", "uv", "bones", "w")}
    f = np.concatenate([m["f"] + o for m, o in zip(meshes, first)])
    key = np.round(np.c_[a["v"] * 1e6, a["uv"] * 1e5, a["n"] * 100]).astype(np.int64)
    _, one, inv = np.unique(key, axis=0, return_index=True, return_inverse=True)
    f = inv.reshape(-1)[f]
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]
    return {**{k: x[one] for k, x in a.items()}, "f": f, "material": meshes[0]["material"]}


def face_shapes(mesh: dict, head: Model, face: dict) -> dict[str, tuple[np.ndarray, np.ndarray]]:
    """Moves of points and normals for each face shape, with the bones as the engine moves them."""
    names, control = face["controls"], np.array(face["control"]).reshape(len(face["bones"]), 6, -1)
    row = {n.lower(): i for i, n in enumerate(face["bones"])}
    base = head.world["head_g"][:3, :3]
    out = {}
    share = [(b, (mesh["bones"] == b) * mesh["w"]) for b in np.unique(mesh["bones"]) if b in row]
    share = [(b, s.sum(1)) for b, s in share]
    # The file's axes are Z up with the character looking along +Y. `TO_FILE` turns glTF's axes to them.
    from drivers import TO_FILE

    back = Model.TURN @ np.asarray(TO_FILE).T
    for name, parts in arkit().items():
        dv, dn = np.zeros_like(mesh["v"]), np.zeros_like(mesh["n"])
        x = sum(control[:, :, names.index(p)] for p in parts)
        for b, s in share:
            k = np.nonzero(s > 0)[0]
            q = x[row[b]]
            if not len(k) or np.abs(q).max() < 1e-7:
                continue
            m = head.world[b]
            # The move and the turn are given in the head bone's space.
            space = base @ back
            r = space @ ex.rotation(q[None, 3:])[0] @ space.T
            dv[k] += s[k, None] * ((mesh["v"][k] - m[:3, 3]) @ (r - np.eye(3)).T + space @ q[:3])
            dn[k] += s[k, None] * (mesh["n"][k] @ (r - np.eye(3)).T)
        out[name] = dv.astype(np.float32), dn.astype(np.float32)
    return out


def read_texture(path: Path) -> tuple[np.ndarray, dict]:
    """The picture of a texture and the material keys in the text at its end."""
    d = path.read_bytes()
    packed, _, w, h, kind, _ = struct.unpack_from("<IfHHBB", d)
    channels = {1: 1, 2: 3, 4: 4, 5: 3, 7: 4}.get(kind)
    if channels is None or (packed and channels == 1):
        raise ValueError(f"{path.name} has a pixel format that this script does not know.")
    if packed:
        # The blocks are those of a .dds file, so Pillow reads them behind a .dds header.
        code = {2: b"DXT1", 4: b"DXT5"}.get(kind, b"DX10")
        header = struct.pack("<4sIIIIIII44x", b"DDS ", 124, 0x81007, h, w, packed, 0, 1) + struct.pack("<II4s20x", 32, 4, code) + struct.pack("<I16x", 0x1000)
        if kind in (5, 7):
            header += struct.pack("<IIIII", {5: 83, 7: 98}[kind], 3, 0, 1, 0)
        a = np.asarray(Image.open(io.BytesIO(header + d[128 : 128 + packed])).convert("RGB" if channels == 3 else "RGBA"))
    else:
        a = np.frombuffer(d, np.uint8, w * h * channels, 128).reshape(h, w, channels)
    # The text follows the pixels without a line break, so the first key is glued to them.
    found = re.findall(r"(?<![a-z_])([a-z_]{4,}) (-?[0-9][-0-9. ]*)(?=[\r\n;]|$)", d[-4000:].decode("latin-1"))
    keys = {k: [float(x) for x in v.split()] for k, v in found}
    return a[::-1], keys


def tint(a: np.ndarray, rgb) -> np.ndarray:
    """Multiplies a picture by a colour. Like the engine, it multiplies the stored values and not linear light."""
    out = a.copy()
    for k in range(3):
        out[..., k] = np.clip(a[..., k] * float(rgb[k]) + 0.5, 0, 255).astype(np.uint8)
    return out


def tint_eye(a: np.ndarray, keys: dict) -> np.ndarray:
    """Gives the iris and the white of an eye the colours that the engine gives them."""
    h, w = a.shape[:2]
    y, x = np.mgrid[:h, :w]
    far = np.hypot((x + 0.5) / w - 0.5, (y + 0.5) / h - 0.5) / float(np.ravel(keys.get("eye_iris_r", 0.14))[0])
    white = np.clip((far - 0.94) / 0.12, 0, 1)[..., None]
    iris, outer = (tint(a, keys.get(k, (1, 1, 1))) for k in ("eye_tint", "sclera_tint"))
    out = a.copy()
    out[..., :3] = (iris[..., :3] * (1 - white) + outer[..., :3] * white + 0.5).astype(np.uint8)
    return out


def material(name: str, mod: Path, out: Path) -> dict:
    """Writes the pictures of one material the way glTF wants them, and returns the material."""
    from stage import SKIN

    o = mod / "override"
    color, keys = read_texture(o / f"{name}.tpc")
    rm = o / f"{name}_rm.tpc"
    m = {"name": name, "pbrMetallicRoughness": {"metallicFactor": 1.0, "roughnessFactor": 1.0}, "extras": {}}
    if rm.is_file():
        a, more = read_texture(rm)
        keys |= more
        skin = "skin_sss" in keys
        orm = np.stack([a[..., 2], a[..., 0], np.zeros_like(a[..., 0]) if skin or "hair_shader" in keys or "eye_shader" in keys else a[..., 1]], -1)
        Image.fromarray(orm).save(out / f"{name}_orm.png")
        m["pbrMetallicRoughness"]["metallicRoughnessTexture"] = m["occlusionTexture"] = {"file": f"{name}_orm.png"}
        if skin and "skin_thin" in keys:
            Image.fromarray(a[..., 1]).save(out / f"{name}_thin.png")
    else:
        m["pbrMetallicRoughness"] |= {"metallicFactor": 0.0, "roughnessFactor": 0.5}
    if "skin_tone" in keys:
        # The usual tone only makes up for the engine's film curve.
        color = tint(color, [x / y for x, y in zip(keys["skin_tone"], SKIN["skin_tone"])])
    if "hair_color" in keys and keys["hair_color"][0] >= 0:
        # The strands keep their light and dark, and their mean brightness becomes the colour (`material_maps.rs`).
        light = color[..., :3].astype(np.float32) @ np.float32([0.299, 0.587, 0.114]) / 255
        solid = color[..., 3].astype(np.float32) if color.shape[-1] == 4 else np.ones_like(light)
        mean = max(float((light * solid).sum() / max(solid.sum(), 1)), 0.02)
        rgb = np.float32(keys["hair_color"]) * np.float32(keys.get("hair_tint", [1, 1, 1])) * HAIR_GAIN / mean
        color = color.copy()
        color[..., :3] = np.clip(light[..., None] * 255 * rgb + 0.5, 0, 255).astype(np.uint8)
    elif "hair_tint" in keys:
        # The engine's hair lets light through its strands. Other programs' plain materials do not, so the strands get a brighter colour there.
        color = tint(color, [HAIR_GAIN * x for x in keys["hair_tint"]])
    if "eye_shader" in keys:
        color = tint_eye(color, keys)
    wet = "wet_shader" in keys
    if wet:
        color = np.dstack([np.full(color.shape[:2] + (3,), 255, np.uint8), (color[..., 0] * 0.12).astype(np.uint8)])
        m["pbrMetallicRoughness"] = {"metallicFactor": 0.0, "roughnessFactor": 0.03}
    Image.fromarray(color).save(out / f"{name}.png")
    m["pbrMetallicRoughness"]["baseColorTexture"] = {"file": f"{name}.png"}
    if color.shape[-1] == 4 and color[..., 3].min() < 250:
        soft = wet or keys.get("hair_soft", [0])[0] > 0.5
        m |= {"alphaMode": "BLEND"} if soft else {"alphaMode": "MASK", "alphaCutoff": 0.4}
        m["doubleSided"] = True
    normal = o / f"{name}_n.tpc"
    if normal.is_file() and not wet:
        a = read_texture(normal)[0][..., :3].copy()
        if "hair_shader" in keys and keys.get("hair_flow", [0])[0]:
            pass  # This picture holds the direction of the hairs, which only the engine's hair shader reads.
        else:
            if a[..., 2].max() < 8:
                # The smallest format stores two directions, and the third follows from them.
                xy = a[..., :2].astype(np.float32) / 127.5 - 1
                a[..., 2] = np.sqrt(np.maximum(1 - (xy * xy).sum(-1), 0)) * 127.5 + 128
            # glTF wants green to point up the picture.
            a[..., 1] = 255 - a[..., 1]
            Image.fromarray(a).save(out / f"{name}_n.png")
            m["normalTexture"] = {"file": f"{name}_n.png"}
    m["extras"] = {"kjk_keys": keys}
    return m


class Writer:
    def __init__(self) -> None:
        self.data, self.views, self.accessors, self.size = [], [], [], 0

    def add(self, a: np.ndarray, target: int | None = None, bounds=False) -> int:
        a = np.ascontiguousarray(a)
        kind = {np.dtype("f4"): 5126, np.dtype("u4"): 5125, np.dtype("u2"): 5123, np.dtype("u1"): 5121}[a.dtype]
        raw = a.tobytes()
        raw += b"\0" * (-len(raw) % 4)
        self.views.append({"buffer": 0, "byteOffset": self.size, "byteLength": a.nbytes} | ({"target": target} if target else {}))
        self.data.append(raw)
        self.size += len(raw)
        shape = "SCALAR" if a.ndim == 1 else {2: "VEC2", 3: "VEC3", 4: "VEC4", 16: "MAT4"}[a.shape[1]]
        acc = {"bufferView": len(self.views) - 1, "componentType": kind, "count": len(a), "type": shape}
        if bounds:
            acc |= {"min": a.min(0).tolist(), "max": a.max(0).tolist()}
        self.accessors.append(acc)
        return len(self.accessors) - 1


def quaternion(r: np.ndarray) -> list[float]:
    w = np.array([1 + r[0, 0] + r[1, 1] + r[2, 2], 1 + r[0, 0] - r[1, 1] - r[2, 2], 1 - r[0, 0] + r[1, 1] - r[2, 2], 1 - r[0, 0] - r[1, 1] + r[2, 2]])
    k = int(w.argmax())
    s = 2 * np.sqrt(max(w[k], 1e-12))
    a, b, d = (r[2, 1], r[1, 2]), (r[0, 2], r[2, 0]), (r[1, 0], r[0, 1])
    q = [
        [(a[0] - a[1]) / s, (b[0] - b[1]) / s, (d[0] - d[1]) / s, s / 4],
        [s / 4, (d[0] + d[1]) / s, (b[0] + b[1]) / s, (a[0] - a[1]) / s],
        [(d[0] + d[1]) / s, s / 4, (a[0] + a[1]) / s, (b[0] - b[1]) / s],
        [(b[0] + b[1]) / s, (a[0] + a[1]) / s, s / 4, (d[0] - d[1]) / s],
    ][k]
    q = np.array(q) / np.linalg.norm(q)
    return [float(x) for x in q]


def export(mod: Path, body_name: str, head_name: str, out: Path, level: int = 0) -> Path:
    out.mkdir(parents=True, exist_ok=True)
    end = f"_lod{level}" if level else ""
    with tempfile.TemporaryDirectory() as t:
        body = Model(mod / "override" / f"{body_name}{end}.mdl", Path(t) / "body")
        head = Model(mod / "override" / f"{head_name}{end}.mdl", Path(t) / "head")
    hook = body.world["headhook"][:3, 3]
    for m in head.world.values():
        m[:3, 3] += hook
    for m in head.meshes:
        m["v"] = m["v"] + hook
    # The skeleton: Unreal's names, and the rest places of the model.
    bones = {"root": np.eye(4)}
    for old, new in NAMES.items():
        source = head if new in ("neck_01", "neck_02", "head", "eye_l", "eye_r") else body
        if old in source.world:
            bones[new] = source.world[old].copy()
    order = ["root"]
    while len(order) < len(bones):
        order += [n for n in bones if n not in order and PARENTS.get(n) in order]
    index = {n: i for i, n in enumerate(order)}
    nodes = []
    for n in order:
        m = bones[n] if n == "root" else np.linalg.inv(bones[PARENTS[n]]) @ bones[n]
        nodes.append({"name": n, "translation": [float(x) for x in m[:3, 3]], "rotation": quaternion(m[:3, :3])})
        if n != "root":
            nodes[index[PARENTS[n]]].setdefault("children", []).append(index[n])
    w = Writer()
    inverse = np.stack([np.linalg.inv(bones[n]).T.reshape(16) for n in order]).astype(np.float32)
    skin = {"joints": list(range(len(order))), "skeleton": 0, "inverseBindMatrices": w.add(inverse)}

    # The body comes in two versions. The one that is worn with clothes has no skin under them, so nothing can poke through.
    groups: dict[tuple[str, str], list[dict]] = {}
    for m in body.meshes:
        if "bare" not in m["name"]:
            groups.setdefault(("Body", m["material"]), []).append(m)
    for m in head.meshes:
        groups.setdefault(("Hair" if m["name"].startswith(("hd_hair", "hd_loose", "hd_gold")) else "Face", m["material"]), []).append(m)
    face = json.loads((mod / "models" / f"{head_name}.kjkface").read_text(encoding="utf-8"))
    shapes = list(arkit())
    materials, found, meshes = [], {}, {}
    fallback = {b: "head" for b in list(head.world)}
    for (part, name), rows in groups.items():
        m = merge(rows)
        if name not in found:
            found[name] = len(materials)
            materials.append(material(name, mod, out))
        moves = face_shapes(m, head, face) if part == "Face" else {}
        to = np.vectorize(lambda b: index[NAMES[b]] if b in NAMES and NAMES[b] in index else index[fallback.get(b, "root")])(m["bones"]).astype(np.uint16)
        # Several face bones may end on the head bone, and then they count as one.
        weight = m["w"].copy()
        for a in range(1, 4):
            for b in range(a):
                same = (to[:, a] == to[:, b]) & (weight[:, a] > 0)
                weight[same, b] += weight[same, a]
                weight[same, a] = 0
        to[weight <= 0] = 0
        n = m["n"] / np.maximum(np.linalg.norm(m["n"], axis=1, keepdims=True), 1e-9)
        attributes = {
            "POSITION": w.add(m["v"].astype(np.float32), 34962, True), "NORMAL": w.add(n.astype(np.float32), 34962), "TEXCOORD_0": w.add(m["uv"], 34962),
            "JOINTS_0": w.add(to, 34962), "WEIGHTS_0": w.add((weight / weight.sum(1, keepdims=True)).astype(np.float32), 34962),
        }
        prim = {"attributes": attributes, "indices": w.add(m["f"].astype(np.uint32).reshape(-1), 34963), "material": found[name], "mode": 4}
        if moves:
            prim["targets"] = [{"POSITION": w.add(moves[s][0], 34962, True), "NORMAL": w.add(moves[s][1], 34962)} for s in shapes]
        meshes.setdefault(part, []).append(prim)
    images, textures = [], []

    def link(d):
        """Turns file names into texture numbers."""
        for v in list(d.values()):
            if isinstance(v, dict) and "file" in v:
                uri = v.pop("file")
                if uri not in [i["uri"] for i in images]:
                    images.append({"uri": uri, "mimeType": "image/png"})
                    textures.append({"source": len(images) - 1, "sampler": 0})
                v["index"] = [i["uri"] for i in images].index(uri)
            elif isinstance(v, dict):
                link(v)

    for m in materials:
        link(m)
    top = [0]
    for k, (part, prims) in enumerate(meshes.items()):
        top.append(len(nodes))
        nodes.append({"name": part, "mesh": k, "skin": 0})
    doc = {
        "asset": {"version": "2.0", "generator": "kjk hero characters"}, "scene": 0, "scenes": [{"nodes": top}], "nodes": nodes, "skins": [skin],
        "meshes": [{"name": p, "primitives": q} | ({"extras": {"targetNames": shapes}, "weights": [0.0] * len(shapes)} if p == "Face" else {}) for p, q in meshes.items()],
        "materials": materials, "images": images, "textures": textures, "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
        "accessors": w.accessors, "bufferViews": w.views, "buffers": [{"byteLength": w.size}],
    }
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    path = out / f"{head_name}{end}.glb"
    path.write_bytes(b"".join([struct.pack("<4sII", b"glTF", 2, 28 + len(text) + w.size), struct.pack("<I4s", len(text), b"JSON"), text, struct.pack("<I4s", w.size, b"BIN\0"), *w.data]))
    count = sum(w.accessors[p["indices"]]["count"] // 3 for q in meshes.values() for p in q)
    print(f"{path.name}: {len(order)} bones, {len(shapes)} face shapes, {count} triangles, {path.stat().st_size / 1e6:.1f} MB", flush=True)
    return path


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("body")
    p.add_argument("head")
    p.add_argument("out", type=Path)
    p.add_argument("--fbx", action="store_true", help="also write an .fbx through Blender")
    p.add_argument("--lods", action="store_true", help="also write the two models for a distance")
    a = p.parse_args()
    for level in (0, 1, 2) if a.lods else (0,):
        path = export(a.mod.resolve(), a.body.lower(), a.head.lower(), a.out.resolve(), level)
        if a.fbx:
            subprocess.run([str(BLENDER), "-b", "--factory-startup", "-P", str(Path(__file__).with_name("export_fbx_blender.py")), "--", str(path)], check=True, capture_output=True)
            print(path.with_suffix(".fbx").name, flush=True)


if __name__ == "__main__":
    main()
