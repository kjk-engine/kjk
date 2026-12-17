"""Step H3: build the game mesh of the head from the original head and the head sculpt.

The method follows step A1. The original head mesh already has its edge loops
where the face bones move it, and its bone links. The script keeps that
layout, subdivides it and moves it onto the sculpt's face part from step H2.
The original head has no real eye openings and only a closed pocket for a
mouth, so the script also rebuilds the eye areas and the lips, and builds new
eyeballs, eyelids and teeth. It does eleven things.

1. It imports the original head with KotorBlender and hangs it on the body's
   headhook, so that the head stands where the sculpt was fitted. It loads
   the face and lashes parts of the sculpt from step H2.
2. It marks the inner faces of the original head. A face whose middle lies
   more than 1.5 mm inside the sculpt is an inner face. Inner faces near the
   mouth form the mouth pocket. Inner faces within 2.2 cm of an eye node
   form the eye sockets.
3. It subdivides the head skin twice with Catmull-Clark subdivision. Each
   original triangle becomes 24 triangles, and the bone links come through.
4. It moves the skin onto the sculpt's face part, as step A1 does. A ray goes
   from each vertex along its normal, in both directions, up to 1.5 cm. If no
   ray hits, the nearest point within 8 mm is used, if it faces the same way.
   The vertices within 1.2 cm of the neck's lower edge move less the nearer
   they are to the edge, and the edge itself stays, so that the neck still
   meets the body. Then 4 rounds even out the spacing. The mouth pocket, the
   eye sockets and every vertex that missed take the movement of their
   neighbours, spread over the mesh in 300 rounds.
5. It plans the new lips. The face turns about 40 degrees to the side at the
   mouth corners, so the mouth is laid out in a flat view unrolled from an
   upright cylinder fitted to the sculpt at lip height. The sculpt's lip line
   is the deepest point of the crease between the lips in each column, 0.5 mm
   wide, and it ends where the crease fades, at the mouth corners. The line
   is smoothed over about 1 mm, set 0.3 mm inside the crease, and split into
   40 equal steps per lip. Seven rows run around it, 0.4 to 7.4 mm above and
   0.4 to 7.8 mm below, and each row rounds each corner as a quarter ellipse.
   Each point of each row takes its bone weights from the matching point of
   the original head's lips, from the faces of the same lip only. The area
   that the patch replaces is cut out before the wrap: the pocket, and every
   skin face within 12 mm above the line, 14 mm below it and 13 mm beyond
   each corner.
6. It measures each eye opening on the sculpt (head_eyes.py). Rays go out
   from the eye node, 0.5 degrees apart, and the opening is the smooth eye
   surface that the rays see between the lid margins. The painted iris gives
   the middle and the size of the new eyeball.
7. It builds each eyeball (`eyeLA`, `eyeRA`): a sclera sphere with a cornea
   cap, scaled from a real eye (iris radius 5.8 mm, sclera radius 12 mm,
   cornea radius 7.8 mm) to the painted iris, and shrunk until it lies at
   least 0.3 mm behind the sculpt's eye surface everywhere. It looks straight
   ahead. Its texture coordinates are a front view with the iris in the
   middle.
8. It cuts each eye area out of the skin and fills it with new rings. The
   opening's two corners are first rounded by a circle of 3 degrees, about
   0.75 mm. The cut starts from the eye socket's faces and grows by rings of
   faces until its edge lies at least 1.5 mm outside the lids' front edge
   all round, in a view of the eye turned 20 degrees outward. The new rings
   run along spokes from the opening's middle. The skin rings lie on the
   sculpt. Where a ray to the sculpt misses, a skin ring point takes the
   sculpt's nearest point. The next ring is the lids' front edge, the rim
   ring lies on the eyeball at the opening's edge, and two lining rings
   fold back under the lids into the eyeball, so that no gap shows when the
   eye turns. The rim stands 0.2 mm off the eyeball, and 0.5 mm more at the
   bottom of the opening, fading to nothing at the corners. The lower lid
   bone lifts the lid almost straight up, while the eyeball bulges forward
   above the rim, so a rim that touches the eyeball sinks into it during a
   blink. At the corners the lining goes straight back into the eyeball,
   because no lid covers it there. Where the upper lid's skin must stand
   outside the blink sheet (step 10), it is pushed out radially from the
   lid's axis. The push is at most 0.3 mm at the corners, growing to 3.5 mm
   at 35 degrees above them, and it fades out over 2.5 mm around each ring
   and outward, so the lid ends in no step. The skin rings and the old skin
   around the cut are then evened out, welded and untangled, as for the
   mouth in step 9. The rings take their bone links from the original
   head. The lower lid bone (`f_llweye_g` or `f_rlweye_g`) gets a weight of
   0.55 at the bottom of the rim. Around the rim it follows -sin of the
   place around the opening, so the lid edge stays one smooth curve when the
   bone lifts it, and it fades with the ring's share of the way out to the
   cheek. The original head gives that bone 0.22 to 0.4 along its rim.
   Last, the bone weights of the skin rings and of the old skin within 3
   rings of them are smoothed over 30 rounds, because the rings' inherited
   weights can differ from the old skin's by half a brow bone's weight.
9. It builds the lip patch in the mouth's cut. The upper and the lower lip
   have separate vertices along the lip line and share only the two corners.
   The seven rows follow, then two blending rows that reach the cut's edge, a
   band of triangles that joins them to the old skin, three rows that turn in
   behind the lips, five pocket rows up to 26 mm deep and a back wall. The
   join is relaxed in 8 rounds and put back on the sculpt. Join vertices
   closer than 0.4 mm are welded, and join faces that face against the
   sculpt are untangled. Each column of the lower lip follows the jaw by one
   share, cos squared of its place along the lip, as on the original head.
   Each corner bone takes over fully at its corner and fades out over 9 mm.
   Then the jaw's share of the skin below the lip is smoothed over 40
   rounds, and each corner bone's share within 22 mm of its corner. Each
   neighbour counts by one over its distance, so that a short edge gets only
   a small step in the weights. Last, any old skin face within 4 mm of the
   sculpt that faces against it is untangled, such as inside the nostrils.
10. It builds each eyelid (`eyeLlid`, `eyeRlid`). The clips turn the lid's
    node about its X axis, down by up to 32 degrees. The lid is a curved
    sheet around that axis. At rest, its lower edge lies 3 degrees above the
    upper rim of the opening, hidden behind the upper lid. Each point of the
    lid lies 0.3 mm inside the rim, or further out if the eyeball needs more
    room. Each point of the lid then clears the eyeball by at least 0.3 mm at
    every angle the clips use. After the skin is finished, any lid point
    that still shows at rest moves toward the axis until the skin hides it.
    This happens at the eye's corners, where the axis runs close to the
    skin. Where even that is not enough, the sheet's end column moves toward
    its neighbour until the skin hides it, and a column that reaches its
    neighbour is left out.
11. It rebuilds the teeth as smooth arcs along the original teeth, and it
    subdivides the tongue once. The new lips can sit further back than the
    original's, so each row of teeth then moves straight back until a ray
    forward from each of its 6 front-most points travels at least the
    original's distance before it meets the skin, which includes the inside
    of the lips. On Bastila that is 3.9 mm for the upper teeth and 7.0 mm
    for the lower teeth. The new lower lip also drops further than the lower
    teeth when the mouth opens. So in the talk clip's widest frame, rays from
    in front, tilted 10 degrees down as kjk's face pictures look, measure how
    tall the lower teeth show. The lower teeth move down until at most
    0.4 mm shows, by no more than 8 mm, measured again after each move.

The checks pose the head as kjk does, with the poses that clip_poses.py wrote
from the body's supermodel. For each blink, they measure how much of each
opening the eyelid and the lower lid cover, seen from the front. For the
mouth, they cast rays at the closed lips from 5 directions to see whether
any reaches the pocket, the teeth or the tongue. In the talk clip's widest
frame, they count the lip patch's edges that stretch past twice or shrink
below half their rest length, and its faces that turn over. They count the
skin faces that face against the sculpt, the lid points that show at rest,
and the rays at each eye that see the lining. Across 30 frames of each clip,
they count the skin vertices around each eye that sink into the eyeball, and
they report how much further out the eyeball reaches when the clips turn it,
because the eye node turns about a point 3.8 mm from the eyeball's centre.
The renders
show the head, the eyes at rest and in each blink, and the mouth closed and
open in the talk clip.

The result is saved as a .blend file that holds the whole original head
model with the new meshes. The head hangs free again, as KotorBlender
expects for export.

Run through run_blender.py:
    python run_blender.py head_game_mesh.py -- --original p_bastilah.mdl --body p_bastilabb.mdl \
        --parts head-75-3-parts.blend --sculpt head-75-3 --poses s_female03-poses.json --out <folder> --name head-75-3
"""

from __future__ import annotations

import argparse
import heapq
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
from mathutils import Matrix, Quaternion, Vector, interpolate  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

import game_mesh  # noqa: E402
import head_eyes  # noqa: E402
import head_parts  # noqa: E402
import head_pose  # noqa: E402
import kb_common  # noqa: E402

LEVELS = 2
RAY_REACH = 0.015
NEAREST_REACH = 0.008
RELAX_ROUNDS = 4
RELAX_REACH = 0.004
INSIDE = 0.0015
MOUTH_INSIDE = 0.002
SOCKET_REACH = 0.022
MOUTH_BOX = ((-0.034, 0.034), (0.03, 0.2), (1.50, 1.552))
NECK_HOLD = 0.012
DIFFUSE_ROUNDS = 300
CREASE_STEP_X = 0.0005
CREASE_STEP_Z = 0.0001
CREASE_LOW, CREASE_HIGH = 1.512, 1.538
CREASE_SHARP = 50.0
CREASE_DEPTH = 0.0003
# The lip patch. Each lip has LIP_COLUMNS segments from corner to corner along the lip line.
LIP_COLUMNS = 40
GUIDE_PASSES = 8
# The rows outside the lip line: their distance above it on the upper lip and below it on the lower lip (m).
LIP_UP = (0.0004, 0.0009, 0.0016, 0.0025, 0.0037, 0.0053, 0.0074)
LIP_DOWN = (0.0004, 0.0009, 0.0016, 0.0025, 0.0037, 0.0055, 0.0078)
# A row turns around a mouth corner over LIP_CORNER plus its distance from the lip line, measured along the line.
LIP_CORNER = 0.0024
# The cut around the mouth reaches this far above the lip line, below it, and beyond the corners (m).
LIP_CUT = (0.012, 0.014, 0.013)
# Rows between the last fixed row and the cut's edge, as shares of the way.
LIP_BLEND = (0.33, 0.66)
# The join between the patch and the old skin is relaxed over this many rounds, reaching this many rings of old faces.
JOIN_ROUNDS = 8
JOIN_RINGS = 2
# Two vertices of the join this close together merge into one (m).
JOIN_WELD = 0.0004
# The join's skin faces that face against the sculpt are untangled in up to this many rounds.
JOIN_UNTANGLE = 30
# A blink sheet point that shows at rest moves toward the lid's axis in these steps, down to this distance (m).
TUCK_STEP = 0.0002
TUCK_LEAST = 0.0002
# The untangle over the whole skin only looks at faces whose middle lies within this distance of the sculpt (m).
SKIN_UNTANGLE_REACH = 0.004
# Each corner of an eye opening is rounded by a circle of this radius, in degrees seen from the eye's centre.
# On Bastila's eyeball, 1 degree is about 0.25 mm, so 3 degrees is about 0.75 mm.
CORNER_ROUND = 3.0
# The rows inside the lips and the pocket behind them: how far back (m), how wide as a share of the lips' width,
# how far the upper half rises and how far the lower half drops (m).
LIP_INSIDE = ((0.0005, 1.0, 0.0001, 0.0001), (0.0012, 1.0, 0.0004, 0.0004), (0.0025, 1.0, 0.0012, 0.0012),
              (0.005, 0.995, 0.0040, 0.0035), (0.009, 0.97, 0.0075, 0.0065), (0.014, 0.93, 0.0100, 0.0085),
              (0.020, 0.82, 0.0110, 0.0090), (0.026, 0.62, 0.0100, 0.0080))
# Each lip keeps only its own bones within the first distance of the lip line, fading out by the second (m).
LIP_OWN = (0.002, 0.011)
# Each mouth corner's bone takes over fully at the corner, fading out over this distance (m).
CORNER_FADE = 0.009
# The weight smoothing leaves the skin within this distance of each mouth corner alone (m).
CORNER_HOLD = 0.001
# The jaw smoothing keeps the weights of the lower lip's first rows, up to this row (0 is the row nearest the lip
# line). The rows after it take part with these strengths, from the first of them outward, and the rest fully.
JAW_KEEP_ROWS = 3
JAW_ROW_STRENGTH = (1 / 3, 2 / 3)
# The jaw's share of the skin below the mouth is smoothed over this many rounds, each taking this share of the
# difference from the neighbours, within this reach across and below the lip line (m), fading over JAW_TAPER.
JAW_ROUNDS = 40
JAW_SHARE = 0.4
JAW_REACH = (0.044, 0.030)
JAW_TAPER = 0.008
CORNER_REACH = 0.022
# The lower lip's jaw share along the lip is cos of its place to this power (2 on the original head).
LOWER_LIP_POWER = 2.0
MOUTH_REGION = 3
LOWER_BONES = ("f_jaw_g", "f_llm_g", "f_rlm_g")
UPPER_BONES = ("head_g", "f_um_g")
EYE_MARGIN = 0.0015
VIEW_TILT = 20.0
REGION_RINGS = 16
SKIN_RINGS = (0.2, 0.4, 0.58, 0.73, 0.85, 0.94)
MARGIN_STEP = 0.8
SKIN_JUMP = 0.003
FRONT_REACH = 0.004
RIM_LIFT = 0.0002
LINING = ((2.0, 0.0003), (5.0, 0.001))
# The lower lid bone's weight at the bottom of the rim. Around the rim it follows -sin of the place around the
# opening, so the lid edge stays one smooth curve when the bone lifts it, and fades over the skin rings outward.
LOWER_LID = 0.55
# The lower rim stands this much further off the eyeball at the bottom of the opening, fading to nothing at the
# corners (m). The lower lid bone lifts the lid almost straight up, while the eyeball's front bulges forward above
# the rim, so a rim that touches the eyeball at rest sinks into it during a blink.
LOW_CLEAR = 0.0005
# The eye node turns about a point about 3.8 mm from the eyeball's centre, so a turned eyeball reaches further out
# in some directions. The checks measure how far, from every TURN_FRAME_STEP-th frame of each clip except the
# clips in TURN_SKIP.
TURN_FRAME_STEP = 4
TURN_SKIP = ("dead", "die")
# The bone weights of each eye patch's skin rings, and of the old skin within EYE_WEIGHT_RINGS rings of them, move
# EYE_WEIGHT_SHARE of the way toward their neighbours' average, EYE_WEIGHT_ROUNDS times.
EYE_WEIGHT_RINGS = 3
EYE_WEIGHT_ROUNDS = 30
EYE_WEIGHT_SHARE = 0.5
# The upper lid's push over the blink sheet is at most PUSH_CORNER at the corners, growing to PUSH_TOP where the
# place around the opening is PUSH_RISE degrees above the corners (m). Near the corners the sheet's ends are tucked in
# behind the skin instead.
PUSH_CORNER = 0.0003
PUSH_TOP = 0.0035
PUSH_RISE = 35.0
# The upper lid's push over the blink sheet fades out over this distance around each ring and outward (m).
PUSH_SPREAD = 0.0025
LID_COLUMNS = 28
LID_ROWS = 12
LID_WIDEN = 0.0005
LID_EDGE = math.radians(1.0)
LID_SPAN = math.radians(45.0)
LID_GAP = 0.0002
# The body's clips turn the lid by up to 21.1 degrees in talk blinks and 28.6 degrees in a laugh, and the eyes by
# up to 19 degrees. A laugh also raises the lower lid, which covers the bottom of the opening.
LID_TURN = math.radians(22.0)
OPENING_GROW = 0.0005
EYE_TURNS = (-19.0, -9.5, 0.0, 9.5, 19.0)
LID_BELOW = math.radians(3.0)
LID_HIDE = 0.0003
BLINK_STEP = 0.00015
# The check of skin sinking into the eyeballs: the reach around each eye's centre (m), the frames posed per clip,
# and the depth below which a vertex counts as sunk (m).
EYE_NEAR = 0.017
CLIP_SAMPLES = 30
SINK_LEAST = 0.00005
TEETH_COLUMNS = 16
# The new lips can sit further back than the original's, and the teeth keep the original's place, so the teeth can
# come too close behind the lips and show whenever the mouth opens. Each row of teeth therefore moves straight back
# until a ray forward from each of its TEETH_FRONT_POINTS front-most points travels at least this far before it
# meets the skin, which includes the inside of the lips (m). On the original Bastila head, measured the same way,
# the least such distance is 3.9 mm for the upper teeth and 7.0 mm for the lower teeth.
TEETH_BEHIND_LIPS = {"teethU": 0.0039, "teethL": 0.0070}
TEETH_FRONT_POINTS = 6
# The new lower lip drops further than the lower teeth when the mouth opens, so the lower teeth showed as a broad
# crescent. In the widest frame of each clip in TEETH_CLIPS, rays from straight in front, TEETH_RAY_STEP apart
# within TEETH_RAY_SIDE of the middle, measure how tall the lower teeth show. The lower teeth then move down until
# that height is at most TEETH_LOWER_SHOWN in the talk clip, but by no more than TEETH_LOWER_MOST (m).
TEETH_CLIPS = ("talk", "tlklaugh")
TEETH_RAY_STEP = 0.00025
TEETH_RAY_SIDE = 0.002
TEETH_LOWER_SHOWN = 0.0004
# The amount shown is read with rays tilted TEETH_RAY_DOWN down from straight in front, as kjk's face pictures see
# the mouth from a little above. From straight in front the first measure found 0.5 mm, while the pictures showed a
# crescent about 2.5 mm deep: the tops of the lower teeth along their arch, seen over the lip. The move is
# measured again up to TEETH_ROUNDS times.
TEETH_RAY_DOWN = math.radians(10)
TEETH_ROUNDS = 3
TEETH_LOWER_MOST = 0.008
KIND = {"skin": 0, "mouth": 1, "socket": 2, "lid skin": 3, "lining": 4, "lip skin": 5}
COLOURS = {"head": (0.72, 0.70, 0.67, 1.0), "eye": (0.86, 0.87, 0.90, 1.0), "lid": (0.80, 0.55, 0.55, 1.0),
           "teeth": (0.95, 0.94, 0.88, 1.0), "tongue": (0.75, 0.35, 0.35, 1.0)}


# ---------------------------------------------------------------- loading


def load_parts(path: Path, names: list[str]) -> list[bpy.types.Object]:
    with bpy.data.libraries.load(str(path)) as (src, dst):
        dst.objects = names
    for obj in dst.objects:
        bpy.context.scene.collection.objects.link(obj)
        obj.hide_render = True
    return list(dst.objects)


def tree_of(objects: list[bpy.types.Object]) -> BVHTree:
    bm = bmesh.new()
    for obj in objects:
        part = bmesh.new()
        part.from_mesh(obj.data)
        part.transform(obj.matrix_world)
        mesh = bpy.data.meshes.new("tree-tmp")
        part.to_mesh(mesh)
        part.free()
        bm.from_mesh(mesh)
        bpy.data.meshes.remove(mesh)
    tree = BVHTree.FromBMesh(bm)
    bm.free()
    return tree


def world_points(obj: bpy.types.Object) -> np.ndarray:
    world = np.array(obj.matrix_world)
    co = np.empty(len(obj.data.vertices) * 3)
    obj.data.vertices.foreach_get("co", co)
    return co.reshape(-1, 3) @ world[:3, :3].T + world[:3, 3]


def set_world_mesh(obj: bpy.types.Object, verts: np.ndarray, faces: list[list[int]], uv: np.ndarray | None) -> None:
    """Replace a rigid mesh's geometry, given in world space, keeping its material and texture name."""
    inverse = np.array(obj.matrix_world.inverted())
    local = verts @ inverse[:3, :3].T + inverse[:3, 3]
    mesh = obj.data
    bm = bmesh.new()
    made = [bm.verts.new(v) for v in local]
    layer = bm.loops.layers.uv.verify()
    for f in faces:
        face = bm.faces.new([made[i] for i in f])
        face.smooth = True
        if uv is not None:
            for loop, i in zip(face.loops, f):
                loop[layer].uv = uv[i]
    bm.to_mesh(mesh)
    bm.free()
    if "custom_normal" in mesh.attributes:
        mesh.attributes.remove(mesh.attributes["custom_normal"])
    mesh.update()


# ---------------------------------------------------------------- the skin


def classify_faces(head: bpy.types.Object, surface: BVHTree, eyes: list[np.ndarray]) -> np.ndarray:
    world = head.matrix_world
    kinds = np.zeros(len(head.data.polygons), dtype=np.int32)
    (x0, x1), (y0, y1), (z0, z1) = MOUTH_BOX
    for poly in head.data.polygons:
        centre = world @ poly.center
        loc, normal, _, _ = surface.find_nearest(centre)
        if loc is None or (centre - loc).dot(normal) > -INSIDE:
            continue
        if x0 < centre.x < x1 and y0 < centre.y < y1 and z0 < centre.z < z1:
            if (centre - loc).dot(normal) < -MOUTH_INSIDE:
                kinds[poly.index] = KIND["mouth"]
        elif min(np.linalg.norm(np.array(centre) - e) for e in eyes) < SOCKET_REACH:
            kinds[poly.index] = KIND["socket"]
    return kinds


def node_kinds(layout: game_mesh.Layout, kinds: np.ndarray) -> dict:
    sizes = np.diff(np.append(layout.starts, len(layout.corners)))
    per_corner = np.repeat(kinds, sizes)
    out = {}
    for name, value in KIND.items():
        touched = np.zeros(layout.count, dtype=bool)
        touched[layout.node_corners[per_corner == value]] = True
        out[name] = touched
    return out


def boundary_loops(edges: np.ndarray, uses: np.ndarray) -> list[np.ndarray]:
    open_edges = edges[uses == 1]
    nbr: dict[int, list[int]] = {}
    for a, b in open_edges:
        nbr.setdefault(int(a), []).append(int(b))
        nbr.setdefault(int(b), []).append(int(a))
    seen: set[int] = set()
    loops = []
    for start in nbr:
        if start in seen:
            continue
        group, todo = [], [start]
        seen.add(start)
        while todo:
            v = todo.pop()
            group.append(v)
            for w in nbr[v]:
                if w not in seen:
                    seen.add(w)
                    todo.append(w)
        loops.append(np.array(group))
    return loops


def surface_distance(edges: np.ndarray, pos: np.ndarray, sources: np.ndarray, count: int) -> np.ndarray:
    """Shortest distance along the mesh's edges from any source vertex."""
    nbr: list[list[tuple[int, float]]] = [[] for _ in range(count)]
    lengths = np.linalg.norm(pos[edges[:, 0]] - pos[edges[:, 1]], axis=1)
    for (a, b), length in zip(edges, lengths):
        nbr[a].append((b, length))
        nbr[b].append((a, length))
    dist = np.full(count, np.inf)
    heap = []
    for s in sources:
        dist[s] = 0.0
        heap.append((0.0, int(s)))
    heapq.heapify(heap)
    while heap:
        d, v = heapq.heappop(heap)
        if d > dist[v]:
            continue
        for w, length in nbr[v]:
            nd = d + length
            if nd < dist[w]:
                dist[w] = nd
                heapq.heappush(heap, (nd, w))
    return dist


def diffuse(edges: np.ndarray, moved: np.ndarray, fixed: np.ndarray, rounds: int) -> np.ndarray:
    """Spread the movement of the fixed vertices over the free ones."""
    out = moved.copy()
    count = len(out)
    hits = np.zeros(count)
    np.add.at(hits, edges[:, 0], 1)
    np.add.at(hits, edges[:, 1], 1)
    free = ~fixed
    for _ in range(rounds):
        total = np.zeros_like(out)
        np.add.at(total, edges[:, 0], out[edges[:, 1]])
        np.add.at(total, edges[:, 1], out[edges[:, 0]])
        average = total / np.maximum(hits, 1)[:, None]
        out[free] = average[free]
    return out


def crease_line(face: BVHTree) -> dict:
    """The sculpt's lip line: the deepest point of the crease in each column."""
    xs = np.arange(-0.030, 0.030 + 1e-9, CREASE_STEP_X)
    zs = np.arange(1.500, 1.560 + 1e-9, CREASE_STEP_Z)
    line = []
    for x in xs:
        depth = np.full(len(zs), np.nan)
        for i, z in enumerate(zs):
            hit = face.ray_cast(Vector((x, 0.2, z)), Vector((0, -1, 0)), 0.2)
            if hit[0] is not None:
                depth[i] = hit[0].y
        if np.isnan(depth).any():
            line.append((x, np.nan, np.nan, 0.0))
            continue
        smooth = np.convolve(depth, np.ones(5) / 5, "same")
        bend = np.zeros_like(smooth)
        bend[2:-2] = smooth[4:] - 2 * smooth[2:-2] + smooth[:-4]
        pick = np.nonzero((zs > CREASE_LOW) & (zs < CREASE_HIGH))[0]
        k = pick[np.argmax(bend[pick])]
        line.append((x, smooth[k], zs[k], bend[k] * 1e6))
    line = np.array(line)
    middle = len(xs) // 2
    sharp = line[:, 3] >= CREASE_SHARP
    left = middle
    while left > 0 and sharp[left - 1]:
        left -= 1
    right = middle
    while right < len(xs) - 1 and sharp[right + 1]:
        right += 1
    keep = line[left:right + 1]
    return {"x": keep[:, 0], "y": keep[:, 1], "z": keep[:, 2], "corners": (float(keep[0, 0]), float(keep[-1, 0]))}


# ---------------------------------------------------------------- the eyes


def node_ids(mesh: bpy.types.Mesh) -> np.ndarray:
    """One id per position, so that the copies of a vertex split at a texture seam share an id."""
    co = np.zeros(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    keys = np.round(co.reshape(-1, 3) / 1e-6).astype(np.int64)
    _, ids = np.unique(keys, axis=0, return_inverse=True)
    return ids.ravel()


def face_rings(mesh: bpy.types.Mesh, ids: np.ndarray, seeds: set[int], count: int) -> list[set[int]]:
    """A set of faces, grown `count` times by every face that shares a corner with it."""
    node_faces: dict[int, list[int]] = {}
    for poly in mesh.polygons:
        for v in poly.vertices:
            node_faces.setdefault(int(ids[v]), []).append(poly.index)
    out = [set(seeds)]
    for _ in range(count):
        grown = set(out[-1])
        for f in out[-1]:
            for v in mesh.polygons[f].vertices:
                grown.update(node_faces[int(ids[v])])
        out.append(grown)
    return out


def order_loop(edges: list[tuple[int, int]]) -> list[int] | None:
    """The vertices of a set of edges in walking order, or None if the edges are not one closed loop."""
    nbr: dict[int, list[int]] = {}
    for a, b in edges:
        nbr.setdefault(a, []).append(b)
        nbr.setdefault(b, []).append(a)
    if not nbr or any(len(v) != 2 for v in nbr.values()):
        return None
    start = next(iter(nbr))
    loop, prev, cur = [start], None, start
    while True:
        nxt = nbr[cur][0] if nbr[cur][0] != prev else nbr[cur][1]
        if nxt == start:
            break
        loop.append(nxt)
        prev, cur = cur, nxt
        if len(loop) > len(nbr):
            return None
    return loop if len(loop) == len(nbr) else None


def region_edge(mesh: bpy.types.Mesh, ids: np.ndarray, faces: set[int]) -> tuple[int, list[int] | None]:
    """The Euler number of a face set (1 for a disc) and its edge loop as node ids."""
    count: dict[tuple[int, int], int] = {}
    nodes = set()
    for f in faces:
        poly = mesh.polygons[f]
        corners = [int(ids[v]) for v in poly.vertices]
        nodes.update(corners)
        for a, b in zip(corners, corners[1:] + corners[:1]):
            key = (min(a, b), max(a, b))
            count[key] = count.get(key, 0) + 1
    edge = [k for k, c in count.items() if c == 1]
    return len(nodes) - len(count) + len(faces), order_loop(edge)


def fill_holes(mesh: bpy.types.Mesh, ids: np.ndarray, faces: set[int]) -> set[int]:
    """Add to a face set every patch of other faces that it encloses.

    The faces outside the set fall into groups that share edges. The largest
    group is the rest of the head. Every smaller group is a hole and joins
    the set.
    """
    edge_faces: dict[tuple[int, int], list[int]] = {}
    for poly in mesh.polygons:
        corners = [int(ids[v]) for v in poly.vertices]
        for a, b in zip(corners, corners[1:] + corners[:1]):
            edge_faces.setdefault((min(a, b), max(a, b)), []).append(poly.index)
    nbr: dict[int, set[int]] = {}
    for pair in edge_faces.values():
        for f in pair:
            nbr.setdefault(f, set()).update(g for g in pair if g != f)
    outside = [p.index for p in mesh.polygons if p.index not in faces]
    seen: set[int] = set()
    groups = []
    for f in outside:
        if f in seen:
            continue
        group, todo = [], [f]
        seen.add(f)
        while todo:
            g = todo.pop()
            group.append(g)
            for h in nbr.get(g, ()):
                if h not in seen and h not in faces:
                    seen.add(h)
                    todo.append(h)
        groups.append(group)
    groups.sort(key=len, reverse=True)
    return set(faces) | {f for group in groups[1:] for f in group}


def inside_polygon(points: np.ndarray, polygon: np.ndarray) -> np.ndarray:
    """Which 2D points lie inside a closed 2D polygon (even-odd rule)."""
    inside = np.zeros(len(points), bool)
    px, py = points[:, 0], points[:, 1]
    for (x1, y1), (x2, y2) in zip(polygon, np.roll(polygon, -1, 0)):
        cond = (y1 > py) != (y2 > py)
        cross = (x2 - x1) * (py - y1) / np.where(y2 != y1, y2 - y1, 1e-12) + x1
        inside ^= cond & (px < cross)
    return inside


class EyeView:
    """A flat view of one eye's area, from in front of the eye and a little to its outer side.

    The view looks along `toward` reversed. It is turned VIEW_TILT degrees
    outward from straight ahead, so that the side of the nose and the temple
    both face it. `flat` gives a point's position across the view in metres.
    """

    def __init__(self, origin: np.ndarray, outward_x: float):
        tilt = math.radians(VIEW_TILT)
        self.origin = np.array(origin)
        self.toward = np.array([outward_x * math.sin(tilt), math.cos(tilt), 0.0])
        self.up = np.array([0.0, 0.0, 1.0])
        self.across = np.cross(self.up, self.toward)

    def flat(self, points: np.ndarray) -> np.ndarray:
        q = np.atleast_2d(points) - self.origin
        return np.stack([q @ self.across, q @ self.up], 1)

    def start(self, uv: np.ndarray) -> np.ndarray:
        return self.origin + np.outer(uv[:, 0], self.across) + np.outer(uv[:, 1], self.up) + self.toward * 0.1


def round_corners(rim: dict, rounding: float) -> tuple[dict, list]:
    """The opening's outline with each corner's tip rounded by a circle of radius `rounding` degrees.

    The outline is a radius in degrees for each direction around the
    opening's middle. At each corner, the two edges meet at a sharp tip.
    The circle touches both edges, and every direction between the two
    touching points takes the circle's arc instead, so the tip moves in.
    """
    turns, middle = rim["turns"], rim["middle"]
    radius = rim["radius"].copy()
    way = np.stack([np.cos(turns), np.sin(turns)], 1)
    points = middle + way * radius[:, None]
    count = len(turns)
    moved = []
    for target in (0.0, np.pi):
        off = np.abs(np.angle(np.exp(1j * (turns - target))))
        near = np.nonzero(off < np.radians(30))[0]
        tip_k = int(near[np.argmax(np.abs(points[near, 0] - middle[0]))])
        tip = points[tip_k]

        def side(step: int) -> np.ndarray:
            k = tip_k
            for _ in range(count // 4):
                k = (k + step) % count
                if np.linalg.norm(points[k] - tip) >= 3 * rounding:
                    break
            d = points[k] - tip
            return d / np.linalg.norm(d)

        u, v = side(1), side(-1)
        half = 0.5 * math.acos(float(np.clip(u @ v, -1.0, 1.0)))
        bisector = (u + v) / np.linalg.norm(u + v)
        centre = tip + bisector * rounding / math.sin(half)
        cap = rounding / math.tan(half) * math.cos(half)
        before = radius[tip_k]
        for k in range(count):
            if (points[k] - tip) @ bisector >= cap:
                continue
            q = middle - centre
            b = way[k] @ q
            disc = b * b - (q @ q - rounding * rounding)
            if disc >= 0:
                radius[k] = min(radius[k], -b + math.sqrt(disc))
        moved.append({"corner": "her right" if target == 0.0 else "her left", "corner_angle_deg": round(math.degrees(2 * half), 1),
                      "tip_moved_in_deg": round(float(before - radius[tip_k]), 2)})
    out = dict(rim)
    out["radius"] = radius
    rounded = middle + way * radius[:, None]
    out["az"], out["el"] = rounded[:, 0], rounded[:, 1]
    return out, moved


def lowness(turns: np.ndarray) -> np.ndarray:
    """How far down each place around the opening lies: 1 at the bottom, 0 at the corners and over the upper half."""
    return np.clip(-np.sin(turns), 0.0, 1.0)


def spread_push(rings: list[np.ndarray], pushes: list[np.ndarray]) -> list[np.ndarray]:
    """Spread each ring's push so that it fades out over PUSH_SPREAD around the ring and outward.

    A vertex never moves less than its own push. Around each ring, a push
    falls off in a straight line with the distance along the ring. The
    rings are ordered from the outermost inward, and each ring takes at
    least the next inner ring's push, falling off with the distance between
    them.
    """
    out = []
    for points, push in zip(rings, pushes):
        step = np.linalg.norm(np.roll(points, -1, 0) - points, axis=1)
        along = np.concatenate([[0.0], np.cumsum(step)[:-1]])
        total = step.sum()
        gap = np.abs(along[:, None] - along[None, :])
        gap = np.minimum(gap, total - gap)
        out.append((push[None, :] * np.clip(1.0 - gap / PUSH_SPREAD, 0.0, None)).max(1))
    for r in range(len(out) - 2, -1, -1):
        reach = np.linalg.norm(rings[r] - rings[r + 1], axis=1)
        out[r] = np.maximum(out[r], out[r + 1] * np.clip(1.0 - reach / PUSH_SPREAD, 0.0, None))
    return out


def clip_eye_turns(poses: Path, node: bpy.types.Object) -> list[np.ndarray]:
    """The eye node's turns in the face clips, as world-space rotations away from its rest.

    Every TURN_FRAME_STEP-th frame of each clip counts. Turns within about
    0.1 degree of one already listed are left out.
    """
    clips = json.loads(Path(poses).read_text())["clips"]
    parent = np.array(node.parent.matrix_world.to_3x3().normalized()) if node.parent else np.eye(3)
    rest = np.array(node.matrix_local.to_3x3().normalized())
    seen, turns = set(), []
    for name, clip in clips.items():
        if name in TURN_SKIP:
            continue
        for frame in clip["nodes"].get(node.name, [])[::TURN_FRAME_STEP]:
            local = np.array(Quaternion(frame["rotation"]).to_matrix())
            turn = parent @ local @ rest.T @ parent.T
            key = tuple(np.round(turn, 3).ravel())
            if key not in seen:
                seen.add(key)
                turns.append(turn)
    return turns


def eye_rims(eye: dict, face_tree: BVHTree) -> None:
    """The opening's rim on the eyeball, the lids' front edge just outside it, and the lining rings.

    The rim's corners are rounded first, by a circle of CORNER_ROUND degrees.
    The rim stands RIM_LIFT off the eyeball, plus LOW_CLEAR at the bottom.
    The report says how much further out the eyeball reaches when the clips
    turn it.
    """
    eye["outline"], eye["corners_rounded"] = round_corners(eye["outline"], CORNER_ROUND)
    centre, sign, rim, ball = eye["centre"], eye["sign"], eye["outline"], eye["ball"]
    spoke = np.stack([np.cos(rim["turns"]), np.sin(rim["turns"])], 1)

    def node_ways(extra: float) -> np.ndarray:
        dirs = rim["middle"] + spoke * (rim["radius"] + extra)[:, None]
        return np.array([head_eyes.directions(np.array(a), np.array(e), sign) for a, e in dirs])

    ways = node_ways(0.0)
    on_ball = ball.hit(centre, ways)
    reach = on_ball.copy()
    for turn in eye["turns"]:
        reach = np.fmax(reach, ball.rotated(centre, turn).hit(centre, ways, miss=np.nan))
    # How much further out the turned eyeball reaches, in 30 degree steps around the opening (0 is her right).
    bins = np.round(np.degrees(np.angle(np.exp(1j * rim["turns"]))) / 30).astype(int) * 30 % 360
    eye["turn_reach_mm"] = {int(b): round(float((reach - on_ball)[bins == b].max()) * 1000, 2) for b in np.unique(bins)}
    eye["rim_points"] = centre + ways * (on_ball + RIM_LIFT + LOW_CLEAR * lowness(rim["turns"]))[:, None]
    front = []
    for way in node_ways(MARGIN_STEP):
        on_ball = ball.hit(centre, way)[0]
        hit = face_tree.ray_cast(Vector(centre), Vector(way), on_ball + FRONT_REACH)
        # A ray that grazes the side of the nose finds no lid nearby; the rim stands in for it.
        dist = hit[3] if hit[0] is not None else on_ball + RIM_LIFT
        front.append(centre + way * dist)
    eye["lid_front"] = np.array(front)
    eye["lining"] = []
    # The lining tucks under the lids above and below the opening. At the corners, where the lids meet, it goes
    # straight back into the eyeball, because there is no lid in front of it there.
    under_lid = np.sin(rim["turns"]) ** 2
    for tuck, sink in LINING:
        ways = node_ways(tuck * under_lid)
        eye["lining"].append(centre + ways * (ball.hit(centre, ways) - sink)[:, None])
    view = EyeView(centre, -sign)
    eye["view"] = view
    eye["rim_flat"] = view.flat(eye["rim_points"])
    eye["front_flat"] = view.flat(eye["lid_front"])
    eye["middle_flat"] = eye["rim_flat"].mean(0)


def wanted_edge(eye: dict, margin: float) -> np.ndarray:
    """The lids' front edge in the flat view, pushed outward from the opening's middle by `margin` metres."""
    way = eye["front_flat"] - eye["middle_flat"]
    way /= np.linalg.norm(way, axis=1)[:, None]
    return eye["front_flat"] + way * margin


def eye_region(mesh: bpy.types.Mesh, ids: np.ndarray, world: Matrix, kinds: np.ndarray, eye: dict) -> dict:
    """The faces of the subdivided head that the new eye area replaces.

    The region starts as the socket faces around the eye and grows by rings
    of faces until it is a disc whose edge, in the eye's flat view, lies at
    least EYE_MARGIN outside the lids' front edge all round. It works on the
    subdivided head before the wrap, where a ring of faces is about a
    millimetre wide.
    """
    co = np.array([(world @ v.co)[:] for v in mesh.vertices])
    centre = eye["centre"]
    seeds = {p.index for p in mesh.polygons if kinds[p.index] == KIND["socket"]
             and np.linalg.norm(np.array((world @ p.center)[:]) - centre) < SOCKET_REACH}
    want = wanted_edge(eye, EYE_MARGIN)
    rings = face_rings(mesh, ids, seeds, REGION_RINGS)
    first_node = {}
    for v in range(len(mesh.vertices)):
        first_node.setdefault(int(ids[v]), v)
    tried = []
    for k, faces in enumerate(rings):
        if k == 0:
            continue
        euler, loop = region_edge(mesh, ids, faces)
        if euler != 1 or loop is None:
            tried.append((k, len(faces), euler, None))
            continue
        inside = inside_polygon(want, eye["view"].flat(co[[first_node[n] for n in loop]]))
        tried.append((k, len(faces), euler, round(float(inside.mean()), 2)))
        if os.environ.get("HEAD_DEBUG"):
            np.save(f"{os.environ['HEAD_DEBUG']}/region-{eye['sign']:+.0f}-{k}.npy", eye["view"].flat(co[[first_node[n] for n in loop]]))
            np.save(f"{os.environ['HEAD_DEBUG']}/want-{eye['sign']:+.0f}.npy", want)
        if inside.all():
            return {"faces": faces, "rings": k, "seed_faces": len(seeds), "edge_nodes": len(loop)}
    raise RuntimeError(f"no ring of faces around the eye encloses the opening; seeds {len(seeds)}, "
                       f"rings (ring, faces, Euler number, share of the edge inside) {tried}")


def eye_patch(bm: bmesh.types.BMesh, eye: dict, snap: dict, layers: dict, groups: dict[str, int],
              face_tree: BVHTree) -> dict:
    """Cut one eye's region out of the skin and fill it with rings that end at the opening.

    The rings run from the hole's edge to the opening, along spokes from the
    opening's middle in the eye's flat view. The skin rings lie on the
    sculpt's face. The next ring is the front edge of the lids, just outside
    the opening. The rim ring lies on the eyeball at the opening's edge. Two
    lining rings fold back under the lids, into the eyeball, so no gap shows
    between the lids and the eyeball when the eye turns.
    """
    centre, sign, ball, view = eye["centre"], eye["sign"], eye["ball"], eye["view"]
    region_layer = layers["region"]
    kinds_layer = layers["kind"]
    deform = bm.verts.layers.deform.verify()
    uv_layer = bm.loops.layers.uv.verify()
    node_layer = bm.verts.layers.int.get("node")
    doomed = [f for f in bm.faces if f[region_layer] == eye["region_id"]]
    touched = {v for f in doomed for v in f.verts}
    bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    hole = [(e.verts[0], e.verts[1]) for e in bm.edges if e.is_boundary and e.verts[0] in touched and e.verts[1] in touched]
    edge = order_loop(hole)
    if edge is None:
        raise RuntimeError(f"the hole around the eye is not one closed loop ({len(hole)} edges)")
    middle = eye["middle_flat"]
    polygon = view.flat(np.array([v.co[:] for v in edge]))
    twice_area = np.sum(polygon[:, 0] * np.roll(polygon[:, 1], -1) - np.roll(polygon[:, 0], -1) * polygon[:, 1])
    if twice_area < 0:
        edge, polygon = edge[::-1], polygon[::-1]
    e_turn = np.mod(np.arctan2(polygon[:, 1] - middle[1], polygon[:, 0] - middle[0]), 2 * np.pi)
    first = int(np.argmin(e_turn))
    edge = edge[first:] + edge[:first]
    polygon = np.roll(polygon, -first, 0)
    e_turn = np.unwrap(np.roll(e_turn, -first))
    front = eye["front_flat"]
    gap = [float(np.min(np.linalg.norm(polygon - p, axis=1))) for p in front]
    inside = inside_polygon(front, polygon)

    # Where each spoke from the opening's middle crosses the hole's edge.
    spoke = front - middle
    reach = np.linalg.norm(spoke, axis=1)
    spoke /= reach[:, None]
    edge_xyz = np.array([v.co[:] for v in edge])
    outer = np.zeros_like(front)
    outer_xyz = np.zeros((len(front), 3))
    for k, way in enumerate(spoke):
        best = None
        for idx, (a, b) in enumerate(zip(polygon, np.roll(polygon, -1, 0))):
            m = np.array([[way[0], a[0] - b[0]], [way[1], a[1] - b[1]]])
            if abs(np.linalg.det(m)) < 1e-14:
                continue
            r, t = np.linalg.solve(m, a - middle)
            if r > reach[k] and 0 <= t <= 1 and (best is None or r < best[0]):
                best = (r, idx, t)
        if best is None:
            raise RuntimeError("a spoke from the opening's middle does not meet the hole's edge")
        r, idx, t = best
        outer[k] = middle + way * r
        outer_xyz[k] = edge_xyz[idx] + (edge_xyz[(idx + 1) % len(edge)] - edge_xyz[idx]) * t
    spoke_turn = np.mod(np.arctan2(spoke[:, 1], spoke[:, 0]), 2 * np.pi)
    # The spokes must run the same way round as the hole's edge, and start at the same angle.
    order = np.arange(len(spoke))
    if np.unwrap(spoke_turn)[-1] < np.unwrap(spoke_turn)[0]:
        order = order[::-1]
    order = np.roll(order, -int(np.argmin(spoke_turn[order])))
    spoke, outer, outer_xyz, front, spoke_turn = spoke[order], outer[order], outer_xyz[order], front[order], spoke_turn[order]
    lid_front = eye["lid_front"][order]
    rim_points = eye["rim_points"][order]
    lining = [points[order] for points in eye["lining"]]
    turns = eye["outline"]["turns"][order]

    def on_skin(t: float) -> np.ndarray:
        """A skin ring a share `t` of the way from the hole's edge to the lid front."""
        flat = outer + (front - outer) * t
        guess = outer_xyz + (lid_front - outer_xyz) * t
        out = guess.copy()
        for k, start in enumerate(view.start(flat)):
            hit = face_tree.ray_cast(Vector(start), Vector(-view.toward), 0.2)
            # A ray that misses, or lands far from the straight line between the two ends, takes the sculpt's point
            # nearest to the straight line instead. Near the temple the face turns away from the view, and the
            # straight line itself runs several millimetres above the skin.
            if hit[0] is None or np.linalg.norm(np.array(hit[0]) - guess[k]) >= SKIN_JUMP:
                hit = face_tree.find_nearest(Vector(guess[k]))
            if hit[0] is not None:
                out[k] = np.array(hit[0])
        return out

    rings, ring_kind, ring_share = [], [], []
    for t in SKIN_RINGS:
        rings.append(on_skin(t))
        ring_kind.append(KIND["lid skin"])
        ring_share.append(t)
    rings.append(lid_front)
    ring_kind.append(KIND["lid skin"])
    ring_share.append(1.0)
    rings.append(rim_points)
    ring_kind.append(KIND["lid skin"])
    ring_share.append(1.0)
    rim_index = len(rings) - 1
    for points in lining:
        rings.append(points)
        ring_kind.append(KIND["lining"])
        ring_share.append(1.0)

    # The upper lid's skin lies at least LID_HIDE outside the blink sheet, so the sheet stays hidden at rest. The push
    # fades out over PUSH_SPREAD, so the lid does not end in a step where the sheet ends.
    skin_count = len(rings) - len(lining)
    pushes = []
    for r in range(skin_count):
        _, rho, _ = eye["frame"].to_local(rings[r])
        want = sheet_rho(eye["lid"], eye["frame"], rings[r]) + LID_HIDE
        pushes.append(np.clip(np.nan_to_num(want - rho, nan=0.0), 0.0, None))
    own_push = np.concatenate(pushes)
    rise = np.clip(np.degrees(np.arcsin(np.clip(np.sin(turns), 0.0, 1.0))) / PUSH_RISE, 0.0, 1.0)
    push_most = PUSH_CORNER + (PUSH_TOP - PUSH_CORNER) * rise
    pushes = [np.minimum(push, push_most) for push in pushes]
    pushes = spread_push(rings[:skin_count], pushes)
    for r in range(skin_count):
        push = pushes[r]
        if push.any():
            x, _, _ = eye["frame"].to_local(rings[r])
            radial = rings[r] - eye["frame"].pivot - np.outer(x, eye["frame"].axis)
            radial /= np.linalg.norm(radial, axis=1)[:, None]
            rings[r] = rings[r] + radial * push[:, None]
    ring_pushes = list(pushes)
    pushes = np.concatenate(pushes)

    # Bone links of the new vertices.
    lid_bone = "f_llweye_g" if sign > 0 else "f_rlweye_g"
    low = lowness(turns)
    made_rings = []
    inherited_lid = []
    for r, points in enumerate(rings):
        links = game_mesh.transfer(snap, points)
        made = []
        for k, p in enumerate(points):
            v = bm.verts.new(Vector(p))
            v[node_layer] = -1
            # The lower lid bone's weight is set outright, so that it changes smoothly around the rim and outward.
            # The other bones share the rest in their inherited proportions.
            if r == rim_index:
                inherited_lid.append(links[k].get(lid_bone, 0.0))
            weights = {n: w for n, w in links[k].items() if w > 1e-4 and n != lid_bone}
            want_lid = LOWER_LID * low[k] * ring_share[r]
            rest = sum(weights.values())
            if rest > 0:
                weights = {n: w * (1.0 - want_lid) / rest for n, w in weights.items()}
            else:
                weights = {"head_g": 1.0 - want_lid}
            if want_lid > 0:
                weights[lid_bone] = want_lid
            for n, w in weights.items():
                if n in groups:
                    v[deform][groups[n]] = w
            made.append(v)
        made_rings.append(made)
    bm.verts.ensure_lookup_table()
    new_faces = []

    def add_face(verts: list, kind: int) -> None:
        try:
            face = bm.faces.new(verts)
        except ValueError:
            return
        face[kinds_layer] = kind
        face[region_layer] = 0
        face.smooth = True
        for loop in face.loops:
            p = np.array(loop.vert.co)
            loop[uv_layer].uv = (0.5 + (p[0] - centre[0]) * 8, 0.5 + (p[2] - centre[2]) * 8)
        new_faces.append(face)

    # Zip the hole's edge to the first ring.
    n = len(spoke)
    first_ring = made_rings[0]
    ring_turn = np.unwrap(spoke_turn)
    if ring_turn[-1] < ring_turn[0]:
        raise RuntimeError("the opening's outline runs the wrong way round")
    while ring_turn[0] < e_turn[0] - np.pi:
        ring_turn += 2 * np.pi
    while ring_turn[0] > e_turn[0] + np.pi:
        ring_turn -= 2 * np.pi
    i = j = 0
    m = len(edge)
    while i < m or j < n:
        b_next = e_turn[i + 1] if i + 1 < m else e_turn[0] + 2 * np.pi
        r_next = ring_turn[j + 1] if j + 1 < n else ring_turn[0] + 2 * np.pi
        if j >= n or (i < m and b_next <= r_next):
            add_face([edge[i % m], edge[(i + 1) % m], first_ring[j % n]], KIND["lid skin"])
            i += 1
        else:
            add_face([edge[i % m], first_ring[(j + 1) % n], first_ring[j % n]], KIND["lid skin"])
            j += 1
    for r in range(len(made_rings) - 1):
        a, b = made_rings[r], made_rings[r + 1]
        for k in range(n):
            add_face([a[k], a[(k + 1) % n], b[(k + 1) % n], b[k]], ring_kind[r + 1])
    # Even out the join of the skin rings with the old skin. The upper lid's points that were pushed out over the
    # blink sheet stay where they are.
    frozen = {v for r in range(len(SKIN_RINGS)) for v, push in zip(made_rings[r], ring_pushes[r]) if push > 0}
    join = settle_join(bm, edge, made_rings[:len(SKIN_RINGS)], face_tree, frozen)
    new_faces = [f for f in new_faces if f.is_valid]
    # Point the new faces toward the viewer, like the skin around them.
    votes = 0
    for f in new_faces:
        if f[kinds_layer] == KIND["lid skin"]:
            f.normal_update()
            votes += 1 if np.array(f.normal) @ view.toward > 0 else -1
    if votes < 0:
        bmesh.ops.reverse_faces(bm, faces=new_faces)
    join |= untangle_join(join.pop("loose"), face_tree, kinds_layer)
    bm.verts.ensure_lookup_table()
    return {
        "rim_verts": made_rings[rim_index],
        "skin_ring_verts": [v for ring in made_rings[:rim_index] for v in ring if v.is_valid],
        "held_verts": [v for ring in made_rings[rim_index:] for v in ring if v.is_valid],
        "rim_points": rings[rim_index],
        "turns": turns,
        "hole_edge_vertices": m,
        "faces_removed": len(doomed),
        "new_faces": len(new_faces),
        "hole_gap_mm": [round(min(gap) * 1000, 2), round(float(np.median(gap)) * 1000, 2)],
        "original_lower_lid_weight_at_rim": [round(float(np.median(inherited_lid)), 3), round(float(np.max(inherited_lid)), 3)],
        "upper_lid_push_mm": {"points_needed": int((own_push > 0).sum()), "points_after_spreading": int((pushes > 0).sum()),
                              "largest": round(float(pushes.max()) * 1000, 2)},
        "lid_edge_inside_hole": round(float(inside.mean()), 3),
        "join": join,
    }


def smooth_eye_weights(bm: bmesh.types.BMesh, loose: list, held: list) -> dict:
    """Even out the bone weights where an eye patch meets the old skin.

    The patch's skin rings took their weights from the original head's
    nearest faces, and the old skin around them kept its own. The two can
    differ by half the weight of a brow bone, which creases the skin when
    the brow moves. The skin rings in `loose` and the old skin within
    EYE_WEIGHT_RINGS rings of them move EYE_WEIGHT_SHARE of the way toward
    the average of their neighbours, each counted by one over its distance,
    over EYE_WEIGHT_ROUNDS rounds. The rim and the lining in `held`, and the
    old skin one ring further out, keep their weights.
    """
    deform = bm.verts.layers.deform.verify()
    held = set(held)
    free = {v for v in loose if v.is_valid} - held
    front = set(free)
    for _ in range(EYE_WEIGHT_RINGS):
        front = {e.other_vert(v) for v in front for e in v.link_edges} - free - held
        free |= front
    weights = {v: dict(v[deform].items()) for v in free}
    for v in free:
        for e in v.link_edges:
            o = e.other_vert(v)
            if o not in weights:
                weights[o] = dict(o[deform].items())
    near = {v: [(e.other_vert(v), 1.0 / max(e.calc_length(), 1e-4)) for e in v.link_edges] for v in free}
    largest = 0.0
    for _ in range(EYE_WEIGHT_ROUNDS):
        new = {}
        for v in free:
            total = sum(w for _, w in near[v])
            mean: dict = {}
            for o, w in near[v]:
                for g, x in weights[o].items():
                    mean[g] = mean.get(g, 0.0) + x * w / total
            mixed = {g: weights[v].get(g, 0.0) + EYE_WEIGHT_SHARE * (mean.get(g, 0.0) - weights[v].get(g, 0.0))
                     for g in set(weights[v]) | set(mean)}
            new[v] = {g: x for g, x in mixed.items() if x > 1e-4}
        weights.update(new)
    for v in free:
        before = dict(v[deform].items())
        total = sum(weights[v].values())
        v[deform].clear()
        for g, x in weights[v].items():
            v[deform][g] = x / total
        largest = max(largest, max(abs(before.get(g, 0.0) - weights[v].get(g, 0.0) / total) for g in set(before) | set(weights[v])))
    return {"vertices": len(free), "largest_change": round(largest, 3)}


def settle_join(bm: bmesh.types.BMesh, edge: list, rings: list[list], face_tree: BVHTree, frozen: set | None = None) -> dict:
    """Even out the join between a new patch and the old skin, and weld its slivers.

    `edge` is the cut's edge in the old skin, and `rings` are the patch's
    loose rings, the outermost first. The loose rings and the old skin
    within JOIN_RINGS rings of the edge move halfway toward the middle of
    their neighbours and back onto the sculpt, JOIN_ROUNDS times. Vertices
    in `frozen` stay where they are. Then two vertices of the join closer
    than JOIN_WELD become one. A ring's vertex merges into the old skin, a
    ring further out, or a vertex of the patch beyond the loose rings, so
    that the old skin stays.
    """
    frozen = frozen or set()
    node_layer = bm.verts.layers.int.get("node")
    ring_index = {v: r for r, ring in enumerate(rings) for v in ring}
    old = set(edge)
    for _ in range(JOIN_RINGS):
        old |= {e.other_vert(v) for v in old for e in v.link_edges if e.other_vert(v)[node_layer] >= 0}
    loose = (set(ring_index) | old) - frozen
    start = {v: Vector(v.co) for v in loose}
    for _ in range(JOIN_ROUNDS):
        moved = {}
        for v in loose:
            around = [e.other_vert(v).co for e in v.link_edges]
            moved[v] = v.co.lerp(sum(around, Vector()) / len(around), 0.5)
        for v, co in moved.items():
            hit = face_tree.find_nearest(co)
            v.co = hit[0] if hit[0] is not None else co
    shift = max((v.co - start[v]).length for v in loose)
    weld: dict = {}
    targets: set = set()
    for v in list(ring_index) + list(old):
        if v in targets or v in weld or v in frozen:
            continue
        for e in v.link_edges:
            other = e.other_vert(v)
            if e.calc_length() >= JOIN_WELD or other in weld:
                continue
            if v in ring_index and other in ring_index and ring_index[other] > ring_index[v]:
                continue
            if v not in ring_index and other not in old:
                continue
            weld[v] = other
            targets.add(other)
            break
    if weld:
        bmesh.ops.weld_verts(bm, targetmap=weld)
    return {"loose": {v for v in loose if v.is_valid}, "join_vertices_relaxed": len(loose),
            "join_largest_shift_mm": round(shift * 1000, 2), "join_vertices_welded": len(weld)}


def untangle_join(loose: set, face_tree: BVHTree, kinds_layer, reach: float = math.inf) -> dict:
    """Untangle a join after its faces have their final direction.

    A skin face of the join that faces against the sculpt, with its middle
    within `reach` of the sculpt, moves its loose corners to the middle of
    their neighbours and back onto the sculpt, up to JOIN_UNTANGLE times.
    """
    skin_kinds = (KIND["skin"], KIND["lip skin"], KIND["lid skin"])
    faces = {f for v in loose for f in v.link_faces if f[kinds_layer] in skin_kinds}

    def backward() -> list:
        out = []
        for f in faces:
            f.normal_update()
            hit = face_tree.find_nearest(f.calc_center_median())
            if hit[0] is not None and hit[3] <= reach and f.normal.dot(hit[1]) < 0.0:
                out.append(f)
        return out

    moves = 0
    for _ in range(JOIN_UNTANGLE):
        wrong = backward()
        if not wrong:
            break
        for v in {v for f in wrong for v in f.verts if v in loose}:
            around = [e.other_vert(v).co for e in v.link_edges]
            hit = face_tree.find_nearest(sum(around, Vector()) / len(around))
            if hit[0] is not None:
                v.co = hit[0]
                moves += 1
    left = backward()
    return {"join_moves_to_untangle": moves, "join_faces_still_backward": len(left),
            "join_backward_at_mm": [[round(c * 1000, 1) for c in f.calc_center_median()] for f in left[:8]]}


def sheet_faces(columns: int, flipped: bool) -> list[list[int]]:
    """The quads of a blink sheet with `columns` columns of LID_ROWS points each."""
    faces = []
    for j in range(columns - 1):
        for i in range(LID_ROWS - 1):
            a = j * LID_ROWS + i
            b = (j + 1) * LID_ROWS + i
            faces.append([b, b + 1, a + 1, a] if flipped else [a, a + 1, b + 1, b])
    return faces


def build_lid(frame: head_eyes.LidFrame, upper_rim: np.ndarray, balls: list, opening: np.ndarray) -> dict:
    """The blink sheet around the lid node's axis, in world space.

    The sheet is a grid of LID_COLUMNS columns along the axis and LID_ROWS
    rows. It starts LID_EDGE above the upper rim and spans LID_SPAN upward.
    Each grid point lies LID_GAP outside every eyeball surface that it can
    pass while the lid turns down by up to LID_TURN, with the eye turned to
    any of the angles in `balls`. Only the eyeball that shows through the
    opening counts: `opening` is the rim seen from the front (x, z), and the
    eyeball behind the skin may touch the sheet unseen. The distances are
    smoothed, and never drop below what that clearance needs. After the
    skin is built, tuck_lid pulls in the points that still show.
    """
    middle = opening.mean(0)
    way_out = opening - middle
    opening = opening + way_out / np.linalg.norm(way_out, axis=1)[:, None] * OPENING_GROW
    rx, rrho, rtheta = frame.to_local(upper_rim)
    order = np.argsort(rx)
    xs = np.linspace(rx.min() - LID_WIDEN, rx.max() + LID_WIDEN, LID_COLUMNS)
    theta_rim = np.interp(xs, rx[order], rtheta[order])
    rho_rim = np.interp(xs, rx[order], rrho[order])
    thetas = theta_rim[:, None] + LID_EDGE + LID_SPAN * np.linspace(0.0, 1.0, LID_ROWS)[None, :]
    sweep = np.radians(np.arange(0.0, math.degrees(LID_TURN) + 1e-6, 1.0))
    need = np.zeros((LID_COLUMNS, LID_ROWS))
    for j, x in enumerate(xs):
        start = frame.pivot + frame.axis * x
        angles = (thetas[j][:, None] - sweep[None, :]).ravel()
        ways = np.outer(np.cos(angles), frame.ahead) + np.outer(np.sin(angles), frame.up)
        reach = np.zeros(len(angles))
        for ball in balls:
            s_hit = ball.hit(start, ways, miss=np.nan)
            points = start + ways * np.nan_to_num(s_hit)[:, None]
            shown = inside_polygon(points[:, [0, 2]], opening) & np.isfinite(s_hit)
            reach = np.fmax(reach, np.where(shown, s_hit, np.nan))
        reach = np.nan_to_num(reach, nan=0.0).reshape(LID_ROWS, len(sweep)).max(1)
        need[j] = np.where(reach > 0, reach + LID_GAP, rho_rim[j])
    rho = need.copy()
    for _ in range(4):
        padded = np.pad(rho, 1, mode="edge")
        smooth = sum(padded[1 + dj:1 + dj + LID_COLUMNS, 1 + di:1 + di + LID_ROWS]
                     for dj in (-1, 0, 1) for di in (-1, 0, 1)) / 9.0
        rho = np.maximum(smooth, need)
    verts = np.array([frame.to_world(np.array(x), np.array(rho[j, i]), np.array(thetas[j, i]))
                      for j, x in enumerate(xs) for i in range(LID_ROWS)])
    faces = sheet_faces(LID_COLUMNS, False)
    # Point the faces away from the axis.
    pts = verts[faces[len(faces) // 2]]
    normal = np.cross(pts[1] - pts[0], pts[2] - pts[0])
    radial = pts.mean(0) - frame.pivot
    radial -= frame.axis * (radial @ frame.axis)
    flipped = bool(normal @ radial < 0)
    faces = sheet_faces(LID_COLUMNS, flipped)
    uv = np.array([[j / (LID_COLUMNS - 1), i / (LID_ROWS - 1)] for j in range(LID_COLUMNS) for i in range(LID_ROWS)])
    standoff = rho[:, 0] - rho_rim
    return {"verts": verts, "faces": faces, "uv": uv, "xs": xs, "thetas": thetas, "rho": rho, "flipped": flipped,
            "info": {"columns": LID_COLUMNS, "rows": LID_ROWS,
                     "rho_mm": [round(float(rho.min()) * 1000, 2), round(float(rho.max()) * 1000, 2)],
                     "edge_outside_rim_mm": [round(float(np.median(standoff)) * 1000, 2), round(float(standoff.max()) * 1000, 2)]}}


def tuck_lid(lid: dict, frame: head_eyes.LidFrame, skin: BVHTree, ways: list[np.ndarray]) -> dict:
    """Pull in the blink sheet's points that the finished skin does not hide at rest.

    The lid's turning axis runs close to the eye's corners, where the upper
    rim lies only about 3 mm from it. To clear the eyeball while it turns,
    the sheet's ends would need about twice that, which puts them in front
    of the skin at the corners. Each point that a ray toward the viewer,
    from any of `ways`, can leave without meeting the skin moves toward the
    axis in steps of TUCK_STEP, down to TUCK_LEAST, until the skin hides it.
    The eyeball may then touch the sheet at the corners during a blink.
    """
    ways = [w / np.linalg.norm(w) for w in ways]
    rho = lid["rho"].copy()

    def shown(point: np.ndarray) -> bool:
        return any(skin.ray_cast(Vector(point + w * 5e-5), Vector(w), 0.3)[0] is None for w in ways)

    moved, largest = 0, 0.0
    pulled = np.zeros(rho.shape, bool)
    for j, x in enumerate(lid["xs"]):
        for i in range(LID_ROWS):
            start = rho[j, i]
            while rho[j, i] > TUCK_LEAST and shown(frame.to_world(np.array(x), np.array(rho[j, i]), np.array(lid["thetas"][j, i]))):
                rho[j, i] -= TUCK_STEP
            if rho[j, i] < start:
                moved += 1
                pulled[j, i] = True
                largest = max(largest, start - rho[j, i])
    # Next to a pulled-in point, a point never stands further out than the average of its neighbours, so that the
    # sheet's pulled-in ends stay smooth. The rest of the sheet keeps its shape.
    near = np.pad(pulled, 1)
    near = sum(near[1 + dj:1 + dj + LID_COLUMNS, 1 + di:1 + di + LID_ROWS] for dj in (-1, 0, 1) for di in (-1, 0, 1)) > 0
    for _ in range(2):
        padded = np.pad(rho, 1, mode="edge")
        smooth = sum(padded[1 + dj:1 + dj + LID_COLUMNS, 1 + di:1 + di + LID_ROWS]
                     for dj in (-1, 0, 1) for di in (-1, 0, 1)) / 9.0
        rho = np.where(near, np.minimum(rho, smooth), rho)
    # Near the corners the lid's axis itself can lie in front of the skin, so a point there stays in view however far
    # it is pulled in. Each end column of the sheet then moves toward its neighbour, along the axis and in its
    # distance from the axis, in tenths of the way, until the skin hides it. At worst it lies on the neighbour.
    xs = np.array(lid["xs"], dtype=float)
    thetas = lid["thetas"]
    shortened = []
    for end, inner in ((0, 1), (LID_COLUMNS - 1, LID_COLUMNS - 2)):
        x0, rho0 = xs[end], rho[end].copy()
        share = 0.0
        while share < 1.0 and any(shown(frame.to_world(np.array(xs[end]), np.array(rho[end, i]), np.array(thetas[end, i])))
                                  for i in range(LID_ROWS)):
            share = min(share + 0.1, 1.0)
            xs[end] = x0 + (xs[inner] - x0) * share
            rho[end] = rho0 + (rho[inner] - rho0) * share
            thetas[end] = thetas[end] + (thetas[inner] - thetas[end]) * share
        shortened.append(round(abs(float(xs[end] - x0)) * 1000, 2))
    # An end column that came to lie on its neighbour is left out.
    keep = [j for j in range(LID_COLUMNS)
            if not ((j == 0 and abs(xs[0] - xs[1]) < 1e-7) or (j == LID_COLUMNS - 1 and abs(xs[-1] - xs[-2]) < 1e-7))]
    lid["xs"] = xs
    lid["rho"] = rho
    lid["verts"] = np.array([frame.to_world(np.array(xs[j]), np.array(rho[j, i]), np.array(thetas[j, i]))
                             for j in keep for i in range(LID_ROWS)])
    lid["uv"] = np.array([lid["uv"][j * LID_ROWS + i] for j in keep for i in range(LID_ROWS)])
    lid["faces"] = sheet_faces(len(keep), lid["flipped"])
    lid["columns_kept"] = keep
    return {"points_pulled_in": moved, "largest_mm": round(float(largest) * 1000, 2), "ends_shortened_mm": shortened}


def sheet_rho(lid: dict, frame: head_eyes.LidFrame, points: np.ndarray) -> np.ndarray:
    """The blink sheet's distance from its axis at each point's place along the axis and angle about it.

    Points below the sheet's lowest row, by up to LID_BELOW, take the lowest
    row's distance. Points outside the sheet give NaN.
    """
    x, _, theta = frame.to_local(points)
    xs, thetas, rho = lid["xs"], lid["thetas"], lid["rho"]
    out = np.full(len(points), np.nan)
    for k in range(len(points)):
        if not xs[0] <= x[k] <= xs[-1]:
            continue
        j = min(int(np.searchsorted(xs, x[k])) - 1, len(xs) - 2)
        j = max(j, 0)
        f = (x[k] - xs[j]) / (xs[j + 1] - xs[j])
        values = []
        for col in (j, j + 1):
            t = thetas[col]
            if theta[k] > t[-1] or theta[k] < t[0] - LID_BELOW:
                values = []
                break
            values.append(np.interp(theta[k], t, rho[col]))
        if values:
            out[k] = values[0] * (1 - f) + values[1] * f
    return out


def hidden_share(lid_points: np.ndarray, skin: BVHTree, ways: list[np.ndarray]) -> dict:
    """How many blink sheet points the skin hides from each viewing direction."""
    out = {}
    for name, way in ways:
        way = way / np.linalg.norm(way)
        shown = 0
        for p in lid_points:
            hit = skin.ray_cast(Vector(p + way * 0.00005), Vector(way), 0.3)
            if hit[0] is None:
                shown += 1
        out[name] = shown
    return out


def lids_in_ball(poser: "head_pose.Poser", rest_points: np.ndarray, near: dict, eye_nodes: dict, clips: tuple,
                 kind_of: np.ndarray, centres: dict) -> dict:
    """How deep the skin around each eye sinks into the eyeball during the face clips.

    `near` holds, for each eye, the head's vertices within EYE_NEAR of the
    eye's centre. Only those that lie outside the eyeball at rest count.
    Each clip is posed at up to CLIP_SAMPLES frames spread over its length.
    A vertex counts as sunk when it lies more than SINK_LEAST inside the
    eyeball.
    """
    balls = {}
    for side, obj in eye_nodes.items():
        part = bmesh.new()
        part.from_mesh(obj.data)
        balls[side] = BVHTree.FromBMesh(part)
        part.free()

    def depth(side: str, points: np.ndarray) -> np.ndarray:
        inverse = np.linalg.inv(np.array(eye_nodes[side].matrix_world))
        local = points @ inverse[:3, :3].T + inverse[:3, 3]
        out = np.empty(len(local))
        for k, q in enumerate(local):
            loc, normal, _, _ = balls[side].find_nearest(Vector(q))
            out[k] = (Vector(q) - loc).dot(normal)
        return out

    poser.reset()
    outside = {side: idx[depth(side, rest_points[idx]) > 0] for side, idx in near.items()}
    result = {}
    for clip in clips:
        if clip not in poser.clips:
            continue
        nodes = poser.clips[clip]["nodes"]
        count = len(nodes["head_g"]) if "head_g" in nodes else len(next(iter(nodes.values())))
        sunk = {side: set() for side in near}
        deepest = {side: (0.0, 0) for side in near}
        for index in np.unique(np.linspace(0, count - 1, min(count, CLIP_SAMPLES)).astype(int)):
            posed = poser.skinned(poser.frame(clip, int(index)), rest_points)
            for side, idx in outside.items():
                d = depth(side, posed[idx])
                sunk[side] |= set(idx[d < -SINK_LEAST].tolist())
                if d.min() < deepest[side][0]:
                    deepest[side] = (float(d.min()), int(index))
        poser.reset()
        result[clip] = {side: {"vertices_sunk": len(sunk[side]), "deepest_mm": round(-deepest[side][0] * 1000, 2),
                               "at_frame": deepest[side][1]} for side in near}
        if os.environ.get("HEAD_DEBUG"):
            for side in near:
                result[clip][side]["kinds_and_places_mm"] = sorted(
                    (int(kind_of[v]), round(float(rest_points[v][0] - centres[side][0]) * 1000, 1),
                     round(float(rest_points[v][2] - centres[side][2]) * 1000, 1)) for v in sunk[side])
    return result


def visible_ball(skin: BVHTree, lid: BVHTree, ball: BVHTree, lo: np.ndarray, hi: np.ndarray, step: float) -> int:
    """How many front-view rays over a box (x, z) first meet the eyeball rather than the skin or the lid."""
    count = 0
    for x in np.arange(lo[0], hi[0], step):
        for z in np.arange(lo[1], hi[1], step):
            origin, way = Vector((x, 0.3, z)), Vector((0, -1, 0))
            hits = [(t.ray_cast(origin, way, 0.5), name) for t, name in ((skin, "skin"), (lid, "lid"), (ball, "ball"))]
            hits = [(h[3], name) for h, name in hits if h[0] is not None]
            if hits and min(hits)[1] == "ball":
                count += 1
    return count


def lining_seen(head: bpy.types.Object, kinds: np.ndarray, eye: dict, ball: BVHTree) -> dict:
    """How many rays at an eye meet the lining before the skin or the eyeball.

    The rays aim at points 0.3 mm apart over a box 32 mm wide and 20 mm tall
    around the opening, from five directions.
    """
    world = head.matrix_world
    verts = [world @ v.co for v in head.data.vertices]
    tree = BVHTree.FromPolygons(verts, [list(p.vertices) for p in head.data.polygons])
    centre, outward = eye["centre"], np.array([-eye["sign"], 0.0, 0.0])
    out = {}
    for name, way in (("front", np.array([0.0, 1.0, 0.0])), ("outward 30 degrees", 0.58 * outward + np.array([0.0, 1.0, 0.0])),
                      ("inward 30 degrees", -0.58 * outward + np.array([0.0, 1.0, 0.0])),
                      ("from 20 degrees above", np.array([0.0, 0.94, 0.34])), ("from 20 degrees below", np.array([0.0, 0.94, -0.34]))):
        way = way / np.linalg.norm(way)
        seen, at = 0, []
        for x in np.arange(-0.016, 0.016, 0.0003):
            for z in np.arange(-0.010, 0.010, 0.0003):
                origin = Vector(centre + np.array([x, 0.0, z]) + way * 0.05)
                hit = tree.ray_cast(origin, Vector(-way), 0.1)
                if hit[0] is None or kinds[hit[2]] != KIND["lining"]:
                    continue
                b = ball.ray_cast(origin, Vector(-way), 0.1)
                if b[0] is None or b[3] > hit[3]:
                    seen += 1
                    at.append(np.array(hit[0]))
        out[name] = seen
        if at:
            out[f"{name} middle_mm"] = [round(float(v) * 1000, 1) for v in np.mean(at, 0)]
    return out


def folds(head: bpy.types.Object, face: BVHTree, kinds: np.ndarray) -> dict:
    """Skin faces that face against the sculpt: their normal and the sculpt's normal at the nearest point disagree."""
    world = head.matrix_world
    turn = world.to_3x3()
    bad = []
    lip_skin = []
    for poly in head.data.polygons:
        if kinds[poly.index] not in (KIND["skin"], KIND["lip skin"]):
            continue
        centre = world @ poly.center
        loc, normal, _, dist = face.find_nearest(centre)
        if loc is None or dist > 0.004:
            continue
        if (turn @ poly.normal).normalized().dot(normal) < 0.0:
            bad.append(np.array(centre))
            if kinds[poly.index] == KIND["lip skin"]:
                lip_skin.append([round(float(v) * 1000, 1) for v in centre])
    clusters: list[list[np.ndarray]] = []
    for c in bad:
        for group in clusters:
            if np.linalg.norm(group[0] - c) < 0.006:
                group.append(c)
                break
        else:
            clusters.append([c])
    clusters.sort(key=len, reverse=True)
    return {"faces": len(bad), "in_lip_patch": len(lip_skin), "in_lip_patch_at_mm": lip_skin[:6], "clusters": [{"faces": len(g), "middle_mm": [round(float(v) * 1000, 1) for v in np.mean(g, 0)]}
                                             for g in clusters[:8]]}


# ---------------------------------------------------------------- the mouth


def split_lips(loop: list[int], pos: np.ndarray, lower_share: np.ndarray) -> dict:
    """Split the lip line into the upper and the lower lip, each running from her left corner to her right corner.

    The corners are the lip line's ends across the face. The lip whose nodes
    move less with the jaw and the lower lip bones is the upper lip.
    """
    loop = list(loop)
    xs = pos[loop, 0]
    left, right = int(np.argmin(xs)), int(np.argmax(xs))
    n = len(loop)
    one = [loop[(left + k) % n] for k in range((right - left) % n + 1)]
    other = [loop[(left - k) % n] for k in range((left - right) % n + 1)]
    share_one = float(np.mean(lower_share[one[1:-1]])) if len(one) > 2 else 0.0
    share_other = float(np.mean(lower_share[other[1:-1]])) if len(other) > 2 else 1.0
    upper, lower = (one, other) if share_one < share_other else (other, one)
    return {"upper": upper, "lower": lower, "corners": (loop[left], loop[right])}


def blend(a: dict, b: dict, s: float) -> dict:
    """Two sets of bone weights mixed, with a share `s` of the second."""
    out = {k: (1 - s) * w for k, w in a.items()}
    for k, w in b.items():
        out[k] = out.get(k, 0.0) + s * w
    return {k: w for k, w in out.items() if w > 1e-5}


def normalised(weights: dict) -> dict:
    """The four strongest bone weights, scaled to add up to 1."""
    top = [kv for kv in sorted(weights.items(), key=lambda kv: -kv[1])[:4] if kv[1] > 1e-4]
    total = sum(w for _, w in top)
    return {k: w / total for k, w in top} if total > 0 else {"head_g": 1.0}


class MouthView:
    """A flat view of the mouth's area, unrolled from an upright cylinder that follows the face.

    The cylinder is fitted to the sculpt's face across the lip line, from
    3.8 cm left of the middle to 3.8 cm right of it. `flat` gives a point's
    distance around the cylinder from straight ahead, and its height, both in
    metres. `cast` finds a surface from outside the cylinder, looking toward
    its axis. The face around the mouth turns about 40 degrees to the side at
    the mouth's corners, so a straight front view would squeeze the corners.
    """

    def __init__(self, face: BVHTree, height: float):
        points = []
        for x in np.arange(-0.038, 0.0381, 0.0025):
            hit = face.ray_cast(Vector((x, 0.3, height)), Vector((0, -1, 0)), 0.5)
            if hit[0] is not None:
                points.append((x, hit[0].y))
        points = np.array(points)
        a = np.c_[points, np.ones(len(points))]
        d, e, f = np.linalg.lstsq(a, -(points ** 2).sum(1), rcond=None)[0]
        self.axis = np.array([-d / 2, -e / 2])
        self.radius = float(np.sqrt(self.axis @ self.axis - f))

    def flat(self, points: np.ndarray) -> np.ndarray:
        p = np.atleast_2d(points)
        angle = np.arctan2(p[:, 0] - self.axis[0], p[:, 1] - self.axis[1])
        return np.stack([angle * self.radius, p[:, 2]], 1)

    def at(self, flat: np.ndarray) -> np.ndarray:
        """Points on the cylinder itself."""
        angle = flat[:, 0] / self.radius
        return np.stack([self.axis[0] + np.sin(angle) * self.radius, self.axis[1] + np.cos(angle) * self.radius,
                         flat[:, 1]], 1)

    def outward(self, points: np.ndarray) -> np.ndarray:
        p = np.atleast_2d(points)
        way = np.stack([p[:, 0] - self.axis[0], p[:, 1] - self.axis[1], np.zeros(len(p))], 1)
        return way / np.linalg.norm(way, axis=1)[:, None]

    def cast(self, tree: BVHTree, flat: np.ndarray) -> np.ndarray:
        """The first point of `tree` at each flat position, seen from outside, or NaN where there is none."""
        out = np.full((len(flat), 3), np.nan)
        for k, (u, v) in enumerate(flat):
            angle = u / self.radius
            way = np.array([math.sin(angle), math.cos(angle), 0.0])
            origin = np.array([self.axis[0], self.axis[1], v]) + way * (self.radius + 0.06)
            hit = tree.ray_cast(Vector(origin), Vector(-way), 0.12)
            if hit[0] is not None:
                out[k] = hit[0]
        return out


def resample(points: np.ndarray, view: MouthView, count: int, weights: list | None = None) -> dict:
    """`count` points spread evenly along a line in the flat view, with bone weights blended along the line."""
    flat = view.flat(points)
    arc = np.r_[0.0, np.cumsum(np.linalg.norm(np.diff(flat, axis=0), axis=1))]
    out, mixed = [], []
    for a in np.linspace(0.0, arc[-1], count):
        j = int(np.clip(np.searchsorted(arc, a, side="right") - 1, 0, len(arc) - 2))
        t = float((a - arc[j]) / max(arc[j + 1] - arc[j], 1e-12))
        out.append(points[j] * (1 - t) + points[j + 1] * t)
        if weights is not None:
            mixed.append(blend(weights[j], weights[j + 1], t))
    out = np.array(out)
    return {"points": out, "flat": view.flat(out), "length": float(arc[-1]), "weights": mixed}


def lip_guide(crease: dict, view: MouthView) -> dict:
    """The line both lips close on: the sculpt's crease, smoothed and moved CREASE_DEPTH inward.

    The crease's height is found in steps of 0.1 mm, so it is smoothed over
    about 1 mm along the mouth, which keeps the dip in the middle. The line
    has LIP_COLUMNS + 1 evenly spaced points from her left corner to her
    right corner.
    """
    points = np.stack([crease["x"], crease["y"], crease["z"]], 1)
    for _ in range(GUIDE_PASSES):
        points[1:-1] = 0.25 * points[:-2] + 0.5 * points[1:-1] + 0.25 * points[2:]
    points = points - view.outward(points) * CREASE_DEPTH
    return resample(points, view, LIP_COLUMNS + 1)


def lip_ring(upper: np.ndarray, lower: np.ndarray, up: float, down: float, side: float) -> np.ndarray:
    """One closed row around the lip line, in the flat view.

    `upper` and `lower` are the two lips' lines from her left corner to her
    right corner. The row lies `up` above the upper lip's line, `down` below
    the lower lip's line, and `side` beyond each corner. Around each corner
    the row is a quarter ellipse. The columns within LIP_CORNER plus the
    row's distance of a corner, measured along the line, spread evenly over
    that quarter ellipse and the start of the straight part, so the row
    rounds the corner with points about as far apart as elsewhere. The row
    runs from her left corner over the upper lip to her right corner, then
    back under the lower lip, LIP_COLUMNS * 2 points in all.
    """
    halves = []
    for line, sign, reach_out in ((upper, 1.0, up), (lower, -1.0, down)):
        tangent = np.gradient(line, axis=0)
        tangent /= np.linalg.norm(tangent, axis=1)[:, None]
        normal = sign * np.stack([-tangent[:, 1], tangent[:, 0]], 1)
        arc = np.r_[0.0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))]
        fan = LIP_CORNER + max(reach_out, side)
        straight = line + reach_out * normal
        points = straight.copy()
        for end in (0, len(line) - 1):
            out_way = -tangent[0] if end == 0 else tangent[-1]
            along = arc if end == 0 else arc[-1] - arc
            near = np.nonzero(along <= fan)[0]
            near = near[np.argsort(along[near])]
            phi = np.linspace(0.5 * math.pi, 0.0, 33)
            cap = line[end] + np.outer(side * np.sin(phi), out_way) + np.outer(reach_out * np.cos(phi), normal[end])
            piece = np.vstack([cap, straight[near]])
            seg = np.r_[0.0, np.cumsum(np.linalg.norm(np.diff(piece, axis=0), axis=1))]
            for k in near:
                target = along[k] / along[near[-1]] * seg[-1]
                points[k] = [np.interp(target, seg, piece[:, c]) for c in range(2)]
        halves.append(points)
    top, bottom = halves
    return np.concatenate([top, bottom[-2:0:-1]])


def lip_sides(lips: dict, pos: np.ndarray, edges: np.ndarray, skip: np.ndarray) -> np.ndarray:
    """Which lip each node of the original head belongs to: 1 for the upper lip, -1 for the lower lip.

    Each node takes the side of its nearest lip-line node, measured along the
    mesh without passing through the mouth pocket.
    """
    count = len(pos)
    nbr: list[list[tuple[int, float]]] = [[] for _ in range(count)]
    for a, b in edges:
        if skip[a] or skip[b]:
            continue
        length = float(np.linalg.norm(pos[a] - pos[b]))
        nbr[a].append((b, length))
        nbr[b].append((a, length))
    dist = np.full(count, np.inf)
    side = np.zeros(count)
    heap = []
    for chain, sign in ((lips["upper"], 1.0), (lips["lower"], -1.0)):
        for node in chain[1:-1]:
            dist[node] = 0.0
            side[node] = sign
            heap.append((0.0, node))
    heapq.heapify(heap)
    while heap:
        d, v = heapq.heappop(heap)
        if d > dist[v]:
            continue
        for w, length in nbr[v]:
            if d + length < dist[w]:
                dist[w] = d + length
                side[w] = side[v]
                heapq.heappush(heap, (d + length, w))
    return side


class OriginalSkin:
    """The subdivided original head before the wrap, with its bone weights, split by lip.

    The new lip patch takes its bone weights from here. A point of the upper
    lip only looks at the faces on the upper lip's side, and a point of the
    lower lip only at those on the lower lip's side, so that no point picks up
    the other lip's bones.
    """

    def __init__(self, pos: np.ndarray, polys: list[list[int]], kinds: np.ndarray, side: np.ndarray, weights: list[dict]):
        self.pos = pos
        self.polys = polys
        self.weights = weights
        skin = [k for k in range(len(polys)) if kinds[k] == KIND["skin"]]
        lean = {k: float(side[polys[k]].sum()) for k in skin}
        verts = [Vector(p) for p in pos]
        self.trees = {}
        for name, keep in (("all", skin), ("upper", [k for k in skin if lean[k] > 0]),
                           ("lower", [k for k in skin if lean[k] < 0])):
            self.trees[name] = (BVHTree.FromPolygons(verts, [polys[k] for k in keep]), keep)

    def weights_at(self, point: np.ndarray, side: str) -> dict:
        tree, faces = self.trees[side]
        loc, _, index, _ = tree.find_nearest(Vector(point))
        poly = self.polys[faces[index]]
        share = interpolate.poly_3d_calc([Vector(self.pos[i]) for i in poly], loc)
        out: dict[str, float] = {}
        for i, s in zip(poly, share):
            for name, w in self.weights[i].items():
                out[name] = out.get(name, 0.0) + s * w
        return out


def own_bones(weights: dict, side: str, strength: float) -> dict:
    """Bone weights with the other lip's bones taken out, by a share `strength`."""
    drop = LOWER_BONES if side == "upper" else UPPER_BONES
    kept = {k: w for k, w in weights.items() if k not in drop}
    total = sum(kept.values())
    kept = {k: w / total for k, w in kept.items()} if total > 0.05 else {("f_um_g" if side == "upper" else "f_jaw_g"): 1.0}
    return blend(weights, kept, strength)


def with_share(weights: dict, share: float, family: tuple, family_default: dict, rest_default: dict) -> dict:
    """Bone weights changed so that the bones in `family` together have a share `share`.

    Within the family, and within the other bones, each bone keeps its part
    of the mix. A group the vertex has no weight in takes its default.
    """
    jaw = {k: w for k, w in weights.items() if k in family}
    rest = {k: w for k, w in weights.items() if k not in family}
    if sum(jaw.values()) <= 1e-6:
        jaw = dict(family_default)
    if sum(rest.values()) <= 1e-6:
        rest = dict(rest_default)
    total_jaw, total_rest = sum(jaw.values()), sum(rest.values())
    out = {k: w * share / total_jaw for k, w in jaw.items()}
    for k, w in rest.items():
        out[k] = out.get(k, 0.0) + w * (1.0 - share) / total_rest
    return {k: w for k, w in out.items() if w > 1e-5}


def lower_lip_share(k: int) -> tuple[float, float]:
    """How much a column of the lower lip follows the jaw, and where it lies (-1 at her left corner, 1 at her right).

    The share is cos squared of the column's place, 1 in the middle and 0 at
    the corners. It is 0.5 halfway to a corner and 0.1 at four fifths of the
    way, as on the original head's lower lip.
    """
    q = 2.0 * (k if k <= LIP_COLUMNS else 2 * LIP_COLUMNS - k) / LIP_COLUMNS - 1.0
    return abs(math.cos(0.5 * math.pi * q)) ** LOWER_LIP_POWER, q


def column_side(k: int) -> str:
    return "corner" if k in (0, LIP_COLUMNS) else ("upper" if k < LIP_COLUMNS else "lower")


def lip_weights(original: OriginalSkin, chains: dict, view: MouthView, guide_flat: np.ndarray,
                rows_flat: list[np.ndarray]) -> dict:
    """Bone weights for the lip line and each fixed row of the new patch.

    The original head's own lip line is laid out like the new one: each lip
    from corner to corner in LIP_COLUMNS equal steps, with rows at the same
    distances from it. Each point of the new patch takes the weights of the
    original skin at the matching point, from the faces on its own lip's
    side. Within LIP_OWN[0] of the lip line, each lip keeps only its own
    bones, and this fades out by LIP_OWN[1]. Each corner's bone takes over
    fully at the corner and fades out over CORNER_FADE.
    """
    upper, lower = chains["upper"], chains["lower"]
    corners = (guide_flat[0], guide_flat[-1])
    corner_bones = ("f_lmc_g", "f_rmc_g")
    n = 2 * LIP_COLUMNS

    def at_corner(w: dict, point: np.ndarray) -> dict:
        dist = [float(np.linalg.norm(point - c)) for c in corners]
        k = int(np.argmin(dist))
        f = max(0.0, 1.0 - dist[k] / CORNER_FADE)
        return blend(w, {corner_bones[k]: 1.0}, f * f * (3 - 2 * f))

    contact = []
    for k in range(n):
        side = column_side(k)
        if side == "corner":
            w = {corner_bones[k // LIP_COLUMNS]: 1.0}
        elif side == "upper":
            w = at_corner(own_bones(upper["weights"][k], "upper", 1.0), guide_flat[k])
        else:
            share, q = lower_lip_share(k)
            w = own_bones(lower["weights"][n - k], "lower", 1.0)
            w = with_share(w, share, LOWER_BONES, {"f_llm_g": 0.5 * (1 - q), "f_rlm_g": 0.5 * (1 + q)},
                           {("f_lmc_g" if q < 0 else "f_rmc_g"): 1.0})
            w = at_corner(w, guide_flat[n - k])
        contact.append(normalised(w))
    rows = []
    for (up, down), flat in zip(zip(LIP_UP, LIP_DOWN), rows_flat):
        old_flat = lip_ring(upper["flat"], lower["flat"], up, down, 0.5 * (up + down))
        surface = view.cast(original.trees["all"][0], old_flat)
        missing = np.isnan(surface).any(1)
        surface[missing] = view.at(old_flat[missing])
        out = []
        for k in range(n):
            side = column_side(k)
            w = original.weights_at(surface[k], "all" if side == "corner" else side)
            if side != "corner":
                d = up if side == "upper" else down
                w = own_bones(w, side, float(np.clip((LIP_OWN[1] - d) / (LIP_OWN[1] - LIP_OWN[0]), 0.0, 1.0)))
            if side == "lower":
                share, q = lower_lip_share(k)
                w = with_share(w, share, LOWER_BONES, {"f_llm_g": 0.5 * (1 - q), "f_rlm_g": 0.5 * (1 + q)},
                               {("f_lmc_g" if q < 0 else "f_rmc_g"): 1.0})
            out.append(normalised(at_corner(w, flat[k])))
        rows.append(out)
    return {"contact": contact, "rows": rows}


def mouth_region(mesh: bpy.types.Mesh, ids: np.ndarray, pos: np.ndarray, kinds: np.ndarray, pocket: set[int],
                 view: MouthView, outline: np.ndarray) -> dict:
    """The faces of the wrapped head that the lip patch replaces.

    They are the mouth pocket, and every skin face in front whose corners all
    lie inside `outline` in the mouth's flat view and that joins the pocket.
    Holes are filled. Where the region's edge touches itself, the faces
    around that point join it, so that the edge is one loop.
    """
    flat = view.flat(pos)
    inside = inside_polygon(flat, outline)
    front = np.hypot(pos[:, 0] - view.axis[0], pos[:, 1] - view.axis[1]) > view.radius - 0.015
    candidates = set(pocket)
    for poly in mesh.polygons:
        corners = [int(ids[v]) for v in poly.vertices]
        if kinds[poly.index] == KIND["skin"] and inside[corners].all() and front[corners].all():
            candidates.add(poly.index)
    node_faces: dict[int, list[int]] = {}
    for f in candidates:
        for v in mesh.polygons[f].vertices:
            node_faces.setdefault(int(ids[v]), []).append(f)
    region, todo = set(pocket), list(pocket)
    while todo:
        f = todo.pop()
        for v in mesh.polygons[f].vertices:
            for g in node_faces[int(ids[v])]:
                if g not in region:
                    region.add(g)
                    todo.append(g)
    all_node_faces: dict[int, list[int]] = {}
    for poly in mesh.polygons:
        for v in poly.vertices:
            all_node_faces.setdefault(int(ids[v]), []).append(poly.index)
    pinches = 0
    euler = None
    for _ in range(8):
        region = fill_holes(mesh, ids, region)
        euler, loop = region_edge(mesh, ids, region)
        if loop is not None and euler == 1:
            return {"faces": region, "edge_nodes": loop, "pinches_opened": pinches}
        count_e: dict[tuple[int, int], int] = {}
        for f in region:
            cs = [int(ids[v]) for v in mesh.polygons[f].vertices]
            for a, b in zip(cs, cs[1:] + cs[:1]):
                key = (min(a, b), max(a, b))
                count_e[key] = count_e.get(key, 0) + 1
        degree: dict[int, int] = {}
        for (a, b), c in count_e.items():
            if c == 1:
                degree[a] = degree.get(a, 0) + 1
                degree[b] = degree.get(b, 0) + 1
        bad = [node for node, d in degree.items() if d > 2]
        if not bad:
            break
        pinches += len(bad)
        for node in bad:
            region |= set(all_node_faces[node])
    raise RuntimeError(f"the cut around the mouth is not a disc with one edge (Euler number {euler}, {len(region)} faces)")


def lip_patch(bm: bmesh.types.BMesh, mouth: dict, layers: dict, groups: dict[str, int], face_tree: BVHTree) -> dict:
    """Cut the mouth's area out of the skin and fill it with rows that run around the lip line.

    Every row is a closed loop of LIP_COLUMNS * 2 points: her left corner,
    the upper lip, her right corner, and the lower lip back. From the cut's
    edge inward come the blending rows, the fixed rows outside the lips, the
    lip line, and then the rows that turn in behind the lips and form the
    pocket. The upper and the lower lip have their own points along the lip
    line. These lie on top of each other at rest, and only the two corners
    are shared. A back wall closes the pocket's last row.
    """
    view = mouth["view"]
    region_layer, kinds_layer = layers["region"], layers["kind"]
    deform = bm.verts.layers.deform.verify()
    uv_layer = bm.loops.layers.uv.verify()
    node_layer = bm.verts.layers.int.get("node")
    names = {i: name.lower() for name, i in groups.items()}
    index_of = {name.lower(): i for name, i in groups.items()}
    n = 2 * LIP_COLUMNS

    def weights_of(v: bmesh.types.BMVert) -> dict:
        return {names[g]: w for g, w in v[deform].items() if g in names}

    doomed = [f for f in bm.faces if f[region_layer] == MOUTH_REGION]
    touched = {v for f in doomed for v in f.verts}
    bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    hole = [(e.verts[0], e.verts[1]) for e in bm.edges if e.is_boundary and e.verts[0] in touched and e.verts[1] in touched]
    edge = order_loop(hole)
    if edge is None:
        raise RuntimeError(f"the hole around the mouth is not one closed loop ({len(hole)} edges)")
    polygon = view.flat(np.array([v.co[:] for v in edge]))
    twice_area = np.sum(polygon[:, 0] * np.roll(polygon[:, 1], -1) - np.roll(polygon[:, 0], -1) * polygon[:, 1])
    if twice_area > 0:
        # The rows run clockwise in the flat view: over the upper lip from her left to her right.
        edge, polygon = edge[::-1], polygon[::-1]
    m = len(edge)
    edge_xyz = np.array([v.co[:] for v in edge])

    # Where each column, carried on beyond the last fixed row, meets the cut's edge.
    rows, rows_flat = mouth["rows"], mouth["rows_flat"]
    last = rows_flat[-1]
    way = rows_flat[-1] - rows_flat[-2]
    way /= np.linalg.norm(way, axis=1)[:, None]
    a_pts, b_pts = polygon, np.roll(polygon, -1, 0)
    params = np.zeros(n)
    crossing = np.zeros((n, 2))
    crossing_xyz = np.zeros((n, 3))
    crossing_weights = []
    for k in range(n):
        # Solve last + way * r = a + (b - a) * t for every edge segment at once.
        d = b_pts - a_pts
        det = way[k, 0] * (-d[:, 1]) - way[k, 1] * (-d[:, 0])
        rel = a_pts - last[k]
        with np.errstate(divide="ignore", invalid="ignore"):
            r = (rel[:, 0] * (-d[:, 1]) - rel[:, 1] * (-d[:, 0])) / det
            t = (way[k, 0] * rel[:, 1] - way[k, 1] * rel[:, 0]) / det
        ok = (np.abs(det) > 1e-14) & (r > 0) & (t >= 0) & (t <= 1)
        if not ok.any():
            raise RuntimeError("a column of the lip patch does not meet the cut's edge")
        idx = int(np.argmin(np.where(ok, r, np.inf)))
        params[k] = idx + t[idx]
        crossing[k] = last[k] + way[k] * r[idx]
        crossing_xyz[k] = edge_xyz[idx] + (edge_xyz[(idx + 1) % m] - edge_xyz[idx]) * t[idx]
        crossing_weights.append(blend(weights_of(edge[idx]), weights_of(edge[(idx + 1) % m]), float(t[idx])))
    first = int(params[0])
    edge = edge[first:] + edge[:first]
    polygon = np.roll(polygon, -first, 0)
    params = np.mod(params - first, m)
    for k in range(1, n):
        if params[k] < params[k - 1] - m / 2:
            params[k] += m
    stepped_back = 0
    for k in range(1, n):
        if params[k] < params[k - 1]:
            params[k] = params[k - 1]
            stepped_back += 1

    # The rows, from the cut's edge inward, with their kinds of face and bone weights.
    # The blending rows follow a smoothed distance to the cut's edge, so that its sawtooth does not reach inward.
    reach = np.linalg.norm(crossing - last, axis=1)
    # A tooth of the edge between two columns may come nearer than either crossing.
    for k in range(n):
        low = params[k - 1] if k > 0 else params[-1] - m
        high = params[k + 1] if k + 1 < n else params[0] + m
        near = [i % m for i in range(int(math.floor(low)), int(math.ceil(high)) + 1)]
        ahead = (polygon[near] - last[k]) @ way[k]
        reach[k] = max(min(reach[k], float(ahead.min())), 0.2 * reach[k])
    smooth = reach.copy()
    for _ in range(6):
        smooth = 0.25 * np.roll(smooth, 1) + 0.5 * smooth + 0.25 * np.roll(smooth, -1)
    smooth = np.minimum(smooth, reach)
    ring_points, ring_weights, ring_side = [], [], []
    for t in LIP_BLEND[::-1]:
        share = smooth * t / np.linalg.norm(crossing - last, axis=1)
        flat = last + (crossing - last) * share[:, None]
        guess = rows[-1] + (crossing_xyz - rows[-1]) * share[:, None]
        hits = view.cast(face_tree, flat)
        far = np.isnan(hits).any(1) | (np.linalg.norm(np.nan_to_num(hits) - guess, axis=1) > SKIN_JUMP)
        hits[far] = guess[far]
        ring_points.append(hits)
        ring_weights.append([normalised(blend(w, c, float(s))) for w, c, s in zip(mouth["weights"]["rows"][-1], crossing_weights, share)])
        ring_side.append(None)
    for r in range(len(rows) - 1, -1, -1):
        ring_points.append(rows[r])
        ring_weights.append(mouth["weights"]["rows"][r])
        ring_side.append(r)
    guide = mouth["guide"]
    contact = np.array([guide[k] if k <= LIP_COLUMNS else guide[n - k] for k in range(n)])
    contact_weights = mouth["weights"]["contact"]
    ring_points.append(contact)
    ring_weights.append(contact_weights)
    ring_side.append("line")
    skin_rings = len(ring_points)
    middle_x = float(guide[:, 0].mean())
    along = np.array([k if k <= LIP_COLUMNS else n - k for k in range(n)]) / LIP_COLUMNS
    taper = np.sqrt(np.clip(1.0 - (2.0 * along - 1.0) ** 2, 0.0, 1.0))
    sides = [column_side(k) for k in range(n)]
    for depth, width, rise, drop in LIP_INSIDE:
        points = contact.copy()
        points[:, 0] = middle_x + (points[:, 0] - middle_x) * width
        points[:, 1] -= depth
        for k, side in enumerate(sides):
            points[k, 2] += rise * taper[k] if side == "upper" else (-drop * taper[k] if side == "lower" else 0.0)
        share = float(np.clip((depth - 0.0012) / (0.013 - 0.0012), 0.0, 1.0))
        target = {"upper": {"head_g": 1.0}, "lower": {"f_jaw_g": 1.0}, "corner": {"head_g": 0.5, "f_jaw_g": 0.5}}
        ring_points.append(points)
        ring_weights.append([normalised(blend(w, target[side], share)) for w, side in zip(contact_weights, sides)])
        ring_side.append("inside")

    made_rings = []
    vert_side: dict = {}
    row_of: dict = {}
    edges_kept: set = set()
    for r, (points, weights) in enumerate(zip(ring_points, ring_weights)):
        made = []
        for k, (p, w) in enumerate(zip(points, weights)):
            v = bm.verts.new(Vector(p))
            v[node_layer] = -1
            for name, value in w.items():
                if name in index_of:
                    v[deform][index_of[name]] = value
            made.append(v)
            if r < skin_rings:
                vert_side[v] = sides[k] if ring_side[r] is not None else None
                if ring_side[r] is not None:
                    row_of[v] = -1 if ring_side[r] == "line" else ring_side[r]
                if ring_side[r] == "line" or ring_side[r] in (0, 1):
                    edges_kept.add(v)
        made_rings.append(made)
    bm.verts.ensure_lookup_table()
    new_faces = []

    def add_face(verts: list, kind: int) -> None:
        if len(set(verts)) < 3:
            return
        try:
            face = bm.faces.new(verts)
        except ValueError:
            return
        face[kinds_layer] = kind
        face[region_layer] = 0
        face.smooth = True
        for loop in face.loops:
            loop[uv_layer].uv = (0.5 + loop.vert.co.x * 8, 0.5 + loop.vert.co.z * 8)
        new_faces.append(face)

    # Zip the cut's edge to the outermost row.
    outer = made_rings[0]
    i = j = 0
    while i < m or j < n:
        b_next = i + 1
        r_next = params[j + 1] if j + 1 < n else params[0] + m
        if j >= n or (i < m and b_next <= r_next):
            add_face([edge[i % m], edge[(i + 1) % m], outer[j % n]], KIND["lip skin"])
            i += 1
        else:
            add_face([edge[i % m], outer[(j + 1) % n], outer[j % n]], KIND["lip skin"])
            j += 1
    for r in range(len(made_rings) - 1):
        a, b = made_rings[r], made_rings[r + 1]
        kind = KIND["lip skin"] if r + 1 < skin_rings else KIND["mouth"]
        for k in range(n):
            add_face([a[k], a[(k + 1) % n], b[(k + 1) % n], b[k]], kind)
    # The back wall joins the last row's upper and lower halves, matched across the face.
    last_ring = made_rings[-1]
    top = last_ring[:LIP_COLUMNS + 1]
    bottom = [last_ring[0]] + last_ring[n - 1:LIP_COLUMNS:-1] + [last_ring[LIP_COLUMNS]]
    i = j = 0
    while i < len(top) - 1 or j < len(bottom) - 1:
        if j >= len(bottom) - 1 or (i < len(top) - 1 and top[i + 1].co.x <= bottom[j + 1].co.x):
            add_face([top[i], top[i + 1], bottom[j]], KIND["mouth"])
            i += 1
        else:
            add_face([top[i], bottom[j + 1], bottom[j]], KIND["mouth"])
            j += 1
    join = settle_join(bm, edge, made_rings[:len(LIP_BLEND)], face_tree)
    new_faces = [f for f in new_faces if f.is_valid]
    short = sum(1 for f in new_faces if f[kinds_layer] == KIND["lip skin"] for e in f.edges if e.calc_length() < JOIN_WELD)
    # The skin faces look out from the face; the rest follow, so the pocket's faces look into the pocket.
    votes = 0
    for f in new_faces:
        if f[kinds_layer] == KIND["lip skin"]:
            f.normal_update()
            centre = np.array(f.calc_center_median())
            votes += 1 if np.array(f.normal) @ view.outward(centre)[0] > 0 else -1
    if votes < 0:
        bmesh.ops.reverse_faces(bm, faces=new_faces)
    join |= untangle_join(join.pop("loose"), face_tree, kinds_layer)
    bm.verts.ensure_lookup_table()
    return {
        "side": {v: s for v, s in vert_side.items() if s is not None},
        "row_of": row_of,
        "edges": edges_kept,
        "info": {"faces_removed": len(doomed), "new_faces": len(new_faces), "cut_edge_vertices": m,
                 "columns_stepping_back": stepped_back, "rows": len(made_rings),
                 **join, "lip_skin_edges_still_short": short,
                 "cut_gap_mm": [round(float(np.min(np.linalg.norm(crossing - last, axis=1))) * 1000, 2),
                                round(float(np.median(np.linalg.norm(crossing - last, axis=1))) * 1000, 2)]},
    }


def smooth_share(bm: bmesh.types.BMesh, mouth: dict, groups: dict[str, int], patch: dict, family: tuple,
                 hold: tuple, area, keep: set, family_default: dict, damp: dict | None = None) -> dict:
    """Even out how much of the skin around the mouth follows one group of bones.

    The share of a vertex is the weight of the bones in `family`, out of its
    weights other than those in `hold`, which stay as they are. `area` tells
    for a vertex's place in the mouth's flat view, and the lip it belongs to,
    how strongly its share is smoothed (0 to 1), or None if the vertex takes
    no part at all. `damp` can lower that strength for single vertices. Over
    JAW_ROUNDS rounds, each vertex moves its share that strength times
    JAW_SHARE of the way toward the average of its neighbours, each counted
    by one over its distance. Vertices in `keep` hold their weights.
    """
    damp = damp or {}
    deform = bm.verts.layers.deform.verify()
    kinds_layer = bm.faces.layers.int.get("kind")
    names = {i: name.lower() for name, i in groups.items()}
    index_of = {name.lower(): i for name, i in groups.items()}
    view = mouth["view"]
    line = mouth["guide_flat"]
    skin_kinds = {KIND["skin"], KIND["lip skin"]}
    share: dict = {}
    strength: dict = {}
    zone = []
    for v in bm.verts:
        if not v.link_faces or any(f[kinds_layer] not in skin_kinds for f in v.link_faces):
            continue
        u, z = view.flat(np.array(v.co))[0]
        role = patch["side"].get(v)
        if role is None:
            role = "lower" if z < float(np.interp(u, line[:, 0], line[:, 1])) else "upper"
        s = area(u, z, role)
        if s is None:
            continue
        weights = {names[g]: w for g, w in v[deform].items() if g in names}
        free = sum(w for k, w in weights.items() if k not in hold)
        if free <= 0.05:
            continue
        share[v] = sum(w for k, w in weights.items() if k in family) / free
        s *= damp.get(v, 1.0)
        if s > 0 and v not in keep:
            zone.append(v)
            strength[v] = s
    start = dict(share)
    # Each neighbour counts by one over its distance, so that a short edge ends up with a small step in the share.
    near = {v: [(w, 1.0 / max(e.calc_length(), 1e-4)) for e in v.link_edges if (w := e.other_vert(v)) in share]
            for v in zone}
    for _ in range(JAW_ROUNDS):
        new = {}
        for v in zone:
            if near[v]:
                mean = sum(share[w] * k for w, k in near[v]) / sum(k for _, k in near[v])
                new[v] = share[v] + JAW_SHARE * strength[v] * (mean - share[v])
        share.update(new)
    changed, largest = 0, 0.0
    for v in zone:
        before, after = start[v], share[v]
        if abs(after - before) < 1e-4:
            continue
        weights = {names[g]: w for g, w in v[deform].items() if g in names}
        held = {k: w for k, w in weights.items() if k in hold}
        free = {k: w for k, w in weights.items() if k not in hold}
        total = sum(free.values())
        new = with_share({k: w / total for k, w in free.items()}, after, family, family_default, {"head_g": 1.0})
        new = {k: w * total for k, w in new.items()}
        for k, w in held.items():
            new[k] = new.get(k, 0.0) + w
        v[deform].clear()
        for k, w in normalised(new).items():
            v[deform][index_of[k]] = w
        changed += 1
        largest = max(largest, abs(after - before))
    return {"vertices_in_area": len(zone), "changed": changed, "largest_change": round(float(largest), 3)}


def smooth_mouth_weights(bm: bmesh.types.BMesh, mouth: dict, groups: dict[str, int], patch: dict) -> dict:
    """Smooth the jaw's share of the lower face, then each corner bone's share around its corner.

    The jaw's share is the weight of the jaw bone and the two lower lip
    bones, which hang from the jaw. Its area reaches JAW_REACH across and
    below the lip line, on the lower lip's side, and fades out over
    JAW_TAPER. The lip line and the lower lip's first rows, up to row
    JAW_KEEP_ROWS, keep their weights, so that the lip's rim moves as one.
    The next rows take part with the strengths in JAW_ROW_STRENGTH, so that
    the lip's lower half blends into the chin. A corner bone's area reaches
    CORNER_REACH from its corner and fades out over JAW_TAPER. Its share is
    taken of the weights other than the jaw's, so the jaw's share stays.
    For the corner bones, the lip line and the first two rows on each side
    keep their weights. Both leave the skin within CORNER_HOLD of each
    corner alone.
    """
    line = mouth["guide_flat"]
    corners = line[[0, -1]]

    def near_corner(u: float, z: float) -> float:
        return min(float(np.hypot(u - c[0], z - c[1])) for c in corners)

    def jaw_area(u: float, z: float, role: str):
        if role != "lower":
            return None
        line_z = float(np.interp(u, line[:, 0], line[:, 1]))
        if near_corner(u, z) < CORNER_HOLD:
            return 0.0
        return max(0.0, min(1.0, (JAW_REACH[0] - abs(u)) / JAW_TAPER)) * \
            max(0.0, min(1.0, (z - (line_z - JAW_REACH[1])) / JAW_TAPER))

    rows = patch["row_of"]
    keep = {v for v, r in rows.items() if r <= JAW_KEEP_ROWS}
    damp = {v: JAW_ROW_STRENGTH[r - JAW_KEEP_ROWS - 1] for v, r in rows.items()
            if 0 < r - JAW_KEEP_ROWS <= len(JAW_ROW_STRENGTH)}
    out = {"jaw": smooth_share(bm, mouth, groups, patch, LOWER_BONES, (), jaw_area, keep, {"f_jaw_g": 1.0}, damp)}
    for name, corner in zip(("f_lmc_g", "f_rmc_g"), corners):
        def corner_area(u: float, z: float, role: str, corner=corner):
            dist = float(np.hypot(u - corner[0], z - corner[1]))
            if dist > CORNER_REACH + 0.01:
                return None
            if dist < CORNER_HOLD:
                return 0.0
            return max(0.0, min(1.0, (CORNER_REACH - dist) / JAW_TAPER))

        out[name] = smooth_share(bm, mouth, groups, patch, (name,), LOWER_BONES, corner_area, patch["edges"], {name: 1.0})
    return out


def faces_tree(obj: bpy.types.Object, keep) -> BVHTree:
    """A tree of the faces of a mesh, in world space, for which `keep(face index)` is true."""
    world = obj.matrix_world
    verts = [world @ v.co for v in obj.data.vertices]
    return BVHTree.FromPolygons(verts, [list(p.vertices) for p in obj.data.polygons if keep(p.index)])


def mouth_seen(skin: BVHTree, inner: BVHTree, view: MouthView, line: np.ndarray) -> dict:
    """How many rays at the closed lips reach the pocket, the teeth or the tongue before the skin.

    The rays aim at points 0.4 mm apart over the lips, from 2 mm beyond each
    corner and 4 mm above and below the lip line, from five directions.
    """
    grid = []
    for u in np.arange(line[0, 0] - 0.002, line[-1, 0] + 0.002, 0.0004):
        middle = float(np.interp(u, line[:, 0], line[:, 1]))
        for dz in np.arange(-0.004, 0.0041, 0.0004):
            grid.append((u, middle + dz))
    points = view.cast(skin, np.array(grid))
    points = points[~np.isnan(points).any(1)]
    out = {"rays": len(points)}
    for name, turn, lift in (("straight on", 0.0, 0.0), ("from 45 degrees to her left", 45.0, 0.0),
                             ("from 45 degrees to her right", -45.0, 0.0), ("from 20 degrees above", 0.0, 20.0),
                             ("from 20 degrees below", 0.0, -20.0)):
        a, b = math.radians(turn), math.radians(lift)
        seen = 0
        for p, o in zip(points, view.outward(points)):
            flat = np.array([o[0] * math.cos(a) - o[1] * math.sin(a), o[0] * math.sin(a) + o[1] * math.cos(a), 0.0])
            way = flat * math.cos(b) + np.array([0.0, 0.0, 1.0]) * math.sin(b)
            origin = Vector(p + way * 0.03)
            s = skin.ray_cast(origin, Vector(-way), 0.06)
            i = inner.ray_cast(origin, Vector(-way), 0.06)
            if i[0] is not None and (s[0] is None or i[3] < s[3] - 1e-5):
                seen += 1
        out[name] = seen
    return out


def lip_stretch(head: bpy.types.Object, kinds: np.ndarray, rest: np.ndarray, posed: np.ndarray) -> dict:
    """How the lip patch's skin stretches and folds in a pose, edge by edge and face by face."""
    faces = [list(p.vertices) for p in head.data.polygons if kinds[p.index] == KIND["lip skin"]]
    pairs = set()
    for f in faces:
        for a, b in zip(f, f[1:] + f[:1]):
            pairs.add((min(a, b), max(a, b)))
    pairs = np.array(sorted(pairs))
    before = np.linalg.norm(rest[pairs[:, 0]] - rest[pairs[:, 1]], axis=1)
    after = np.linalg.norm(posed[pairs[:, 0]] - posed[pairs[:, 1]], axis=1)
    ratio = after / np.maximum(before, 1e-9)

    def normal(points: np.ndarray) -> np.ndarray:
        return sum(np.cross(points[i], points[(i + 1) % len(points)]) for i in range(len(points)))

    turned = [f for f in faces if normal(rest[f]) @ normal(posed[f]) < 0]
    worst = np.argsort(-ratio)[:6]
    return {"edges": len(pairs), "stretched_past_twice": int((ratio > 2).sum()), "shrunk_below_half": int((ratio < 0.5).sum()),
            "largest_stretch": round(float(ratio.max()), 2), "smallest": round(float(ratio.min()), 2),
            "faces": len(faces), "faces_turned_over": len(turned),
            "most_stretched": [{"at_mm": [round(float(v) * 1000, 1) for v in rest[pairs[i]].mean(0)],
                                "rest_mm": round(float(before[i]) * 1000, 2), "ratio": round(float(ratio[i]), 1)} for i in worst],
            "turned_over_at_mm": [[round(float(v) * 1000, 1) for v in rest[f].mean(0)] for f in turned[:6]]}


# ---------------------------------------------------------------- teeth


def smooth_teeth(obj: bpy.types.Object) -> dict:
    """Rebuild a teeth strip as a smooth arc through the original's columns."""
    co = world_points(obj)
    zs = co[:, 2]
    low = zs <= np.median(zs)
    bottom, top = co[low], co[~low]
    bottom = bottom[np.argsort(bottom[:, 0])]
    top = top[np.argsort(top[:, 0])]

    def spline(points: np.ndarray, count: int) -> np.ndarray:
        seg = np.r_[0, np.cumsum(np.linalg.norm(np.diff(points, axis=0), axis=1))]
        t = np.linspace(0, seg[-1], count)
        out = np.stack([np.interp(t, seg, points[:, k]) for k in range(3)], 1)
        for _ in range(3):
            out[1:-1] = 0.25 * out[:-2] + 0.5 * out[1:-1] + 0.25 * out[2:]
        return out

    lower = spline(bottom, TEETH_COLUMNS + 1)
    upper = spline(top, TEETH_COLUMNS + 1)
    middle = 0.5 * (lower + upper)
    rows = [lower, middle, upper]
    verts = np.concatenate(rows)
    width = TEETH_COLUMNS + 1
    faces = []
    for r in range(len(rows) - 1):
        for c in range(TEETH_COLUMNS):
            a = r * width + c
            faces.append([a, a + 1, a + 1 + width, a + width])
    centre = co.mean(0)
    p = verts[faces[TEETH_COLUMNS // 2]]
    normal = np.cross(p[1] - p[0], p[2] - p[0])
    if normal[1] < 0:
        faces = [f[::-1] for f in faces]
    uv = np.array([[c / TEETH_COLUMNS, r / (len(rows) - 1)] for r in range(len(rows)) for c in range(width)])
    set_world_mesh(obj, verts, faces, uv)
    return {"triangles": 2 * len(faces), "middle_m": [round(float(v), 4) for v in centre]}


def set_back_teeth(obj: bpy.types.Object, skin_tree: BVHTree, least: float) -> dict:
    """Move a row of teeth straight back until its front lies at least `least` behind the skin, seen from the front."""
    co = world_points(obj)

    def nearest_gap(points: np.ndarray) -> float:
        front = points[np.argsort(-points[:, 1])[:TEETH_FRONT_POINTS]]
        gaps = [hit[3] for hit in (skin_tree.ray_cast(Vector(p), Vector((0.0, 1.0, 0.0)), 0.05) for p in front)
                if hit[0] is not None]
        return float(min(gaps)) if gaps else float("inf")

    before = nearest_gap(co)
    back = max(0.0, least - before) if before != float("inf") else 0.0
    if back > 0:
        moved = co - np.array([0.0, back, 0.0])
        inverse = np.array(obj.matrix_world.inverted())
        local = moved @ inverse[:3, :3].T + inverse[:3, 3]
        obj.data.vertices.foreach_set("co", local.ravel())
        obj.data.update()
    after = nearest_gap(world_points(obj))
    return {"least_gap_mm_before": round(before * 1000, 1), "moved_back_mm": round(back * 1000, 1),
            "least_gap_mm_after": round(after * 1000, 1)}


def lower_teeth_shown(head: bpy.types.Object, poser, clip: str, down_angle: float = 0.0) -> dict:
    """How tall the lower teeth show in the clip's widest frame (m), and that frame.

    The rays come from in front, tilted down by `down_angle` (radians), so that a view from a little above the
    mouth also sees the tops of the lower teeth along their arch.
    """
    rest_turn = poser.rest["f_jaw_g"][2] if poser.rest["f_jaw_g"][1] == "QUATERNION" else \
        poser.rest["f_jaw_g"][3].to_quaternion()
    frames = poser.clips[clip]["nodes"]["f_jaw_g"]
    widest = max(range(len(frames)), key=lambda k: rest_turn.rotation_difference(Quaternion(frames[k]["rotation"])).angle)
    pose = poser.frame(clip, widest)
    points = poser.skinned(pose)
    skin = BVHTree.FromPolygons([Vector(p) for p in points], [list(poly.vertices) for poly in head.data.polygons])
    teeth = tree_of([bpy.data.objects["teethL"]])
    upper = tree_of([bpy.data.objects["teethU"]])
    co = world_points(bpy.data.objects["teethL"])
    middle_x = float((co[:, 0].min() + co[:, 0].max()) / 2)
    heights = []
    way = Vector((0.0, -math.cos(down_angle), -math.sin(down_angle)))
    front = float(co[:, 1].max())
    for x in np.arange(middle_x - TEETH_RAY_SIDE, middle_x + TEETH_RAY_SIDE + 1e-9, TEETH_RAY_STEP):
        hit_z = []
        for z in np.arange(co[:, 2].min() - 0.006, co[:, 2].max() + 0.012, TEETH_RAY_STEP):
            origin = Vector((x, front, z)) - way * 0.1
            t_hit = teeth.ray_cast(origin, way, 0.3)
            if t_hit[0] is None:
                continue
            s_hit, u_hit = skin.ray_cast(origin, way, 0.3), upper.ray_cast(origin, way, 0.3)
            if (s_hit[0] is None or s_hit[3] > t_hit[3]) and (u_hit[0] is None or u_hit[3] > t_hit[3]):
                hit_z.append(z)
        heights.append((max(hit_z) - min(hit_z) + TEETH_RAY_STEP) * math.cos(down_angle) if hit_z else 0.0)
    poser.reset()
    return {"frame": widest, "jaw_turn_deg": round(math.degrees(rest_turn.rotation_difference(
        Quaternion(frames[widest]["rotation"])).angle), 1), "shown_mm": round(float(np.median(heights)) * 1000, 2)}


def lower_the_lower_teeth(head: bpy.types.Object, poses: Path) -> dict:
    """Move the lower teeth down until they show at most TEETH_LOWER_SHOWN in the talk clip's widest frame.

    The amount shown is read from TEETH_RAY_DOWN above, and the move is measured again up to TEETH_ROUNDS times,
    because the tops of the teeth do not hide at the same rate as the teeth move.
    """
    face_nodes = {o.name for o in bpy.data.objects["head_g"].children_recursive}
    poser = head_pose.Poser(head, poses, only=face_nodes)
    clips = [c for c in TEETH_CLIPS if c in poser.clips]

    def measure() -> dict:
        return {clip: {"straight": lower_teeth_shown(head, poser, clip),
                       "from_above": lower_teeth_shown(head, poser, clip, TEETH_RAY_DOWN)} for clip in clips}

    before = measure()
    total = 0.0
    now = before
    teeth = bpy.data.objects["teethL"]
    for _ in range(TEETH_ROUNDS):
        if "talk" not in now:
            break
        step = min(TEETH_LOWER_MOST - total, now["talk"]["from_above"]["shown_mm"] / 1000 - TEETH_LOWER_SHOWN)
        if step < 0.0001:
            break
        co = world_points(teeth) - np.array([0.0, 0.0, step])
        inverse = np.array(teeth.matrix_world.inverted())
        teeth.data.vertices.foreach_set("co", (co @ inverse[:3, :3].T + inverse[:3, 3]).ravel())
        teeth.data.update()
        total += step
        now = measure()
    return {"moved_down_mm": round(total * 1000, 2), "before": before, "after": now,
            "points_outside_the_skin": teeth_outside_skin(head, teeth)}


def teeth_outside_skin(head: bpy.types.Object, teeth: bpy.types.Object) -> int:
    """How many of the teeth's points, at rest, see out of the head in at least one of five outward directions."""
    tree = tree_of([head])
    ways = [Vector(w).normalized() for w in ((0, 1, 0), (0, 1, -1), (0, 0, -1), (1, 1, 0), (-1, 1, 0))]
    count = 0
    for q in world_points(teeth):
        if any(tree.ray_cast(Vector(q) + w * 1e-5, w, 0.3)[0] is None for w in ways):
            count += 1
    return count


# ---------------------------------------------------------------- renders


def paint(obj: bpy.types.Object, colour: tuple) -> None:
    mat = bpy.data.materials.get(f"check-{colour}") or bpy.data.materials.new(f"check-{colour}")
    mat.diffuse_color = colour
    obj.data.materials.clear()
    obj.data.materials.append(mat)


def shots(scene: bpy.types.Scene, objects: list[tuple[bpy.types.Object, tuple, bool]], out: Path, stem: str,
          views: dict, size: int) -> list[str]:
    """Render orthographic views of world-space copies of `objects` (object, colour, with edges)."""
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = size
    scene.render.resolution_y = size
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
    shown = []
    for obj, colour, wire in objects:
        for edges in ((False, True) if wire else (False,)):
            copy = obj.copy()
            copy.data = obj.data.copy()
            copy.parent = None
            copy.matrix_world = obj.matrix_world
            copy.modifiers.clear()
            paint(copy, (0.08, 0.08, 0.1, 1.0) if edges else colour)
            if edges:
                mod = copy.modifiers.new("edges", "WIREFRAME")
                mod.thickness = 0.00012
                mod.use_relative_offset = False
                mod.use_even_offset = False
                mod.offset = 1.0
            copy.hide_render = False
            scene.collection.objects.link(copy)
            shown.append(copy)
    hidden = [o for o in scene.objects if o.type in ("MESH", "EMPTY") and o not in shown and not o.hide_render]
    for o in hidden:
        o.hide_render = True
    cam_data = bpy.data.cameras.new(f"{stem}-camera")
    cam_data.type = "ORTHO"
    cam = bpy.data.objects.new(f"{stem}-camera", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    written = []
    for name, (target, way, scale) in views.items():
        cam_data.ortho_scale = scale
        cam_data.clip_start = 0.001
        target = Vector(target)
        cam.location = target + Vector(way).normalized() * 0.6
        cam.rotation_euler = (target - cam.location).to_track_quat("-Z", "Y").to_euler()
        bpy.context.view_layer.update()
        png = out / f"{stem}-{name}.png"
        scene.render.filepath = str(png)
        bpy.ops.render.render(write_still=True)
        written.append(png.name)
    for o in shown:
        bpy.data.objects.remove(o)
    bpy.data.objects.remove(cam)
    for o in hidden:
        o.hide_render = False
    return written


def posed_copy(head: bpy.types.Object, points: np.ndarray) -> bpy.types.Object:
    copy = head.copy()
    copy.data = head.data.copy()
    copy.parent = None
    copy.matrix_world = Matrix.Identity(4)
    copy.data.vertices.foreach_set("co", points.ravel())
    copy.data.update()
    bpy.context.scene.collection.objects.link(copy)
    return copy


# ---------------------------------------------------------------- main


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--original", required=True)
    parser.add_argument("--body", required=True)
    parser.add_argument("--parts", required=True)
    parser.add_argument("--sculpt", required=True, help="the sculpt's name in the parts file, such as head-75-3")
    parser.add_argument("--poses", required=True, help="clip poses from clip_poses.py")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--levels", type=int, default=LEVELS)
    parser.add_argument("--size", type=int, default=900)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    began = time.time()
    kb_common.enable_kotorblender()
    kb_common.empty_scene()
    report: dict = {"original": str(Path(args.original).resolve()), "parts": str(Path(args.parts).resolve()),
                    "levels": args.levels}

    def say(text: str) -> None:
        print(f"[head_game_mesh] {text} ({time.time() - began:.0f} s)", flush=True)

    head_objects = head_parts.attach_head(Path(args.original), Path(args.body))
    head_names = {o.name for o in head_objects}
    body_objects = [o for o in bpy.data.objects if o.name not in head_names]
    face_obj, lashes_obj = load_parts(Path(args.parts), [f"{args.sculpt}-face", f"{args.sculpt}-lashes"])
    face_tree = tree_of([face_obj])
    surface = head_eyes.Surface([face_obj, lashes_obj])
    head = bpy.data.objects["head"]
    eye_nodes = {"left": bpy.data.objects["eyeLA"], "right": bpy.data.objects["eyeRA"]}
    lid_nodes = {"left": bpy.data.objects["eyeLlid"], "right": bpy.data.objects["eyeRlid"]}
    eye_centres = {side: np.array(o.matrix_world.translation) for side, o in eye_nodes.items()}
    before = {o.name: {"vertices": len(o.data.vertices), "triangles": sum(len(p.vertices) - 2 for p in o.data.polygons)}
              for o in head_objects if o.type == "MESH" and o.kb.render}
    report["before"] = before

    # The eye openings on the sculpt.
    eyes = {}
    for side, centre in eye_centres.items():
        sign = 1.0 if centre[0] < 0 else -1.0
        rays = head_eyes.ray_map(surface, centre, sign)
        found = head_eyes.opening(rays)
        rim = head_eyes.outline(rays, found["mask"])
        iris = head_eyes.iris(rays, found["mask"], centre, sign)
        mask = found["mask"]
        inside_points = centre + rays["dirs"][mask] * rays["dist"][mask][:, None]
        ball, ball_info = head_eyes.fit_eyeball(inside_points, iris["middle_front"], iris["radius"])
        eyes[side] = {"centre": centre, "sign": sign, "rays": rays, "mask": mask, "outline": rim, "iris": iris,
                      "ball": ball, "turns": clip_eye_turns(Path(args.poses), eye_nodes[side])}
        rim_xyz = centre + head_eyes.directions(rim["az"], rim["el"], sign) * rim["dist"][:, None]
        report.setdefault("eyes", {})[side] = {
            "opening_rays": int(mask.sum()), "fit_rms_mm": round(found["fit_rms_mm"], 3),
            "opening_width_mm": round(float(np.ptp(rim_xyz[:, 0])) * 1000, 2),
            "opening_height_mm": round(float(np.ptp(rim_xyz[:, 2])) * 1000, 2),
            "iris_radius_mm": round(iris["radius"] * 1000, 2), "iris_edge_points": iris["edge_points"],
            "iris_middle_m": [round(float(v), 4) for v in iris["middle_front"]],
            "eyeball": ball_info,
            "eyeball_centre_from_node_mm": [round(float(v) * 1000, 2) for v in ball.centre - centre],
        }
        say(f"{side} eye: {report['eyes'][side]}")
        eye_rims(eyes[side], face_tree)
        report["eyes"][side]["corners_rounded"] = eyes[side]["corners_rounded"]
        report["eyes"][side]["eyeball_reach_in_clips_mm"] = eyes[side]["turn_reach_mm"]
        say(f"{side} eyeball reaches further out in the clips, by place around the opening {eyes[side]['turn_reach_mm']}")
        say(f"{side} eye corners rounded {eyes[side]['corners_rounded']}")

    # The blink sheets. They come before the skin, because the upper lids are shaped to hide them.
    for side, eye in eyes.items():
        lid = lid_nodes[side]
        frame = head_eyes.LidFrame(np.array(lid.matrix_world.translation),
                                   np.array(lid.matrix_world.to_3x3() @ Vector((1, 0, 0))))
        upper = eye["rim_points"][np.sin(eye["outline"]["turns"]) >= -0.05]
        turn_axis = np.array(eye_nodes[side].matrix_world.to_3x3() @ Vector((0, 0, 1)))
        balls = [eye["ball"].turned(eye["centre"], turn_axis, math.radians(a)) for a in EYE_TURNS]
        sheet = build_lid(frame, upper, balls, eye["rim_points"][:, [0, 2]])
        set_world_mesh(lid, sheet["verts"], sheet["faces"], sheet["uv"])
        eye["frame"] = frame
        eye["lid"] = sheet
        report["eyes"][side]["lid"] = sheet["info"]
        say(f"{side} lid {sheet['info']}")

    # The inner faces of the original head, and its bone links for later.
    snap = game_mesh.snapshot(head)
    kinds = classify_faces(head, surface.tree, list(eye_centres.values()))
    attr = head.data.attributes.new("kind", "INT", "FACE")
    attr.data.foreach_set("value", kinds)
    report["original_inner_faces"] = {"mouth": int((kinds == KIND["mouth"]).sum()),
                                      "socket": int((kinds == KIND["socket"]).sum())}
    say(f"inner faces {report['original_inner_faces']}")
    # A copy of the original head, posed beside the new one in the checks.
    original_copy = head.copy()
    original_copy.data = head.data.copy()
    original_copy.name = "head-original-check"
    bpy.context.scene.collection.objects.link(original_copy)
    original_copy.hide_render = True

    game_mesh.subdivide(head, args.levels)
    kinds = np.zeros(len(head.data.polygons), dtype=np.int32)
    head.data.attributes["kind"].data.foreach_get("value", kinds)
    layout = game_mesh.Layout([head])
    nodes = layout.node_positions()
    start = nodes.copy()
    count = layout.count
    edges, uses = layout.edges()
    ring = game_mesh.neighbour_lists(edges, count)
    touched = node_kinds(layout, kinds)
    skin_like = touched["skin"]
    inner = (touched["mouth"] | touched["socket"]) & ~skin_like
    seam = touched["mouth"] & skin_like
    loops = boundary_loops(edges, uses)
    neck = min(loops, key=lambda loop: nodes[loop, 2].mean())
    neck_dist = surface_distance(edges, nodes, neck, count)
    hold = np.clip(neck_dist / NECK_HOLD, 0.0, 1.0)
    # The area around each eye that the new eye rings replace.
    region_ids = np.zeros(len(head.data.polygons), dtype=np.int32)
    for number, (side, eye) in enumerate(eyes.items(), start=1):
        eye["region"] = eye_region(head.data, layout.node, head.matrix_world, kinds, eye)
        eye["region_id"] = number
        region_ids[list(eye["region"]["faces"])] = number
        report["eyes"][side]["region"] = {k: v for k, v in eye["region"].items() if k != "faces"} | {
            "faces": len(eye["region"]["faces"])}
        say(f"{side} eye region {report['eyes'][side]['region']}")
    head.data.attributes.new("cut_region", "INT", "FACE").data.foreach_set("value", region_ids)
    in_region = region_ids > 0
    sizes = np.diff(np.append(layout.starts, len(layout.corners)))
    corner_region = np.repeat(in_region, sizes)
    region_nodes = np.zeros(count, bool)
    region_nodes[layout.node_corners[corner_region]] = True
    outside_nodes = np.zeros(count, bool)
    outside_nodes[layout.node_corners[~corner_region]] = True
    eye_zone = region_nodes & ~outside_nodes
    weight = hold.copy()
    weight[inner | eye_zone] = 0.0
    moving = weight > 0
    normals = layout.vertex_normals(nodes, layout.node_corners, count)
    hit, status = game_mesh.project(face_tree, nodes, normals, moving, RAY_REACH, NEAREST_REACH, ring)
    nodes = nodes + (hit - nodes) * weight[:, None]
    first_status = status.copy()
    settle = weight.copy()
    settle[first_status == 3] = 0.0
    for round_no in range(RELAX_ROUNDS):
        nodes, normals = game_mesh.relax(layout, nodes, edges, uses, settle)
        normals = layout.vertex_normals(nodes, layout.node_corners, count)
        hit, status = game_mesh.project(face_tree, nodes, normals, moving & (first_status != 3), RELAX_REACH, RELAX_REACH)
        nodes = nodes + (hit - nodes) * settle[:, None]
    fixed = (moving & (first_status != 3)) | (hold <= 0.0)
    nodes = start + diffuse(edges, nodes - start, fixed, DIFFUSE_ROUNDS)
    report["wrap"] = {
        "vertices": int(count), "moved_by_ray": int((first_status == 1).sum()), "moved_to_nearest": int((first_status == 2).sum()),
        "missed": int(((first_status == 3) & moving).sum()), "mouth_pocket_and_sockets": int(inner.sum()),
        "eye_zones": int(eye_zone.sum()), "held_at_neck_edge": int((hold <= 0).sum()),
    }
    say(f"wrap {report['wrap']}")

    # The lips. The original head's mouth pocket, and its edge, which is the original lip line.
    groups = {g.index: g.name.lower() for g in head.vertex_groups}
    lower_share = np.zeros(count)
    node_weights: list[dict] = [{} for _ in range(count)]
    for v in head.data.vertices:
        node = int(layout.node[v.index])
        if not node_weights[node]:
            node_weights[node] = {groups[g.group]: g.weight for g in v.groups}
        lower_share[node] = max(lower_share[node], sum(g.weight for g in v.groups if groups[g.group] in LOWER_BONES))
    mouth_faces = set(np.nonzero(kinds == KIND["mouth"])[0].tolist())
    filled = fill_holes(head.data, layout.node, mouth_faces)
    if len(filled) > len(mouth_faces):
        kinds[list(filled - mouth_faces)] = KIND["mouth"]
        head.data.attributes["kind"].data.foreach_set("value", kinds)
    report["mouth_holes_filled"] = len(filled) - len(mouth_faces)
    mouth_faces = filled
    # Where the pocket's edge touches itself, the faces around that point join the pocket.
    node_faces: dict[int, list[int]] = {}
    for poly in head.data.polygons:
        for v in poly.vertices:
            node_faces.setdefault(int(layout.node[v]), []).append(poly.index)
    pinches = 0
    for _ in range(6):
        euler, lip_loop = region_edge(head.data, layout.node, mouth_faces)
        if lip_loop is not None and euler == 1:
            break
        degree: dict[int, int] = {}
        count_e: dict = {}
        for f in mouth_faces:
            cs = [int(layout.node[v]) for v in head.data.polygons[f].vertices]
            for a, b in zip(cs, cs[1:] + cs[:1]):
                count_e[(min(a, b), max(a, b))] = count_e.get((min(a, b), max(a, b)), 0) + 1
        for (a, b), c in count_e.items():
            if c == 1:
                degree[a] = degree.get(a, 0) + 1
                degree[b] = degree.get(b, 0) + 1
        bad = [n for n, d in degree.items() if d > 2]
        pinches += len(bad)
        for n in bad:
            mouth_faces |= set(node_faces[n])
        mouth_faces = fill_holes(head.data, layout.node, mouth_faces)
    kinds[list(mouth_faces)] = KIND["mouth"]
    head.data.attributes["kind"].data.foreach_set("value", kinds)
    report["mouth_pinches_opened"] = pinches
    if lip_loop is None:
        count_e: dict = {}
        node_set = set()
        for f in mouth_faces:
            cs = [int(layout.node[v]) for v in head.data.polygons[f].vertices]
            node_set.update(cs)
            for a, b in zip(cs, cs[1:] + cs[:1]):
                count_e[(min(a, b), max(a, b))] = count_e.get((min(a, b), max(a, b)), 0) + 1
        open_e = [k for k, c in count_e.items() if c == 1]
        comps = boundary_loops(np.array(open_e), np.ones(len(open_e), dtype=int))
        info = [(len(c), [round(float(v) * 1000, 1) for v in nodes[c].mean(0)]) for c in comps]
        raise RuntimeError(f"the mouth's inner pocket does not meet the skin along one loop (Euler number {euler}, "
                           f"{len(mouth_faces)} faces, {len(node_set)} nodes, {len(count_e)} edges, open edge groups "
                           f"(nodes, mean position in mm) {info})")
    lips = split_lips(lip_loop, start, lower_share)
    lip_nodes = np.zeros(count, bool)
    lip_nodes[lip_loop] = True
    pocket_nodes = np.zeros(count, bool)
    sizes = np.diff(np.append(layout.starts, len(layout.corners)))
    corner_mouth = np.repeat(np.isin(np.arange(len(kinds)), list(mouth_faces)), sizes)
    pocket_nodes[layout.node_corners[corner_mouth]] = True
    pocket_nodes &= ~lip_nodes
    # The new lip line on the sculpt, the fixed rows around it, and their bone weights from the original.
    crease = crease_line(face_tree)
    view = MouthView(face_tree, float(np.interp(0.0, crease["x"], crease["z"])))
    guide = lip_guide(crease, view)
    rows_flat = [lip_ring(guide["flat"], guide["flat"], up, down, 0.5 * (up + down)) for up, down in zip(LIP_UP, LIP_DOWN)]
    rows = []
    for flat in rows_flat:
        hits = view.cast(face_tree, flat)
        missing = np.isnan(hits).any(1)
        hits[missing] = view.at(flat[missing])
        rows.append(hits)
    polys = [[int(layout.node[v]) for v in p.vertices] for p in head.data.polygons]
    original = OriginalSkin(start, polys, kinds, lip_sides(lips, start, edges, pocket_nodes), node_weights)
    chains = {name: resample(start[lips[name]], view, LIP_COLUMNS + 1, [node_weights[n] for n in lips[name]])
              for name in ("upper", "lower")}
    mouth = {"view": view, "guide": guide["points"], "guide_flat": guide["flat"], "rows": rows, "rows_flat": rows_flat,
             "weights": lip_weights(original, chains, view, guide["flat"], rows_flat)}
    # The area the lip patch replaces.
    outline = lip_ring(guide["flat"], guide["flat"], *LIP_CUT)
    region = mouth_region(head.data, layout.node, nodes, kinds, mouth_faces, view, outline)
    region_ids[list(region["faces"])] = MOUTH_REGION
    head.data.attributes["cut_region"].data.foreach_set("value", region_ids)
    edge_flat = view.flat(nodes[region["edge_nodes"]])
    gaps = np.array([np.min(np.linalg.norm(edge_flat - p, axis=1)) for p in rows_flat[-1]])
    if os.environ.get("HEAD_DEBUG"):
        np.savez(f"{os.environ['HEAD_DEBUG']}/mouth.npz", outline=outline, edge=edge_flat, guide=guide["flat"],
                 rows=np.array(rows_flat), upper=chains["upper"]["flat"], lower=chains["lower"]["flat"],
                 pocket=view.flat(nodes[lip_loop]))
    report["lip_line"] = {
        "cylinder_radius_mm": round(view.radius * 1000, 1), "cylinder_axis_mm": [round(float(v) * 1000, 1) for v in view.axis],
        "corners_mm": [round(c * 1000, 1) for c in crease["corners"]], "length_mm": round(guide["length"] * 1000, 1),
        "middle_height_m": round(float(np.interp(0.0, crease["x"], crease["z"])), 4),
        "original_lip_nodes": {"upper": len(lips["upper"]), "lower": len(lips["lower"])},
        "original_length_mm": {name: round(chains[name]["length"] * 1000, 1) for name in chains},
        "cut_faces": len(region["faces"]), "cut_edge_nodes": len(region["edge_nodes"]),
        "cut_pinches_opened": region["pinches_opened"],
        "last_row_inside_cut": round(float(inside_polygon(rows_flat[-1], edge_flat).mean()), 3),
        "last_row_to_cut_mm": [round(float(gaps.min()) * 1000, 2), round(float(np.median(gaps)) * 1000, 2)],
    }
    say(f"lip line {report['lip_line']}")
    layout.write(nodes)
    head.data.attributes.new("node", "INT", "POINT").data.foreach_set("value", np.asarray(layout.node, dtype=np.int32))

    # The eyeballs.
    for side, eye in eyes.items():
        verts, faces, uv = eye["ball"].mesh()
        set_world_mesh(eye_nodes[side], verts, faces, uv)

    # The eye openings in the skin.
    bm = bmesh.new()
    bm.from_mesh(head.data)
    bm.transform(head.matrix_world)
    # Copies of a vertex at a texture seam become one vertex; the bake makes new texture coordinates.
    # Only copies of the same node are joined, so lips that touch stay apart.
    node_layer = bm.verts.layers.int.get("node")
    keep: dict[int, bmesh.types.BMVert] = {}
    targets = {}
    for v in bm.verts:
        first = keep.setdefault(v[node_layer], v)
        if first is not v:
            targets[v] = first
    bmesh.ops.weld_verts(bm, targetmap=targets)
    layers = {"kind": bm.faces.layers.int.get("kind"), "region": bm.faces.layers.int.get("cut_region")}
    group_ids = {g.name: g.index for g in head.vertex_groups}
    for side, eye in eyes.items():
        info = eye_patch(bm, eye, snap, layers, group_ids, face_tree)
        info["weights_smoothed"] = smooth_eye_weights(bm, info.pop("skin_ring_verts"), info.pop("held_verts"))
        eye["patch"] = info
        report["eyes"][side]["patch"] = {k: v for k, v in info.items() if k in (
            "hole_edge_vertices", "faces_removed", "new_faces", "hole_gap_mm", "lid_edge_inside_hole", "original_lower_lid_weight_at_rim", "upper_lid_push_mm", "join", "weights_smoothed")}
        say(f"{side} eye patch {report['eyes'][side]['patch']}")
    patch = lip_patch(bm, mouth, layers, group_ids, face_tree)
    report["mouth"] = patch["info"]
    say(f"mouth {report['mouth']}")
    report["mouth_weight_smoothing"] = smooth_mouth_weights(bm, mouth, group_ids, patch)
    say(f"mouth weight smoothing {report['mouth_weight_smoothing']}")
    # Untangle the rest of the skin the same way, such as inside the nostrils, where the wrap pulls the old mesh
    # into the sculpt's deep holes.
    kinds_layer = bm.faces.layers.int.get("kind")
    node_layer = bm.verts.layers.int.get("node")
    old_skin = {v for v in bm.verts if v[node_layer] >= 0 and v.link_faces
                and all(f[kinds_layer] == KIND["skin"] for f in v.link_faces)}
    report["skin_untangle"] = untangle_join(old_skin, face_tree, kinds_layer, SKIN_UNTANGLE_REACH)
    say(f"skin untangle {report['skin_untangle']}")
    bm.verts.index_update()
    for eye in eyes.values():
        eye["patch"]["rim"] = [v.index for v in eye["patch"].pop("rim_verts")]
    bm.transform(head.matrix_world.inverted())
    bm.to_mesh(head.data)
    bm.free()
    head.data.update()

    kinds_now = np.zeros(len(head.data.polygons), dtype=np.int32)
    head.data.attributes["kind"].data.foreach_get("value", kinds_now)
    if os.environ.get("HEAD_DEBUG"):
        lower_names = {g.index: g.name.lower() for g in head.vertex_groups}
        np.savez(f"{os.environ['HEAD_DEBUG']}/weights.npz", co=world_points(head),
                 jaw=np.array([sum(g.weight for g in v.groups if lower_names[g.group] in LOWER_BONES) for v in head.data.vertices]),
                 corner=np.array([sum(g.weight for g in v.groups if lower_names[g.group] in ("f_lmc_g", "f_rmc_g")) for v in head.data.vertices]),
                 upper=np.array([sum(g.weight for g in v.groups if lower_names[g.group] == "f_um_g") for v in head.data.vertices]),
                 lip=np.array([sum(g.weight for g in v.groups if lower_names[g.group] in ("f_llm_g", "f_rlm_g")) for v in head.data.vertices]))
        co = world_points(head)
        gap = np.zeros(len(co))
        for i, p in enumerate(co):
            loc, normal, _, _ = face_tree.find_nearest(Vector(p))
            gap[i] = (Vector(p) - loc).dot(normal) if loc is not None else np.nan
        node_of = np.zeros(len(co), dtype=np.int32)
        head.data.attributes["node"].data.foreach_get("value", node_of)
        np.savez(f"{os.environ['HEAD_DEBUG']}/skin.npz", co=co, gap=gap, node=node_of, kinds=kinds_now,
                 counts=np.array([len(p.vertices) for p in head.data.polygons]),
                 corners=np.array([v for p in head.data.polygons for v in p.vertices]),
                 status=first_status, inner=inner, eye_zone=eye_zone)
    report["folds"] = folds(head, face_tree, kinds_now)
    say(f"folded skin faces {report['folds']}")

    # The skin must hide the blink sheets at rest.
    skin_tree = tree_of([head])
    for side, eye in eyes.items():
        outward = np.array([-eye["sign"], 0.0, 0.0])
        ways = [("front", np.array([0.0, 1.0, 0.0])), ("outward 45 degrees", outward + np.array([0.0, 1.0, 0.0])),
                ("inward 30 degrees", -0.58 * outward + np.array([0.0, 1.0, 0.0])),
                ("from 20 degrees below", np.array([0.0, 0.94, -0.34])), ("from 20 degrees above", np.array([0.0, 0.94, 0.34]))]
        report["eyes"][side]["lid_tuck"] = tuck_lid(eye["lid"], eye["frame"], skin_tree, [w for _, w in ways])
        set_world_mesh(lid_nodes[side], eye["lid"]["verts"], eye["lid"]["faces"], eye["lid"]["uv"])
        say(f"{side} lid tucked behind the skin {report['eyes'][side]['lid_tuck']}")
        report["eyes"][side]["lid_points_shown"] = hidden_share(eye["lid"]["verts"], skin_tree, ways)
        say(f"{side} lid points shown at rest, of {len(eye['lid']['verts'])}: {report['eyes'][side]['lid_points_shown']}")
        if os.environ.get("HEAD_DEBUG"):
            shown = [(k // LID_ROWS, k % LID_ROWS) for k, q in enumerate(eye["lid"]["verts"])
                     if skin_tree.ray_cast(Vector(q + np.array([0, 1e-4, 0])), Vector((0, 1, 0)), 0.3)[0] is None]
            say(f"{side} lid points shown from the front (column, row): {shown}")
        report["eyes"][side]["lining_seen"] = lining_seen(head, kinds_now, eye, tree_of([eye_nodes[side]]))
        say(f"{side} eye lining seen, rays 0.3 mm apart: {report['eyes'][side]['lining_seen']}")

    # Teeth and tongue.
    report["teeth"] = {name: smooth_teeth(bpy.data.objects[name]) for name in ("teethU", "teethL")}
    game_mesh.subdivide(bpy.data.objects["tongue"], 1)
    report["links"] = {name: game_mesh.limit_links(bpy.data.objects[name]) for name in ("head", "tongue")}
    inner_objects = [bpy.data.objects[name] for name in ("teethU", "teethL", "tongue")]
    lip_skin_tree = faces_tree(head, lambda f: kinds_now[f] != KIND["mouth"])
    for name, least in TEETH_BEHIND_LIPS.items():
        report["teeth"][name]["set_back"] = set_back_teeth(bpy.data.objects[name], tree_of([head]), least)
        say(f"{name} set back {report['teeth'][name]['set_back']}")
    report["teeth"]["teethL"]["lowered"] = lower_the_lower_teeth(head, Path(args.poses))
    say(f"teethL lowered {report['teeth']['teethL']['lowered']}")
    tongue_front = float(world_points(bpy.data.objects["tongue"])[:, 1].max())
    report["teeth"]["tongue_front_behind_lower_teeth_mm"] = round(
        (float(world_points(bpy.data.objects["teethL"])[:, 1].max()) - tongue_front) * 1000, 1)
    inner_bm = bmesh.new()
    for obj in [head] + inner_objects:
        part = bmesh.new()
        part.from_mesh(obj.data)
        part.transform(obj.matrix_world)
        if obj is head:
            bmesh.ops.delete(part, geom=[f for f in part.faces if kinds_now[f.index] != KIND["mouth"]], context="FACES")
        temp = bpy.data.meshes.new("inner-tmp")
        part.to_mesh(temp)
        part.free()
        inner_bm.from_mesh(temp)
        bpy.data.meshes.remove(temp)
    inner_tree = BVHTree.FromBMesh(inner_bm)
    inner_bm.free()
    report["mouth_seen_through_closed_lips"] = mouth_seen(lip_skin_tree, inner_tree, mouth["view"], mouth["guide_flat"])
    say(f"mouth seen through the closed lips {report['mouth_seen_through_closed_lips']}")

    # Checks: the blinks.
    face_nodes = {o.name for o in bpy.data.objects["head_g"].children_recursive}
    poser = head_pose.Poser(head, Path(args.poses), only=face_nodes)
    rest_points = poser.rest_points()
    checks = {}
    polygons = [list(poly.vertices) for poly in head.data.polygons]
    boxes = {}
    for side, eye in eyes.items():
        xz = eye["rim_points"][:, [0, 2]]
        boxes[side] = (xz.min(0) - 0.001, xz.max(0) + 0.001)

    def ball_seen(points: np.ndarray) -> dict:
        skin = BVHTree.FromPolygons([Vector(p) for p in points], polygons)
        return {side: visible_ball(skin, tree_of([lid_nodes[side]]), tree_of([eye_nodes[side]]), *boxes[side], BLINK_STEP)
                for side in eyes}

    seen_at_rest = ball_seen(rest_points)
    report["eyeball_rays_seen_at_rest"] = seen_at_rest
    for clip in ("pause1", "pause2", "tlknorm", "listen", "tlklaugh", "dead"):
        if clip not in poser.clips:
            continue
        nodes_of = poser.clips[clip]["nodes"]
        lid_frames = nodes_of.get("eyeLlid")
        if not lid_frames:
            continue
        turn = [2 * math.degrees(math.asin(max(-1.0, min(1.0, -f["rotation"][1])))) for f in lid_frames]
        peak = int(np.argmax(turn))
        pose = poser.frame(clip, peak)
        posed = poser.skinned(pose, rest_points)
        entry = {"frame": peak, "lid_turn_deg": round(turn[peak], 1)}
        seen = ball_seen(posed)
        for side in eyes:
            entry[f"{side}_covered"] = round(1.0 - seen[side] / max(seen_at_rest[side], 1), 3)
        checks[clip] = entry
        poser.reset()
        say(f"blink {clip}: {entry}")
    report["blinks"] = checks
    near = {side: np.nonzero(np.linalg.norm(rest_points - eye["centre"], axis=1) < EYE_NEAR)[0] for side, eye in eyes.items()}
    # Each vertex takes the largest kind among its faces, so a vertex of the lining reads as lining.
    vertex_kinds = np.zeros(len(rest_points), dtype=np.int32)
    for poly in head.data.polygons:
        for v in poly.vertices:
            vertex_kinds[v] = max(vertex_kinds[v], kinds_now[poly.index])
    report["lids_in_eyeball"] = lids_in_ball(poser, rest_points, near, eye_nodes,
                                             ("pause1", "pause2", "tlknorm", "listen", "tlklaugh", "dead", "talk"),
                                             vertex_kinds, {side: eye["centre"] for side, eye in eyes.items()})
    say(f"skin sunk into the eyeballs {report['lids_in_eyeball']}")

    # Renders.
    scene = bpy.context.scene
    drawn = [(head, COLOURS["head"], True), (eye_nodes["left"], COLOURS["eye"], False), (eye_nodes["right"], COLOURS["eye"], False),
             (lid_nodes["left"], COLOURS["lid"], False), (lid_nodes["right"], COLOURS["lid"], False),
             (bpy.data.objects["teethU"], COLOURS["teeth"], False), (bpy.data.objects["teethL"], COLOURS["teeth"], False),
             (bpy.data.objects["tongue"], COLOURS["tongue"], False)]
    views = {
        "front": ((0.0, 0.03, 1.565), (0, 1, 0), 0.26),
        "45": ((0.0, 0.03, 1.565), (-0.7, 0.7, 0.0), 0.26),
        "side": ((0.0, 0.01, 1.565), (-1, 0, 0), 0.26),
        "eyes": ((0.0, 0.07, 1.593), (0, 1, 0), 0.10),
        "eye-left": ((-0.032, 0.07, 1.593), (-0.25, 1, 0.1), 0.045),
        "mouth": ((0.0, 0.09, 1.527), (0, 1, -0.1), 0.07),
        "mouth-45": ((0.0, 0.085, 1.527), (-0.7, 0.7, -0.1), 0.07),
    }
    if os.environ.get("HEAD_DEBUG"):
        views["mouth-top"] = ((0.0, 0.095, 1.537), (0, 1, 0.15), 0.025)
        views["mouth-corner"] = ((-0.026, 0.085, 1.527), (-0.6, 1, 0.0), 0.025)
        views["eye-outer"] = ((-0.045, 0.066, 1.594), (-0.5, 1, 0.1), 0.014)
        views["eye-inner"] = ((-0.023, 0.072, 1.592), (0.2, 1, 0.1), 0.014)
        views["nose-below"] = ((0.0, 0.095, 1.553), (0, 1, -0.8), 0.035)
    renders = shots(scene, drawn, out, f"{args.name}-game-head", views, args.size)
    posed_views = {"eyes": views["eyes"], "eye-left": views["eye-left"]}
    for clip in ("pause1", "tlknorm", "dead"):
        if clip not in checks:
            continue
        pose = poser.frame(clip, checks[clip]["frame"])
        posed = poser.skinned(pose, rest_points)
        copy = posed_copy(head, posed)
        items = [(copy, COLOURS["head"], False)] + drawn[1:]
        renders += shots(scene, items, out, f"{args.name}-{clip}-blink", posed_views, args.size)
        bpy.data.objects.remove(copy)
        poser.reset()
    if os.environ.get("HEAD_DEBUG"):
        # The frames where the turned eyeball reaches deepest into the left eye's skin.
        for clip in ("pause2", "listen"):
            sunk = report["lids_in_eyeball"].get(clip, {}).get("left")
            if not sunk or not sunk["vertices_sunk"]:
                continue
            posed = poser.skinned(poser.frame(clip, sunk["at_frame"]), rest_points)
            copy = posed_copy(head, posed)
            items = [(copy, COLOURS["head"], False)] + drawn[1:]
            renders += shots(scene, items, out, f"{args.name}-{clip}-eye-turn", {"eye-left": views["eye-left"]}, args.size)
            bpy.data.objects.remove(copy)
            poser.reset()
    if "talk" in poser.clips:
        jaw = poser.clips["talk"]["nodes"]["f_jaw_g"]
        widest = int(np.argmin([f["rotation"][1] for f in jaw]))
        pose = poser.frame("talk", widest)
        posed = poser.skinned(pose, rest_points)
        report["lip_patch_in_talk"] = lip_stretch(head, kinds_now, rest_points, posed)
        if os.environ.get("HEAD_DEBUG"):
            poser.reset()
            bones = ("f_jaw_g", "f_Llm_g", "f_Rlm_g", "f_lmc_g", "f_rmc_g", "f_um_g", "head_g")
            rest_m = {b: np.array(bpy.data.objects[b].matrix_world) for b in bones}
            poser.apply(pose)
            sample = mouth["guide"][::5]
            for b in bones:
                move = np.array(bpy.data.objects[b].matrix_world) @ np.linalg.inv(rest_m[b])
                shift = (np.c_[sample, np.ones(len(sample))] @ move.T)[:, :3] - sample
                say(f"bone {b} moves the lip line points (x mm, then shift in mm): " + "; ".join(
                    f"{p[0] * 1000:+.0f}: {s[0] * 1000:+.1f} {s[1] * 1000:+.1f} {s[2] * 1000:+.1f}" for p, s in zip(sample, shift)))
        say(f"lip patch in the widest talk frame {report['lip_patch_in_talk']}")
        copy = posed_copy(head, posed)
        items = [(copy, COLOURS["head"], True)] + drawn[1:]
        renders += shots(scene, items, out, f"{args.name}-talk-open",
                         {"mouth": views["mouth"], "mouth-45": views["mouth-45"]}, args.size)
        bpy.data.objects.remove(copy)
        poser.reset()
        # The original head in the same pose, for comparison.
        original_poser = head_pose.Poser(original_copy, Path(args.poses), only=face_nodes)
        posed = original_poser.skinned(pose, original_poser.rest_points())
        copy = posed_copy(original_copy, posed)
        items = [(copy, COLOURS["head"], True)] + drawn[5:]
        renders += shots(scene, items, out, f"{args.name}-talk-open-original",
                         {"mouth": views["mouth"], "mouth-45": views["mouth-45"]}, args.size)
        bpy.data.objects.remove(copy)
        original_poser.reset()
        report["talk_open_frame"] = widest
    report["renders"] = renders

    # Counts.
    after = {}
    for o in head_objects:
        if o.type == "MESH" and o.kb.render:
            after[o.name] = {"vertices": len(o.data.vertices), "triangles": sum(len(p.vertices) - 2 for p in o.data.polygons)}
    report["after"] = after
    report["triangles_total"] = sum(v["triangles"] for v in after.values())
    report["triangles_face_eyes_mouth"] = sum(after[n]["triangles"] for n in ("head", "eyeLA", "eyeRA", "eyeLlid", "eyeRlid",
                                                                              "teethU", "teethL", "tongue") if n in after)

    # Save the head on its own.
    if "kind" in head.data.attributes:
        kinds_after = np.zeros(len(head.data.polygons), dtype=np.int32)
        head.data.attributes["kind"].data.foreach_get("value", kinds_after)
        np.save(out / f"{args.name}-face-kinds.npy", kinds_after)
    bpy.data.objects.remove(original_copy, do_unlink=True)
    root = next(o for o in head_objects if o.parent is None or o.parent.name not in head_names)
    root.parent = None
    root.matrix_basis = Matrix.Identity(4)
    for o in body_objects + [face_obj, lashes_obj]:
        bpy.data.objects.remove(o, do_unlink=True)
    blend = out / f"{args.name}-game-head.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    report["blend"] = str(blend)
    report["seconds"] = round(time.time() - began, 1)
    (out / f"{args.name}-game-head.json").write_text(json.dumps(report, indent=2, default=float), encoding="utf-8")
    say(f"done, {report['triangles_total']:,} triangles")


if __name__ == "__main__":
    main()
