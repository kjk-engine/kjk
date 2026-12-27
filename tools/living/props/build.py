"""Builds every prop of the living Refugee Landing Pad: the models, their
lighter versions and their textures.

    Blender -b --factory-startup -P tools/living/props/build.py -- --out data/mods/nar-shaddaa-life

It writes `shared/<name>.glb`, `override/<sheet>*.tpc` and the cloth's
`surface/301nar.materials.toml` under `--out`.

    --only a,b      builds these models or sheets alone (`models.py`), for a
                    quick look. Their sheets then hold nothing else, so this
                    needs an `--out` without sheets.
    --side 1024     smaller sheets, and `--samples 8`: a quick look
    --pictures DIR  also writes the sheets as pictures, for `look.py`
"""
import argparse
import json
import math
import os
import sys
import time

import bmesh
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import glb  # noqa: E402
import models  # noqa: E402
import pictures  # noqa: E402
import surfaces  # noqa: E402
import tpc  # noqa: E402
import weave  # noqa: E402

LOOK = {"tint": (0.5, 0.5, 0.5), "wear": 0.5, "dirt": 0.6, "rough": 0.55, "glow": 0.0}
CLOTH, LIT = "life_cloth", "life_glow"
# Surfaces with a sheet of their own. The light of a lamp then never runs into
# the things beside it on the sheet, and the wind moves the cloth alone.
OWN_SHEET = {"cloth": CLOTH, "glow": LIT, "screen": LIT, "embers": LIT}
# Sheets at half the size of the others.
HALF = (LIT, "life_held")
# A mesh of a standing thing with more triangles than this gets lighter
# versions for the distance. These are the ends of their names, and how many of
# the triangles each keeps.
MANY = 500
LIGHTER = {"-near": 0.5, "-mid": 0.3, "-far": 0.17}
# A lighter version whose surface lies further than this from the full one
# (metres) is left out.
WORST = 0.03
# A face that sees less than this of the sky and the room is left out.
HIDDEN, LEAST = 0.004, 0.02
# How brightly a glow map's white shines (`docs/TEXTURE-MAPS.md`).
GLOW_TXI = "emissive_strength 6\n"
RAYS = [Vector((math.cos(a) * r, math.sin(a) * r, math.sqrt(1 - r * r))) for k in range(24) for r, a in [(math.sqrt((k + 0.5) / 24), k * 2.39996)]]


class Placed:
    """A part of a model, with its place on its sheet."""

    def __init__(self, model, part, number):
        self.model, self.part, self.shape = model, part, part.shape
        self.look = LOOK | part.look
        self.sheet = OWN_SHEET.get(part.surface, model.sheet)
        self.mesh = self.look.get("mesh") or {CLOTH: "cloth", LIT: "glow"}.get(self.sheet, "body")
        self.key = part.key if part.key and part.key[0] == "@" else f"{model.name}:{part.key or number}"
        self.own = (hash_of(self.key) % 997) / 997
        self.open = None


def hash_of(text):
    out = 5381
    for letter in text.encode():
        out = (out * 33 + letter) % (1 << 31)
    return out


def linear(colour):
    return tuple(max(v, 0) ** 2.2 for v in colour)


def openness(model, placed):
    """How much of the sky or the room each face sees, from 0 to 1. A face
    that sees nothing is never drawn."""
    points, faces = [], []
    for one in placed:
        at = len(points)
        points += [tuple(p) for p in one.shape.points]
        faces += [tuple(i + at for i in f) for f in one.shape.faces]
    if model.ground:
        at = len(points)
        points += [(-30, -30, 0), (30, -30, 0), (30, 30, 0), (-30, 30, 0)]
        faces.append((at, at + 1, at + 2, at + 3))
    tree = BVHTree.FromPolygons(points, faces)
    for one in placed:
        # Wind and rounding move a cloth, so all of it stays, with its backs.
        one.open = np.full(len(one.shape.faces), LEAST if one.sheet == CLOTH else 0.0)
        for n, (face, normal) in enumerate(zip(one.shape.faces, one.shape.normals())):
            corners = one.shape.points[list(face)]
            middle, normal = corners.mean(0), Vector(normal)
            if normal.length < 0.5:
                continue
            turn = normal.to_track_quat("Z", "Y")
            # A bent face lies partly over its own middle.
            lift = 1e-4 + float(np.abs((corners - middle) @ normal).max())
            # A big face can be covered in its corners and open between them.
            far = (0.3, 0.6, 0.85, 0.97) if face_area(one.shape.uv[n]) > 0.004 else (0.6, 0.95)
            spots = [middle, *(middle + (c - middle) * f for f in far for c in corners[:: max(1, len(corners) // 4)])]
            free = sum(tree.ray_cast(Vector(spot) + normal * lift, turn @ ray, 6.0)[0] is None for spot in spots for ray in RAYS)
            one.open[n] = max(one.open[n], free / (len(spots) * len(RAYS)))


def raw_mesh(name, placed, layers, chosen=None):
    """A Blender mesh of placed parts. `layers`: a name and a function that
    gives a placed part's texture coordinates, face by face."""
    points, faces, rows = [], [], []
    at = 0
    for one in placed:
        keep = [n for n in range(len(one.shape.faces)) if chosen is None or chosen(one, n)]
        points.append(one.shape.points)
        faces += [tuple(i + at for i in one.shape.faces[n]) for n in keep]
        rows.append((one, keep))
        at += len(one.shape.points)
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(np.concatenate(points).tolist(), [], faces)
    for layer, place in layers.items():
        uv = [corner for one, keep in rows for coordinates in [place(one)] for n in keep for corner in coordinates[n]]
        mesh.uv_layers.new(name=layer).data.foreach_set("uv", np.array(uv, "f").ravel())
    if len(mesh.polygons) != len(faces):
        raise ValueError(f"{name}: Blender dropped faces")
    return mesh, rows


def packed(name, mesh, margin):
    """Lays the pieces of the mesh's first texture coordinates out on one
    square, without overlaps. They keep their sizes to each other."""
    o = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.objects.active = o
    o.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(rotate=True, rotate_method="CARDINAL", scale=True, margin_method="FRACTION", margin=margin, shape_method="CONCAVE")
    bpy.ops.object.mode_set(mode="OBJECT")
    out = np.empty(len(mesh.loops) * 2, "f")
    mesh.uv_layers[0].data.foreach_get("uv", out)
    bpy.data.objects.remove(o)
    return out.reshape(-1, 2)


def pieces(faces, uv):
    """The pieces of a texture layout: which one each face belongs to."""
    parent = list(range(len(faces)))

    def top(n):
        while parent[n] != n:
            parent[n] = parent[parent[n]]
            n = parent[n]
        return n

    seen = {}
    for n, (face, corners) in enumerate(zip(faces, uv)):
        for i, (u, v) in zip(face, corners):
            other = seen.setdefault((i, round(u, 4), round(v, 4)), n)
            parent[top(n)] = top(other)
    return [top(n) for n in range(len(faces))]


def lay_out_sheet(sheet, placed):
    """Every different part of a sheet gets its place. Parts with one key
    share it, and the back of a cloth shares that of its front."""
    first, seen, tall = {}, {}, {}
    for one in placed:
        first.setdefault(one.key, one)
        seen[one.key] = np.maximum(seen.get(one.key, 0), one.open)
    if any(one.shape.turned_over for one in first.values()):
        raise ValueError(f"{sheet}: the back of a cloth came before its front")
    for key, one in first.items():
        group = pieces(one.shape.faces, one.shape.uv)
        area = np.array([max(1e-9, abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(c, [*c[1:], c[0]])))) for c in one.shape.uv])
        light = np.minimum(1, 1.6 * seen[key])
        size = {g: 0.4 + 0.6 * np.average(light[m], weights=area[m]) for g in set(group) for m in [np.array(group) == g]}
        fine = one.model.fine * one.look.get("fine", 1.0)
        tall[key] = [size[g] * fine for g in group]
    mesh, rows = raw_mesh(sheet, first.values(), {"flat": lambda one: [[(u * k, v * k) for u, v in c] for c, k in zip(one.shape.uv, tall[one.key])]}, lambda one, n: seen[one.key][n] > HIDDEN)
    laid = packed(sheet, mesh, 0.0016)
    places, at = {}, 0
    for one, keep in rows:
        own = [[(0.0, 0.0)] * len(f) for f in one.shape.faces]
        for n in keep:
            size = len(one.shape.faces[n])
            own[n] = [tuple(c) for c in laid[at:at + size].tolist()]
            at += size
        places[one.key] = own
    share = math.sqrt(sum(face_area(places[k][n]) for k in places for n in range(len(places[k]))) / sum(face_area(first[k].shape.uv[n]) * tall[k][n] ** 2 for k in places for n in range(len(places[k])) if seen[k][n] > HIDDEN))
    print(f"SHEET {sheet}: {len(first)} parts, {share:.4f} of the sheet's side for a metre")
    bpy.data.meshes.remove(mesh)
    return first, places


def face_area(corners):
    return abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(corners, [*corners[1:], corners[0]]))) / 2


def on_sheet(places):
    def of(one):
        own = places[one.sheet][one.key]
        return [c[::-1] for c in own] if one.shape.turned_over else own
    return of


def picture_places(where):
    def of(one):
        out = [[(-1.0, -1.0)] * len(f) for f in one.shape.faces]
        for n, corners in one.shape.pictures.items():
            left, bottom, wide, high = where[corners[0][0]]
            out[n] = [(left + s * wide, bottom + t * high) for _, s, t in corners]
        return out
    return of


def cells_of(one, where):
    out = {}
    for n, corners in one.shape.pictures.items():
        left, bottom, wide, high = where[corners[0][0]]
        out[n] = (left, bottom, left + wide, bottom + high)
    return out


def dressed(name, placed, layers, chosen, where, offset=0.0):
    """An object of placed parts with everything the surfaces read, and soft
    normals over its bevels."""
    mesh, rows = raw_mesh(name, placed, layers, chosen)
    for vector, kind in (("place", "FLOAT_VECTOR"), ("tint", "FLOAT_COLOR"), ("look", "FLOAT_VECTOR"), ("more", "FLOAT_VECTOR")):
        data = []
        for one, _ in rows:
            look, count = one.look, len(one.shape.points)
            data.append({
                "place": lambda: one.shape.points + [0, 0, 0 if one.model.ground else 3.0],
                "tint": lambda: np.tile((*linear(look["tint"]), 1), (count, 1)),
                "look": lambda: np.tile((look["wear"], look["dirt"], look["rough"]), (count, 1)),
                "more": lambda: np.tile((one.own, float(one.model.ground), look["glow"]), (count, 1)),
            }[vector]())
        mesh.attributes.new(vector, kind, "POINT").data.foreach_set("color" if kind == "FLOAT_COLOR" else "vector", np.concatenate(data).astype("f").ravel())
    cells = [cell for one, keep in rows for own in [cells_of(one, where)] for n in keep for cell in [own.get(n, (2, 2, 2, 2))] * len(one.shape.faces[n])]
    mesh.attributes.new("cell", "FLOAT_COLOR", "CORNER").data.foreach_set("color", np.array(cells, "f").ravel())
    names = sorted({one.part.surface for one, _ in rows})
    for surface in names:
        mesh.materials.append(bpy.data.materials.get(surface))
    mesh.polygons.foreach_set("material_index", [names.index(one.part.surface) for one, keep in rows for _ in keep])
    o = finished(name, mesh)
    o.location.x = offset
    return o


def finished(name, mesh):
    """Drops loose points, cuts the faces into triangles and gives bevels soft
    normals."""
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    bmesh.ops.triangulate(bm, faces=bm.faces, quad_method="BEAUTY", ngon_method="BEAUTY")
    bm.to_mesh(mesh)
    bm.free()
    mesh.shade_smooth()
    mesh.set_sharp_from_angle(angle=math.radians(50))
    o = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(o)
    weighted = o.modifiers.new("soft", "WEIGHTED_NORMAL")
    weighted.keep_sharp, weighted.weight = True, 50
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.modifier_apply(modifier=weighted.name)
    return o


# ---- The sheets


def painted_on(everything, first, places):
    """Which faces the sheet is painted from. A face that several copies of a
    part share is painted from the copy that shows it best."""
    best = {}
    for one in everything:
        if one.key in first and not one.shape.turned_over:
            for n, share in enumerate(one.open):
                # The front of a cloth is painted for its back too, so it
                # counts even where nobody sees it.
                if share > best.get((one.key, n), (-1,))[0] and face_area(places[one.key][n]) > 0:
                    best[one.key, n] = (share, id(one))
    out = {}
    for (_, n), (_, one) in best.items():
        out.setdefault(one, set()).add(n)
    return out


def bake(sheet, everything, first, places, where, side, samples):
    """The pictures of one sheet, as arrays of rows from the bottom."""
    scene = bpy.context.scene
    painted = painted_on([one for one in everything if one.sheet == sheet], first, places[sheet])
    mine = list(dict.fromkeys(one.model.name for one in everything if id(one) in painted))
    targets, others = [], []
    for n, name in enumerate(mine):
        parts_of = [one for one in everything if one.model.name == name]
        own = [one for one in parts_of if id(one) in painted]
        layers = {"UVMap": on_sheet(places), "flat": lambda one: one.shape.uv, "picture": picture_places(where)}
        targets.append(dressed(name, own, layers, lambda one, k: k in painted[id(one)], where, n * 14.0))
        rest = lambda one, k: k not in painted.get(id(one), ())  # noqa: E731
        if any(rest(one, k) for one in parts_of for k in range(len(one.shape.faces))):
            mesh, _ = raw_mesh(name + "-rest", parts_of, {}, rest)
            others.append(bpy.data.objects.new(name + "-rest", mesh))
            others[-1].location.x = n * 14.0
            scene.collection.objects.link(others[-1])
        if parts_of[0].model.ground:
            floor = bpy.data.meshes.new("floor")
            floor.from_pydata([(-6, -6, 0), (6, -6, 0), (6, 6, 0), (-6, 6, 0)], [], [(0, 1, 2, 3)])
            others.append(bpy.data.objects.new("floor", floor))
            others[-1].location.x = n * 14.0
            scene.collection.objects.link(others[-1])
    bpy.ops.object.select_all(action="DESELECT")
    for o in targets:
        o.select_set(True)
    bpy.context.view_layer.objects.active = targets[0]
    bpy.ops.object.transform_apply(location=True)
    if len(targets) > 1:
        bpy.ops.object.join()
    whole = targets[0]
    whole.data.uv_layers["UVMap"].active = True
    whole.data.uv_layers["UVMap"].active_render = True
    out = {}
    scene.render.bake.margin, scene.render.bake.margin_type = max(8, side // 128), "EXTEND"
    for key in ("colour", "numbers", "normal", "glow"):
        # Roughness and metal need fewer texels than colour and bumps.
        size = side // (2 if sheet in HALF else 1) // (2 if key == "numbers" else 1)
        if key == "glow" and sheet != LIT:
            continue
        image = bpy.data.images.new(key, size, size, alpha=False, float_buffer=True, is_data=True)
        image.generated_color = {"normal": (0.5, 0.5, 1, 1), "numbers": (0.7, 0, 1, 1)}.get(key, (0, 0, 0, 1))
        for material in whole.data.materials:
            surfaces.show(material, key)
            material.node_tree.nodes["target"].image = image
        scene.cycles.samples = samples
        start = time.time()
        bpy.ops.object.bake(type="NORMAL" if key == "normal" else "EMIT", use_clear=True)
        seen = np.empty(size * size * 4, "f")
        image.pixels.foreach_get(seen)
        out[key] = seen.reshape(size, size, 4)[..., :3]
        bpy.data.images.remove(image)
        print(f"BAKED {sheet} {key}: {time.time() - start:.0f} s")
    for o in (whole, *others):
        bpy.data.objects.remove(o)
    return out


def unit(level):
    way = level * 2 - 1
    return way / np.maximum(np.linalg.norm(way, axis=2, keepdims=True), 1e-6) / 2 + 0.5


SUFFIX = {"colour": "", "numbers": "_rm", "normal": "_n", "glow": "_e"}


def write_sheet(sheet, baked, folder, shown):
    for key, seen in baked.items():
        name = sheet + SUFFIX[key]
        if key in ("colour", "glow"):
            seen = np.clip(seen, 0, 1) ** (1 / 2.2)
        tpc.write(os.path.join(folder, name + ".tpc"), seen, GLOW_TXI if key == "glow" else "", unit if key == "normal" else lambda level: level)
        if shown:
            image = bpy.data.images.new(name, seen.shape[1], seen.shape[0], alpha=False, is_data=True)
            image.pixels.foreach_set(np.dstack([seen, np.ones(seen.shape[:2])]).astype("f").ravel())
            image.filepath_raw, image.file_format = os.path.join(shown, name + ".png"), "PNG"
            image.save()
            bpy.data.images.remove(image)


# ---- The models


def corners_of(o, wind=None):
    """An object's corners as kjk reads them: one for each point, normal and
    pair of texture coordinates."""
    mesh = o.data
    count = len(mesh.loops)
    point, normal = np.empty(count, "i"), np.empty(count * 3, "f")
    mesh.loops.foreach_get("vertex_index", point)
    mesh.corner_normals.foreach_get("vector", normal)
    places = np.empty(len(mesh.vertices) * 3, "f")
    mesh.vertices.foreach_get("co", places)
    columns = [places.reshape(-1, 3)[point], normal.reshape(-1, 3)]
    for layer in ("UVMap", "light"):
        uv = np.empty(count * 2, "f")
        mesh.uv_layers[layer].data.foreach_get("uv", uv)
        columns.append(uv.reshape(-1, 2))
    for name in ("reach", "tilt"):
        held = mesh.attributes.get(name)
        if held:
            four = np.empty(len(mesh.vertices) * 4, "f")
            held.data.foreach_get("color", four)
            columns.append(four.reshape(-1, 4)[point])
    whole = np.concatenate(columns, 1)
    _, first, back = np.unique(np.round(whole, 5), axis=0, return_index=True, return_inverse=True)
    order = np.argsort(first)
    rank = np.empty(len(order), int)
    rank[order] = np.arange(len(order))
    whole = whole[first[order]]
    corners = {"POSITION": whole[:, :3], "NORMAL": whole[:, 3:6], "TEXCOORD_0": whole[:, 6:8], "TEXCOORD_1": whole[:, 8:10]}
    if whole.shape[1] > 10:
        corners |= {"_KJK_WIND": whole[:, 10:14], "_KJK_WIND_TILT": whole[:, 14:18]}
    triangles = rank[back.reshape(-1)].reshape(-1, 3)
    a, b, c = (whole[triangles[:, k], :3] for k in range(3))
    return corners, triangles[np.linalg.norm(np.cross(b - a, c - a), axis=1) > 1e-9]


def on_surface(mesh, count=4000):
    """Points spread evenly over a mesh of triangles."""
    points = np.array([v.co[:] for v in mesh.vertices])
    a, b, c = (points[[p.vertices[k] for p in mesh.polygons]] for k in range(3))
    area = np.linalg.norm(np.cross(b - a, c - a), axis=1)
    dice = np.random.default_rng(1)
    at = dice.choice(len(area), count, p=area / area.sum())
    u, v = np.sqrt(dice.random((count, 1))), dice.random((count, 1))
    return a[at] * (1 - u) + b[at] * u * (1 - v) + c[at] * u * v


def lighter(full, share):
    """A copy of `full` with `share` of its triangles, and how far its surface
    lies from the full one. A hundredth of the surface may lie further, such
    as the head of a bolt."""
    o = full.copy()
    o.data = full.data.copy()
    bpy.context.scene.collection.objects.link(o)
    fewer = o.modifiers.new("fewer", "DECIMATE")
    fewer.ratio, fewer.use_collapse_triangulate = share, True
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.modifier_apply(modifier=fewer.name)
    o.data.shade_smooth()
    o.data.set_sharp_from_angle(angle=math.radians(50))
    gaps = []
    for a, b in ((full, o), (o, full)):
        tree = BVHTree.FromPolygons([v.co[:] for v in b.data.vertices], [p.vertices[:] for p in b.data.polygons])
        gaps += [tree.find_nearest(point)[3] for point in on_surface(a.data)]
    return o, float(np.percentile(gaps, 99))


def export(model, placed, places, folder):
    """Writes one model. Its light layout covers all of its meshes."""
    mesh, rows = raw_mesh(model.name, placed, {"flat": lambda one: one.shape.uv}, lambda one, n: one.open[n] > HIDDEN)
    laid = packed(model.name, mesh, 0.003)
    bpy.data.meshes.remove(mesh)
    light, at = {}, 0
    for one, keep in rows:
        own = [[(0.0, 0.0)] * len(f) for f in one.shape.faces]
        for n in keep:
            size = len(one.shape.faces[n])
            own[n] = [tuple(c) for c in laid[at:at + size].tolist()]
            at += size
        light[id(one)] = own
    meshes, count, fewer = [], 0, 0
    groups = {}
    for one in placed:
        groups.setdefault((one.mesh, one.sheet), []).append(one)
    for (name, sheet), group in groups.items():
        layers = {"UVMap": on_sheet(places), "light": lambda one: light[id(one)]}
        raw, _ = raw_mesh(name, group, layers, lambda one, n: one.open[n] > HIDDEN)
        if any("wind" in one.look for one in group):
            blown(raw, group)
        o = finished(name, raw)
        material = f"{sheet}|{'light' if model.standing else ''}"
        corners, triangles = corners_of(o)
        name = o.name.split(".")[0]
        meshes.append({"name": name, "material": material, "extras": {}, "corners": corners, "triangles": triangles})
        count += len(triangles)
        # A lighter cloth would cut through the patches that lie on it.
        if model.standing and len(triangles) > MANY and sheet != CLOTH:
            least = 0.0
            for suffix, share in LIGHTER.items():
                less, gap = lighter(o, share)
                # Each version must be at least a little further off than the
                # one before it, or the game could not put them in order.
                gap = max(gap, least + 0.0005)
                if gap < WORST:
                    corners, triangles = corners_of(less)
                    meshes.append({"name": name + suffix, "material": material, "extras": {"kjk_lod": {"of": name, "error_m": round(gap, 4)}}, "corners": corners, "triangles": triangles})
                    fewer += len(triangles)
                    least = gap
                bpy.data.objects.remove(less)
        bpy.data.objects.remove(o)
    glb.write(os.path.join(folder, model.name + ".glb"), meshes)
    every = np.concatenate([m["corners"]["POSITION"] for m in meshes])
    size = " x ".join(f"{a:.2f}..{b:.2f}" for a, b in zip(every.min(0), every.max(0)))
    far = ", ".join(str(m["extras"]["kjk_lod"]["error_m"]) for m in meshes if m["extras"])
    print(f"MODEL {model.name}: {count} triangles, {fewer} far ({far} m), {size}")


def blown(mesh, placed):
    """Writes how the area's wind moves each point (`cloth_wind.rs`)."""
    still = lambda points: np.zeros((2, len(points), 4))  # noqa: E731
    both = [one.look.get("wind", still)(one.shape.points) for one in placed]
    for n, name in enumerate(("reach", "tilt")):
        mesh.attributes.new(name, "FLOAT_COLOR", "POINT").data.foreach_set("color", np.concatenate([one[n] for one in both]).astype("f").ravel())


def ready_cycles():
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.use_denoising = False
    scene.cycles.seed = 1
    settings = bpy.context.preferences.addons["cycles"].preferences
    settings.compute_device_type = "METAL" if sys.platform == "darwin" else "OPTIX"
    settings.get_devices()
    for device in settings.devices:
        device.use = device.type != "CPU"
    scene.cycles.device = "GPU" if any(d.use for d in settings.devices) else "CPU"


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("--out", required=True)
    ask.add_argument("--only", default="")
    ask.add_argument("--side", type=int, default=2048)
    ask.add_argument("--samples", type=int, default=48)
    ask.add_argument("--pictures", default="")
    said = ask.parse_args(sys.argv[sys.argv.index("--") + 1:])
    bpy.ops.wm.read_factory_settings(use_empty=True)
    ready_cycles()
    shared, override = (os.path.join(said.out, name) for name in ("shared", "override"))
    only = [name for name in said.only.split(",") if name]
    if only and os.path.exists(override):
        sys.exit("--only paints sheets that hold the chosen models alone, and the other models need theirs. Choose a new --out.")
    for folder in filter(None, (shared, override, said.pictures)):
        os.makedirs(folder, exist_ok=True)
    drawn, where = pictures.sheet()
    for name in surfaces.SURFACES:
        surfaces.make(name, drawn)
    everything = []
    for model in models.MODELS:
        if only and model.name not in only and model.sheet not in only:
            continue
        placed = [Placed(model, part, n) for n, part in enumerate(model.build())]
        openness(model, placed)
        everything += placed
        print(f"BUILT {model.name}: {len(placed)} parts, {sum(len(p.shape.faces) for p in placed)} faces", flush=True)
    places = {}
    for sheet in dict.fromkeys(one.sheet for one in everything):
        first, places[sheet] = lay_out_sheet(sheet, [one for one in everything if one.sheet == sheet])
        baked = bake(sheet, everything, first, places, where, said.side, said.samples) if said.samples else {}
        write_sheet(sheet, {k: np.array(v, float) for k, v in baked.items()}, override, said.pictures)
        print(f"PAINTED {sheet}", flush=True)
    for model in dict.fromkeys(one.model for one in everything):
        export(model, [one for one in everything if one.model is model], places, shared)
    weave.write(os.path.join(said.out, "surface"))
    print(json.dumps({"sheets": list(places)}))


if __name__ == "__main__":
    main()
