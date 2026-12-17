"""Step A1: build the game mesh from the original body and the cleaned sculpt.

The original body mesh already has edge loops at the joints and bone links.
This script keeps that layout for the torso and the arms and moves it onto
the cleaned sculpt of step 2.3. The flaps are rebuilt from the sculpt
instead, because the original flaps do not match the sculpt's flaps closely
enough to be wrapped. The script does eight things.

1. It imports the original body with KotorBlender and loads the sculpt from
   the parts file of step 2.3. Only the sculpt faces with cut code 0 are
   used. The head, the hands, the hair tails, the loose pieces and the collar
   shards are left out.
2. It finds the flaps on the sculpt. A face belongs to a thin sheet when a
   ray cast inward from its centre meets a face that points the other way
   within 6 mm. The thin faces are split into pieces that share vertices.
   Each piece of at least 100 cm2 is a flap, with both of its sides. Each
   flap goes to the original flap mesh that lies nearest to it, within 5 cm.
   The two back panels both go to `backflaps`.
3. It subdivides the torso and the arms twice with Catmull-Clark
   subdivision. Each original triangle becomes 24 triangles. Blender carries
   the bone links through the subdivision.
4. It welds the vertices that two meshes share, such as the seam between the
   torso and an arm, so that the seam stays closed. Two vertices are welded
   when they lie within 0.1 mm of each other and their normals point the same
   way.
5. It moves the torso and the arms onto the sculpt, without the flaps. A ray
   is cast from each vertex along its normal, in both directions, up to 3 cm.
   Every hit where the sculpt's face points the same way as the vertex is a
   candidate. The nearest candidate is taken first. Then 3 rounds let each
   vertex take the candidate nearest to the median choice of its neighbours,
   so that an area with stacked layers settles on one layer. If no ray hits,
   the nearest sculpt point within 2 cm is used, if it faces the same way.
   Otherwise the vertex stays and counts as a miss.
6. It softens overhangs. Where two neighbours landed more than 4 mm apart
   along their normals, such as at the lower edge of a hip panel, the edge
   loops cross the overhang at an angle and the step looks torn. Around each
   such step, 1 ring wide, 4 rounds lift the lower vertices towards the
   average of their neighbours. A vertex is never lowered. The step becomes a
   short slope. Then 4 rounds even out the spacing of the other vertices,
   moving each one halfway towards its neighbours along the surface and
   casting it onto the sculpt again.
7. The hands keep the original shape. Each arm vertex has a hand share, which
   is the sum of its bone links to the hand, finger and thumb bones. A vertex
   with a hand share of 0.3 or less moves fully onto the sculpt. A vertex with
   a hand share of 0.8 or more does not move. The vertices in between move
   part of the way.
8. It rebuilds each flap as two layers. A regular grid with 8 mm spacing lies
   across the flap's average outward direction. A ray from outside finds the
   flap's outer face at each grid point, and the outline points are pushed
   out to the flap's real edge. The inner layer lies on the flap's lining,
   found by a ray cast inward from each outer vertex, and its faces point
   the other way. The two layers meet at the flap's edge, so that kjk's
   strand solver swings them as one piece. The bone links of `backflaps`
   and the sway weights of the dangly flaps are copied from the nearest
   face of the original mesh. The sway weights are blended as the freedom
   the game reads from them, because a plain blend of a held vertex
   (weight 0) and a free one gives weights just above 0, and the game
   reads those as almost fully free. Each flap's texture coordinates hold
   the place in the original texture that each vertex had, taken from the
   nearest original face that points the same way. Step A4 reads them.

Each skin mesh keeps at most 4 bone links per vertex, and the links of each
vertex add up to 1.

The script reports, for each mesh, how many vertices moved, how many missed,
and how many faces turned over. It also measures how well the game mesh
covers the sculpt. It spreads 300,000 points evenly over the sculpt's surface
and finds the distance from each point to the game mesh. Places where the
sculpt lies more than 1 cm from the game mesh are listed by area, in cells
of 4 cm.

The result is saved as a .blend file that holds the whole original model with
the drawn meshes replaced. KotorBlender can export it as it is. The script
also renders 4 clay views of the game mesh with its edges drawn.

Run through run_blender.py:
    python run_blender.py game_mesh.py -- --original p_bastilabb.mdl \
        --sculpt body-75-1-parts.blend --out <folder> --name body-75-1 [--levels 2] [--rebuild backflaps]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector, interpolate  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

import kb_common  # noqa: E402

WHOLE = "body-75-1-whole"
WELD = 1e-4
RAY_REACH = 0.03
NEAREST_REACH = 0.02
RELAX_ROUNDS = 4
RELAX_REACH = 0.015
AGREE = 0.1
HAND_FREE = 0.3
HAND_FIXED = 0.8
MAX_LINKS = 4
COVER_SAMPLES = 300_000
COVER_FAR = 0.01
COVER_CELL = 0.04
THIN_REACH = 0.006
OPPOSITE = -0.5
FLAP_LEAST_AREA = 0.01
FLAP_NEAR = 0.05
FLAP_EDGE = 0.008
HOLE_SIDES = 64
INNER_REACH = 0.008
INNER_GAP = 0.0006
STEP = 0.004
STEP_RINGS = 1
STEP_ROUNDS = 4
OPEN_ROUNDS = 3
LABELS = {0: "skin", 1: "hair", 2: "soft cloth", 3: "padded cloth", 4: "leather", 5: "metal", 6: "rubber", 7: "eye", 8: "lip"}
VIEWS = {"front": 0, "left": 90, "back": 180, "right": 270}


def hand_bone(name: str) -> bool:
    low = name.lower()
    return low in ("lhand_g", "rhand_g") or "fngr" in low or "thumb" in low


def drawn_meshes(texture: str) -> list[bpy.types.Object]:
    found = []
    for obj in bpy.data.objects:
        if obj.type != "MESH":
            continue
        kb = obj.kb
        if not kb.render or kb.bitmap.lower() != texture.lower():
            continue
        found.append(obj)
    return sorted(found, key=lambda o: o.name)


def load_target(path: Path) -> tuple[BVHTree, dict]:
    """Load the sculpt and build a ray tree of its kept faces."""
    with bpy.data.libraries.load(str(path)) as (src, dst):
        dst.objects = [WHOLE]
    sculpt = dst.objects[0]
    mesh = sculpt.data
    count = len(mesh.polygons)
    cut = np.zeros(count, np.int8)
    mesh.attributes["cut"].data.foreach_get("value", cut)
    label = np.zeros(count, np.int8)
    mesh.attributes["label"].data.foreach_get("value", label)
    keep = cut == 0
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[f for f, k in zip(bm.faces, keep) if not k], context="FACES")
    bm.faces.ensure_lookup_table()
    bm.verts.ensure_lookup_table()
    tree = BVHTree.FromBMesh(bm)
    verts = np.array([v.co[:] for v in bm.verts], dtype=np.float64)
    tris = np.array([[v.index for v in f.verts] for f in bm.faces], dtype=np.int64)
    bm.free()
    info = {"verts": verts, "tris": tris, "labels": label[keep], "faces_used": int(keep.sum()), "faces_total": count}
    bpy.data.objects.remove(sculpt)
    return tree, info


def subdivide(obj: bpy.types.Object, levels: int) -> None:
    mod = obj.modifiers.new("subdivide", "SUBSURF")
    mod.levels = levels
    mod.render_levels = levels
    mod.uv_smooth = "PRESERVE_BOUNDARIES"
    mod.boundary_smooth = "PRESERVE_CORNERS"
    with bpy.context.temp_override(object=obj, active_object=obj, selected_objects=[obj]):
        bpy.ops.object.modifier_apply(modifier=mod.name)
    mesh = obj.data
    if "custom_normal" in mesh.attributes:
        mesh.attributes.remove(mesh.attributes["custom_normal"])
    smooth = np.ones(len(mesh.polygons), dtype=bool)
    mesh.polygons.foreach_set("use_smooth", smooth)
    mesh.update()


class Layout:
    """All drawn meshes as one set of welded nodes in world space."""

    def __init__(self, objects: list[bpy.types.Object]):
        self.objects = objects
        self.ranges = []
        positions, normals, polys, starts, owners = [], [], [], [], []
        offset = 0
        loop_offset = 0
        for obj in objects:
            mesh = obj.data
            world = obj.matrix_world
            co = np.empty(len(mesh.vertices) * 3)
            mesh.vertices.foreach_get("co", co)
            co = co.reshape(-1, 3)
            co = co @ np.array(world.to_3x3()).T + np.array(world.translation)
            positions.append(co)
            corner = np.empty(len(mesh.loops), dtype=np.int64)
            mesh.loops.foreach_get("vertex_index", corner)
            start = np.empty(len(mesh.polygons), dtype=np.int64)
            mesh.polygons.foreach_get("loop_start", start)
            polys.append(corner + offset)
            starts.append(start + loop_offset)
            loop_offset += len(corner)
            owners.append(np.full(len(co), len(self.ranges)))
            self.ranges.append((offset, offset + len(co)))
            offset += len(co)
        self.raw = np.concatenate(positions)
        self.corners = np.concatenate(polys)
        self.starts = np.concatenate(starts)
        self.owner = np.concatenate(owners)
        raw_normals = self.vertex_normals(self.raw, self.corners, len(self.raw))
        self.node = self.weld(self.raw, raw_normals)
        self.count = int(self.node.max()) + 1
        self.node_corners = self.node[self.corners]

    def face_normals(self, pos: np.ndarray, corners: np.ndarray) -> np.ndarray:
        """Area-weighted face normals by Newell's method, one per polygon."""
        nxt = np.empty_like(corners)
        ends = np.append(self.starts[1:], len(corners))
        nxt[:-1] = corners[1:]
        nxt[ends - 1] = corners[self.starts]
        cross = np.cross(pos[corners], pos[nxt])
        return np.add.reduceat(cross, self.starts, axis=0) * 0.5

    def vertex_normals(self, pos: np.ndarray, corners: np.ndarray, count: int) -> np.ndarray:
        faces = self.face_normals(pos, corners)
        sizes = np.diff(np.append(self.starts, len(corners)))
        out = np.zeros((count, 3))
        np.add.at(out, corners, np.repeat(faces, sizes, axis=0))
        length = np.linalg.norm(out, axis=1, keepdims=True)
        return out / np.maximum(length, 1e-12)

    def weld(self, pos: np.ndarray, normals: np.ndarray) -> np.ndarray:
        keys = np.round(pos / WELD).astype(np.int64)
        order = np.lexsort(keys.T[::-1])
        node = np.full(len(pos), -1, dtype=np.int64)
        count = 0
        i = 0
        welded = 0
        while i < len(order):
            j = i + 1
            while j < len(order) and np.array_equal(keys[order[j]], keys[order[i]]):
                j += 1
            group = order[i:j]
            free = list(group)
            while free:
                first = free.pop(0)
                node[first] = count
                rest = []
                for other in free:
                    if self.owner[other] != self.owner[first] and normals[other] @ normals[first] > 0.0:
                        node[other] = count
                        welded += 1
                    else:
                        rest.append(other)
                free = rest
                count += 1
            i = j
        self.welded = welded
        return node

    def node_positions(self) -> np.ndarray:
        out = np.zeros((int(self.node.max()) + 1, 3))
        hits = np.zeros(len(out))
        np.add.at(out, self.node, self.raw)
        np.add.at(hits, self.node, 1)
        return out / hits[:, None]

    def edges(self) -> tuple[np.ndarray, np.ndarray]:
        """Unique node edges and how many faces use each."""
        corners = self.node_corners
        nxt = np.empty_like(corners)
        ends = np.append(self.starts[1:], len(corners))
        nxt[:-1] = corners[1:]
        nxt[ends - 1] = corners[self.starts]
        pairs = np.sort(np.stack([corners, nxt], axis=1), axis=1)
        unique, uses = np.unique(pairs, axis=0, return_counts=True)
        return unique, uses

    def write(self, nodes: np.ndarray) -> None:
        pos = nodes[self.node]
        for obj, (a, b) in zip(self.objects, self.ranges):
            world_inv = obj.matrix_world.inverted()
            local = pos[a:b] @ np.array(world_inv.to_3x3()).T + np.array(world_inv.translation)
            obj.data.vertices.foreach_set("co", local.ravel())
            obj.data.update()


def cast(tree: BVHTree, origin: Vector, direction: Vector, reach: float, facing: Vector):
    """The nearest hit along one ray whose face points the same way as `facing`."""
    start = origin.copy()
    left = reach
    for _ in range(6):
        hit = tree.ray_cast(start, direction, left)
        if hit[0] is None:
            return None
        travelled = (hit[0] - origin).length
        if hit[1].dot(facing) > AGREE:
            return hit[0], travelled
        start = hit[0] + direction * 1e-5
        left = reach - travelled - 1e-5
        if left <= 0:
            return None
    return None


def all_hits(tree: BVHTree, origin: Vector, direction: Vector, reach: float, facing: Vector) -> list[float]:
    """Distances of every hit along one ray whose face points the same way as `facing`."""
    found = []
    start = origin.copy()
    left = reach
    for _ in range(8):
        hit = tree.ray_cast(start, direction, left)
        if hit[0] is None:
            break
        travelled = (hit[0] - origin).length
        if hit[1].dot(facing) > AGREE:
            found.append(travelled)
        start = hit[0] + direction * 1e-5
        left = reach - travelled - 1e-5
        if left <= 0:
            break
    return found


def project(tree: BVHTree, pos: np.ndarray, normals: np.ndarray, moving: np.ndarray, reach: float, nearest: float,
            neighbours: list[np.ndarray] | None = None):
    """Move each moving vertex onto the sculpt along its normal.

    Every hit along the normal, in both directions, is a candidate, as long as
    the sculpt's face points the same way as the vertex. The nearest
    candidate is taken first. Where the sculpt has stacked layers, such as a
    belt over trousers, neighbouring vertices can then sit on different
    layers and tear the surface. With `neighbours` given, 3 more rounds let
    each vertex take the candidate nearest to the median choice of its
    neighbours, so that a whole area settles on one layer.
    """
    out = pos.copy()
    status = np.zeros(len(pos), dtype=np.int8)  # 0 still, 1 ray, 2 nearest, 3 miss
    choices: dict[int, list[float]] = {}
    offset = np.zeros(len(pos))
    for i in np.nonzero(moving)[0]:
        p = Vector(pos[i])
        n = Vector(normals[i])
        found = all_hits(tree, p, n, reach, n) + [-t for t in all_hits(tree, p, -n, reach, n)]
        if found:
            choices[i] = found
            offset[i] = min(found, key=abs)
            status[i] = 1
            continue
        loc, normal, _, dist = tree.find_nearest(p, nearest)
        if loc is not None and normal.dot(n) > AGREE:
            out[i] = loc[:]
            status[i] = 2
        else:
            status[i] = 3
    if neighbours is not None:
        for _ in range(3):
            settled = offset.copy()
            for i, found in choices.items():
                if len(found) < 2:
                    continue
                ring = neighbours[i]
                ring = ring[status[ring] == 1]
                if len(ring) == 0:
                    continue
                target = float(np.median(np.append(offset[ring], offset[i])))
                settled[i] = min(found, key=lambda t: abs(t - target))
            offset = settled
    for i in choices:
        out[i] = pos[i] + normals[i] * offset[i]
    return out, status


def neighbour_lists(edges: np.ndarray, count: int) -> list[np.ndarray]:
    order = np.argsort(np.concatenate([edges[:, 0], edges[:, 1]]), kind="stable")
    src = np.concatenate([edges[:, 0], edges[:, 1]])[order]
    dst = np.concatenate([edges[:, 1], edges[:, 0]])[order]
    cuts = np.searchsorted(src, np.arange(count + 1))
    return [dst[cuts[i]:cuts[i + 1]] for i in range(count)]


def relax(layout: Layout, pos: np.ndarray, edges: np.ndarray, uses: np.ndarray, weight: np.ndarray) -> np.ndarray:
    """Move each node halfway to its neighbours' average, along the surface."""
    count = len(pos)
    open_edge = uses == 1
    on_rim = np.zeros(count, dtype=bool)
    on_rim[edges[open_edge].ravel()] = True
    total = np.zeros((count, 3))
    hits = np.zeros(count)
    a, b = edges[:, 0], edges[:, 1]
    rim_edge = open_edge
    # Inner node: every neighbour. Rim node: rim-edge neighbours only.
    for src, dst in ((a, b), (b, a)):
        take = ~on_rim[src] | rim_edge
        np.add.at(total, src[take], pos[dst[take]])
        np.add.at(hits, src[take], 1)
    average = np.where(hits[:, None] > 0, total / np.maximum(hits, 1)[:, None], pos)
    corners = layout.node_corners
    normals = layout.vertex_normals(pos, corners, count)
    step = (average - pos) * 0.5
    inner = ~on_rim
    step[inner] -= normals[inner] * np.sum(step[inner] * normals[inner], axis=1, keepdims=True)
    return pos + step * weight[:, None], normals


def limit_links(obj: bpy.types.Object) -> dict:
    """Keep the 4 strongest bone links of each vertex and make them add up to 1."""
    groups = list(obj.vertex_groups)
    if not groups:
        return {}
    over = 0
    most = 0
    for v in obj.data.vertices:
        links = sorted(((g.weight, g.group) for g in v.groups if g.weight > 0.0), reverse=True)
        if len(links) > MAX_LINKS:
            over += 1
        kept = links[:MAX_LINKS]
        total = sum(w for w, _ in kept) or 1.0
        keep_ids = {gid for _, gid in kept}
        for g in list(v.groups):
            if g.group not in keep_ids:
                groups[g.group].remove([v.index])
        for w, gid in kept:
            groups[gid].add([v.index], w / total, "REPLACE")
        most = max(most, len(kept))
    return {"vertices_over_4_links_before": over, "most_links_after": most}


def sculpt_faces(info: dict) -> None:
    """Add each kept sculpt face's area, normal and centre to `info`."""
    verts, tris = info["verts"], info["tris"]
    a, b, c = verts[tris[:, 0]], verts[tris[:, 1]], verts[tris[:, 2]]
    cross = np.cross(b - a, c - a)
    double = np.linalg.norm(cross, axis=1)
    info["area"] = 0.5 * double
    info["normal"] = cross / np.maximum(double, 1e-15)[:, None]
    info["centre"] = (a + b + c) / 3


def pieces(faces: np.ndarray, tris: np.ndarray) -> list[np.ndarray]:
    """Split a set of faces into pieces that share vertices, largest first."""
    parent: dict[int, int] = {}

    def find(x: int) -> int:
        root = x
        while parent.get(root, root) != root:
            root = parent[root]
        while parent.get(x, x) != root:
            parent[x], x = root, parent[x]
        return root

    for f in faces:
        v0, v1, v2 = (int(v) for v in tris[f])
        r0 = find(v0)
        for v in (v1, v2):
            r = find(v)
            if r != r0:
                parent[r] = r0
    roots = np.array([find(int(tris[f, 0])) for f in faces])
    out = [faces[roots == r] for r in np.unique(roots)]
    return sorted(out, key=len, reverse=True)


def thin_sheets(tree: BVHTree, info: dict) -> tuple[np.ndarray, list[np.ndarray]]:
    """Find the sculpt faces that belong to a thin sheet, such as a flap.

    A face is thin when a ray cast inward from its centre meets a face that
    points the other way within THIN_REACH. The thin faces are then split
    into pieces that share vertices. Each large piece is one flap, with both
    of its sides.
    """
    normal, centre, area = info["normal"], info["centre"], info["area"]
    thick = np.full(len(normal), np.inf)
    for i in np.nonzero(area > 0)[0]:
        n = Vector(normal[i])
        hit = tree.ray_cast(Vector(centre[i]) - n * 1e-5, -n, THIN_REACH)
        if hit[0] is not None and hit[1].dot(n) < OPPOSITE:
            thick[i] = hit[3]
    thin = np.nonzero(np.isfinite(thick))[0]
    found = [p for p in pieces(thin, info["tris"]) if area[p].sum() >= FLAP_LEAST_AREA]
    return thick, found


def snapshot(obj: bpy.types.Object) -> dict:
    """The original mesh in world space with its weights and texture
    coordinates, for transfers."""
    world = obj.matrix_world
    verts = [world @ v.co for v in obj.data.vertices]
    polys = [list(p.vertices) for p in obj.data.polygons]
    names = {g.index: g.name for g in obj.vertex_groups}
    weights = [{names[g.group]: g.weight for g in v.groups} for v in obj.data.vertices]
    layer = obj.data.uv_layers.active
    uvs = [[tuple(layer.data[k].uv) for k in p.loop_indices] for p in obj.data.polygons] if layer else None
    turn = world.to_3x3().inverted().transposed()
    normals = [(turn @ p.normal).normalized() for p in obj.data.polygons]
    return {"verts": verts, "polys": polys, "weights": weights, "uvs": uvs, "normals": normals,
            "tree": BVHTree.FromPolygons(verts, polys)}


def freedom(weight: float) -> float:
    """How far the game lets a dangly vertex sway, from its sway weight.

    kjk reads the sway weight as KOTOR does. A weight of exactly 0 holds the
    vertex to its node. Any other weight w lets the vertex sway 1 - w of the
    way, so a weight just above 0 is almost fully free.
    """
    return 0.0 if weight <= 0.0 else max(0.0, 1.0 - weight)


def transfer(snap: dict, points: np.ndarray, sway: str | None = None) -> list[dict]:
    """Weights at each point, interpolated over the nearest original face.

    The sway weight of a dangly mesh is not interpolated as it is. Between a
    held vertex (weight 0) and a free one (weight 0.8, say), a plain blend
    gives weights just above 0, which the game reads as almost fully free.
    The freedom is interpolated instead and turned back into a weight.
    """
    out = []
    for p in points:
        loc, _, index, _ = snap["tree"].find_nearest(Vector(p))
        poly = snap["polys"][index]
        share = interpolate.poly_3d_calc([snap["verts"][i] for i in poly], loc)
        weights: dict[str, float] = {}
        free = 0.0
        for i, s in zip(poly, share):
            for name, value in snap["weights"][i].items():
                if name != sway:
                    weights[name] = weights.get(name, 0.0) + s * value
            if sway is not None:
                free += s * freedom(snap["weights"][i].get(sway, 0.0))
        if sway is not None:
            weights[sway] = 0.0 if free <= 1e-4 else 1.0 - free
        out.append(weights)
    return out


def transfer_uvs(snap: dict, points: np.ndarray, facing: np.ndarray, outward: bool) -> np.ndarray:
    """The original texture coordinates at each point, from the nearest
    original face that points the same way.

    A flap of the original model is two-sided. Its outer faces and its
    lining faces lie on top of each other and use different parts of the
    texture, so each layer of the new flap only looks at faces that point
    its own way.
    """
    if snap["uvs"] is None:
        return np.zeros((len(points), 2))
    way = Vector(facing / np.linalg.norm(facing))
    keep = [k for k, n in enumerate(snap["normals"]) if (n.dot(way) > 0.0) == outward]
    if not keep:
        keep = list(range(len(snap["polys"])))
    tree = BVHTree.FromPolygons(snap["verts"], [snap["polys"][k] for k in keep])
    out = np.zeros((len(points), 2))
    for j, p in enumerate(points):
        loc, _, index, _ = tree.find_nearest(Vector(p))
        k = keep[index]
        poly = snap["polys"][k]
        share = interpolate.poly_3d_calc([snap["verts"][i] for i in poly], loc)
        out[j] = sum(np.array(uv) * s for uv, s in zip(snap["uvs"][k], share))
    return out


def object_world(obj: bpy.types.Object) -> tuple[np.ndarray, list[list[int]]]:
    world = obj.matrix_world
    co = np.empty(len(obj.data.vertices) * 3)
    obj.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3) @ np.array(world.to_3x3()).T + np.array(world.translation)
    return co, [list(p.vertices) for p in obj.data.polygons]


def quadriflow(verts: np.ndarray, faces: list[list[int]], target: int, name: str) -> tuple[np.ndarray, list[list[int]], str]:
    """Remesh one open sheet into quads of about the same size."""
    bm = bmesh.new()
    bm_verts = [bm.verts.new(v) for v in verts]
    for f in faces:
        try:
            bm.faces.new([bm_verts[i] for i in f])
        except ValueError:
            pass
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)
    bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=1e-7)
    # QuadriFlow needs a manifold sheet with faces that agree on their
    # direction. Faces on an edge that more than two faces share go, and so
    # do pieces that touch the rest only at one vertex.
    crowded = {f for e in bm.edges if len(e.link_faces) > 2 for f in e.link_faces}
    bmesh.ops.delete(bm, geom=list(crowded), context="FACES")
    bmesh.ops.holes_fill(bm, edges=bm.edges, sides=HOLE_SIDES)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.faces.ensure_lookup_table()
    seen: set = set()
    biggest: list = []
    for f in bm.faces:
        if f in seen:
            continue
        group, todo = [], [f]
        seen.add(f)
        while todo:
            g = todo.pop()
            group.append(g)
            for e in g.edges:
                if not e.is_manifold and len(e.link_faces) != 1:
                    continue
                for h in e.link_faces:
                    if h not in seen:
                        seen.add(h)
                        todo.append(h)
        if len(group) > len(biggest):
            biggest = group
    keep = set(biggest)
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if f not in keep], context="FACES")
    for v in list(bm.verts):
        if not v.link_faces:
            bm.verts.remove(v)
    for v in list(bm.verts):
        if len(v.link_faces) and not v.is_manifold and not v.is_boundary:
            bmesh.utils.vert_separate(v, v.link_edges)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    method = "quadriflow"
    before = len(mesh.polygons)
    with bpy.context.temp_override(object=obj, active_object=obj, selected_objects=[obj], selected_editable_objects=[obj]):
        try:
            bpy.ops.object.quadriflow_remesh(
                use_mesh_symmetry=False, use_preserve_sharp=False, use_preserve_boundary=True,
                preserve_attributes=False, smooth_normals=False, mode="FACES", target_faces=target, seed=0,
            )
        except RuntimeError as error:
            print(f"[game_mesh] QuadriFlow failed on {name}: {error}")
    if len(obj.data.polygons) == before or len(obj.data.polygons) == 0:
        method = "decimate"
        mod = obj.modifiers.new("decimate", "DECIMATE")
        mod.ratio = min(1.0, 2.0 * target / max(before, 1))
        with bpy.context.temp_override(object=obj, active_object=obj, selected_objects=[obj]):
            bpy.ops.object.modifier_apply(modifier=mod.name)
    co = np.empty(len(obj.data.vertices) * 3)
    obj.data.vertices.foreach_get("co", co)
    out_faces = [list(p.vertices) for p in obj.data.polygons]
    old = obj.data
    bpy.data.objects.remove(obj)
    bpy.data.meshes.remove(old)
    return co.reshape(-1, 3), out_faces, method


def sheet_normals(verts: np.ndarray, faces: list[list[int]]) -> np.ndarray:
    out = np.zeros_like(verts)
    for f in faces:
        p = verts[f]
        n = np.zeros(3)
        for k in range(len(f)):
            n += np.cross(p[k], p[(k + 1) % len(f)])
        for i in f:
            out[i] += n
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)


def open_faces(faces: np.ndarray, tris: np.ndarray, rounds: int) -> np.ndarray:
    """Remove spikes narrower than about 2 x `rounds` faces from a face set.

    The set is eroded `rounds` times, by dropping every face that touches a
    vertex it shares with a face outside the set. It then grows back the same
    number of times, but only into faces of the original set.
    """
    original = np.zeros(len(tris), dtype=bool)
    original[faces] = True
    current = original.copy()
    count = int(tris.max()) + 1

    def border(mask: np.ndarray) -> np.ndarray:
        inside = np.zeros(count, dtype=bool)
        outside = np.zeros(count, dtype=bool)
        inside[tris[mask].ravel()] = True
        outside[tris[~mask].ravel()] = True
        return inside & outside

    for _ in range(rounds):
        edge = border(current)
        current &= ~edge[tris].any(axis=1)
    for _ in range(rounds):
        edge = border(current)
        current |= original & edge[tris].any(axis=1)
    return np.nonzero(current)[0]


def first_hit(tree: BVHTree, origin: Vector, direction: Vector, reach: float, want: float):
    """The first hit whose face normal, dotted with -direction, has the sign of `want`."""
    start = origin.copy()
    left = reach
    for _ in range(8):
        hit = tree.ray_cast(start, direction, left)
        if hit[0] is None:
            return None
        if -hit[1].dot(direction) * want > AGREE:
            return hit[0]
        travelled = (hit[0] - origin).length
        start = hit[0] + direction * 1e-5
        left = reach - travelled - 1e-5
        if left <= 0:
            return None
    return None


def grid_sheet(tree: BVHTree, points: np.ndarray, facing: np.ndarray, edge: float):
    """Sample one flap on a regular grid seen from outside.

    The grid lies in the plane across `facing`, which is the flap's average
    outward direction. A ray from outside along -facing finds the flap's
    outer face at each grid point. The grid points that hit become vertices,
    and every grid cell with 3 or 4 hits becomes faces. A vertex on the
    outline is then pushed out to the flap's real edge by halving the step
    towards its missing neighbour 5 times.
    """
    n = facing / np.linalg.norm(facing)
    up = np.array([0.0, 0.0, 1.0])
    u = np.cross(up, n)
    if np.linalg.norm(u) < 1e-6:
        u = np.array([1.0, 0.0, 0.0])
    u /= np.linalg.norm(u)
    v = np.cross(n, u)
    centre = points.mean(axis=0)
    pu = (points - centre) @ u
    pv = (points - centre) @ v
    depth = float(np.ptp((points - centre) @ n)) + 0.2
    iu = np.arange(np.floor(pu.min() / edge) - 1, np.ceil(pu.max() / edge) + 2)
    iv = np.arange(np.floor(pv.min() / edge) - 1, np.ceil(pv.max() / edge) + 2)
    nn = Vector(n)

    def sample(su: float, sv: float):
        origin = Vector(centre + u * su + v * sv + n * (depth / 2))
        return first_hit(tree, origin, -nn, depth, 1.0)

    grid = {}
    for a, gu in enumerate(iu):
        for b, gv in enumerate(iv):
            hit = sample(gu * edge, gv * edge)
            if hit is not None:
                grid[(a, b)] = [gu * edge, gv * edge, np.array(hit[:])]
    # Push outline vertices out to the flap's edge.
    for (a, b), cell in grid.items():
        push = np.zeros(2)
        for da, db in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            if (a + da, b + db) in grid:
                continue
            lo, hi = 0.0, 1.0
            for _ in range(5):
                mid = (lo + hi) / 2
                if sample(cell[0] + da * edge * mid, cell[1] + db * edge * mid) is not None:
                    lo = mid
                else:
                    hi = mid
            push += np.array([da, db]) * lo * edge
        if push.any():
            hit = sample(cell[0] + push[0], cell[1] + push[1])
            if hit is not None:
                cell[2] = np.array(hit[:])
    index = {key: i for i, key in enumerate(grid)}
    verts = np.array([grid[key][2] for key in grid]) if grid else np.zeros((0, 3))
    faces = []
    for (a, b) in grid:
        corners = [(a, b), (a + 1, b), (a + 1, b + 1), (a, b + 1)]
        have = [c for c in corners if c in index]
        if len(have) == 4:
            faces.append([index[c] for c in corners])
        elif len(have) == 3:
            faces.append([index[c] for c in have])
    # u runs to her right of the facing direction and v runs up, so the
    # corners above go round anticlockwise as seen from outside.
    return verts, faces


def border_vertices(faces: list[list[int]]) -> np.ndarray:
    """The vertices on the outline of a sheet: those on an edge that only
    one face uses."""
    uses: dict[tuple[int, int], int] = {}
    for f in faces:
        for a, b in zip(f, f[1:] + f[:1]):
            key = (min(a, b), max(a, b))
            uses[key] = uses.get(key, 0) + 1
    return np.array(sorted({v for key, n in uses.items() if n == 1 for v in key}), dtype=np.int64)


def rebuild_flap(obj: bpy.types.Object, snap: dict, sheets: list[np.ndarray], info: dict, tree: BVHTree, body: BVHTree) -> dict:
    """Replace a flap mesh with a two-layer grid sampled from the sculpt's flap."""
    tris, normal, centre, area = info["tris"], info["normal"], info["centre"], info["area"]
    out_verts, out_faces, notes, lining, orig_uvs = [], [], [], [], []
    for faces in sheets:
        outer = np.zeros(len(faces), dtype=bool)
        for k, f in enumerate(faces):
            loc = body.find_nearest(Vector(centre[f]))[0]
            outer[k] = loc is not None and float(np.dot(normal[f], centre[f] - np.array(loc))) > 0.0
        facing = (normal[faces[outer]] * area[faces[outer], None]).sum(axis=0)
        used, inverse = np.unique(tris[faces], return_inverse=True)
        own = BVHTree.FromPolygons(info["verts"][used].tolist(), inverse.reshape(-1, 3).tolist(), all_triangles=True)
        verts, quads = grid_sheet(own, info["verts"][used], facing, FLAP_EDGE)
        if len(verts) == 0:
            continue
        # Make the faces point outward.
        check = sheet_normals(verts, quads)
        if float(np.mean(check @ (facing / np.linalg.norm(facing)))) < 0:
            quads = [f[::-1] for f in quads]
        normals = sheet_normals(verts, quads)
        inner = verts.copy()
        lined = 0
        for i, (p, nrm) in enumerate(zip(verts, normals)):
            nv = Vector(nrm)
            hit = first_hit(own, Vector(p) - nv * 1e-5, -nv, INNER_REACH, -1.0)
            if hit is not None:
                inner[i] = hit[:]
                lined += 1
            else:
                inner[i] = p - nrm * INNER_GAP
        # The two layers meet at the flap's edge. kjk's strand solver joins
        # vertices that lie at one place, so the outer face and the lining
        # become one piece and swing as one strand. Apart, they would make
        # two strands that drift through each other.
        rim = border_vertices(quads)
        inner[rim] = verts[rim]
        orig_uvs += [transfer_uvs(snap, verts, facing, True), transfer_uvs(snap, inner, facing, False)]
        base = sum(len(x) for x in out_verts)
        count = len(verts)
        out_verts += [verts, inner]
        out_faces += [[base + i for i in f] for f in quads]
        out_faces += [[base + count + i for i in f[::-1]] for f in quads]
        lining += [0] * len(quads) + [1] * len(quads)
        notes.append({
            "sheet_area_cm2_both_sides": round(float(area[faces].sum()) * 1e4, 1),
            "method": "grid",
            "grid_mm": FLAP_EDGE * 1000,
            "outer_vertices": count,
            "faces_per_side": len(quads),
            "inner_vertices_on_the_lining": lined,
            "edge_vertices_joined": len(rim),
        })
    verts = np.concatenate(out_verts)
    world_inv = obj.matrix_world.inverted()
    local_co = verts @ np.array(world_inv.to_3x3()).T + np.array(world_inv.translation)
    old = obj.data
    mesh = bpy.data.meshes.new(old.name)
    mesh.from_pydata(local_co.tolist(), [], out_faces)
    for mat in old.materials:
        mesh.materials.append(mat)
    # The texture coordinates hold, for now, the place in the original
    # texture that each vertex had. Step A4 reads them to bring the
    # original colours onto the new texture sheet, and then lays the flap
    # out again.
    layer = mesh.uv_layers.new(name="UVMap")
    corner_vertex = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", corner_vertex)
    layer.data.foreach_set("uv", np.concatenate(orig_uvs)[corner_vertex].ravel())
    mesh.polygons.foreach_set("use_smooth", np.ones(len(mesh.polygons), dtype=bool))
    # The inner layer is the lining. The texture layout of step A4 gives it
    # fewer pixels, because it is seen less.
    mesh.attributes.new("lining", "INT8", "FACE").data.foreach_set("value", np.array(lining, dtype=np.int8))
    mesh.update()
    obj.data = mesh
    # Blender keeps vertex group names on the mesh, so the new mesh needs
    # the original groups made again before the weights go in.
    names = sorted({name for w in snap["weights"] for name in w})
    groups = {name: obj.vertex_groups.new(name=name) for name in names}
    # KotorBlender reads the sway weight of every vertex of a dangly mesh, so
    # its "constraints" group must hold every vertex, also those at 0.
    sway = obj.kb.constraints if obj.kb.meshtype == "DANGLYMESH" else None
    weights = transfer(snap, verts, sway)
    for i, w in enumerate(weights):
        for name, value in w.items():
            if name in groups and (value > 0.0 or name == sway):
                groups[name].add([i], value, "REPLACE")
    if sway in groups:
        groups[sway].add([i for i, w in enumerate(weights) if sway not in w], 0.0, "REPLACE")
    return {"sheets": notes, "vertices": len(verts), "triangles": int(sum(len(f) - 2 for f in out_faces))}


def hand_source(obj: bpy.types.Object) -> bpy.types.Object | None:
    """Copy the original hand faces of an arm, in world space, for the bake.

    The sculpt has no hands, so step A4 bakes the hands from the original
    texture. A face is kept when the average hand share of its vertices is
    at least 0.5. The copy is not part of the model and is left out of the
    export.
    """
    hand = {g.index for g in obj.vertex_groups if hand_bone(g.name)}
    if not hand:
        return None
    share = np.array([sum(g.weight for g in v.groups if g.group in hand) for v in obj.data.vertices])
    mesh = obj.data.copy()
    mesh.name = f"{obj.name}-hand-source"
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    drop = [f for f in bm.faces if np.mean([share[v.index] for v in f.verts]) < 0.5]
    bmesh.ops.delete(bm, geom=drop, context="FACES")
    bm.transform(obj.matrix_world)
    bm.to_mesh(mesh)
    bm.free()
    copy = bpy.data.objects.new(f"{obj.name}-hand-source", mesh)
    collection = bpy.data.collections.get("bake-sources") or bpy.data.collections.new("bake-sources")
    if collection.name not in bpy.context.scene.collection.children:
        bpy.context.scene.collection.children.link(collection)
    collection.objects.link(copy)
    copy.hide_render = True
    return copy


def coverage(info: dict, objects: list[bpy.types.Object], seed: int = 7) -> dict:
    verts, tris, labels = info["verts"], info["tris"], info["labels"]
    a, b, c = verts[tris[:, 0]], verts[tris[:, 1]], verts[tris[:, 2]]
    area = 0.5 * np.linalg.norm(np.cross(b - a, c - a), axis=1)
    rng = np.random.default_rng(seed)
    pick = rng.choice(len(tris), size=COVER_SAMPLES, p=area / area.sum())
    r1, r2 = rng.random(COVER_SAMPLES), rng.random(COVER_SAMPLES)
    flip = r1 + r2 > 1
    r1[flip], r2[flip] = 1 - r1[flip], 1 - r2[flip]
    points = a[pick] + (b[pick] - a[pick]) * r1[:, None] + (c[pick] - a[pick]) * r2[:, None]
    all_verts, all_polys = [], []
    for obj in objects:
        co, polys = object_world(obj)
        base = sum(len(v) for v in all_verts)
        all_verts.append(co)
        all_polys += [[base + i for i in poly] for poly in polys]
    tree = BVHTree.FromPolygons(np.concatenate(all_verts).tolist(), all_polys)
    dist = np.empty(COVER_SAMPLES)
    for i, p in enumerate(points):
        dist[i] = tree.find_nearest(Vector(p))[3]
    each = area.sum() / COVER_SAMPLES
    far = dist > COVER_FAR
    report = {
        "sculpt_area_m2": round(float(area.sum()), 4),
        "median_mm": round(float(np.median(dist)) * 1000, 2),
        "p90_mm": round(float(np.percentile(dist, 90)) * 1000, 2),
        "p99_mm": round(float(np.percentile(dist, 99)) * 1000, 2),
        "share_over_1cm": round(float(far.mean()), 4),
        "by_label": {},
        "far_cells": [],
    }
    point_labels = labels[pick]
    for code, name in LABELS.items():
        sel = point_labels == code
        if sel.sum() < 50:
            continue
        report["by_label"][name] = {
            "share_of_area": round(float(sel.mean()), 4),
            "median_mm": round(float(np.median(dist[sel])) * 1000, 2),
            "p90_mm": round(float(np.percentile(dist[sel], 90)) * 1000, 2),
            "share_over_1cm": round(float(far[sel].mean()), 4),
        }
    cells = np.floor(points[far] / COVER_CELL).astype(np.int64)
    if len(cells):
        unique, inverse, counts = np.unique(cells, axis=0, return_inverse=True, return_counts=True)
        inverse = inverse.ravel()
        far_dist = dist[far]
        far_labels = point_labels[far]
        for k in np.argsort(-counts)[:20]:
            sel = inverse == k
            centre = (unique[k] + 0.5) * COVER_CELL
            report["far_cells"].append({
                "centre_m": [round(float(x), 3) for x in centre],
                "area_cm2": round(float(counts[k] * each * 1e4), 1),
                "median_mm": round(float(np.median(far_dist[sel])) * 1000, 1),
                "label": LABELS.get(int(np.bincount(far_labels[sel]).argmax()), "?"),
            })
    return report


def render_views(objects: list[bpy.types.Object], out: Path, stem: str, size: int, wire: bool) -> list[str]:
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = size
    scene.render.resolution_y = int(size * 1.25)
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.view_settings.view_transform = "Standard"
    shading = scene.display.shading
    shading.light = "STUDIO"
    shading.color_type = "MATERIAL"
    shading.show_backface_culling = True
    shading.show_cavity = False
    shading.show_shadows = False
    world = bpy.data.worlds.get("check") or bpy.data.worlds.new("check")
    world.color = (0.2, 0.2, 0.21)
    scene.world = world
    clay = bpy.data.materials.get("clay") or bpy.data.materials.new("clay")
    clay.diffuse_color = (0.72, 0.70, 0.67, 1.0)
    dark = bpy.data.materials.get("edges") or bpy.data.materials.new("edges")
    dark.diffuse_color = (0.08, 0.08, 0.1, 1.0)
    shown = []
    for obj in objects:
        copy = obj.copy()
        copy.data = obj.data.copy()
        copy.parent = None
        copy.matrix_world = obj.matrix_world
        copy.data.materials.clear()
        copy.data.materials.append(clay)
        scene.collection.objects.link(copy)
        shown.append(copy)
        if wire:
            edges = obj.copy()
            edges.data = obj.data.copy()
            edges.parent = None
            edges.matrix_world = obj.matrix_world
            edges.data.materials.clear()
            edges.data.materials.append(dark)
            mod = edges.modifiers.new("edges", "WIREFRAME")
            mod.thickness = 0.0007
            mod.use_relative_offset = False
            mod.use_even_offset = False
            mod.offset = 1.0
            scene.collection.objects.link(edges)
            shown.append(edges)
    hidden = []
    for obj in scene.objects:
        if obj.type in ("MESH", "EMPTY") and obj not in shown:
            if not obj.hide_render:
                hidden.append(obj)
                obj.hide_render = True
    cam_data = bpy.data.cameras.new(f"{stem}-camera")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = 1.95
    cam = bpy.data.objects.new(f"{stem}-camera", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    target = Vector((0.0, 0.0, 0.80))
    written = []
    for view, angle in VIEWS.items():
        bearing = math.radians(90 + angle)
        cam.location = target + Vector((math.cos(bearing), math.sin(bearing), 0.0)) * 4.0
        cam.rotation_euler = (target - cam.location).to_track_quat("-Z", "Y").to_euler()
        bpy.context.view_layer.update()
        png = out / f"{stem}-{view}.png"
        scene.render.filepath = str(png)
        bpy.ops.render.render(write_still=True)
        written.append(png.name)
    for obj in shown:
        bpy.data.objects.remove(obj)
    bpy.data.objects.remove(cam)
    for obj in hidden:
        obj.hide_render = False
    return written


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--original", required=True)
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--levels", type=int, default=2)
    parser.add_argument("--texture", default="p_bastilabb01")
    parser.add_argument("--size", type=int, default=900)
    parser.add_argument("--rebuild", default="backflaps", help="skin meshes to rebuild from the sculpt like the dangly flaps, comma separated")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    kb_common.enable_kotorblender()
    kb_common.empty_scene()
    bpy.ops.kb.mdlimport(filepath=str(Path(args.original).resolve()))
    objects = drawn_meshes(args.texture)
    report: dict = {"original": str(Path(args.original).resolve()), "sculpt": str(Path(args.sculpt).resolve()), "levels": args.levels, "meshes": {}}
    before = {o.name: {"vertices": len(o.data.vertices), "faces": len(o.data.polygons)} for o in objects}
    tree, info = load_target(Path(args.sculpt))
    report["target_faces"] = info["faces_used"]
    print(f"[game_mesh] target: {info['faces_used']:,} of {info['faces_total']:,} sculpt faces, {time.time() - started:.1f} s")

    rebuild = set(args.rebuild.split(",")) if args.rebuild else set()
    flaps = [o for o in objects if o.kb.meshtype == "DANGLYMESH" or o.name in rebuild]
    wrapped = [o for o in objects if o not in flaps]
    snaps = {o.name: snapshot(o) for o in flaps}
    # Flaps: rebuild each one from the sculpt's thin sheets.
    sculpt_faces(info)
    thick, sheets = thin_sheets(tree, info)
    print(f"[game_mesh] {int(np.isfinite(thick).sum()):,} thin faces in {len(sheets)} sheets of at least {FLAP_LEAST_AREA * 1e4:.0f} cm2")
    owners: dict[str, list[np.ndarray]] = {o.name: [] for o in flaps}
    report["sheets"] = []
    for faces in sheets:
        sample = info["centre"][faces[:: max(1, len(faces) // 300)]]
        best, best_d = None, FLAP_NEAR
        for obj in flaps:
            d = float(np.median([snaps[obj.name]["tree"].find_nearest(Vector(p))[3] for p in sample]))
            if d < best_d:
                best, best_d = obj.name, d
        centre = (info["centre"][faces] * info["area"][faces, None]).sum(0) / info["area"][faces].sum()
        report["sheets"].append({
            "centre_m": [round(float(x), 3) for x in centre],
            "area_cm2_both_sides": round(float(info["area"][faces].sum()) * 1e4, 1),
            "thickness_median_mm": round(float(np.median(thick[faces])) * 1000, 2),
            "mesh": best,
            "distance_cm": round(best_d * 100, 2) if best else None,
        })
        if best:
            owners[best].append(faces)
    # The body wraps onto the sculpt without the flap sheets, so that a hip
    # vertex lands on the trousers and not on the outside of a flap.
    flap_faces = np.zeros(len(info["tris"]), dtype=bool)
    for sheets_of in owners.values():
        for faces in sheets_of:
            flap_faces[faces] = True
    body_target = BVHTree.FromPolygons(info["verts"].tolist(), info["tris"][~flap_faces].tolist(), all_triangles=True)
    report["faces_left_out_of_body_target"] = int(flap_faces.sum())

    report["hand_sources"] = [h.name for h in (hand_source(o) for o in wrapped) if h is not None]
    for obj in wrapped:
        subdivide(obj, args.levels)
    layout = Layout(wrapped)
    report["welded_vertices"] = layout.welded
    print(f"[game_mesh] {len(layout.raw):,} vertices in {len(wrapped)} wrapped meshes, {layout.welded} welded across seams")

    # The wrap weight of each node: 1 moves fully onto the sculpt, 0 stays.
    weight_raw = np.ones(len(layout.raw))
    for obj, (a, b) in zip(wrapped, layout.ranges):
        hand = [g.index for g in obj.vertex_groups if hand_bone(g.name)]
        if not hand:
            continue
        for v in obj.data.vertices:
            share = sum(g.weight for g in v.groups if g.group in hand)
            weight_raw[a + v.index] = float(np.clip((HAND_FIXED - share) / (HAND_FIXED - HAND_FREE), 0.0, 1.0))
    weight = np.ones(layout.count)
    np.minimum.at(weight, layout.node, weight_raw)

    nodes = layout.node_positions()
    start_nodes = nodes.copy()
    normals = layout.vertex_normals(nodes, layout.node_corners, layout.count)
    start_faces = layout.face_normals(nodes, layout.node_corners)
    moving = weight > 0
    edges, uses = layout.edges()
    ring = neighbour_lists(edges, layout.count)
    hit, status = project(body_target, nodes, normals, moving, RAY_REACH, NEAREST_REACH, ring)
    nodes = nodes + (hit - nodes) * weight[:, None]
    first_status = status.copy()
    # Smooth the overhangs. Where two neighbours landed more than STEP apart
    # along their normals, the sculpt has an overhang, such as the lower edge
    # of a hip panel. The edge loops of the game mesh cross such an edge at an
    # angle, so the step looks torn. Around each step, out to STEP_RINGS
    # rings, the distance moved along the normal is averaged with the
    # neighbours, which turns the step into a short slope. These vertices
    # then stay where they are while the rest is evened out.
    offset = np.sum((nodes - start_nodes) * normals, axis=1)
    jump = np.abs(offset[edges[:, 0]] - offset[edges[:, 1]]) > STEP
    zone = np.zeros(layout.count, dtype=bool)
    zone[edges[jump].ravel()] = True
    for _ in range(STEP_RINGS):
        zone[edges[zone[edges[:, 0]] | zone[edges[:, 1]]].ravel()] = True
    zone &= weight > 0
    lifted = offset.copy()
    for _ in range(STEP_ROUNDS):
        total = np.zeros(layout.count)
        hits = np.zeros(layout.count)
        np.add.at(total, edges[:, 0], offset[edges[:, 1]])
        np.add.at(hits, edges[:, 0], 1)
        np.add.at(total, edges[:, 1], offset[edges[:, 0]])
        np.add.at(hits, edges[:, 1], 1)
        offset = np.where(zone, np.maximum(lifted, total / np.maximum(hits, 1)), offset)
    nodes[zone] = start_nodes[zone] + normals[zone] * offset[zone, None]
    report["step_edges"] = int(jump.sum())
    report["step_zone_vertices"] = int(zone.sum())
    settle = weight.copy()
    settle[zone] = 0.0
    moving &= ~zone
    for round_no in range(RELAX_ROUNDS):
        nodes, normals = relax(layout, nodes, edges, uses, settle)
        normals = layout.vertex_normals(nodes, layout.node_corners, layout.count)
        hit, status = project(body_target, nodes, normals, moving & (first_status != 3), RELAX_REACH, RELAX_REACH)
        nodes = nodes + (hit - nodes) * settle[:, None]
        print(f"[game_mesh] relax round {round_no + 1}: {int((status == 3).sum())} misses")
    end_faces = layout.face_normals(nodes, layout.node_corners)
    turned = np.sum(start_faces * end_faces, axis=1) < 0
    layout.write(nodes)

    moved = np.linalg.norm(nodes - start_nodes, axis=1)
    sizes = np.diff(np.append(layout.starts, len(layout.corners)))
    face_owner = layout.owner[layout.corners[layout.starts]]
    for k, obj in enumerate(wrapped):
        a, b = layout.ranges[k]
        mine = np.unique(layout.node[a:b])
        tris = int(np.sum(sizes[face_owner == k] - 2))
        entry = {
            "kind": obj.kb.meshtype,
            "method": "wrap",
            "original_vertices": before[obj.name]["vertices"],
            "original_faces": before[obj.name]["faces"],
            "vertices": len(obj.data.vertices),
            "triangles": tris,
            "bones": len(obj.vertex_groups) if obj.kb.meshtype == "SKIN" else 0,
            "kept_shape_vertices": int(np.sum(weight[mine] == 0)),
            "first_cast": {
                "ray": int(np.sum(first_status[mine] == 1)),
                "nearest": int(np.sum(first_status[mine] == 2)),
                "miss": int(np.sum(first_status[mine] == 3)),
            },
            "moved_median_mm": round(float(np.median(moved[mine])) * 1000, 2),
            "moved_p90_mm": round(float(np.percentile(moved[mine], 90)) * 1000, 2),
            "faces_turned_over": int(np.sum(turned[face_owner == k])),
        }
        if obj.kb.meshtype == "SKIN":
            entry.update(limit_links(obj))
        report["meshes"][obj.name] = entry
        print(f"[game_mesh] {obj.name}: {entry}")

    body_verts, body_polys = [], []
    for obj in wrapped:
        co, polys = object_world(obj)
        base = sum(len(v) for v in body_verts)
        body_verts.append(co)
        body_polys += [[base + i for i in poly] for poly in polys]
    body = BVHTree.FromPolygons(np.concatenate(body_verts).tolist(), body_polys)
    # The sculpt faces of each flap, by their centres, so that step A4 can
    # bake each flap from its own faces only.
    np.savez_compressed(out / f"{args.name}-flap-faces.npz", **{
        name: np.concatenate([info["centre"][f] for f in sheets_of]) for name, sheets_of in owners.items() if sheets_of
    })
    for obj in flaps:
        if not owners[obj.name]:
            print(f"[game_mesh] {obj.name}: no sculpt sheet found, it keeps the original shape")
            report["meshes"][obj.name] = {"kind": obj.kb.meshtype, "method": "original"}
            continue
        entry = {"kind": obj.kb.meshtype, "method": "rebuilt from the sculpt", "original_vertices": before[obj.name]["vertices"], "original_faces": before[obj.name]["faces"]}
        entry.update(rebuild_flap(obj, snaps[obj.name], owners[obj.name], info, tree, body))
        if obj.kb.meshtype == "SKIN":
            entry["bones"] = len(obj.vertex_groups)
            entry.update(limit_links(obj))
        report["meshes"][obj.name] = entry
        print(f"[game_mesh] {obj.name}: {entry}")

    report["triangles_total"] = sum(m.get("triangles", 0) for m in report["meshes"].values())
    report["coverage"] = coverage(info, objects)
    print(f"[game_mesh] coverage: {json.dumps({k: v for k, v in report['coverage'].items() if k != 'far_cells'})}")
    for cell in report["coverage"]["far_cells"]:
        print(f"[game_mesh]   far cell {cell}")

    blend = out / f"{args.name}-game-mesh.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    report["blend"] = str(blend)
    report["renders"] = render_views(objects, out, f"{args.name}-game-mesh", args.size, wire=True)
    report["seconds"] = round(time.time() - started, 1)
    (out / f"{args.name}-game-mesh.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[game_mesh] done in {report['seconds']} s, {report['triangles_total']:,} triangles")


if __name__ == "__main__":
    main()
