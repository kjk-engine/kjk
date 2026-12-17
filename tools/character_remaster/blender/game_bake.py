"""Step A4: lay out the game mesh's texture and bake its maps from the sculpt.

The input is the game mesh of step A1 and the sculpt with its materials from
step 2.4. The script does six things.

1. It lays out one texture sheet for all drawn body meshes.
   - The torso and the arms keep the seams of the original model. Their
     texture coordinates came through the subdivision, and every border
     between two of the original texture islands becomes a seam.
   - Every mesh is then unwrapped again, because the wrap of step A1 moved
     the vertices and the old coordinates would stretch.
   - All islands get the same number of pixels per centimetre. The linings of
     the flaps then shrink to half of that, because they are seen less.
   - Blender packs the islands onto the sheet and may turn them. No island is
     mirrored, because every face keeps its direction.
2. It splits the sculpt into bake sources. Each flap of the game mesh bakes
   only from its own sculpt faces, which step A1 recorded. The torso and the
   arms bake from the rest of the sculpt. Without this split, a leg would
   pick up the flap that hangs in front of it.
3. The sculpt has no hands. Each arm therefore also bakes from a copy of its
   own hand faces, made before the new layout. The copy still has the
   original model's texture coordinates, which came through the subdivision,
   and it shows the original 512 by 512 texture. Because the copy lies
   exactly on the game mesh, the bake copies the old hand texture without
   stretching, and the hand's normal map stays flat. An earlier version
   copied the low-poly hand of the original model instead. Its facets showed
   up as stripes in the normal map. After each arm's bake, the hand faces
   bake a second time from the hand copy alone, because the sculpt still has
   pieces of the hand guards near the fingers.
4. It bakes, with Cycles on the GPU, from the sources onto each game mesh.
   - The colour is the base colour of the sculpt's material, without light.
   - The normal map is in tangent space, with red for +U and green for +V.
     This is Blender's default, and kjk reads it the same way. It holds the
     difference between the sculpt and the game mesh, Meshy's normal map and
     the fine detail of step 2.4.
   - The roughness comes from the sculpt's material, and so does the
     metalness, which is 1 on the metal part and 0 elsewhere.
   - The ambient occlusion is baked on the game mesh itself. The dangly
     flaps swing, so they are hidden while the torso and the arms bake. A
     flap that hung in place at bake time printed dark squares of its grid
     on the legs and the boot tops, and those squares stayed when the flap
     moved away. Each flap bakes with everything in place.
   Each mesh is baked with no margin, because a margin would paint over the
   islands of the meshes baked before it. At the end, every map is grown
   outward by 16 pixels from the baked texels.
5. It draws two guide maps, without Cycles, for the paint step
   (`game_paint.py`).
   - `<texture>_orig.png` is the original 512 by 512 texture laid onto the
     new sheet. Each texel takes the colour that its place on the body had
     in the original texture. The torso and the arms read it through their
     texture coordinates from before the new layout. The flaps read it
     through the coordinates that step A1 copied from the original flaps.
   - `<texture>_ids.png` says what each texel is. Red and blue hold the
     texture island's number (red + 256 × blue). Green holds flags: 1 for a
     flap lining, 2 for a boot sole, 4 for a flap, and 8 for a hand. A sole
     face points down (its normal's height is under -0.5) and lies less than
     5 cm above the floor. A hand face has a mean hand share of 0.5 or more.
     Alpha is 255 on every texel that a face covers.
   - `<texture>_surface.npz` holds, for each texel, its place on the body
     at rest (`position`, in metres), the number of its mesh (`mesh`, with
     the names in `names`, 255 for no mesh), and its share of weight on the
     upper arm bones (`upper_arm`). The rows run from the top, as in the PNG
     files.
6. It writes the maps as PNG files.
   - `<texture>.png` is the colour.
   - `<texture>_n.png` is the normal map.
   - `<texture>_rm.png` holds roughness in red, metalness in green and the
     cavity in blue, with alpha at 255 everywhere. kjk treats an alpha under
     255 as paint, and the outfit has none. The cavity is the ambient
     occlusion, where 0 is a fully closed recess and 255 is open surface.
   tpc_write.py then turns them into TPC files.

The game mesh .blend is saved again with the new texture coordinates, as
`<name>-game-baked.blend`.

Run through run_blender.py:
    python run_blender.py game_bake.py -- --game body-75-1-game-mesh.blend --flaps body-75-1-flap-faces.npz \
        --detail body-75-1-detail.blend --original-texture p_bastilabb01.tga --out <folder> --name body-75-1 \
        [--size 4096] [--texture p_bastilabb01]
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402

import kb_common  # noqa: E402
import uv_raster  # noqa: E402
from game_mesh import hand_bone, hand_source  # noqa: E402

PARTS = ("soft-cloth", "padded-cloth", "leather", "rubber", "metal")
METALLIC = {"metal": 1.0}
PACK_MARGIN = 0.003
LINING_SCALE = 0.5
CAGE = 0.02
REACH = 0.04
GROW = 16
SKIN_ROUGHNESS = 0.6
SOLE_HEIGHT = 0.05
SOLE_FACING = -0.5
FLAG_LINING, FLAG_SOLE, FLAG_FLAP, FLAG_HAND = 1, 2, 4, 8
UPPER_ARM = ("lbicep_g", "lbicepL_g", "rbicep_g", "rbicepL_g")


def use_gpu() -> str:
    prefs = bpy.context.preferences.addons["cycles"].preferences
    for kind in ("OPTIX", "CUDA"):
        try:
            prefs.compute_device_type = kind
        except TypeError:
            continue
        prefs.get_devices()
        devices = [d for d in prefs.devices if d.type == kind]
        if devices:
            for d in prefs.devices:
                d.use = d.type == kind
            bpy.context.scene.cycles.device = "GPU"
            return f"{kind}: {', '.join(d.name for d in devices)}"
    return "CPU"


def drawn_meshes(texture: str) -> list[bpy.types.Object]:
    found = [o for o in bpy.data.objects if o.type == "MESH" and o.kb.render and o.kb.bitmap.lower() == texture.lower()]
    return sorted(found, key=lambda o: o.name)


def face_keys(centres: np.ndarray) -> np.ndarray:
    """One byte string per face centre, rounded to 0.1 micrometre."""
    return np.ascontiguousarray(np.round(centres * 1e7).astype(np.int64)).view("S24").ravel()


def edit(objects: list[bpy.types.Object]):
    for o in bpy.context.view_layer.objects:
        o.select_set(False)
    for o in objects:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]
    return bpy.context.temp_override(active_object=objects[0], object=objects[0], selected_objects=objects,
                                     selected_editable_objects=objects)


def uv_islands(mesh: bpy.types.Mesh, faces: np.ndarray) -> list[np.ndarray]:
    """Split faces into pieces that share vertices."""
    parent = {}

    def find(x):
        root = x
        while parent.get(root, root) != root:
            root = parent[root]
        while parent.get(x, x) != root:
            parent[x], x = root, parent[x]
        return root

    polys = mesh.polygons
    for f in faces:
        verts = list(polys[f].vertices)
        r0 = find(verts[0])
        for v in verts[1:]:
            r = find(v)
            if r != r0:
                parent[r] = r0
    roots = np.array([find(polys[f].vertices[0]) for f in faces])
    return [faces[roots == r] for r in np.unique(roots)]


def layout(objects: list[bpy.types.Object], size: int) -> dict:
    scene = bpy.context.scene
    scene.tool_settings.use_uv_select_sync = True
    # The torso and the arms take their seams from the original texture
    # islands. The rebuilt flaps have no texture coordinates yet, so they get
    # no seams. Each of their layers is a sheet of its own and unwraps whole.
    wrapped = [o for o in objects if "lining" not in o.data.attributes]
    for obj in objects:
        if obj not in wrapped:
            obj.data.edges.foreach_set("use_seam", np.zeros(len(obj.data.edges), dtype=bool))
    with edit(wrapped):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.seams_from_islands(mark_seams=True)
        bpy.ops.object.mode_set(mode="OBJECT")
    with edit(objects):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.unwrap(method="ANGLE_BASED", fill_holes=True, correct_aspect=True, margin=0.0)
        bpy.ops.uv.average_islands_scale()
        bpy.ops.object.mode_set(mode="OBJECT")
    # The linings get fewer pixels.
    shrunk = 0
    for obj in objects:
        mesh = obj.data
        if "lining" not in mesh.attributes:
            continue
        flag = np.zeros(len(mesh.polygons), dtype=np.int8)
        mesh.attributes["lining"].data.foreach_get("value", flag)
        uv = np.empty(len(mesh.loops) * 2)
        mesh.uv_layers["UVMap"].data.foreach_get("uv", uv)
        uv = uv.reshape(-1, 2)
        for island in uv_islands(mesh, np.nonzero(flag)[0]):
            loops = np.concatenate([np.arange(mesh.polygons[f].loop_start, mesh.polygons[f].loop_start + mesh.polygons[f].loop_total) for f in island])
            centre = uv[loops].mean(axis=0)
            uv[loops] = centre + (uv[loops] - centre) * LINING_SCALE
            shrunk += 1
        mesh.uv_layers["UVMap"].data.foreach_set("uv", uv.ravel())
    with edit(objects):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.pack_islands(rotate=True, scale=True, merge_overlap=False, margin_method="FRACTION",
                                margin=PACK_MARGIN, shape_method="CONCAVE")
        bpy.ops.object.mode_set(mode="OBJECT")
    report = {"linings_shrunk": shrunk, "meshes": {}}
    for obj in objects:
        seams = np.zeros(len(obj.data.edges), dtype=bool)
        obj.data.edges.foreach_get("use_seam", seams)
        report["meshes"][obj.name] = {"seam_edges": int(seams.sum())}
    total_uv = 0.0
    for obj in objects:
        mesh = obj.data
        mesh.calc_loop_triangles()
        world = obj.matrix_world
        uvs = mesh.uv_layers["UVMap"].data
        area3, area_uv = 0.0, 0.0
        for tri in mesh.loop_triangles:
            a, b, c = (world @ mesh.vertices[v].co for v in tri.vertices)
            area3 += (b - a).cross(c - a).length / 2
            ua, ub, uc = (uvs[i].uv for i in tri.loops)
            area_uv += abs((ub - ua).cross(uc - ua)) / 2
        total_uv += area_uv
        density = (area_uv / max(area3, 1e-12)) ** 0.5 * size / 100.0
        report["meshes"][obj.name].update({"sheet_share": round(area_uv, 4), "pixels_per_cm": round(density, 1)})
    report["sheet_used"] = round(total_uv, 4)
    return report


def load_sources(detail: Path, name: str) -> list[bpy.types.Object]:
    with bpy.data.libraries.load(str(detail)) as (src, dst):
        dst.objects = [f"{name}-{part}" for part in PARTS if f"{name}-{part}" in src.objects]
    parts = []
    for obj in dst.objects:
        bpy.context.scene.collection.objects.link(obj)
        parts.append(obj)
    # Appended images keep paths relative to the detail file.
    for image in bpy.data.images:
        if image.source != "FILE" or not image.filepath:
            continue
        path = bpy.path.abspath(image.filepath)
        if not os.path.exists(path) and image.filepath.startswith("//"):
            guess = os.path.normpath(os.path.join(str(detail.parent), image.filepath[2:]))
            if os.path.exists(guess):
                image.filepath = guess
        image.reload()
    for obj in parts:
        part = obj.name[len(name) + 1:]
        for mat in obj.data.materials:
            bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
            value = METALLIC.get(part, 0.0)
            bsdf.inputs["Emission Color"].default_value = (value, value, value, 1.0)
            bsdf.inputs["Emission Strength"].default_value = 1.0
    return parts


def split_sources(parts: list[bpy.types.Object], flaps: dict[str, np.ndarray]) -> dict[str, list[bpy.types.Object]]:
    """Cut each sculpt part into one source per flap and one for the body."""
    keys = {name: np.sort(face_keys(c)) for name, c in flaps.items()}
    out: dict[str, list[bpy.types.Object]] = {"body": []}
    for part in parts:
        mesh = part.data
        co = np.empty(len(mesh.vertices) * 3)
        mesh.vertices.foreach_get("co", co)
        co = co.reshape(-1, 3)
        count = len(mesh.polygons)
        tri = np.empty(count * 3, dtype=np.int64)
        mesh.polygons.foreach_get("vertices", tri)
        tri = tri.reshape(-1, 3)
        centres = (co[tri[:, 0]] + co[tri[:, 1]] + co[tri[:, 2]]) / 3
        mine = face_keys(centres)
        owner = np.full(count, -1)
        names = list(keys)
        for k, name in enumerate(names):
            hit = np.isin(mine, keys[name])
            owner[hit & (owner < 0)] = k
        for k in [-1] + list(range(len(names))):
            sel = owner == k
            if not sel.any():
                continue
            label = "body" if k < 0 else names[k]
            piece_mesh = mesh.copy()
            bm = bmesh.new()
            bm.from_mesh(piece_mesh)
            bm.faces.ensure_lookup_table()
            bmesh.ops.delete(bm, geom=[bm.faces[i] for i in np.nonzero(~sel)[0]], context="FACES")
            bm.to_mesh(piece_mesh)
            bm.free()
            piece = bpy.data.objects.new(f"{part.name}-{label}", piece_mesh)
            bpy.context.scene.collection.objects.link(piece)
            out.setdefault(label, []).append(piece)
            print(f"[game_bake] source {piece.name}: {int(sel.sum()):,} faces", flush=True)
        bpy.data.objects.remove(part)
    return out


def hand_material(texture: Path) -> bpy.types.Material:
    mat = bpy.data.materials.new("hand-source")
    mat.use_nodes = True
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    bsdf = next(n for n in nodes if n.type == "BSDF_PRINCIPLED")
    image = nodes.new("ShaderNodeTexImage")
    image.image = bpy.data.images.load(str(texture), check_existing=True)
    links.new(image.outputs["Color"], bsdf.inputs["Base Color"])
    bsdf.inputs["Roughness"].default_value = SKIN_ROUGHNESS
    bsdf.inputs["Metallic"].default_value = 0.0
    bsdf.inputs["Emission Color"].default_value = (0.0, 0.0, 0.0, 1.0)
    return mat


def new_image(name: str, size: int, colour: bool) -> bpy.types.Image:
    image = bpy.data.images.new(name, size, size, alpha=True, float_buffer=not colour)
    image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    image.pixels.foreach_set(np.zeros(size * size * 4, dtype=np.float32))
    return image


def hand_target(arm: bpy.types.Object) -> bpy.types.Object | None:
    """A copy of an arm's hand faces with the new texture coordinates.

    Each arm bakes first from the sculpt and its hand copy together. The
    sculpt still has pieces of the hand guards near the fingers, and a ray
    takes the first surface it meets, so some finger texels came from those
    pieces. The hand faces then bake a second time onto this copy, from the
    hand copy alone, and their texels replace the first ones.
    """
    hand = {g.index for g in arm.vertex_groups if hand_bone(g.name)}
    if not hand:
        return None
    share = np.array([sum(g.weight for g in v.groups if g.group in hand) for v in arm.data.vertices])
    mesh = arm.data.copy()
    mesh.name = f"{arm.name}-hand-target"
    bm = bmesh.new()
    bm.from_mesh(mesh)
    drop = [f for f in bm.faces if np.mean([share[v.index] for v in f.verts]) < 0.5]
    bmesh.ops.delete(bm, geom=drop, context="FACES")
    bm.to_mesh(mesh)
    bm.free()
    copy = bpy.data.objects.new(f"{arm.name}-hand-target", mesh)
    copy.matrix_world = arm.matrix_world.copy()
    bpy.context.scene.collection.objects.link(copy)
    return copy


def bake_node(obj: bpy.types.Object, image: bpy.types.Image) -> None:
    for mat in obj.data.materials:
        nodes = mat.node_tree.nodes if mat.use_nodes else None
        if nodes is None:
            mat.use_nodes = True
            nodes = mat.node_tree.nodes
        node = nodes.get("bake-target") or nodes.new("ShaderNodeTexImage")
        node.name = "bake-target"
        node.image = image
        nodes.active = node


def grow(pixels: np.ndarray, rounds: int) -> np.ndarray:
    """Spread baked texels outward into empty ones, `rounds` pixels far."""
    rgb = pixels[..., :3].copy()
    known = pixels[..., 3] > 0.5
    for _ in range(rounds):
        total = np.zeros_like(rgb)
        hits = np.zeros(known.shape, dtype=np.float32)
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)):
            shifted_known = np.roll(np.roll(known, dy, 0), dx, 1)
            total += np.roll(np.roll(rgb, dy, 0), dx, 1) * shifted_known[..., None]
            hits += shifted_known
        fill = ~known & (hits > 0)
        rgb[fill] = total[fill] / hits[fill, None]
        known = known | fill
    out = pixels.copy()
    out[..., :3] = rgb
    out[..., 3] = known
    return out


def loop_uvs(obj: bpy.types.Object) -> np.ndarray:
    uv = np.empty(len(obj.data.loops) * 2)
    obj.data.uv_layers["UVMap"].data.foreach_get("uv", uv)
    return uv.reshape(-1, 2)


def face_flags(obj: bpy.types.Object) -> np.ndarray:
    """The flags of the ids map for each face of a drawn mesh."""
    mesh = obj.data
    count = len(mesh.polygons)
    flags = np.zeros(count, dtype=np.int64)
    if "lining" in mesh.attributes:
        lining = np.zeros(count, dtype=np.int8)
        mesh.attributes["lining"].data.foreach_get("value", lining)
        flags |= FLAG_FLAP
        flags[lining > 0] |= FLAG_LINING
        return flags
    world = obj.matrix_world
    turn = world.to_3x3().inverted().transposed()
    for p in mesh.polygons:
        if (turn @ p.normal).normalized().z < SOLE_FACING and (world @ p.center).z < SOLE_HEIGHT:
            flags[p.index] |= FLAG_SOLE
    hand = {g.index for g in obj.vertex_groups if hand_bone(g.name)}
    if hand:
        share = np.array([sum(g.weight for g in v.groups if g.group in hand) for v in mesh.vertices])
        for p in mesh.polygons:
            if np.mean([share[v] for v in p.vertices]) >= 0.5:
                flags[p.index] |= FLAG_HAND
    return flags


def guide_maps(targets: list[bpy.types.Object], before: dict[str, np.ndarray], texture: Path, size: int):
    """The original texture laid onto the new sheet, and the ids map.

    `before` holds each mesh's texture coordinates from before the layout,
    which point into the original texture.
    """
    source = bpy.data.images.load(str(texture), check_existing=True)
    w, h = source.size
    pixels = np.empty(w * h * 4, dtype=np.float32)
    source.pixels.foreach_get(pixels)
    pixels = pixels.reshape(h, w, 4)[..., :3]
    orig = np.zeros((size, size, 4), dtype=np.float32)
    ids = np.zeros((size, size, 4), dtype=np.float32)
    first_island = 1
    report = {}
    for obj in targets:
        mesh = obj.data
        mesh.calc_loop_triangles()
        tris = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
        mesh.loop_triangles.foreach_get("loops", tris)
        tris = tris.reshape(-1, 3)
        tri_face = np.empty(len(mesh.loop_triangles), dtype=np.int64)
        mesh.loop_triangles.foreach_get("polygon_index", tri_face)
        vertex_of_loop = np.empty(len(mesh.loops), dtype=np.int64)
        mesh.loops.foreach_get("vertex_index", vertex_of_loop)
        face_of_loop = np.repeat(np.arange(len(mesh.polygons)), [p.loop_total for p in mesh.polygons])
        new = loop_uvs(obj)
        island = uv_raster.islands(vertex_of_loop, new, face_of_loop, len(mesh.polygons)) + first_island
        first_island = int(island.max()) + 1
        flags = face_flags(obj)
        for t, rows, cols, old in uv_raster.rasterize(size, new[tris], before[obj.name][tris]):
            f = tri_face[t]
            orig[rows, cols, :3] = uv_raster.sample(pixels, old)
            orig[rows, cols, 3] = 1.0
            ids[rows, cols] = (island[f] % 256 / 255.0, flags[f] / 255.0, island[f] // 256 / 255.0, 1.0)
        report[obj.name] = {
            "islands": int(len(np.unique(island))),
            "sole_faces": int(((flags & FLAG_SOLE) > 0).sum()),
            "hand_faces": int(((flags & FLAG_HAND) > 0).sum()),
            "lining_faces": int(((flags & FLAG_LINING) > 0).sum()),
        }
    return orig, ids, report


def surface_maps(targets: list[bpy.types.Object], size: int) -> dict:
    """Each texel's place on the body, its mesh and its upper arm share.

    The paint step reads these to make its colour gains change smoothly
    across texture seams, and to find the skin that stretches when an arm
    rises.
    """
    position = np.zeros((size, size, 3), dtype=np.float32)
    upper_arm = np.zeros((size, size), dtype=np.float32)
    mesh_of = np.full((size, size), 255, dtype=np.uint8)
    for number, obj in enumerate(targets):
        mesh = obj.data
        mesh.calc_loop_triangles()
        tris = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
        mesh.loop_triangles.foreach_get("loops", tris)
        tris = tris.reshape(-1, 3)
        vertex_of_loop = np.empty(len(mesh.loops), dtype=np.int64)
        mesh.loops.foreach_get("vertex_index", vertex_of_loop)
        co = np.empty(len(mesh.vertices) * 3)
        mesh.vertices.foreach_get("co", co)
        world = np.array(obj.matrix_world)
        co = co.reshape(-1, 3) @ world[:3, :3].T + world[:3, 3]
        arm = {g.index for g in obj.vertex_groups if g.name in UPPER_ARM}
        share = np.array([sum(g.weight for g in v.groups if g.group in arm) for v in mesh.vertices])
        corners = np.concatenate([co, share[:, None]], axis=1)[vertex_of_loop]
        for _, rows, cols, mixed in uv_raster.rasterize(size, loop_uvs(obj)[tris], corners[tris]):
            position[rows, cols] = mixed[:, :3]
            upper_arm[rows, cols] = mixed[:, 3]
            mesh_of[rows, cols] = number
    return {"position": position[::-1].astype(np.float16), "upper_arm": upper_arm[::-1].astype(np.float16),
            "mesh": mesh_of[::-1], "names": np.array([o.name for o in targets])}


def read(image: bpy.types.Image, size: int) -> np.ndarray:
    pixels = np.empty(size * size * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    return pixels.reshape(size, size, 4)


def write_png(path: Path, pixels: np.ndarray, colour: bool) -> None:
    size = pixels.shape[0]
    image = bpy.data.images.new(path.stem, size, size, alpha=True, float_buffer=False)
    image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    image.pixels.foreach_set(np.clip(pixels, 0, 1).astype(np.float32).ravel())
    image.filepath_raw = str(path)
    image.file_format = "PNG"
    image.save()
    bpy.data.images.remove(image)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--game", required=True)
    parser.add_argument("--flaps", required=True)
    parser.add_argument("--detail", required=True)
    parser.add_argument("--original-texture", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--size", type=int, default=4096)
    parser.add_argument("--texture", default="p_bastilabb01")
    parser.add_argument("--samples", type=int, default=16)
    parser.add_argument("--ao-samples", type=int, default=64)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.game).resolve()))
    scene = bpy.context.scene
    targets = drawn_meshes(args.texture)
    report: dict = {"game": str(Path(args.game).resolve()), "size": args.size}

    # The hand sources are copied from the game mesh before the layout
    # changes its texture coordinates. Older copies of the low-poly hand go.
    for arm in ("ArmL", "ArmR"):
        old = bpy.data.objects.get(f"{arm}-hand-source")
        if old is not None:
            bpy.data.objects.remove(old, do_unlink=True)
        if bpy.data.objects.get(arm) is not None:
            hand_source(bpy.data.objects[arm])
    bpy.context.view_layer.update()
    # The texture coordinates from before the layout point into the
    # original texture. The guide maps read them.
    before = {t.name: loop_uvs(t) for t in targets}
    report["layout"] = layout(targets, args.size)
    print(f"[game_bake] layout: {json.dumps(report['layout'])}", flush=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-game-baked.blend"))

    flaps = dict(np.load(args.flaps))
    sources = split_sources(load_sources(Path(args.detail).resolve(), args.name), flaps)
    hands = {"ArmL": bpy.data.objects.get("ArmL-hand-source"), "ArmR": bpy.data.objects.get("ArmR-hand-source")}
    # Made after the blend file is saved, so the export never sees them.
    hand_targets = {name: hand_target(bpy.data.objects[name]) for name in hands if bpy.data.objects.get(name) is not None}
    bpy.context.view_layer.update()
    hand_mat = hand_material(Path(args.original_texture).resolve())
    for hand in hands.values():
        if hand is not None:
            hand.data.materials.clear()
            hand.data.materials.append(hand_mat)
            hand.hide_render = False
            for collection in hand.users_collection:
                collection.hide_render = False

    scene.render.engine = "CYCLES"
    report["device"] = use_gpu()
    scene.cycles.samples = args.samples
    bake = scene.render.bake
    bake.use_selected_to_active = True
    bake.cage_extrusion = CAGE
    bake.max_ray_distance = REACH
    bake.margin = 0
    bake.use_clear = False
    bake.target = "IMAGE_TEXTURES"

    maps = {
        "colour": ("DIFFUSE", True),
        "normal": ("NORMAL", False),
        "roughness": ("ROUGHNESS", False),
        "metal": ("EMIT", False),
    }
    images = {}
    for key, (kind, colour) in maps.items():
        image = new_image(f"{args.name}-{key}", args.size, colour)
        images[key] = image
        for target in targets:
            src = sources.get(target.name, []) if target.name in flaps else list(sources["body"])
            if target.name in hands and hands[target.name] is not None:
                src.append(hands[target.name])
            if not src:
                print(f"[game_bake] {target.name}: no source, skipped", flush=True)
                continue
            bake_node(target, image)
            t = time.time()
            with edit([target] + src):
                bpy.context.view_layer.objects.active = target
                kwargs = {"type": kind, "use_selected_to_active": True, "cage_extrusion": CAGE, "max_ray_distance": REACH,
                          "margin": 0, "use_clear": False, "target": "IMAGE_TEXTURES"}
                if kind == "DIFFUSE":
                    kwargs["pass_filter"] = {"COLOR"}
                if kind == "NORMAL":
                    kwargs["normal_space"] = "TANGENT"
                bpy.ops.object.bake(**kwargs)
            print(f"[game_bake] {key} {target.name}: {time.time() - t:.1f} s", flush=True)
            again = hand_targets.get(target.name)
            if again is not None and hands.get(target.name) is not None:
                bake_node(again, image)
                with edit([again, hands[target.name]]):
                    bpy.context.view_layer.objects.active = again
                    bpy.ops.object.bake(**kwargs)

    # Ambient occlusion on the game mesh itself, with every source hidden.
    for group in sources.values():
        for obj in group:
            obj.hide_render = True
    for hand in hands.values():
        if hand is not None:
            hand.hide_render = True
    for obj in scene.objects:
        if obj.type == "MESH" and obj not in targets:
            obj.hide_render = True
    scene.cycles.samples = args.ao_samples
    image = new_image(f"{args.name}-ao", args.size, False)
    images["ao"] = image
    swinging = [t for t in targets if t.kb.meshtype == "DANGLYMESH"]
    for target in targets:
        for flap in swinging:
            flap.hide_render = target not in swinging
        bake_node(target, image)
        with edit([target]):
            bpy.ops.object.bake(type="AO", use_selected_to_active=False, margin=0, use_clear=False, target="IMAGE_TEXTURES")
        print(f"[game_bake] ao {target.name}", flush=True)
    for flap in swinging:
        flap.hide_render = False

    grown = {key: grow(read(image, args.size), GROW) for key, image in images.items()}
    covered = float((read(images["colour"], args.size)[..., 3] > 0.5).mean())
    report["texels_baked"] = round(covered, 4)
    stem = args.texture
    write_png(out / f"{stem}.png", grown["colour"], True)
    write_png(out / f"{stem}_n.png", grown["normal"], False)
    rm = np.zeros_like(grown["roughness"])
    rm[..., 0] = grown["roughness"][..., 0]
    rm[..., 1] = grown["metal"][..., 0]
    rm[..., 2] = grown["ao"][..., 0]
    rm[..., 3] = 1.0
    write_png(out / f"{stem}_rm.png", rm, False)
    t = time.time()
    orig, ids, report["guide_maps"] = guide_maps(targets, before, Path(args.original_texture).resolve(), args.size)
    write_png(out / f"{stem}_orig.png", orig, True)
    write_png(out / f"{stem}_ids.png", ids, False)
    np.savez(out / f"{stem}_surface.npz", **surface_maps(targets, args.size))
    print(f"[game_bake] guide maps: {time.time() - t:.1f} s, {json.dumps(report['guide_maps'])}", flush=True)
    for target in targets:
        for mat in target.data.materials:
            node = mat.node_tree.nodes.get("bake-target") if mat.use_nodes else None
            if node is not None:
                mat.node_tree.nodes.remove(node)
    report["seconds"] = round(time.time() - started, 1)
    (out / f"{args.name}-bake.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[game_bake] done in {report['seconds']} s, {covered:.1%} of the sheet baked", flush=True)


if __name__ == "__main__":
    main()
