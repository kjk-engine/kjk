"""Step 2.3, part 5: repair the back of the collar where the hair tails hung.

Meshy made the hair's two tails and the yoke below the collar one surface. The
head cut in sculpt_parts.py removes most of each tail, but it used to leave
the underside of each tail tube, which faces the body, and the tail tips.
These were thin open shells lying on the yoke, and the camera saw their dark
insides through their open tops. sculpt_parts.py calls the two functions here
on the whole welded mesh, after it has decided which faces to cut and before
it splits the mesh into parts.

`remove_tail_remnants` finds the rest of each tail.
1. The neck's axis is found by fitting a circle to the collar between 1.44 m
   and 1.50 m.
2. The search zone is the back of the yoke. A face is in the zone when its
   centre is between 1.36 m and 5 mm below the collar top, at least 2 cm
   behind the neck's axis, within 12 cm of the middle, and more than 7.4 cm
   from the neck's axis. The last rule keeps the inside of the collar out of
   the zone.
3. The seeds are the faces already cut as hair tail (cut code 4), and the
   faces in the zone that were cut as head (cut code 1) and labelled hair.
4. The tail grows from the seeds through kept faces in the zone whose normal
   points toward the body, which means a normal with a forward (+Y) part
   larger than 0.1. The outer surface of the yoke faces backward, so the
   growth stops at it. The grown faces get cut code 4.
5. The tail tips hang free once the rest of the tail is cut, and a few small
   spikes stand on the collar's top rim. Among the kept faces around the neck,
   every connected piece other than the biggest one is cut if it has fewer
   than 3,000 faces. These faces get cut code 5.

`smooth_collar_rim` removes the shards that stand up from the collar's top
rim, where the head was cut off. The rim is the cut edge above 1.46 m and
within 11 cm of the neck's axis. The rim is about 4 cm lower at the front of
the neck than at the back, so the band is measured from the rim itself: it
holds the kept faces within 16 rings of faces of the rim, which is about
2.2 cm. The smoothing eats the cut edge back by 7 rings of faces in that band,
then grows the eaten faces back by 7 rings where they touch a kept face. A
shard less than about 2 cm wide is eaten away completely and cannot grow back,
while the rest of the rim returns to where it was. The shard faces get cut
code 7.

`fill_slits` closes the holes that the tails leave in the yoke. Where a tail
joined the yoke, the cut leaves a narrow slit through the surface, one on each
side of the neck.
1. The rim of each slit is ragged. Kept faces with two or more open edges are
   cut. Each hole is then widened by two rings of faces, which is about 3 mm,
   so that its rim lies on clean surface past the small knots that Meshy left
   where the tail joined. Faces with two or more open edges are cut again, up
   to 4 times, and so are the kept faces around any vertex where a rim touches
   itself. All these faces get cut code 6.
2. Each rim is then a simple closed loop. The loop is laid flat on the plane
   that fits it best, and Blender's constrained Delaunay triangulation fills
   the outline with new points about 1.2 mm apart. The new triangles use the
   rim's own vertices, so the patch joins the mesh without a gap.
3. The new points are smoothed 1,500 times while the rim stays fixed. The
   patch then bends with the rim, so it follows the curve of the yoke instead
   of lying flat. Then the rim and one ring of old vertices around it are
   relaxed 10 times with Taubin's smoothing, which evens out the jagged edge
   of the hole without shrinking the surface.
4. The patch faces turn the same way as the kept faces beside them.
5. Each new face takes the label of the nearest kept face, and gets cut code
   0. Meshy's colours around the rim are a mix of leather and the tail's
   browns, so no part of Meshy's texture fits the patch. Each patch instead
   gets its own area of the texture, in the islands of the head, the hair and
   the hands, which no kept face uses any more. Its flat layout from step 2
   becomes its texture coordinates, at 2 texels per millimetre on a 4,096
   texel texture. Meshy's texture has about 2.2 texels per millimetre around
   the collar, so the patch is about as sharp as the leather beside it.
   sculpt_texture.py paints that area.

The fill works on the whole mesh, because a slit's rim can touch both the
leather and the soft cloth.

Run alone, the script repairs the whole mesh of an existing parts blend and
renders the back of the neck in Workbench, in grey and in colour, from 135,
180 and 225 degrees. It does not save the blend. This is a quick check while
the rules are being tuned:
    python run_blender.py sculpt_collar.py -- --parts body-75-1-parts.blend --out <folder> --name body-75-1
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402
from mathutils.geometry import delaunay_2d_cdt  # noqa: E402

import kb_common  # noqa: E402
import sculpt_views  # noqa: E402

HAIR = 1
TAIL, LOOSE, RIM, SHARD = 4, 5, 6, 7

# The neck's axis comes from the collar in this height band.
AXIS_BAND = (1.44, 1.50)
# The zone where tail remnants are searched for.
ZONE_LOW = 1.36
ZONE_BELOW_TOP = 0.005
ZONE_BEHIND = 0.02
ZONE_HALF_WIDTH = 0.12
ZONE_MIN_RADIUS = 0.074
TOWARD_BODY = 0.1
# The area searched for loose pieces, and the size below which a piece is cut.
LOOSE_HALF_WIDTH = 0.20
LOOSE_LOW = 1.25
LOOSE_FRONT = 0.12
LOOSE_MAX_FACES = 3000
# The collar's top rim is the cut edge above this height and within this
# distance of the neck's axis. The smoothing works in a band of faces this
# many rings deep below the rim, and eats back and grows again this many rings.
SHARD_RIM_LOW = 1.46
SHARD_RADIUS = 0.11
SHARD_BAND_RINGS = 16
SHARD_ROUNDS = 7
# The area where slit rims are searched for and filled.
SLIT_LOW = 1.30
SLIT_BELOW_TOP = 0.02
SLIT_HALF_WIDTH = 0.15
STRIP_ROUNDS = 4
WIDEN_ROUNDS = 2
BAND_ROUNDS = 10
PINCH_ROUNDS = 8
MAX_RIM = 0.40
STEP = 0.0012
SMOOTH_ROUNDS = 1500
# Each patch gets its own area of the texture, in the islands of the head,
# the hair and the hands, which no kept face uses any more. The texture
# coordinates are laid out on a grid of 1,024 cells across, at 2 texels per
# millimetre, close to the 2.2 texels per millimetre of Meshy's texture
# around the collar.
UV_CELLS = 1024
UV_PER_M = 2000.0 / 4096.0
UV_MARGIN_CELLS = 3


def face_arrays(mesh: bpy.types.Mesh) -> dict:
    """Face centres, face normals and the face of each corner, as arrays."""
    count = len(mesh.polygons)
    centres = np.empty(count * 3)
    mesh.polygons.foreach_get("center", centres)
    normals = np.empty(count * 3)
    mesh.polygons.foreach_get("normal", normals)
    sizes = np.empty(count, dtype=np.int64)
    mesh.polygons.foreach_get("loop_total", sizes)
    corner_edge = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("edge_index", corner_edge)
    corner_vert = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", corner_vert)
    edge_verts = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edge_verts)
    vertices = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", vertices)
    return {
        "vertices": vertices.reshape(-1, 3),
        "centres": centres.reshape(-1, 3),
        "normals": normals.reshape(-1, 3),
        "face_of_corner": np.repeat(np.arange(count), sizes),
        "corner_edge": corner_edge,
        "corner_vert": corner_vert,
        "edge_verts": edge_verts.reshape(-1, 2),
        "vertex_count": len(mesh.vertices),
    }


def face_pairs(arrays: dict) -> np.ndarray:
    """Pairs of faces that share an edge."""
    order = np.argsort(arrays["corner_edge"], kind="stable")
    edge = arrays["corner_edge"][order]
    face = arrays["face_of_corner"][order]
    same = edge[1:] == edge[:-1]
    return np.stack([face[:-1][same], face[1:][same]], axis=1)


def neck_axis(centres: np.ndarray, label: np.ndarray, cut: np.ndarray, leather: int) -> tuple[float, float, float]:
    """The neck's axis, from a circle fitted to the kept collar between 1.44 m and 1.50 m."""
    band = (label == leather) & (cut == 0) & (centres[:, 2] > AXIS_BAND[0]) & (centres[:, 2] < AXIS_BAND[1])
    band &= np.hypot(centres[:, 0], centres[:, 1] + 0.03) < 0.12
    xy = centres[band][:, :2]
    a = np.column_stack([xy[:, 0], xy[:, 1], np.ones(len(xy))])
    c = np.linalg.lstsq(a, -(xy ** 2).sum(1), rcond=None)[0]
    cx, cy = -c[0] / 2, -c[1] / 2
    return float(cx), float(cy), float(math.sqrt(cx * cx + cy * cy - c[2]))


def grow(seeds: np.ndarray, allowed: np.ndarray, pairs: np.ndarray) -> np.ndarray:
    """The faces reached from the seeds through allowed faces that share an edge."""
    reached = seeds.copy()
    useful = pairs[(reached[pairs[:, 0]] | allowed[pairs[:, 0]]) & (reached[pairs[:, 1]] | allowed[pairs[:, 1]])]
    a, b = useful[:, 0], useful[:, 1]
    while True:
        add = np.zeros_like(reached)
        add[b[reached[a] & allowed[b] & ~reached[b]]] = True
        add[a[reached[b] & allowed[a] & ~reached[a]]] = True
        if not add.any():
            return reached
        reached |= add


def pieces(member: np.ndarray, pairs: np.ndarray) -> np.ndarray:
    """A piece number for each member face, with faces that share an edge in the same piece. Others get -1."""
    piece = np.where(member, np.arange(len(member)), -1)
    links = pairs[member[pairs[:, 0]] & member[pairs[:, 1]]]
    a, b = links[:, 0], links[:, 1]
    while True:
        low = np.minimum(piece[a], piece[b])
        before = piece.copy()
        np.minimum.at(piece, a, low)
        np.minimum.at(piece, b, low)
        # Point each face at its piece's current root, which speeds this up a lot.
        inside = piece >= 0
        piece[inside] = piece[piece[inside]]
        if np.array_equal(piece, before):
            return piece


def remove_tail_remnants(arrays: dict, pairs: np.ndarray, label: np.ndarray, cut: np.ndarray,
                         axis: tuple[float, float], collar_top: float) -> dict:
    """Cut the rest of the hair tails (cut code 4) and the loose pieces around the neck (cut code 5)."""
    centres, normals = arrays["centres"], arrays["normals"]
    cx, cy = axis
    radius = np.hypot(centres[:, 0] - cx, centres[:, 1] - cy)
    zone = (centres[:, 2] > ZONE_LOW) & (centres[:, 2] < collar_top - ZONE_BELOW_TOP)
    zone &= (centres[:, 1] < cy - ZONE_BEHIND) & (np.abs(centres[:, 0]) < ZONE_HALF_WIDTH) & (radius > ZONE_MIN_RADIUS)
    seeds = (cut == TAIL) | ((cut == 1) & (label == HAIR) & zone)
    allowed = (cut == 0) & zone & (normals[:, 1] > TOWARD_BODY)
    tail = grow(seeds, allowed, pairs) & (cut == 0)
    cut[tail] = TAIL

    near = (cut == 0) & (np.abs(centres[:, 0]) < LOOSE_HALF_WIDTH) & (centres[:, 2] > LOOSE_LOW) & (centres[:, 1] < LOOSE_FRONT)
    piece = pieces(near, pairs)
    ids, counts = np.unique(piece[near], return_counts=True)
    biggest = ids[counts.argmax()]
    small = ids[(counts < LOOSE_MAX_FACES) & (ids != biggest)]
    loose = near & np.isin(piece, small)
    cut[loose] = LOOSE
    return {
        "zone_faces": int(zone.sum()),
        "seed_faces": int(seeds.sum()),
        "grown_tail_faces": int(tail.sum()),
        "pieces_near_neck": int(len(ids)),
        "loose_pieces_cut": int(len(small)),
        "loose_faces_cut": int(loose.sum()),
    }


def smooth_collar_rim(arrays: dict, cut: np.ndarray, axis: tuple[float, float]) -> dict:
    """Remove the shards that stand up from the collar's cut top rim (cut code 7).

    This is a morphological opening on the kept surface. The band holds the
    kept faces within 16 rings of the rim. In the band, the faces that touch
    the cut edge are removed 7 times. Then the faces removed this way grow
    back 7 times, each time where they touch a kept face. A shard narrower
    than about 7 rings on each side is eaten away completely and has nothing
    to grow back from, while the rest of the rim returns to where it was.
    """
    cx, cy = axis
    centres = arrays["centres"]
    vertices = arrays["vertices"]
    face_of_corner = arrays["face_of_corner"]
    corners = arrays["corner_vert"]
    near = np.hypot(centres[:, 0] - cx, centres[:, 1] - cy) < SHARD_RADIUS
    kept = cut == 0

    def open_vertices(member: np.ndarray) -> np.ndarray:
        count = np.bincount(arrays["corner_edge"][member[face_of_corner]], minlength=len(arrays["edge_verts"]))
        mask = np.zeros(arrays["vertex_count"], dtype=bool)
        mask[arrays["edge_verts"][count == 1].ravel()] = True
        return mask

    def touching(chosen: np.ndarray) -> np.ndarray:
        hit = np.zeros(len(centres), dtype=bool)
        hit[face_of_corner[chosen[corners]]] = True
        return hit

    def vertices_of(member: np.ndarray) -> np.ndarray:
        mask = np.zeros(arrays["vertex_count"], dtype=bool)
        mask[corners[member[face_of_corner]]] = True
        return mask

    rim = open_vertices(kept) & (vertices[:, 2] > SHARD_RIM_LOW)
    rim &= np.hypot(vertices[:, 0] - cx, vertices[:, 1] - cy) < SHARD_RADIUS
    band = touching(rim) & kept & near
    for _ in range(SHARD_BAND_RINGS):
        band |= touching(vertices_of(band)) & kept & near
    now = kept.copy()
    for _ in range(SHARD_ROUNDS):
        now &= ~(touching(open_vertices(now)) & band)
    eaten = kept & ~now
    for _ in range(SHARD_ROUNDS):
        now |= eaten & touching(vertices_of(now))
    shards = kept & ~now
    cut[shards] = SHARD
    return {"rim_vertices": int(rim.sum()), "band_faces": int(band.sum()), "eaten_faces": int(eaten.sum()),
            "shard_faces_cut": int(shards.sum())}


def _kept_count(edge: bmesh.types.BMEdge, cut: list[int]) -> int:
    return sum(1 for f in edge.link_faces if cut[f.index] == 0)


def _rim_graph(edges: list[bmesh.types.BMEdge], cut: list[int]) -> dict:
    """The open edges of the kept surface, as a graph from vertex to vertices."""
    graph: dict = {}
    for e in edges:
        if _kept_count(e, cut) == 1:
            a, b = e.verts
            graph.setdefault(a, []).append(b)
            graph.setdefault(b, []).append(a)
    return graph


def _loops(graph: dict) -> tuple[list[list[bmesh.types.BMVert]], int]:
    """The closed rims of the graph, each as an ordered list of vertices, and the number of open chains."""
    loops, chains, seen = [], 0, set()
    for start in graph:
        if start in seen:
            continue
        ring, prev, cur = [start], None, start
        seen.add(start)
        closed = False
        while True:
            nxt = [n for n in graph[cur] if n is not prev]
            if not nxt:
                break
            if nxt[0] is start:
                closed = True
                break
            if nxt[0] in seen:
                break
            prev, cur = cur, nxt[0]
            seen.add(cur)
            ring.append(cur)
        if closed and len(ring) >= 3:
            loops.append(ring)
        else:
            chains += 1
    return loops, chains


def _inside(points: np.ndarray, polygon: np.ndarray) -> np.ndarray:
    """Even-odd test of 2D points against a closed polygon."""
    x, y = points[:, 0:1], points[:, 1:2]
    ax, ay = polygon[:, 0], polygon[:, 1]
    bx, by = np.roll(ax, -1), np.roll(ay, -1)
    crosses = (ay > y) != (by > y)
    with np.errstate(divide="ignore", invalid="ignore"):
        at = ax + (y - ay) * (bx - ax) / (by - ay)
    return ((crosses & (x < at)).sum(1) % 2) == 1


def _segment_distance(points: np.ndarray, polygon: np.ndarray) -> np.ndarray:
    """The distance of each 2D point to the nearest side of a closed polygon."""
    a = polygon
    b = np.roll(polygon, -1, axis=0)
    ab = b - a
    t = ((points[:, None, :] - a[None]) * ab[None]).sum(-1) / np.maximum((ab * ab).sum(-1), 1e-18)[None]
    t = np.clip(t, 0.0, 1.0)
    nearest = a[None] + t[..., None] * ab[None]
    return np.linalg.norm(points[:, None, :] - nearest, axis=-1).min(1)


def _fill_loop(bm: bmesh.types.BMesh, ring: list[bmesh.types.BMVert]) -> tuple[list[bmesh.types.BMFace], dict, dict]:
    """Fill one closed rim with new triangles about STEP apart.

    It returns the new faces, a report, and the flat position of each vertex
    of the patch, in metres, which later becomes its texture coordinates.
    """
    rim = np.array([tuple(v.co) for v in ring])
    centre = rim.mean(0)
    _u, _s, vt = np.linalg.svd(rim - centre, full_matrices=False)
    flat = (rim - centre) @ vt[:2].T
    low, high = flat.min(0), flat.max(0)
    gx, gy = np.meshgrid(np.arange(low[0], high[0], STEP), np.arange(low[1], high[1], STEP))
    grid = np.column_stack([gx.ravel(), gy.ravel()])
    grid = grid[_inside(grid, flat)]
    if len(grid):
        grid = grid[_segment_distance(grid, flat) > 0.6 * STEP]
    points = [Vector((float(p[0]), float(p[1]))) for p in np.concatenate([flat, grid])]
    result = delaunay_2d_cdt(points, [], [list(range(len(ring)))], 1, 1e-9)
    out_verts, out_faces, origins = result[0], result[2], result[3]

    made_verts: dict[int, bmesh.types.BMVert] = {}
    flat_of: dict = {}
    crossings = 0
    for i, sources in enumerate(origins):
        rim_sources = [s for s in sources if s < len(ring)]
        if rim_sources:
            made_verts[i] = ring[rim_sources[0]]
        else:
            if not sources:
                crossings += 1
            p = Vector(centre) + Vector(vt[0]) * out_verts[i].x + Vector(vt[1]) * out_verts[i].y
            made_verts[i] = bm.verts.new(p)
        flat_of[made_verts[i]] = (out_verts[i].x, out_verts[i].y)
    faces = []
    for face in out_faces:
        vs = [made_verts[i] for i in face]
        if len(set(vs)) < 3:
            continue
        try:
            faces.append(bm.faces.new(vs))
        except ValueError:
            continue
    rim_set = set(ring)
    inner = sorted({v for f in faces for v in f.verts if v not in rim_set}, key=lambda v: v.index)
    normal = Vector(vt[2])
    if normal.dot(Vector(centre) - Vector((0.0, -0.02, 1.40))) < 0:
        normal = -normal
    return faces, {"centre": [round(float(c), 4) for c in centre], "normal": [round(float(c), 3) for c in normal],
                   "rim_vertices": len(ring), "new_vertices": len(inner), "new_faces": len(faces),
                   "outline_crossings": crossings, "width_mm": round(float((high - low).min()) * 1000, 1),
                   "length_mm": round(float((high - low).max()) * 1000, 1)}, flat_of


def _smooth(faces: list[bmesh.types.BMFace], ring: list[bmesh.types.BMVert]) -> None:
    """Move each new vertex to the average of its neighbours, many times, with the rim fixed."""
    rim_set = set(ring)
    verts = sorted({v for f in faces for v in f.verts}, key=lambda v: v.index)
    index = {v: i for i, v in enumerate(verts)}
    pairs = set()
    for f in faces:
        vs = list(f.verts)
        for k in range(len(vs)):
            a, b = index[vs[k]], index[vs[(k + 1) % len(vs)]]
            pairs.add((min(a, b), max(a, b)))
    pairs_a = np.array(sorted(pairs))
    co = np.array([tuple(v.co) for v in verts])
    free = np.array([v not in rim_set for v in verts])
    degree = np.bincount(pairs_a.ravel(), minlength=len(verts)).astype(np.float64)[:, None]
    for _ in range(SMOOTH_ROUNDS):
        total = np.zeros_like(co)
        np.add.at(total, pairs_a[:, 0], co[pairs_a[:, 1]])
        np.add.at(total, pairs_a[:, 1], co[pairs_a[:, 0]])
        co[free] = (total / np.maximum(degree, 1.0))[free]
    for v, p in zip(verts, co):
        if v not in rim_set:
            v.co = Vector(p)


def _relax_band(patch: set, rim_verts: set, cut: list[int]) -> int:
    """Relax the rim and one ring of old vertices around it, with Taubin's smoothing, which does not shrink the surface.

    Only edges of kept faces and patch faces count as links, so the cut faces
    that still overlap the patch do not pull on it.
    """
    def kept(f: bmesh.types.BMFace) -> bool:
        return f in patch or (f.index >= 0 and f.index < len(cut) and cut[f.index] == 0)

    patch_verts = {v for f in patch for v in f.verts}
    free = set(patch_verts)
    for v in rim_verts:
        for e in v.link_edges:
            if any(kept(f) for f in e.link_faces):
                free.add(e.other_vert(v))
    links = set()
    for v in free:
        for e in v.link_edges:
            if any(kept(f) for f in e.link_faces):
                links.add(e)
    verts = sorted({v for e in links for v in e.verts}, key=lambda v: v.index)
    index = {v: i for i, v in enumerate(verts)}
    pairs = np.array([(index[e.verts[0]], index[e.verts[1]]) for e in links])
    co = np.array([tuple(v.co) for v in verts])
    move = np.array([v in free for v in verts])
    degree = np.bincount(pairs.ravel(), minlength=len(verts)).astype(np.float64)[:, None]
    for _ in range(BAND_ROUNDS):
        for step in (0.5, -0.53):
            total = np.zeros_like(co)
            np.add.at(total, pairs[:, 0], co[pairs[:, 1]])
            np.add.at(total, pairs[:, 1], co[pairs[:, 0]])
            change = total / np.maximum(degree, 1.0) - co
            co[move] += step * change[move]
    for v, p in zip(verts, co):
        if v in free:
            v.co = Vector(p)
    return int(move.sum())


def _orient(faces: list[bmesh.types.BMFace], cut: list[int]) -> tuple[int, int]:
    """Turn the whole patch over when most of its rim edges run against the kept faces beside them.

    Two faces that face the same way run along a shared edge in opposite
    directions. The triangulation gives the patch one consistent direction,
    so the patch is either right everywhere or wrong everywhere.
    """
    agree = disagree = 0
    new = set(faces)
    for f in faces:
        for loop in f.loops:
            for other in loop.edge.link_loops:
                if other.face in new or other.face.index < 0 or cut[other.face.index] != 0:
                    continue
                if other.vert is not loop.vert:
                    agree += 1
                else:
                    disagree += 1
    if disagree > agree:
        for f in faces:
            f.normal_flip()
    return agree, disagree


def _used_cells(mesh: bpy.types.Mesh, cut: list[int]) -> np.ndarray:
    """The cells of the texture grid that a kept face uses, with a margin around them."""
    uv = np.empty(len(mesh.loops) * 2)
    mesh.uv_layers.active.data.foreach_get("uv", uv)
    uv = uv.reshape(-1, 2)
    sizes = np.empty(len(mesh.polygons), dtype=np.int64)
    mesh.polygons.foreach_get("loop_total", sizes)
    face_of_corner = np.repeat(np.arange(len(sizes)), sizes)
    kept = np.asarray(cut[: len(sizes)]) == 0
    points = uv[kept[face_of_corner]]
    # Each face covers only a few texels, so its corners and its centre mark it well enough.
    starts = np.concatenate([[0], np.cumsum(sizes)[:-1]])
    centres = np.add.reduceat(uv, starts) / sizes[:, None]
    points = np.concatenate([points, centres[kept]])
    cells = np.clip((points * UV_CELLS).astype(np.int64), 0, UV_CELLS - 1)
    used = np.zeros((UV_CELLS, UV_CELLS), dtype=bool)
    used[cells[:, 1], cells[:, 0]] = True
    for _ in range(UV_MARGIN_CELLS):
        grown = used.copy()
        grown[1:] |= used[:-1]
        grown[:-1] |= used[1:]
        grown[:, 1:] |= used[:, :-1]
        grown[:, :-1] |= used[:, 1:]
        used = grown
    return used


def _free_area(used: np.ndarray, width: int, height: int) -> tuple[int, int] | None:
    """The first place on the grid where a rectangle of the given size touches no used cell."""
    total = np.zeros((UV_CELLS + 1, UV_CELLS + 1), dtype=np.int64)
    total[1:, 1:] = used.astype(np.int64).cumsum(0).cumsum(1)
    sums = total[height:, width:] - total[:-height, width:] - total[height:, :-width] + total[:-height, :-width]
    free = np.argwhere(sums == 0)
    if not len(free):
        return None
    row, col = free[0]
    return int(col), int(row)


def fill_slits(mesh: bpy.types.Mesh, label: np.ndarray, cut: np.ndarray, axis: tuple[float, float],
               collar_top: float) -> tuple[np.ndarray, np.ndarray, np.ndarray, dict]:
    """Strip the ragged rims of the slits in the yoke and fill each slit.

    It returns the longer label and cut arrays, and an array with the number
    of the patch (1, 2, ...) that each face belongs to, 0 for the old faces.
    """
    cut_l = cut.astype(np.int64).tolist()
    label_l = label.astype(np.int64).tolist()
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.verts.ensure_lookup_table()
    bm.edges.ensure_lookup_table()
    bm.faces.ensure_lookup_table()
    count = len(mesh.vertices)
    co = np.empty(count * 3)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    _cx, cy = axis
    in_area = (co[:, 2] > SLIT_LOW) & (co[:, 2] < collar_top - SLIT_BELOW_TOP) & (co[:, 1] < cy) & (np.abs(co[:, 0]) < SLIT_HALF_WIDTH)
    edge_verts = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edge_verts)
    edge_verts = edge_verts.reshape(-1, 2)
    area_edges = [bm.edges[i] for i in np.nonzero(in_area[edge_verts[:, 0]] & in_area[edge_verts[:, 1]])[0]]
    area_faces = {f for e in area_edges for f in e.link_faces}
    report: dict = {"stripped_faces": 0, "pinch_faces": 0}

    def strip() -> None:
        for _ in range(STRIP_ROUNDS):
            rim_edges = {e for e in area_edges if _kept_count(e, cut_l) == 1}
            spikes = [f for f in area_faces if cut_l[f.index] == 0 and sum(1 for e in f.edges if e in rim_edges) >= 2]
            if not spikes:
                break
            for f in spikes:
                cut_l[f.index] = RIM
            report["stripped_faces"] += len(spikes)

    # Widen each hole by two rings of faces, so that its rim lies on clean
    # surface, past the small knots that Meshy left where the tail joined.
    report["widened_faces"] = 0
    for _ in range(WIDEN_ROUNDS):
        rim_verts = {v for e in area_edges if _kept_count(e, cut_l) == 1 for v in e.verts}
        for v in rim_verts:
            for f in v.link_faces:
                if f in area_faces and cut_l[f.index] == 0:
                    cut_l[f.index] = RIM
                    report["widened_faces"] += 1
    strip()
    for _ in range(PINCH_ROUNDS):
        graph = _rim_graph(area_edges, cut_l)
        pinches = [v for v, ns in graph.items() if len(ns) > 2]
        if not pinches:
            break
        for v in pinches:
            for f in v.link_faces:
                if cut_l[f.index] == 0:
                    cut_l[f.index] = RIM
                    report["pinch_faces"] += 1

    # 2. and 3. Fill each closed rim and smooth the new vertices.
    loops, chains = _loops(_rim_graph(area_edges, cut_l))
    report["open_chains_left_alone"] = chains
    report["slits"] = []
    old_kept = [f for f in area_faces if cut_l[f.index] == 0]
    filled: list[tuple[list[bmesh.types.BMFace], dict, dict]] = []
    rim_verts: set = set()
    for ring in sorted(loops, key=len, reverse=True):
        length = sum((ring[k].co - ring[k - 1].co).length for k in range(len(ring)))
        if length > MAX_RIM:
            report["slits"].append({"skipped_rim_m": round(length, 3)})
            continue
        faces, info, flat_of = _fill_loop(bm, ring)
        _smooth(faces, ring)
        info["rim_m"] = round(length, 4)
        filled.append((faces, info, flat_of))
        rim_verts.update(ring)
    new_faces = [f for faces, _info, _flat in filled for f in faces]
    bm.faces.index_update()
    bm.verts.index_update()
    report["relaxed_vertices"] = _relax_band(set(new_faces), rim_verts, cut_l)

    # 4. and 5. Give each new face the label of the nearest kept face, lay
    # each patch out in its own free area of the texture, and turn each patch
    # the right way.
    tree = BVHTree.FromPolygons([v.co.copy() for v in bm.verts], [[v.index for v in f.verts] for f in old_kept])
    uv_layer = bm.loops.layers.uv.active
    used = _used_cells(mesh, cut_l)
    patch_l = [0] * len(cut_l)
    for number, (faces, info, flat_of) in enumerate(filled, start=1):
        flat = np.array(list(flat_of.values()))
        low = flat.min(0)
        size = np.ceil((flat.max(0) - low) * UV_PER_M * UV_CELLS).astype(int) + 2 * UV_MARGIN_CELLS
        place = _free_area(used, int(size[0]), int(size[1]))
        if place is None:
            raise RuntimeError("no free area of the texture is large enough for a collar patch")
        used[place[1]:place[1] + size[1], place[0]:place[0] + size[0]] = True
        origin = (np.array(place) + UV_MARGIN_CELLS) / UV_CELLS
        info["texture_area"] = [round(float(place[0]) / UV_CELLS, 5), round(float(place[1]) / UV_CELLS, 5),
                                round(float(size[0]) / UV_CELLS, 5), round(float(size[1]) / UV_CELLS, 5)]
        for f in faces:
            f.smooth = True
            f.normal_update()
            _loc, _n, hit, _d = tree.find_nearest(f.calc_center_median())
            for loop in f.loops:
                loop[uv_layer].uv = tuple(origin + (np.array(flat_of[loop.vert]) - low) * UV_PER_M)
            cut_l.append(0)
            label_l.append(label_l[old_kept[hit].index])
            patch_l.append(number)
        info["faces_agreeing"], info["faces_turned_against"] = _orient(faces, cut_l)
        report["slits"].append(info)
        print(f"[collar] slit filled: {info}", flush=True)

    # The open edges of the kept surface that are left in the area, for the report.
    left = set(area_edges) | {e for f in new_faces for e in f.edges}
    report["open_edges_left"] = sum(1 for e in left if _kept_count(e, cut_l) == 1)
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()
    return np.array(label_l, dtype=np.int64), np.array(cut_l, dtype=np.int64), np.array(patch_l, dtype=np.int64), report


def rim_edge_keys(mesh: bpy.types.Mesh, cut: np.ndarray) -> set[tuple[int, int]]:
    """The edges of the whole mesh that have exactly one kept face, as pairs of vertex indices."""
    arrays = face_arrays(mesh)
    kept = cut[arrays["face_of_corner"]] == 0
    count = np.bincount(arrays["corner_edge"][kept], minlength=len(mesh.edges))
    edge_verts = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edge_verts)
    edge_verts = np.sort(edge_verts.reshape(-1, 2)[count == 1], axis=1)
    return set(map(tuple, edge_verts.tolist()))


def _check_render(whole: bpy.types.Object, cut: np.ndarray, out: Path, name: str, slits: list[dict]) -> list[str]:
    """Render the kept faces at the back of the neck in Workbench, in grey and in colour."""
    bm = bmesh.new()
    bm.from_mesh(whole.data)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.faces[i] for i in np.nonzero(cut != 0)[0]], context="FACES")
    mesh = bpy.data.meshes.new(f"{name}-kept")
    bm.to_mesh(mesh)
    bm.free()
    for material in whole.data.materials:
        mesh.materials.append(material)
    kept = bpy.data.objects.new(f"{name}-kept", mesh)
    bpy.context.scene.collection.objects.link(kept)
    sculpt_views.show_base_colour([kept])
    for obj in bpy.data.objects:
        if obj is not kept and obj.type == "MESH":
            obj.hide_render = True
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = scene.render.resolution_y = 1200
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    shading = scene.display.shading
    shading.light = "STUDIO"
    shading.show_backface_culling = True
    cam = bpy.data.objects.new("check", bpy.data.cameras.new("check"))
    cam.data.lens = 85.0
    scene.collection.objects.link(cam)
    scene.camera = cam
    look = Vector((0.0, -0.04, 1.42))
    written = []
    for angle in (135, 180, 225):
        a = math.radians(angle)
        cam.location = Vector((look.x - math.sin(a) * 0.55, look.y + math.cos(a) * 0.55, look.z + 0.08))
        cam.rotation_euler = (look - cam.location).to_track_quat("-Z", "Y").to_euler()
        for kind, colour in (("clay", "SINGLE"), ("colour", "TEXTURE")):
            shading.color_type = colour
            shading.single_color = (0.6, 0.6, 0.6)
            path = out / f"{name}-collar-{kind}-{angle:03d}.png"
            scene.render.filepath = str(path)
            bpy.ops.render.render(write_still=True)
            written.append(path.name)
    for number, slit in enumerate(s for s in slits if "centre" in s and s["new_faces"] > 50):
        centre, normal = Vector(slit["centre"]), Vector(slit["normal"])
        for side, tilt in (("straight", 0.0), ("low", -0.12)):
            view = (normal + Vector((0.0, 0.0, tilt))).normalized()
            cam.location = centre + view * 0.22
            cam.rotation_euler = (centre - cam.location).to_track_quat("-Z", "Y").to_euler()
            for kind, colour in (("clay", "SINGLE"), ("colour", "TEXTURE")):
                shading.color_type = colour
                path = out / f"{name}-patch{number}-{side}-{kind}.png"
                scene.render.filepath = str(path)
                bpy.ops.render.render(write_still=True)
                written.append(path.name)
    return written


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--parts", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    parts_path = Path(args.parts).resolve()
    report_in = json.loads(parts_path.with_name(f"{args.name}-parts.json").read_text())
    collar_top = report_in["cuts"]["collar_top_m"]
    bpy.ops.wm.open_mainfile(filepath=str(parts_path))
    whole = bpy.data.objects[f"{args.name}-whole"]
    mesh = whole.data
    label = np.empty(len(mesh.polygons), dtype=np.int8)
    mesh.attributes["label"].data.foreach_get("value", label)
    cut = np.empty(len(mesh.polygons), dtype=np.int8)
    mesh.attributes["cut"].data.foreach_get("value", cut)
    label, cut = label.astype(np.int64), cut.astype(np.int64)
    # An older parts blend may already hold the codes of this repair.
    cut[cut >= LOOSE] = 0

    arrays = face_arrays(mesh)
    pairs = face_pairs(arrays)
    cx, cy, r = neck_axis(arrays["centres"], label, cut, 4)
    report: dict = {"neck_axis": [round(cx, 4), round(cy, 4)], "collar_radius": round(r, 4)}
    report["tails"] = remove_tail_remnants(arrays, pairs, label, cut, (cx, cy), collar_top)
    report["rim"] = smooth_collar_rim(arrays, cut, (cx, cy))
    print(f"[collar] {report}", flush=True)
    label, cut, _patch, report["fill"] = fill_slits(mesh, label, cut, (cx, cy), collar_top)
    print(f"[collar] {report['fill']}", flush=True)
    report["renders"] = _check_render(whole, cut, out, args.name, report["fill"]["slits"])
    (out / f"{args.name}-collar-check.json").write_text(json.dumps(report, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
