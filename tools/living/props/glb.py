"""Writes a shared model's `.glb` as `docs/SHARED-MODELS.md` asks for it."""
import json
import struct

import numpy as np

FLOATS, WHOLE = 5126, 5125
KINDS = {1: "SCALAR", 2: "VEC2", 3: "VEC3", 4: "VEC4"}


def write(path, meshes):
    """`meshes`: dicts with `name`, `material`, `extras`, `corners` (attribute
    name to an array of rows) and `triangles` (n, 3)."""
    binary, views, accessors, out, materials, nodes = b"", [], [], [], [], []

    def accessor(rows, kind, target):
        nonlocal binary
        rows = np.asarray(rows)
        data = rows.astype("<f4" if kind == FLOATS else "<u4").tobytes()
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(data), "target": target})
        binary += data
        width = rows.shape[1] if rows.ndim == 2 else 1
        entry = {"bufferView": len(views) - 1, "componentType": kind, "count": len(rows), "type": KINDS[width]}
        if width == 3:
            entry |= {"min": [float(v) for v in rows.min(0)], "max": [float(v) for v in rows.max(0)]}
        accessors.append(entry)
        return len(accessors) - 1

    for mesh in meshes:
        if mesh["material"] not in materials:
            materials.append(mesh["material"])
        primitive = {
            "attributes": {name: accessor(rows, FLOATS, 34962) for name, rows in mesh["corners"].items()},
            "indices": accessor(np.asarray(mesh["triangles"]).reshape(-1), WHOLE, 34963),
            "material": materials.index(mesh["material"]),
            "mode": 4,
        }
        nodes.append({"name": mesh["name"], "mesh": len(out)})
        out.append({"name": mesh["name"], "extras": mesh["extras"], "primitives": [primitive]})
    # The root node turns the model upright for ordinary glTF viewers. kjk
    # reads the points alone.
    nodes.append({"name": "KJK_ZUP_ROOT", "rotation": [-0.5 ** 0.5, 0, 0, 0.5 ** 0.5], "children": list(range(len(out)))})
    doc = {
        "asset": {"version": "2.0", "generator": "kjk tools/living/props"},
        "scene": 0,
        "scenes": [{"nodes": [len(nodes) - 1]}],
        "nodes": nodes,
        "meshes": out,
        "materials": [{"name": name} for name in materials],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(binary)}],
    }
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    body = struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(binary), b"BIN\0") + binary
    with open(path, "wb") as file:
        file.write(struct.pack("<III", 0x46546C67, 2, 12 + len(body)) + body)
