"""Step 2.3, parts 2 to 4: close the sculpt, label it by material, split it, and cut off the head and the hands.

The input is the fitted sculpt from sculpt_align.py. The script does six things.

1. It welds the vertices that share a position. glTF stores a vertex once for
   each texture island it touches, so the imported mesh looks full of holes
   until it is welded. The texture coordinates survive, because Blender keeps
   them on the face corners. The plan's voxel remesh is not used. The flaps are
   closed shells only about 0.5 mm thick, and a voxel remesh fine enough to keep
   them would produce about 40 million faces. After welding, the mesh already
   has no holes.
2. It gives every vertex a material label from Astra's label masks of step 1.4.
   Each vertex is projected into the 4 guide cameras. A view counts only if the
   vertex faces that camera and a ray from the camera reaches it. The views vote,
   and a view that looks at the surface straight on counts more than one that
   grazes it.
   - The design has skin only on the head, the neck and the hands, and hair,
     eyes and lips only on the head. A skin vote counts only above 1.30 m or in
     a hand zone, and a hair, eye or lip vote counts only above 1.20 m. Without
     this rule, a flap seen through the gap between two fingers took the skin
     label of the hand that covers it in Astra's side view.
   - Vertices that no camera sees, such as the trousers under the flaps, take
     the label of their neighbours on the surface.
   - A few small pieces lie hidden inside the body, where no camera and no
     labelled neighbour reaches them. They take the label of the nearest
     labelled vertex.
   - A patch of fewer than 40 vertices joins the label around it. For metal the
     limit is 8 vertices, because the studs and bars are small.
3. It turns the metal faces on the outer pouch on her right hip into leather.
   The sculpt has no real buckle frames there, so these faces were scattered
   over the pouch and rendered as black and white smudges. It then marks the
   head and the hands for removal. The head is everything above the top of
   the leather collar, every skin vertex above 1.30 m, every hair, eye and lip
   vertex, and the metal tail ties of the hair above 1.47 m. The two hair
   tails hang over the back of the collar. Their inner sides face
   the collar and took its label, so they are found by shape. They stand more
   than 1.3 cm off the original model's neck, while the collar stays within
   about 1.5 cm of it. A hand zone holds the vertices that are nearest to the
   part of the original arm mesh that the hand and finger bones move, from 2 cm
   before the wrist outward. A vertex in a hand zone is cut when it lies past
   the wrist or is skin.
4. It repairs the back of the collar with sculpt_collar.py. That script cuts
   the rest of each hair tail, the loose pieces around the neck, and the
   shards on the collar's cut top rim. It then fills the two slits that the
   tails leave in the yoke with new faces, and gives each patch its own area
   of the texture.
5. Above 1.38 m, it strips the slivers that the cut leaves, which are faces
   with two or more open edges made by the cut. An open edge made by the cut
   is an edge with exactly one kept face in the whole mesh. A border with
   another material therefore does not count. It closes the small holes that
   the cut made below the collar top. A hole is closed only if its whole rim
   was made by the cut and it is under 15 cm around, so the borders between
   materials stay open.
6. It writes one object per material for the faces that are kept, and keeps the
   whole welded mesh too. Each face carries its label in the attribute
   `label`, its cut code in `cut`, and the number of its collar patch in
   `patch` (0 for every other face). The face corners carry the label colour
   in `label_colour`.

The cut codes are 0 for a kept face, 1 for the head, 2 and 3 for the left and
right hands, 4 for the hair tails, 5 for loose pieces around the neck, 6 for
faces stripped from the rims of the slits before they are filled, and 7 for
the shards that stood up from the collar's top rim.

Renders with the label colours from the 4 guide cameras are compared with
Astra's masks, pixel by pixel, and the agreement goes into the report.

Run through run_blender.py:
    python run_blender.py sculpt_parts.py -- --sculpt body-75-1-aligned.blend --original p_bastilabb.mdl \
        --guides <guides folder> --masks <masks folder> --out <folder> --name body-75-1
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from collections import deque
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402
from mathutils.kdtree import KDTree  # noqa: E402

import kb_common  # noqa: E402
import pose_guides  # noqa: E402
import sculpt_align  # noqa: E402
import sculpt_collar  # noqa: E402
import sculpt_texture  # noqa: E402
import sculpt_views  # noqa: E402

# The mask names of step 1.4, the part names used here, and the label colours.
LABELS = [
    ("skin", "skin", (255, 0, 0)),
    ("hair", "hair", (128, 64, 0)),
    ("cloth", "soft-cloth", (0, 0, 255)),
    ("quilted-cloth", "padded-cloth", (0, 255, 255)),
    ("leather", "leather", (255, 128, 0)),
    ("metal", "metal", (160, 160, 160)),
    ("extra-1", "rubber", (0, 255, 0)),
    ("extra-2", "eye", (255, 255, 0)),
    ("extra-3", "lip", (128, 0, 255)),
]
SKIN, HAIR, EYE, LIP, LEATHER = 0, 1, 7, 8, 4
VIEWS = {0: "front", 90: "left", 180: "back", 270: "right"}
FILL_PIXELS = 10
SEEN_TOLERANCE = 0.00025
MIN_PATCH = 40
MIN_METAL_PATCH = 8
TAIL_TIES = 1.47
# The hair's two tails hang over the back of the collar. Their outer sides are
# labelled hair, but their inner sides face the collar, where no camera sees
# them, and they took the collar's leather label. They are found by shape: the
# collar lies within about 1.5 cm of the original model's neck, and the tails
# stand 2 to 3.3 cm out.
TAIL_ZONE_LOW = 1.40
# Slivers and small holes left by the head cut are tidied above this height.
NECK_ZONE = 1.38
TAIL_SEED = 0.020
TAIL_GROW = 0.013
METAL = 5
HAND_BONES = ("hand_g", "fngr", "thumb")


def load_masks_blender(folder: Path, view: str) -> np.ndarray:
    index = np.full((2048, 2048), -1, dtype=np.int8)
    for number, (mask_name, _part, _colour) in enumerate(LABELS):
        path = folder / f"labels-{view}-{mask_name}.png"
        if not path.exists():
            continue
        image = bpy.data.images.load(str(path), check_existing=False)
        w, h = image.size
        pixels = np.empty(w * h * 4, dtype=np.float32)
        image.pixels.foreach_get(pixels)
        bpy.data.images.remove(image)
        # Blender stores the bottom row first.
        mask = pixels.reshape(h, w, 4)[::-1, :, 0] >= 0.5
        index[mask] = number
    return index


def grow(index: np.ndarray, steps: int) -> np.ndarray:
    """Let each label spread a few pixels into the background around it."""
    out = index.copy()
    for _ in range(steps):
        empty = out < 0
        if not empty.any():
            break
        new = out.copy()
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            shifted = np.full_like(out, -1)
            ys = slice(max(dy, 0), out.shape[0] + min(dy, 0))
            yd = slice(max(-dy, 0), out.shape[0] + min(-dy, 0))
            xs = slice(max(dx, 0), out.shape[1] + min(dx, 0))
            xd = slice(max(-dx, 0), out.shape[1] + min(-dx, 0))
            shifted[yd, xd] = out[ys, xs]
            take = empty & (new < 0) & (shifted >= 0)
            new[take] = shifted[take]
        out = new
    return out


def weld(obj: bpy.types.Object) -> dict:
    mesh = obj.data
    before = len(mesh.vertices)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    open_edges = sum(1 for e in bm.edges if len(e.link_faces) < 2)
    shared = sum(1 for e in bm.edges if len(e.link_faces) > 2)
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()
    return {"vertices_before": before, "vertices_after": len(mesh.vertices), "open_edges": open_edges, "edges_on_more_than_two_faces": shared}


def mesh_arrays(mesh: bpy.types.Mesh) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
    nv = len(mesh.vertices)
    co = np.empty(nv * 3, dtype=np.float64)
    mesh.vertices.foreach_get("co", co)
    normals = np.empty(nv * 3, dtype=np.float64)
    mesh.vertex_normals.foreach_get("vector", normals)
    edges = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edges)
    corners = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", corners)
    return co.reshape(-1, 3), normals.reshape(-1, 3), edges.reshape(-1, 2), corners


def vote(obj: bpy.types.Object, co: np.ndarray, normals: np.ndarray, guides: Path, masks: Path) -> tuple[np.ndarray, dict]:
    tree = BVHTree.FromObject(obj, bpy.context.evaluated_depsgraph_get())
    votes = np.zeros((len(co), len(LABELS)), dtype=np.float32)
    seen_any = np.zeros(len(co), dtype=bool)
    stats = {}
    for angle, view in VIEWS.items():
        record = json.loads((guides / f"body-{angle:03d}.json").read_text())
        index = grow(load_masks_blender(masks, view), FILL_PIXELS)
        cam = np.array(record["camera_to_world_opencv"])
        rot, centre = cam[:3, :3], cam[:3, 3]
        k = record["intrinsics"]
        to_vertex = co - centre
        dist = np.linalg.norm(to_vertex, axis=1)
        facing = -(normals * to_vertex).sum(1) / dist
        local = to_vertex @ rot
        u = k["fx"] * local[:, 0] / local[:, 2] + k["cx"]
        v = k["fy"] * local[:, 1] / local[:, 2] + k["cy"]
        col = np.floor(u).astype(np.int64)
        row = np.floor(v).astype(np.int64)
        inside = (col >= 0) & (col < k["width"]) & (row >= 0) & (row < k["height"])
        candidates = np.nonzero((facing > 0.05) & inside)[0]
        origin = Vector(centre)
        seen = np.zeros(len(co), dtype=bool)
        for i in candidates:
            direction = Vector(to_vertex[i] / dist[i])
            hit, _n, _f, _d = tree.ray_cast(origin, direction, dist[i] + 0.002)
            if hit is not None and (hit - Vector(co[i])).length < SEEN_TOLERANCE:
                seen[i] = True
        visible = np.nonzero(seen)[0]
        labels = index[row[visible], col[visible]]
        good = labels >= 0
        np.add.at(votes, (visible[good], labels[good].astype(np.int64)), facing[visible[good]] ** 2)
        seen_any |= seen
        stats[view] = {"facing": int(len(candidates)), "seen": int(len(visible)), "with_label": int(good.sum())}
        print(f"[parts] {view}: {len(visible)} vertices seen, {int(good.sum())} with a label", flush=True)
    stats["seen_by_any_view"] = round(float(seen_any.mean()), 4)
    return votes, stats


def neighbours(edges: np.ndarray, count: int) -> tuple[np.ndarray, np.ndarray]:
    """Compressed lists of each vertex's neighbours."""
    both = np.concatenate([edges, edges[:, ::-1]])
    order = np.argsort(both[:, 0], kind="stable")
    both = both[order]
    start = np.searchsorted(both[:, 0], np.arange(count + 1))
    return start, both[:, 1]


def spread(labels: np.ndarray, edges: np.ndarray) -> int:
    """Give each unlabelled vertex the most common label among its labelled neighbours."""
    rounds = 0
    while (labels < 0).any():
        counts = np.zeros((len(labels), len(LABELS)), dtype=np.int32)
        for a, b in ((0, 1), (1, 0)):
            src, dst = edges[:, a], edges[:, b]
            ok = (labels[src] >= 0) & (labels[dst] < 0)
            np.add.at(counts, (dst[ok], labels[src[ok]]), 1)
        take = (labels < 0) & (counts.sum(1) > 0)
        if not take.any():
            break
        labels[take] = counts[take].argmax(1)
        rounds += 1
    return rounds


def fill_unreached(labels: np.ndarray, co: np.ndarray) -> int:
    """Give the vertices that spreading cannot reach the label of the nearest labelled vertex."""
    missing = np.nonzero(labels < 0)[0]
    if not len(missing):
        return 0
    known = np.nonzero(labels >= 0)[0]
    tree = KDTree(len(known))
    for i in known:
        tree.insert(Vector(co[i]), int(i))
    tree.balance()
    for i in missing:
        _p, index, _d = tree.find(Vector(co[i]))
        labels[i] = labels[index]
    return int(len(missing))


def merge_small_patches(labels: np.ndarray, start: np.ndarray, adj: np.ndarray) -> int:
    seen = np.zeros(len(labels), dtype=bool)
    merged = 0
    start_l = start.tolist()
    adj_l = adj.tolist()
    labels_l = labels.tolist()
    for seed in range(len(labels_l)):
        if seen[seed]:
            continue
        own = labels_l[seed]
        patch = [seed]
        seen[seed] = True
        queue = deque([seed])
        border: dict[int, int] = {}
        while queue:
            v = queue.popleft()
            for n in adj_l[start_l[v]:start_l[v + 1]]:
                other = labels_l[n]
                if other == own:
                    if not seen[n]:
                        seen[n] = True
                        patch.append(n)
                        queue.append(n)
                else:
                    border[other] = border.get(other, 0) + 1
        limit = MIN_METAL_PATCH if own == METAL else MIN_PATCH
        if len(patch) < limit and border:
            new = max(border, key=border.get)
            for v in patch:
                labels_l[v] = new
            merged += 1
    labels[:] = labels_l
    return merged


def face_labels(labels: np.ndarray, mesh: bpy.types.Mesh, corners: np.ndarray) -> np.ndarray:
    starts = np.empty(len(mesh.polygons), dtype=np.int64)
    mesh.polygons.foreach_get("loop_start", starts)
    sizes = np.empty(len(mesh.polygons), dtype=np.int64)
    mesh.polygons.foreach_get("loop_total", sizes)
    counts = np.zeros((len(mesh.polygons), len(LABELS)), dtype=np.int32)
    face_of_corner = np.repeat(np.arange(len(mesh.polygons)), sizes)
    np.add.at(counts, (face_of_corner, labels[corners]), 1)
    return counts.argmax(1)


def hand_samples(objects: list[bpy.types.Object]) -> tuple[KDTree, np.ndarray]:
    """Points spread over the original body, marked when the hand or finger bones move them."""
    depsgraph = bpy.context.evaluated_depsgraph_get()
    points, tags = [], []
    rng = np.random.default_rng(3)
    for obj in objects:
        hand_vertex = np.zeros(len(obj.data.vertices), dtype=bool)
        names = [g.name.lower() for g in obj.vertex_groups]
        for v in obj.data.vertices:
            if v.groups:
                best = max(v.groups, key=lambda g: g.weight)
                hand_vertex[v.index] = any(key in names[best.group] for key in HAND_BONES)
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        mesh.calc_loop_triangles()
        verts = np.array([tuple(evaluated.matrix_world @ v.co) for v in mesh.vertices])
        tris = np.array([t.vertices[:] for t in mesh.loop_triangles])
        evaluated.to_mesh_clear()
        a, b, c = verts[tris[:, 0]], verts[tris[:, 1]], verts[tris[:, 2]]
        area = np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2
        count = max(200, int(area.sum() * 60000))
        pick = rng.choice(len(tris), size=count, p=area / area.sum())
        r1, r2 = rng.random(count), rng.random(count)
        flip = r1 + r2 > 1
        r1[flip], r2[flip] = 1 - r1[flip], 1 - r2[flip]
        weights = np.stack([1 - r1 - r2, r1, r2], axis=1)
        p = a[pick] * weights[:, :1] + b[pick] * weights[:, 1:2] + c[pick] * weights[:, 2:]
        main_corner = tris[pick, weights.argmax(1)]
        points.append(p)
        tags.append(hand_vertex[main_corner])
    points_all = np.concatenate(points)
    tags_all = np.concatenate(tags)
    tree = KDTree(len(points_all))
    for i, p in enumerate(points_all):
        tree.insert(Vector(p), i)
    tree.balance()
    return tree, tags_all


def hand_zones(co: np.ndarray, drawn: list[bpy.types.Object]) -> tuple[np.ndarray, np.ndarray]:
    """Mark the vertices of each hand zone (2 for the left hand, 3 for the right) and those past the wrist."""
    names = {o.name.lower(): o for o in bpy.data.objects}
    tree, tags = hand_samples(drawn)
    zone = np.zeros(len(co), dtype=np.int8)
    past_wrist = np.zeros(len(co), dtype=bool)
    for side, value in (("l", 2), ("r", 3)):
        wrist = np.array(names[f"{side}hand_g"].matrix_world.translation)
        elbow = np.array(names[f"{side}forearm_g"].matrix_world.translation)
        axis = (wrist - elbow) / np.linalg.norm(wrist - elbow)
        along = (co - wrist) @ axis
        near = (along > -0.02) & (np.linalg.norm(co - wrist, axis=1) < 0.25)
        for i in np.nonzero(near)[0]:
            _p, index, distance = tree.find(Vector(co[i]))
            if tags[index] and distance < 0.04:
                zone[i] = value
        past_wrist |= (zone == value) & (along > -0.005)
    return zone, past_wrist


def find_cuts(co: np.ndarray, labels: np.ndarray, zone: np.ndarray, past_wrist: np.ndarray) -> tuple[np.ndarray, dict]:
    cut = np.zeros(len(co), dtype=np.int8)
    neck = co[(labels == LEATHER) & (co[:, 2] > 1.35) & (np.hypot(co[:, 0], co[:, 1]) < 0.14)]
    collar_top = float(np.percentile(neck[:, 2], 99.5)) if len(neck) else 1.5
    head = (co[:, 2] > collar_top + 0.002)
    head |= (labels == SKIN) & (co[:, 2] > 1.30)
    head |= np.isin(labels, [HAIR, EYE, LIP]) & (co[:, 2] > 1.20)
    # The hair's tail ties are metal and sit at the back of the neck, from 1.48 m
    # up. The throat bars at the front sit below 1.46 m and stay.
    head |= (labels == METAL) & (co[:, 2] > TAIL_TIES)
    cut[head] = 1
    info = {"collar_top_m": round(collar_top, 4), "head_vertices": int(head.sum())}
    for value, side in ((2, "left"), (3, "right")):
        hand = (zone == value) & (past_wrist | (labels == SKIN)) & (cut == 0)
        cut[hand] = value
        info[f"{side}_hand_vertices"] = int(hand.sum())
    return cut, info


def hair_tails(co: np.ndarray, cut: np.ndarray, edges: np.ndarray, drawn: list[bpy.types.Object]) -> np.ndarray:
    """Vertices of the hair tails that the labels missed, behind the neck and well outside the original surface."""
    tree, _points = sculpt_align.original_tree(drawn, 1000)
    zone = (cut == 0) & (co[:, 2] > TAIL_ZONE_LOW) & (co[:, 1] < -0.02) & (np.abs(co[:, 0]) < 0.12)
    dist = np.zeros(len(co))
    for i in np.nonzero(zone)[0]:
        _loc, _n, _f, d = tree.find_nearest(Vector(co[i]))
        dist[i] = d if d is not None else 0.0
    grow_ok = zone & (dist > TAIL_GROW)
    tail = zone & (dist > TAIL_SEED)
    links = edges[grow_ok[edges[:, 0]] & grow_ok[edges[:, 1]]]
    while True:
        add = np.zeros(len(co), dtype=bool)
        add[links[tail[links[:, 0]], 1]] = True
        add[links[tail[links[:, 1]], 0]] = True
        add &= ~tail
        if not add.any():
            break
        tail |= add
    return tail


def set_face_attributes(mesh: bpy.types.Mesh, faces: np.ndarray, face_cut: np.ndarray, patch: np.ndarray) -> None:
    for name, values in (("label", faces), ("cut", face_cut), ("patch", patch)):
        if name in mesh.attributes:
            mesh.attributes.remove(mesh.attributes[name])
        attr = mesh.attributes.new(name, "INT8", "FACE")
        attr.data.foreach_set("value", values.astype(np.int8))
    sizes = np.empty(len(mesh.polygons), dtype=np.int64)
    mesh.polygons.foreach_get("loop_total", sizes)
    palette = np.array([c for _m, _p, c in LABELS], dtype=np.float32) / 255.0
    corner_colour = palette[np.repeat(faces, sizes)]
    rgba = np.concatenate([corner_colour, np.ones((len(corner_colour), 1), dtype=np.float32)], axis=1)
    colour = mesh.color_attributes.new("label_colour", "BYTE_COLOR", "CORNER")
    colour.data.foreach_set("color_srgb", rgba.ravel())
    mesh.color_attributes.active_color = colour


def boundary_loops(bm: bmesh.types.BMesh) -> list[list[bmesh.types.BMEdge]]:
    """The open rims of the mesh, each as a list of edges. Rims that touch themselves are left out."""
    loops, seen = [], set()
    for start in bm.edges:
        if not start.is_boundary or start in seen:
            continue
        rim, edge, vert, ok = [], start, start.verts[0], True
        while True:
            seen.add(edge)
            rim.append(edge)
            vert = edge.other_vert(vert)
            nexts = [e for e in vert.link_edges if e.is_boundary and e is not edge]
            if len(nexts) != 1:
                ok = False
                break
            edge = nexts[0]
            if edge is start:
                break
            if edge in seen:
                ok = False
                break
        if ok:
            loops.append(rim)
    return loops


def tidy_neck(bm: bmesh.types.BMesh, rim_keys: set[tuple[int, int]], collar_top: float) -> dict:
    """Strip slivers left by the head cut, and close small holes that the cut made below the collar top.

    rim_keys holds the open edges made by the cut, as pairs of vertex indices
    in the whole mesh.
    """
    layer = bm.verts.layers.int["whole_index"]
    rim_keys = set(rim_keys)

    def key(edge: bmesh.types.BMEdge) -> tuple[int, int]:
        a, b = edge.verts[0][layer], edge.verts[1][layer]
        return (a, b) if a < b else (b, a)

    def in_zone(face: bmesh.types.BMFace) -> bool:
        return all(v.co.z > NECK_ZONE for v in face.verts)

    def cut_rim(edge: bmesh.types.BMEdge) -> bool:
        # An open edge made by the cut, not a border with another material.
        return edge.is_boundary and key(edge) in rim_keys

    stripped = 0
    for _ in range(3):
        spikes = [f for f in bm.faces if in_zone(f) and sum(1 for e in f.edges if cut_rim(e)) >= 2]
        if not spikes:
            break
        # A stripped face counts as cut, so the edges it leaves open count as made by the cut.
        rim_keys.update(key(e) for f in spikes for e in f.edges)
        bmesh.ops.delete(bm, geom=spikes, context="FACES")
        stripped += len(spikes)
    loose = [v for v in bm.verts if not v.link_faces]
    bmesh.ops.delete(bm, geom=loose, context="VERTS")

    uv = bm.loops.layers.uv.active
    colour = bm.loops.layers.color.get("label_colour")
    filled = 0
    for rim in boundary_loops(bm):
        verts = {v for e in rim for v in e.verts}
        length = sum(e.calc_length() for e in rim)
        if length > 0.15 or not all(NECK_ZONE < v.co.z < collar_top - 0.01 for v in verts):
            continue
        if not all(key(e) in rim_keys for e in rim):
            continue
        new = bmesh.ops.holes_fill(bm, edges=rim, sides=len(rim) + 1)["faces"]
        for face in new:
            for loop in face.loops:
                for other in loop.vert.link_loops:
                    if other.face not in new:
                        if uv is not None:
                            loop[uv].uv = other[uv].uv
                        if colour is not None:
                            loop[colour] = other[colour]
                        break
        bmesh.ops.triangulate(bm, faces=new)
        filled += 1
    return {"slivers_removed": stripped, "holes_closed": filled}


def split_parts(whole: bpy.types.Object, faces: np.ndarray, face_cut: np.ndarray, name: str, rim_keys: set[tuple[int, int]], collar_top: float) -> tuple[list[bpy.types.Object], dict]:
    collection = bpy.data.collections.new(f"{name}-parts")
    bpy.context.scene.collection.children.link(collection)
    parts = []
    tidy = {}
    for number, (_mask, part, _colour) in enumerate(LABELS):
        keep = (faces == number) & (face_cut == 0)
        if not keep.any():
            continue
        bm = bmesh.new()
        bm.from_mesh(whole.data)
        layer = bm.verts.layers.int.new("whole_index")
        for v in bm.verts:
            v[layer] = v.index
        bm.faces.ensure_lookup_table()
        drop = [bm.faces[i] for i in np.nonzero(~keep)[0]]
        bmesh.ops.delete(bm, geom=drop, context="FACES")
        loose = [v for v in bm.verts if not v.link_faces]
        bmesh.ops.delete(bm, geom=loose, context="VERTS")
        tidy[part] = tidy_neck(bm, rim_keys, collar_top)
        bm.verts.layers.int.remove(layer)
        mesh = bpy.data.meshes.new(f"{name}-{part}")
        bm.to_mesh(mesh)
        bm.free()
        for attr_name, value in (("label", number), ("cut", 0)):
            if attr_name in mesh.attributes:
                mesh.attributes[attr_name].data.foreach_set("value", [value] * len(mesh.polygons))
        for material in whole.data.materials:
            mesh.materials.append(material)
        if "label_colour" in mesh.color_attributes:
            mesh.color_attributes.active_color = mesh.color_attributes["label_colour"]
        obj = bpy.data.objects.new(f"{name}-{part}", mesh)
        collection.objects.link(obj)
        parts.append(obj)
        print(f"[parts] {part}: {len(mesh.polygons)} faces, {tidy[part]}", flush=True)
    return parts, tidy


def render_labels(guides: Path, masks: Path, out: Path, stem: str, angles) -> dict:
    shading = bpy.context.scene.display.shading
    pose_guides.setup_render(2048)
    shading.color_type = "VERTEX"
    shading.show_backface_culling = False
    palette = np.array([c for _m, _p, c in LABELS], dtype=np.float32)
    report = {}
    for angle in angles:
        record = json.loads((guides / f"body-{angle:03d}.json").read_text())
        cam = sculpt_views.camera_from(record)
        bpy.context.scene.camera = cam
        png = out / f"{stem}-{angle:03d}.png"
        bpy.context.scene.render.filepath = str(png)
        bpy.ops.render.render(write_still=True)
        bpy.data.objects.remove(cam, do_unlink=True)
        image = bpy.data.images.load(str(png), check_existing=False)
        w, h = image.size
        pixels = np.empty(w * h * 4, dtype=np.float32)
        image.pixels.foreach_get(pixels)
        bpy.data.images.remove(image)
        pixels = pixels.reshape(h, w, 4)[::-1] * 255.0
        gap = np.linalg.norm(pixels[..., None, :3] - palette[None, None], axis=-1)
        rendered = np.where((pixels[..., 3] >= 128) & (gap.min(-1) < 40), gap.argmin(-1), -1)
        painted = load_masks_blender(masks, VIEWS[angle]).astype(np.int64)
        both = (rendered >= 0) & (painted >= 0)
        agree = both & (rendered == painted)
        row = {"pixels_compared": int(both.sum()), "agreement": round(float(agree.sum() / max(both.sum(), 1)), 4), "by_label": {}}
        for number, (_mask, part, _colour) in enumerate(LABELS):
            r, p = rendered == number, painted == number
            union = (both & (r | p)).sum()
            if union:
                row["by_label"][part] = round(float((both & r & p).sum() / union), 3)
        report[VIEWS[angle]] = row
        print(f"[parts] {VIEWS[angle]}: {row['agreement'] * 100:.1f}% of pixels agree with the masks", flush=True)
    return report


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--original", required=True)
    parser.add_argument("--guides", required=True)
    parser.add_argument("--masks", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--debug", action="store_true", help="also save the vertex arrays as <name>-debug.npz")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    guides, masks = Path(args.guides).resolve(), Path(args.masks).resolve()
    kb_common.empty_scene()

    original = pose_guides.import_model(Path(args.original).resolve())
    drawn = [o for o in original if pose_guides.drawn(o)]
    bpy.context.view_layer.update()

    with bpy.data.libraries.load(str(Path(args.sculpt).resolve()), link=False) as (src, dst):
        dst.objects = [n for n in src.objects]
    whole = next(o for o in dst.objects if o is not None and o.type == "MESH")
    bpy.context.scene.collection.objects.link(whole)
    whole.name = f"{args.name}-whole"
    whole.data.name = f"{args.name}-whole"
    report: dict = {"sculpt": str(Path(args.sculpt).resolve())}

    report["weld"] = weld(whole)
    print(f"[parts] welded: {report['weld']}", flush=True)
    bpy.context.view_layer.update()
    co, normals, edges, corners = mesh_arrays(whole.data)

    zone, past_wrist = hand_zones(co, drawn)
    votes, report["views"] = vote(whole, co, normals, guides, masks)
    votes[~((co[:, 2] > 1.30) | (zone > 0)), SKIN] = 0
    low = np.nonzero(co[:, 2] <= 1.20)[0]
    votes[low[:, None], [HAIR, EYE, LIP]] = 0
    labels = np.where(votes.sum(1) > 0, votes.argmax(1), -1).astype(np.int64)
    from_views = labels.copy()
    report["labelled_by_views"] = round(float((labels >= 0).mean()), 4)
    report["spread_rounds"] = spread(labels, edges)
    report["filled_by_nearest"] = fill_unreached(labels, co)
    spread_labels = labels.copy()
    start, adj = neighbours(edges, len(co))
    report["small_patches_merged"] = merge_small_patches(labels, start, adj)

    cut, report["cuts"] = find_cuts(co, labels, zone, past_wrist)
    tails = hair_tails(co, cut, edges, drawn)
    # The tails get their own cut code, 4, because sculpt_collar.py grows the
    # rest of each tail from them.
    cut[tails] = 4
    report["cuts"]["hair_tail_vertices"] = int(tails.sum())
    if args.debug:
        np.savez_compressed(out / f"{args.name}-debug.npz", co=co, normals=normals, votes=votes, from_views=from_views,
                            spread=spread_labels, labels=labels, cut=cut, edges=edges)
    faces = face_labels(labels, whole.data, corners)
    face_cut = face_labels(cut.astype(np.int64), whole.data, corners)
    # The body keeps no skin, hair, eye or lip, so a face with one of these
    # labels is cut even when most of its corners lie just inside the cut line.
    starts = np.empty(len(whole.data.polygons), dtype=np.int64)
    whole.data.polygons.foreach_get("loop_start", starts)
    corner_cut = np.maximum.reduceat(cut[corners].astype(np.int64), starts)
    stray = np.isin(faces, [SKIN, HAIR, EYE, LIP]) & (face_cut == 0)
    face_cut[stray] = np.where(corner_cut[stray] > 0, corner_cut[stray], 1)
    report["cuts"]["edge_faces_cut"] = int(stray.sum())

    # Astra's labels mark the two painted buckle frames on the outer pouch as
    # metal. Meshy's sculpt has only blurred bumps there, in other places, so
    # the metal label fell on scattered faces of the pouch's leather, which
    # render black under a metal material. Every metal face on the outer pouch
    # becomes leather. sculpt_texture.py paints the frames into the colour
    # texture, and step A1.3 models them as separate meshes.
    arrays = sculpt_collar.face_arrays(whole.data)
    record = json.loads((guides / "body-270.json").read_text())
    pouch = sculpt_texture.outer_pouch(arrays["centres"], arrays["normals"], record) & (faces == METAL)
    faces[pouch] = LEATHER
    report["outer_pouch_metal_faces_to_leather"] = int(pouch.sum())
    print(f"[parts] outer pouch: {int(pouch.sum())} metal faces became leather", flush=True)

    # Repair the back of the collar, where the hair tails hung. This adds
    # vertices and faces to the whole mesh, and longer face arrays come back.
    collar_top = report["cuts"]["collar_top_m"]
    pairs = sculpt_collar.face_pairs(arrays)
    cx, cy, radius = sculpt_collar.neck_axis(arrays["centres"], faces, face_cut, LEATHER)
    report["collar"] = {"neck_axis_m": [round(cx, 4), round(cy, 4)], "collar_radius_m": round(radius, 4)}
    report["collar"]["tails"] = sculpt_collar.remove_tail_remnants(arrays, pairs, faces, face_cut, (cx, cy), collar_top)
    report["collar"]["rim"] = sculpt_collar.smooth_collar_rim(arrays, face_cut, (cx, cy))
    print(f"[parts] collar: {report['collar']}", flush=True)
    faces, face_cut, patch, report["collar"]["fill"] = sculpt_collar.fill_slits(whole.data, faces, face_cut, (cx, cy), collar_top)
    set_face_attributes(whole.data, faces, face_cut, patch)

    areas = np.empty(len(whole.data.polygons))
    whole.data.polygons.foreach_get("area", areas)
    report["labels"] = {
        part: {
            "faces": int((faces == n).sum()),
            "area_m2": round(float(areas[faces == n].sum()), 4),
            "kept_faces": int(((faces == n) & (face_cut == 0)).sum()),
        }
        for n, (_m, part, _c) in enumerate(LABELS)
    }

    for obj in original:
        bpy.data.objects.remove(obj, do_unlink=True)
    report["agreement"] = render_labels(guides, masks, out, f"{args.name}-labels", VIEWS.keys())

    rim_keys = sculpt_collar.rim_edge_keys(whole.data, face_cut)
    parts, report["neck_tidy"] = split_parts(whole, faces, face_cut, args.name, rim_keys, collar_top)
    whole.hide_render = True
    for angle in (0, 180):
        record = json.loads((guides / f"body-{angle:03d}.json").read_text())
        cam = sculpt_views.camera_from(record)
        bpy.context.scene.camera = cam
        bpy.context.scene.render.filepath = str(out / f"{args.name}-parts-{angle:03d}.png")
        bpy.ops.render.render(write_still=True)
        bpy.data.objects.remove(cam, do_unlink=True)
    whole.hide_render = False
    report["parts"] = [p.name for p in parts]

    (out / f"{args.name}-parts.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-parts.blend"), compress=True)
    print(f"[parts] saved {args.name}-parts.blend", flush=True)


if __name__ == "__main__":
    main()
