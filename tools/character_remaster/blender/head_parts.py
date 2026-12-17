"""Step H2, part 2: split a fitted head sculpt into its face, hair and gold parts.

Step H3 wraps the original head mesh onto the sculpt's face, and step H4 builds
hair cards over the sculpt's hair. Each step needs its own part, without the
other, because a lock that hangs beside the cheek would otherwise catch the
face wrap.

Meshy's sculpt is one connected surface, so the script sorts its vertices.
1. Each vertex gets a colour label from head_labels.py: hair, skin, lips, gold
   or eye.
2. Each vertex gets its signed distance from the original head's skin mesh,
   which hangs on the body's headhook as in sculpt_align.py. A positive
   distance means the vertex lies outside the original skin.
3. A vertex belongs to the face when its colour is skin, lips or eye, or when
   it lies less than SURFACE metres from the original skin. The second rule
   keeps the brows, the eyelid makeup and the lash lines with the face,
   because they are dark like hair but lie on the skin.
4. A vertex with the gold colour belongs to the gold part. Every other vertex
   belongs to the hair.
5. The face and hair labels are smoothed by SMOOTH rounds of a majority vote
   among each vertex and its neighbours. Then every connected patch of one part
   with fewer than ISLAND vertices joins the part around it. Gold patches with
   fewer than GOLD_ISLAND vertices join the hair.
6. Every hair patch that lies wholly within LASH_REACH metres of the centre
   of one of the original eye meshes (eyeLA or eyeRA) becomes the lashes part.
   Meshy sculpts the lashes as thin shapes that stand off the skin, so they
   would otherwise join the hair. Step H3 rebuilds the eyes and lashes.
7. Every other hair patch becomes face when it has fewer than ENCLOSED
   vertices, its border is at least 90% face, and the median distance of its
   vertices from the original skin is under ENCLOSED_REACH metres. Such a patch
   lies on the skin and is cut off from the hair mass, so it cannot be a lock.
   On Bastila, this returns the outer end of her left eyebrow, which stands
   more than SURFACE off the original skin. Without the distance rule, hair
   patches at the hairline, behind the ears and at the nape also became face.
8. A triangle belongs to the part that holds at least two of its corners.

The script saves the parts as four objects in one .blend file, writes a
report, and renders the parts in flat label colours from the head cameras.
The face is peach, the hair is brown, the gold is yellow and the lashes are
blue.

Run through run_blender.py:
    python run_blender.py head_parts.py -- --sculpt aligned/head-75-3-aligned.blend
        --original p_bastilah.mdl --body p_bastilabb.mdl --guides <guides folder>
        --cameras <folder with head-180.json and head-270.json> --out <folder> --name head-75-3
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
from mathutils import Matrix, Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

import head_labels  # noqa: E402
import kb_common  # noqa: E402
import pose_guides  # noqa: E402
import sculpt_views  # noqa: E402

SURFACE = 0.003
SMOOTH = 3
ISLAND = 400
GOLD_ISLAND = 60
LASH_REACH = 0.025
ENCLOSED = 20000
ENCLOSED_REACH = 0.006
FACE, HAIR, GOLD, LASHES = 0, 1, 2, 3
PART_NAMES = {FACE: "face", HAIR: "hair", GOLD: "gold", LASHES: "lashes"}
PART_COLOURS = {FACE: (0.94, 0.75, 0.63, 1.0), HAIR: (0.40, 0.22, 0.08, 1.0), GOLD: (0.95, 0.80, 0.05, 1.0),
                LASHES: (0.20, 0.45, 1.0, 1.0)}


def attach_head(original: Path, body: Path) -> list[bpy.types.Object]:
    """Import the original head and hang it on the body's headhook, as pose_guides.py does."""
    head_objects = pose_guides.import_model(original)
    body_objects = pose_guides.import_model(body)
    hooks = [o for o in body_objects if o.name.lower().split(".")[0] == "headhook"]
    if not hooks:
        raise RuntimeError("the body has no headhook")
    root = pose_guides.root_of(head_objects)
    root.parent = hooks[0]
    root.matrix_parent_inverse = Matrix.Identity(4)
    root.matrix_basis = Matrix.Identity(4)
    bpy.context.view_layer.update()
    return head_objects


def eye_centres(objects: list[bpy.types.Object]) -> np.ndarray:
    centres = []
    for obj in objects:
        if obj.type == "MESH" and obj.name.lower() in ("eyela", "eyera"):
            corners = np.array([obj.matrix_world @ Vector(c) for c in obj.bound_box])
            centres.append(corners.mean(0))
    if len(centres) != 2:
        raise RuntimeError("the original head must have the eye meshes eyeLA and eyeRA")
    return np.array(centres)


def lash_patches(labels: np.ndarray, co: np.ndarray, start: np.ndarray, nbr: np.ndarray,
                 eyes: np.ndarray) -> np.ndarray:
    """Hair patches that lie wholly within LASH_REACH of an eye centre become lashes."""
    patch, sizes = patches(labels, start, nbr)
    reach = np.min(np.linalg.norm(co[:, None, :] - eyes[None, :, :], axis=2), axis=1)
    farthest = np.zeros(len(sizes))
    np.maximum.at(farthest, patch, reach)
    patch_label = np.zeros(len(sizes), np.int8)
    patch_label[patch] = labels
    lashes = (patch_label == HAIR) & (farthest < LASH_REACH)
    labels = labels.copy()
    labels[lashes[patch]] = LASHES
    return labels


def enclosed_hair(labels: np.ndarray, start: np.ndarray, nbr: np.ndarray, edges: np.ndarray,
                  distance: np.ndarray) -> tuple[np.ndarray, int]:
    """Small hair patches that lie on the skin and that the face surrounds become face."""
    patch, sizes = patches(labels, start, nbr)
    order = np.argsort(patch, kind="stable")
    bounds = np.searchsorted(patch[order], np.arange(len(sizes) + 1))
    reach = np.abs(np.where(np.isfinite(distance), distance, 1.0))[order]
    median = np.array([np.median(reach[bounds[i]:bounds[i + 1]]) if sizes[i] < ENCLOSED else 1.0
                       for i in range(len(sizes))])
    patch_label = np.zeros(len(sizes), np.int8)
    patch_label[patch] = labels
    a, b = edges[:, 0], edges[:, 1]
    across = patch[a] != patch[b]
    votes = np.zeros((len(sizes), len(PART_NAMES)), np.int64)
    np.add.at(votes, (patch[a[across]], labels[b[across]]), 1)
    np.add.at(votes, (patch[b[across]], labels[a[across]]), 1)
    total = np.maximum(votes.sum(1), 1)
    enclosed = ((patch_label == HAIR) & (sizes < ENCLOSED) & (votes[:, FACE] >= 0.9 * total)
                & (votes.sum(1) > 0) & (median < ENCLOSED_REACH))
    labels = labels.copy()
    labels[enclosed[patch]] = FACE
    return labels, int(enclosed.sum())


def skin_tree(objects: list[bpy.types.Object]) -> BVHTree:
    skin = [o for o in objects if o.type == "MESH" and o.name.lower() == "head"]
    if not skin:
        raise RuntimeError("the original model has no skin mesh named head")
    depsgraph = bpy.context.evaluated_depsgraph_get()
    evaluated = skin[0].evaluated_get(depsgraph)
    mesh = evaluated.to_mesh()
    mesh.calc_loop_triangles()
    verts = [evaluated.matrix_world @ v.co for v in mesh.vertices]
    tris = [list(t.vertices) for t in mesh.loop_triangles]
    evaluated.to_mesh_clear()
    return BVHTree.FromPolygons(verts, tris)


def signed_distances(tree: BVHTree, points: np.ndarray) -> np.ndarray:
    out = np.empty(len(points))
    for i, p in enumerate(points):
        v = Vector(p)
        loc, normal, _index, d = tree.find_nearest(v)
        if loc is None:
            out[i] = np.inf
            continue
        out[i] = d if (v - loc).dot(normal) >= 0 else -d
    return out


def neighbours(edges: np.ndarray, count: int) -> tuple[np.ndarray, np.ndarray]:
    """Compressed lists of each vertex's neighbours: (start offsets, neighbour indices)."""
    a = np.concatenate([edges[:, 0], edges[:, 1]])
    b = np.concatenate([edges[:, 1], edges[:, 0]])
    order = np.argsort(a, kind="stable")
    a, b = a[order], b[order]
    start = np.zeros(count + 1, np.int64)
    np.add.at(start, a + 1, 1)
    return np.cumsum(start), b


def smooth(labels: np.ndarray, edges: np.ndarray, rounds: int) -> np.ndarray:
    """Majority vote between face and hair among each vertex and its neighbours. Gold stays."""
    labels = labels.copy()
    for _ in range(rounds):
        hair_votes = (labels == HAIR).astype(np.int32)
        face_votes = (labels == FACE).astype(np.int32)
        np.add.at(hair_votes, edges[:, 0], labels[edges[:, 1]] == HAIR)
        np.add.at(hair_votes, edges[:, 1], labels[edges[:, 0]] == HAIR)
        np.add.at(face_votes, edges[:, 0], labels[edges[:, 1]] == FACE)
        np.add.at(face_votes, edges[:, 1], labels[edges[:, 0]] == FACE)
        movable = labels != GOLD
        labels[movable & (hair_votes > face_votes)] = HAIR
        labels[movable & (face_votes > hair_votes)] = FACE
    return labels


def patches(labels: np.ndarray, start: np.ndarray, nbr: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Connected patches of equal label. Returns the patch of each vertex and each patch's size."""
    patch = np.full(len(labels), -1, np.int64)
    sizes = []
    for seed in range(len(labels)):
        if patch[seed] >= 0:
            continue
        index = len(sizes)
        patch[seed] = index
        stack = [seed]
        size = 0
        label = labels[seed]
        while stack:
            v = stack.pop()
            size += 1
            for w in nbr[start[v]:start[v + 1]]:
                if patch[w] < 0 and labels[w] == label:
                    patch[w] = index
                    stack.append(w)
        sizes.append(size)
    return patch, np.array(sizes)


def absorb_small(labels: np.ndarray, start: np.ndarray, nbr: np.ndarray, edges: np.ndarray) -> tuple[np.ndarray, dict]:
    """Give every small patch the label that most of its border neighbours have."""
    labels = labels.copy()
    report = {}
    a, b = edges[:, 0], edges[:, 1]
    for round_ in range(3):
        patch, sizes = patches(labels, start, nbr)
        patch_label = np.zeros(len(sizes), np.int8)
        patch_label[patch] = labels
        small = sizes < np.where(patch_label == GOLD, GOLD_ISLAND, ISLAND)
        if not small.any():
            break
        # Count the labels of the neighbours just outside each patch.
        across = patch[a] != patch[b]
        votes = np.zeros((len(sizes), len(PART_NAMES)), np.int64)
        np.add.at(votes, (patch[a[across]], labels[b[across]]), 1)
        np.add.at(votes, (patch[b[across]], labels[a[across]]), 1)
        new = np.argmax(votes, axis=1).astype(np.int8)
        new[(patch_label == GOLD) & (new == FACE)] = HAIR
        change = small & (votes.sum(1) > 0) & (new != patch_label)
        labels = np.where(change[patch], new[patch], labels).astype(np.int8)
        report[f"round_{round_}"] = {"small_patches": int(small.sum()), "relabelled": int(change.sum())}
        if not change.any():
            break
    return labels, report


def split(obj: bpy.types.Object, face_part: np.ndarray, name: str) -> list[bpy.types.Object]:
    """Copy the object once per part and delete the other parts' faces from each copy."""
    parts = []
    for part, label in PART_NAMES.items():
        copy = obj.copy()
        copy.data = obj.data.copy()
        copy.name = f"{name}-{label}"
        bpy.context.scene.collection.objects.link(copy)
        bm = bmesh.new()
        bm.from_mesh(copy.data)
        bm.faces.ensure_lookup_table()
        doomed = [f for f in bm.faces if face_part[f.index] != part]
        bmesh.ops.delete(bm, geom=doomed, context="FACES")
        bm.to_mesh(copy.data)
        bm.free()
        parts.append(copy)
    return parts


def label_renders(obj: bpy.types.Object, labels: np.ndarray, records: dict, out: Path, name: str) -> None:
    mesh = obj.data
    attribute = mesh.color_attributes.new("part", "FLOAT_COLOR", "POINT")
    colours = np.array([PART_COLOURS[int(x)] for x in range(len(PART_COLOURS))], np.float32)[labels]
    attribute.data.foreach_set("color", colours.ravel())
    mesh.color_attributes.active_color = attribute
    shading = bpy.context.scene.display.shading
    shading.light = "FLAT"
    shading.color_type = "VERTEX"
    bpy.context.scene.display.shading.show_backface_culling = False
    pose_guides.setup_render(next(iter(records.values()))["intrinsics"]["width"])
    shading = bpy.context.scene.display.shading
    shading.light = "FLAT"
    shading.color_type = "VERTEX"
    for angle, record in records.items():
        cam = sculpt_views.camera_from(record)
        bpy.context.scene.camera = cam
        bpy.context.scene.render.filepath = str(out / f"{name}-parts-{angle:03d}.png")
        bpy.ops.render.render(write_still=True)
    mesh.color_attributes.remove(attribute)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--original", required=True)
    parser.add_argument("--body", required=True)
    parser.add_argument("--guides", required=True)
    parser.add_argument("--cameras", required=True, help="folder with head-180.json and head-270.json")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    began = time.time()
    kb_common.empty_scene()

    original = attach_head(Path(args.original).resolve(), Path(args.body).resolve())
    tree = skin_tree(original)
    eyes = eye_centres(original)
    sculpt = sculpt_views.import_sculpt(Path(args.sculpt).resolve())[0]
    for obj in list(bpy.data.objects):
        if obj is not sculpt:
            bpy.data.objects.remove(obj, do_unlink=True)
    mesh = sculpt.data
    count = len(mesh.vertices)
    co = np.empty(count * 3)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    edges = np.empty(len(mesh.edges) * 2, np.int64)
    mesh.edges.foreach_get("vertices", edges)
    edges = edges.reshape(-1, 2)

    colour = head_labels.vertex_labels(sculpt)
    distance = signed_distances(tree, co)
    print(f"[head_parts] labels and distances took {time.time() - began:.0f} s", flush=True)

    labels = np.full(count, HAIR, np.int8)
    on_skin = np.abs(distance) < SURFACE
    labels[np.isin(colour, [head_labels.SKIN, head_labels.LIPS, head_labels.EYE]) | on_skin] = FACE
    labels[colour == head_labels.GOLD] = GOLD
    first = {PART_NAMES[k]: int((labels == k).sum()) for k in PART_NAMES}
    labels = smooth(labels, edges, SMOOTH)
    start, nbr = neighbours(edges, count)
    labels, absorbed = absorb_small(labels, start, nbr, edges)
    labels = lash_patches(labels, co, start, nbr, eyes)
    labels, enclosed = enclosed_hair(labels, start, nbr, edges, distance)
    print(f"[head_parts] labels settled after {time.time() - began:.0f} s", flush=True)

    tri = np.empty(len(mesh.polygons) * 3, np.int64)
    if any(p.loop_total != 3 for p in mesh.polygons):
        raise RuntimeError("the sculpt must be all triangles")
    mesh.polygons.foreach_get("vertices", tri)
    tri = tri.reshape(-1, 3)
    corner = labels[tri]
    face_part = np.full(len(tri), HAIR, np.int8)
    for part in (FACE, GOLD, LASHES, HAIR):
        face_part[(corner == part).sum(1) >= 2] = part

    records = {a: json.loads((Path(args.guides) / f"head-{a:03d}.json").read_text()) for a in (0, 45, 90)}
    records.update({a: json.loads((Path(args.cameras) / f"head-{a:03d}.json").read_text()) for a in (180, 270)})
    label_renders(sculpt, labels, records, out, args.name)

    parts = split(sculpt, face_part, args.name)
    bpy.data.objects.remove(sculpt, do_unlink=True)
    for image in bpy.data.images:
        if image.source == "FILE" and not image.packed_file and image.filepath:
            image.pack()
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-parts.blend"), compress=True)

    np.savez_compressed(out / f"{args.name}-vertex-labels.npz", part=labels, colour=colour,
                        distance=distance.astype(np.float32))
    report = {
        "sculpt": str(Path(args.sculpt).resolve()),
        "vertices": count,
        "triangles": int(len(tri)),
        "rules": {"surface_m": SURFACE, "smooth_rounds": SMOOTH, "island_vertices": ISLAND,
                  "gold_island_vertices": GOLD_ISLAND},
        "colour_labels": {head_labels.NAMES[k]: int((colour == k).sum()) for k in head_labels.NAMES},
        "on_original_skin": int(on_skin.sum()),
        "first_labels": first,
        "small_patches": absorbed,
        "enclosed_hair_patches_made_face": enclosed,
        "vertex_parts": {PART_NAMES[k]: int((labels == k).sum()) for k in PART_NAMES},
        "triangle_parts": {PART_NAMES[k]: int((face_part == k).sum()) for k in PART_NAMES},
        "objects": {p.name: len(p.data.polygons) for p in parts},
        "seconds": round(time.time() - began),
    }
    (out / f"{args.name}-parts.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[head_parts] {json.dumps(report['triangle_parts'])}, {report['seconds']} s")


if __name__ == "__main__":
    main()
