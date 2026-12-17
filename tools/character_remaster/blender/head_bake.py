"""Step H3, part 2: lay out the game head's texture and bake its maps from the head sculpt.

The input is the game head of `head_game_mesh.py` and the head sculpt's
detail file of step H2. The script does these things.

1. It hangs the head on the body's headhook, so that it stands where the
   sculpt was fitted, as `head_game_mesh.py` did.
2. It lays out one texture sheet for the head skin, both eyeballs, both
   blink sheets, the teeth and the tongue. The two hair meshes are left
   alone, because step H4 replaces them.
   - The head skin keeps the seams of the original head's texture islands
     between its old faces. The eye and lip patches join the face island.
     A seam also runs wherever the skin meets the mouth's inner pocket or the
     eyes' lining. The skin and the tongue are then unwrapped again.
   - Each eyeball keeps its front view, with the iris in the middle. Each
     blink sheet keeps its grid, and the teeth keep their strips.
   - Each island gets a share of pixels for its size on the head. The skin
     gets 1, the blink sheets 0.5, the lining 0.5, the teeth 0.5, the tongue
     0.3 and the mouth's pocket 0.25. Each eyeball gets 2.5, because the
     iris is seen up close in dialogue. Blender then packs the islands onto
     the sheet and may turn them.
3. It bakes, with Cycles on the GPU, from the sculpt's face part onto the
   head skin and the blink sheets: the colour without light, the normal map
   in tangent space, and the roughness. Each skin point looks for the
   sculpt from 3 mm outside to 3 mm inside. Each blink sheet point looks
   from 6 mm outside, because the sheet lies up to 4 mm behind the upper
   lid's skin. The sculpt has no lashes in this bake, so they do not smear
   onto the lids.
4. It bakes the ambient occlusion on the head skin, the teeth and the
   tongue, with the eyeballs and the blink sheets hidden. The eyeballs turn
   and the blink sheets move, so a shadow baked onto them would move with
   them. They get no occlusion.
5. It paints each eyeball from the sculpt's iris. The upper lid covers
   about the upper half of the iris, and the lower lid a little of the
   bottom, so the sculpt has no colour there. The iris is read in 48 rings
   of 256 points around its middle. In each ring, a hidden stretch takes
   the ring's shown points mirrored about each of its two ends, and the two
   mirror images cross-fade in the middle third of the stretch. A mirror
   image meets the shown points without a step, and the iris's fibres stay
   fibres that run outward.
   The white of the eye is one colour. It starts as the median of what the
   sculpt shows between 1.2 and 1.6 iris radii from the middle, which is
   shaded and pink. That colour moves halfway to its own grey and is then
   scaled so that its brightest channel is 0.80. The white darkens by up to
   15% toward the back of the eyeball.
6. It paints flat colours where the sculpt has nothing to give: the mouth's
   pocket, the eyes' lining, the teeth and the tongue. The teeth are an
   ivory that darkens to 45% toward the back of the arch and by 30% at the
   gum, with a thin darker line between teeth every 7.5 mm, so they do not
   read as one white band when she talks. Skin that the bake
   did not reach, mostly under the hair, takes the colour of the nearest
   baked skin. A band of forehead under the roll of hair shows, and a dark
   flat colour there looked like a hole.
   - A baked normal that leans more than about 60 degrees from the game
     surface fades to flat. Such normals come from rays that met the inside
     of the sculpt's hair shell along the hairline.
   - The strip of forehead that the sculpt's diagonal lock of hair covered
     was painted a little lighter and without pores. Step H4 removes the
     lock, so the strip is evened out: its colour, averaged along the
     lock's line, is smoothed across it over 1.5 mm, and each texel takes
     the pores of the skin 18 mm further down her forehead.
7. It writes the maps as PNG files, and the laid-out head as a .blend file
   for the export of step H5.
   - `<texture>.png` is the colour.
   - `<texture>_n.png` is the normal map.
   - `<texture>_rm.png` holds roughness in red, metalness in green and the
     cavity in blue, with alpha at 255 everywhere. kjk multiplies all
     diffuse light by the cavity, so the baked occlusion is softened as
     `game_paint.py` softens the body's. It is raised to at least 0.5, and
     then 60% of what remains below 1 is kept, so the darkest cavity is 0.7.
   - `<texture>_eye.png` is the eye texture in the eyeball's front view, for
     the review.

Run through run_blender.py:
    python run_blender.py head_bake.py -- --game head-75-3-game-head.blend --body p_bastilabb.mdl \\
        --detail head-75-3-detail.blend --sculpt head-75-3 --out <folder> --name head-75-3
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

import game_bake  # noqa: E402
import head_eyes  # noqa: E402
import kb_common  # noqa: E402
import pose_guides  # noqa: E402
import uv_raster  # noqa: E402

SKIN = "head"
EYES = ("eyeLA", "eyeRA")
LIDS = ("eyeLlid", "eyeRlid")
TEETH = ("teethU", "teethL")
TONGUE = "tongue"
# The face kinds that head_game_mesh.py stores on the head skin.
KIND_SKIN, KIND_MOUTH, KIND_SOCKET, KIND_LID_SKIN, KIND_LINING, KIND_LIP_SKIN = range(6)
SKIN_KINDS = (KIND_SKIN, KIND_LID_SKIN, KIND_LIP_SKIN)
LINING_KINDS = (KIND_SOCKET, KIND_LINING)
# The share of pixels each kind of island gets for its size, as a square of the length scale.
SHARE = {"skin": 1.0, "mouth": 0.25, "lining": 0.5, "lid": 0.5, "teeth": 0.5, "tongue": 0.3, "eye": 2.5}
PACK_MARGIN = 0.003
# How far outside each surface the bake starts looking for the sculpt, and how far it looks (m).
SKIN_CAGE, SKIN_REACH = 0.003, 0.006
LID_CAGE, LID_REACH = 0.006, 0.012
GROW = 16
# Flat colours (sRGB, 0 to 1) and roughness for the parts the sculpt does not cover.
FLAT = {
    "mouth": ((0.30, 0.11, 0.11), 0.5),
    "lining": ((0.78, 0.50, 0.47), 0.3),
    "teeth": ((0.80, 0.76, 0.68), 0.3),
    "tongue": ((0.68, 0.33, 0.33), 0.45),
}
# The teeth are shaded so they do not read as one white band. Distances run along the arch of the teeth, a
# circle of TEETH_ARCH radius behind the front teeth (m). Teeth beyond TEETH_FRONT from the middle darken, down
# to TEETH_BACK of the colour at TEETH_FRONT + TEETH_FADE. A thin dark line of width TEETH_GAP and strength
# TEETH_GAP_DARK parts the teeth every TEETH_WIDTH, starting at the middle. The teeth darken by TEETH_ROOT_DARK
# toward the gum, over TEETH_ROOT from the gum edge.
TEETH_ARCH = 0.025
TEETH_FRONT = 0.008
TEETH_FADE = 0.015
TEETH_BACK = 0.45
TEETH_WIDTH = 0.0075
TEETH_GAP = 0.0004
TEETH_GAP_DARK = 0.35
TEETH_ROOT = 0.002
TEETH_ROOT_DARK = 0.3
# Skin that the bake did not reach takes the colour of the nearest baked skin. The sculpt's face part ends in a
# ragged edge under the hair, and the original head's opening for the hair starts lower at the front than the
# sculpt's hairline, so a band of forehead under the roll of hair shows. A dark flat colour there looked like a
# hole. The nearest baked skin is found among at most SCALP_SOURCES baked texels, and the filled texels get
# SCALP_ROUGHNESS.
SCALP_SOURCES = 400000
SCALP_ROUGHNESS = 0.6
EYE_ROUGHNESS = 0.1
# The eye texture: its size in pixels, the rings and angles that read the iris, how far beyond the iris's edge the
# iris blends into the white (as a share of its radius), and how far a sculpt point may lie from the eyeball (m).
EYE_SIZE = 512
IRIS_RINGS = 48
IRIS_ANGLES = 256
IRIS_BLEND = (1.0, 1.08)
EYE_NEAR = 0.0004
WHITE_RING = (1.2, 1.6)
WHITE_DARKEN = 0.15
# The sculpt's eye white is shaded and pink. It moves halfway to its own grey and is then scaled so that its
# brightest channel is 0.80.
WHITE_GREY = 0.5
WHITE_TARGET = 0.80
# A baked normal that leans further from the game surface than this (as the cosine) is not sculpt detail. It comes
# from rays that met the inside of the sculpt's hair shell. It fades to flat between the two values.
NORMAL_FADE = (0.35, 0.65)
# The cavity is raised to at least 0.5, and then 60% of what remains below 1 is kept, as in game_paint.py.
CAVITY_FLOOR = 0.5
CAVITY_KEEP = 0.6


# The sculpt's skin under the diagonal lock of hair that crossed her forehead was painted without pores and a few
# shades lighter. The lock is gone (step H4), so that strip showed as a faint diagonal stripe. The strip's middle
# line runs through LOCK_LINE, two points given as (m to her right of the head's middle, m above the eyes), the
# same line that head_hair.py uses to remove the lock. Seen from the front, a texel's distance from that line,
# taken square to it, decides how much it changes: fully up to BAND_FULL, and not at all from BAND_NONE (m).
# Only skin in front of BAND_BEHIND behind the eyes and along the visible part of the strip, BAND_ALONG (m along
# the line from its first point), is touched, fading out over BAND_END at both ends. Texels whose blurred colour
# is darker than BAND_SKIN (sRGB luma, fading in over 0.1) are painted hair, and they are left alone. No texel
# changes by more than BAND_MOST.
LOCK_LINE = ((0.0388, 0.0403), (-0.033, 0.0671))
BAND_FULL = 0.005
BAND_NONE = 0.008
BAND_BEHIND = 0.03
BAND_ALONG = (-0.035, 0.08)
BAND_END = 0.01
BAND_SKIN = 0.45
BAND_MOST = 0.06
# Two changes are made. First, the strip's colour, averaged along the line in bins BAND_BIN long and BAND_STEP
# wide, is smoothed across the line over BAND_SMOOTH, so that the lighter strip and its darker edge fade into the
# skin around them while the slow darkening toward the hairline stays. Second, each texel gets the pores of the
# skin BAND_SHIFT further down her forehead: that texel's colour less its colour blurred over BAND_BLUR texels.
BAND_BIN = 0.005
BAND_STEP = 0.0005
BAND_SMOOTH = 0.0015
BAND_SHIFT = 0.018
BAND_BLUR = 6
BAND_PORE = 0.025


def box_blur(image: np.ndarray, radius: int, passes: int = 3) -> np.ndarray:
    """A blur close to a Gaussian, made from box blurs along both axes."""
    out = image.astype(np.float32)
    for _ in range(passes):
        for axis in (0, 1):
            pad = [(0, 0)] * out.ndim
            pad[axis] = (radius + 1, radius)
            c = np.cumsum(np.pad(out, pad, mode="edge"), axis=axis)
            hi = np.take(c, np.arange(2 * radius + 1, c.shape[axis]), axis=axis)
            lo = np.take(c, np.arange(0, c.shape[axis] - 2 * radius - 1), axis=axis)
            out = (hi - lo) / (2 * radius + 1)
    return out


def even_lock_band(colour: np.ndarray, mask: np.ndarray, place: np.ndarray, middle_x: float, eye_y: float,
                   eye_z: float) -> dict:
    """Even out the strip of forehead skin that the removed lock of hair covered, in place.

    `colour` is the (size, size, 4) colour sheet, `mask` marks its skin texels, and `place` holds the position of
    each of them on the hung head, in the order np.nonzero gives.
    """
    from mathutils.kdtree import KDTree
    (x1, z1), (x2, z2) = LOCK_LINE
    along = np.array([x2 - x1, z2 - z1])
    along /= np.linalg.norm(along)
    up = np.array([-along[1], along[0]])
    if up[1] < 0:
        up = -up
    flat = np.stack([place[:, 0] - middle_x - x1, place[:, 2] - eye_z - z1], 1)
    t = flat @ along
    d = flat @ up
    reach = BAND_SHIFT + BAND_NONE + 0.004
    near = (place[:, 1] > eye_y - BAND_BEHIND) & (t > BAND_ALONG[0] - 0.01) & (t < BAND_ALONG[1] + 0.01) & (np.abs(d) < reach)
    rows, cols = np.nonzero(mask)
    rows, cols, t, d, place = rows[near], cols[near], t[near], d[near], place[near]
    rgb = colour[rows, cols, :3].astype(np.float64)

    # The colour across the line, averaged along it.
    t0 = BAND_ALONG[0] - 0.01
    t_bins = int(np.ceil((BAND_ALONG[1] - BAND_ALONG[0] + 0.02) / BAND_BIN))
    d_bins = int(np.ceil(2 * reach / BAND_STEP))
    ti = np.clip(((t - t0) / BAND_BIN).astype(int), 0, t_bins - 1)
    di = np.clip(((d + reach) / BAND_STEP).astype(int), 0, d_bins - 1)
    total = np.zeros((t_bins, d_bins, 3))
    count = np.zeros((t_bins, d_bins))
    np.add.at(total, (ti, di), rgb)
    np.add.at(count, (ti, di), 1.0)
    sigma = BAND_SMOOTH / BAND_STEP
    k = np.arange(-int(3 * sigma), int(3 * sigma) + 1)
    kernel = np.exp(-0.5 * (k / sigma) ** 2)

    def across(a: np.ndarray) -> np.ndarray:
        return np.apply_along_axis(lambda v: np.convolve(v, kernel, mode="same"), 1, a)

    smooth_total = np.stack([across(total[..., c]) for c in range(3)], -1)
    smooth_count = across(count)
    raw = total / np.maximum(count, 1)[..., None]
    smooth = smooth_total / np.maximum(smooth_count, 1e-9)[..., None]
    shift = np.where((count >= 20)[..., None], smooth - raw, 0.0)
    # Between the bins' middles along the line, the shift changes in a straight line, so no bin edge shows.
    tf = np.clip((t - t0) / BAND_BIN - 0.5, 0.0, t_bins - 1.0)
    ta = np.floor(tf).astype(int)
    tb = np.minimum(ta + 1, t_bins - 1)
    tw = (tf - ta)[:, None]

    # The pores of the skin further down.
    r0, r1 = rows.min() - 4 * BAND_BLUR, rows.max() + 4 * BAND_BLUR + 1
    c0, c1 = cols.min() - 4 * BAND_BLUR, cols.max() + 4 * BAND_BLUR + 1
    r0, c0 = max(r0, 0), max(c0, 0)
    patch = colour[r0:r1, c0:c1, :3]
    blurred = box_blur(patch, BAND_BLUR)
    detail = patch - blurred
    luma = blurred @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    skin = np.clip((luma - BAND_SKIN) / 0.1, 0.0, 1.0)
    source = d < -BAND_NONE
    tree = KDTree(int(source.sum()))
    for i, q in enumerate(place[source]):
        tree.insert(q, i)
    tree.balance()
    src_rows, src_cols = rows[source], cols[source]
    band = np.abs(d) < BAND_NONE
    br, bc = rows[band] - r0, cols[band] - c0
    tb_ = t[band]
    weight = (np.clip((BAND_NONE - np.abs(d[band])) / (BAND_NONE - BAND_FULL), 0.0, 1.0)
              * np.clip((tb_ - BAND_ALONG[0]) / BAND_END, 0.0, 1.0) * np.clip((BAND_ALONG[1] - tb_) / BAND_END, 0.0, 1.0)
              * skin[br, bc])
    down = np.array([up[0], 0.0, up[1]]) * BAND_SHIFT
    found = np.array([tree.find(q)[1] for q in place[band] - down])
    sr, sc = src_rows[found] - r0, src_cols[found] - c0
    # A copied texel that stands out by more than BAND_PORE is a crease or an island's edge, not a pore.
    pores = np.clip(detail[sr, sc], -BAND_PORE, BAND_PORE) * skin[sr, sc][:, None] - detail[br, bc]
    di_b = di[band]
    smoothing = shift[ta[band], di_b] * (1 - tw[band]) + shift[tb[band], di_b] * tw[band]
    change = np.clip((smoothing + pores) * weight[:, None], -BAND_MOST, BAND_MOST)
    colour[rows[band], cols[band], :3] = np.clip(rgb[band] + change, 0.0, 1.0)
    return {"texels": int(band.sum()), "fully": int((weight >= 1).sum()),
            "largest_smoothing_shift": round(float(np.abs(smoothing[weight > 0.5]).max()) * 255, 1),
            "mean_change": round(float(np.abs(change).mean()) * 255, 2)}


def loop_uvs(obj: bpy.types.Object) -> np.ndarray:
    uv = np.empty(len(obj.data.loops) * 2)
    obj.data.uv_layers["UVMap"].data.foreach_get("uv", uv)
    return uv.reshape(-1, 2)


def set_loop_uvs(obj: bpy.types.Object, uv: np.ndarray) -> None:
    obj.data.uv_layers["UVMap"].data.foreach_set("uv", uv.ravel())


def triangles(obj: bpy.types.Object) -> tuple[np.ndarray, np.ndarray]:
    """The loops of each triangle and the face it belongs to."""
    mesh = obj.data
    mesh.calc_loop_triangles()
    loops = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
    mesh.loop_triangles.foreach_get("loops", loops)
    face = np.empty(len(mesh.loop_triangles), dtype=np.int64)
    mesh.loop_triangles.foreach_get("polygon_index", face)
    return loops.reshape(-1, 3), face


def world_corners(obj: bpy.types.Object) -> np.ndarray:
    """The world place of each loop's vertex."""
    mesh = obj.data
    co = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    world = np.array(obj.matrix_world)
    co = co.reshape(-1, 3) @ world[:3, :3].T + world[:3, 3]
    vertex_of_loop = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", vertex_of_loop)
    return co[vertex_of_loop]


def face_kinds(obj: bpy.types.Object) -> np.ndarray:
    kinds = np.zeros(len(obj.data.polygons), dtype=np.int32)
    if "kind" in obj.data.attributes:
        obj.data.attributes["kind"].data.foreach_get("value", kinds)
    return kinds


def uv_layer_named(obj: bpy.types.Object) -> None:
    """Give the mesh's texture coordinates the name UVMap, as KotorBlender's export and the bake expect."""
    layers = obj.data.uv_layers
    if "UVMap" not in layers:
        layers[0].name = "UVMap"
    layers.active = layers["UVMap"]
    for layer in list(layers):
        if layer.name != "UVMap":
            layers.remove(layer)


def skin_seams(obj: bpy.types.Object) -> int:
    """Mark the head skin's seams and return how many edges they take.

    A seam runs between faces of different groups (skin, mouth pocket,
    lining), and between two old skin faces whose texture coordinates
    differ at the edge, which is where the original head's islands meet.
    """
    mesh = obj.data
    kinds = face_kinds(obj)
    group = np.where(np.isin(kinds, SKIN_KINDS), 0, np.where(kinds == KIND_MOUTH, 1, 2))
    uv = loop_uvs(obj)
    vertex_of_loop = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", vertex_of_loop)
    corner = {}
    for poly in mesh.polygons:
        for k in range(poly.loop_start, poly.loop_start + poly.loop_total):
            corner[(poly.index, int(vertex_of_loop[k]))] = uv[k]
    edge_faces: dict = {}
    for poly in mesh.polygons:
        for key in poly.edge_keys:
            edge_faces.setdefault(key, []).append(poly.index)
    seams = np.zeros(len(mesh.edges), dtype=bool)
    for edge in mesh.edges:
        faces = edge_faces.get(edge.key, [])
        if len(faces) != 2:
            continue
        a, b = faces
        if group[a] != group[b]:
            seams[edge.index] = True
        elif kinds[a] == KIND_SKIN and kinds[b] == KIND_SKIN:
            seams[edge.index] = any(np.abs(corner[(a, v)] - corner[(b, v)]).max() > 1e-5 for v in edge.key)
    mesh.edges.foreach_set("use_seam", seams)
    return int(seams.sum())


def eye_geometry(obj: bpy.types.Object) -> dict:
    """The eyeball's centre, axis, sclera radius and iris radius, read back from its mesh.

    The first vertex is the front pole and the last is the back pole. The
    texture coordinates put the iris's edge at 0.30 of the square's width
    from the middle.
    """
    mesh = obj.data
    world = np.array(obj.matrix_world)
    co = np.array([v.co for v in mesh.vertices]) @ world[:3, :3].T + world[:3, 3]
    back = co[-1]
    uv = loop_uvs(obj)
    vertex_of_loop = np.array([loop.vertex_index for loop in mesh.loops])
    radius_back = None
    # The sclera's radius is the same in every direction away from the cornea, so the centre lies one radius in
    # front of the back pole, along the line to the front pole.
    axis = co[0] - back
    axis /= np.linalg.norm(axis)
    side_points = co[np.abs((co - back) @ axis - np.linalg.norm(co[0] - back) / 2) < 0.002]
    if len(side_points):
        # A sphere through the back pole: |p - (back + axis r)| = r for points on the side.
        d = side_points - back
        radius_back = float(np.median((d * d).sum(1) / (2 * (d @ axis))))
    sclera = radius_back if radius_back else float(np.linalg.norm(co[0] - back) / 2)
    centre = back + axis * sclera
    flat = np.linalg.norm((co - centre) - np.outer((co - centre) @ axis, axis), axis=1)
    off = np.linalg.norm(uv - 0.5, axis=1)
    pick = (off > 0.05) & (off < 0.4)
    iris = float(np.median(flat[vertex_of_loop[pick]] * 0.30 / off[pick]))
    return {"centre": centre, "axis": axis, "sclera": sclera, "iris": iris}


def island_scale(objects: list[bpy.types.Object], eyes: dict) -> dict:
    """Scale each island about its middle so its pixels match its share for its size on the head."""
    report = {}
    for obj in objects:
        mesh = obj.data
        uv = loop_uvs(obj)
        vertex_of_loop = np.empty(len(mesh.loops), dtype=np.int64)
        mesh.loops.foreach_get("vertex_index", vertex_of_loop)
        face_of_loop = np.repeat(np.arange(len(mesh.polygons)), [p.loop_total for p in mesh.polygons])
        island = uv_raster.islands(vertex_of_loop, uv, face_of_loop, len(mesh.polygons))
        loops, tri_face = triangles(obj)
        pos = world_corners(obj)
        a, b, c = pos[loops[:, 0]], pos[loops[:, 1]], pos[loops[:, 2]]
        area3 = np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2
        ua, ub, uc = uv[loops[:, 0]], uv[loops[:, 1]], uv[loops[:, 2]]
        area_uv = np.abs((ub - ua)[:, 0] * (uc - ua)[:, 1] - (ub - ua)[:, 1] * (uc - ua)[:, 0]) / 2
        if obj.name == SKIN:
            kinds = face_kinds(obj)
            kind_share = np.where(np.isin(kinds, SKIN_KINDS), SHARE["skin"],
                                  np.where(kinds == KIND_MOUTH, SHARE["mouth"], SHARE["lining"]))
            weight = kind_share[tri_face]
        elif obj.name in LIDS:
            weight = np.full(len(tri_face), SHARE["lid"])
        elif obj.name in TEETH:
            weight = np.full(len(tri_face), SHARE["teeth"])
        else:
            weight = np.full(len(tri_face), SHARE["tongue"])
        tri_island = island[tri_face]
        for i in np.unique(island):
            pick = tri_island == i
            loops_here = np.nonzero(island[face_of_loop] == i)[0]
            middle = uv[loops_here].mean(0)
            if obj.name in EYES:
                # One unit of the eye's front view spans iris / 0.30 on the eyeball.
                scale = math.sqrt(SHARE["eye"]) * eyes[obj.name]["iris"] / 0.30
            else:
                uv_area = area_uv[pick].sum()
                if uv_area <= 0:
                    continue
                scale = math.sqrt((area3[pick] * weight[pick]).sum() / uv_area)
            uv[loops_here] = middle + (uv[loops_here] - middle) * scale
        set_loop_uvs(obj, uv)
        report[obj.name] = {"islands": int(island.max()) + 1}
    return report


def layout(objects: list[bpy.types.Object], eyes: dict) -> dict:
    """Seams, unwrapping, island sizes and packing."""
    skin = bpy.data.objects[SKIN]
    tongue = bpy.data.objects[TONGUE]
    report = {"skin_seam_edges": skin_seams(skin)}
    bpy.context.scene.tool_settings.use_uv_select_sync = True
    with game_bake.edit([skin]):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.unwrap(method="ANGLE_BASED", fill_holes=True, correct_aspect=True, margin=0.0)
        bpy.ops.object.mode_set(mode="OBJECT")
    with game_bake.edit([tongue]):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.0, correct_aspect=True)
        bpy.ops.object.mode_set(mode="OBJECT")
    report["islands"] = island_scale(objects, eyes)
    with game_bake.edit(objects):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.pack_islands(rotate=True, scale=True, merge_overlap=False, margin_method="FRACTION",
                                margin=PACK_MARGIN, shape_method="CONCAVE")
        bpy.ops.object.mode_set(mode="OBJECT")
    used = 0.0
    for obj in objects:
        uv = loop_uvs(obj)
        loops, _ = triangles(obj)
        ua, ub, uc = uv[loops[:, 0]], uv[loops[:, 1]], uv[loops[:, 2]]
        area = np.abs((ub - ua)[:, 0] * (uc - ua)[:, 1] - (ub - ua)[:, 1] * (uc - ua)[:, 0]) / 2
        if obj.name in EYES:
            area = area / 2  # the front view covers the front and the back of the eyeball
        used += float(area.sum())
    report["sheet_used"] = round(used, 4)
    return report


def load_part(detail: Path, name: str) -> bpy.types.Object:
    with bpy.data.libraries.load(str(detail)) as (src, dst):
        dst.objects = [name]
    part = dst.objects[0]
    bpy.context.scene.collection.objects.link(part)
    return part


def fill_iris(polar: np.ndarray, seen: np.ndarray) -> int:
    """Fill the iris points that the lids hid in the sculpt, in place, and return how many were filled.

    The sculpt shows only part of each ring of the iris. In each ring, a hidden stretch takes the ring's shown
    points mirrored about each of its two ends. Near its left end it shows the mirror image of the points left of
    it, and near its right end the mirror image of the points right of it. The two mirror images cross-fade in the
    middle. A mirror image meets the shown points without a step, and the iris's fibres, which run outward from
    the middle, stay fibres that run outward.
    """
    rings, count, _ = polar.shape
    filled = 0
    for i in range(rings):
        if not seen[i].any():
            # A ring that the sculpt hides entirely takes the nearest ring inward that it shows.
            j = i - 1
            while j >= 0 and not seen[j].any():
                j -= 1
            if j >= 0:
                polar[i] = polar[j]
                seen[i] = seen[j]
                filled += count
    for i in range(rings):
        shown = seen[i]
        if shown.all() or not shown.any():
            continue
        source = polar[i].copy()
        shown_at = np.nonzero(shown)[0]

        def nearest_shown(k: int) -> int:
            gap = np.abs((shown_at - k + count // 2) % count - count // 2)
            return int(shown_at[np.argmin(gap)])

        start = int(shown_at[0])
        # Find each hidden stretch, going round from a shown point.
        stretches, stretch = [], []
        for step in range(1, count + 1):
            k = (start + step) % count
            if not shown[k]:
                stretch.append(k)
            elif stretch:
                stretches.append(stretch)
                stretch = []
        for stretch in stretches:
            width = len(stretch)
            left, right = (stretch[0] - 1) % count, (stretch[-1] + 1) % count
            for d, k in enumerate(stretch):
                from_left = source[nearest_shown((left - d) % count)]
                from_right = source[nearest_shown((right + (width - 1 - d)) % count)]
                t = (d + 0.5) / width
                w = float(np.clip((t - 0.35) / 0.3, 0.0, 1.0))
                w = w * w * (3 - 2 * w)
                polar[i, k] = from_left * (1 - w) + from_right * w
                filled += 1
    return filled


def eye_texture(obj: bpy.types.Object, before: np.ndarray, eye: dict, surface: head_eyes.Surface) -> tuple[np.ndarray, dict]:
    """The eye texture in the eyeball's front view, rows from the bottom up, sRGB 0 to 1."""
    size = EYE_SIZE
    loops, _ = triangles(obj)
    pos = world_corners(obj)
    centre, axis = eye["centre"], eye["axis"]
    # Only the front half: the front view also holds the back of the eyeball.
    middle = (pos[loops[:, 0]] + pos[loops[:, 1]] + pos[loops[:, 2]]) / 3
    front = ((middle - centre) @ axis) > 0
    owner, share = uv_raster.cover(size, before[loops[front]])
    tri = np.nonzero(front)[0]
    has = owner >= 0
    corners = pos[loops[tri]]  # (T, 3, 3)
    point = np.einsum("hwk,hwkj->hwj", share, corners[np.where(has, owner, 0)])
    known = np.zeros((size, size), dtype=bool)
    colour = np.zeros((size, size, 3), dtype=np.float32)
    ys, xs = np.nonzero(has)
    rho = np.hypot((xs + 0.5) / size - 0.5, (ys + 0.5) / size - 0.5) / 0.30
    for y, x, r in zip(ys, xs, rho):
        if r > WHITE_RING[1] + 0.1:
            continue
        p = Vector(point[y, x])
        loc, normal, index, dist = surface.tree.find_nearest(p, EYE_NEAR)
        if loc is None:
            continue
        out = np.array(p) - centre
        out /= np.linalg.norm(out)
        if np.array(normal) @ out < 0.9:
            continue
        colour[y, x] = surface.colour(index, loc)
        known[y, x] = True
    # The white of the eye.
    grid_y, grid_x = np.mgrid[0:size, 0:size]
    rho_all = np.hypot((grid_x + 0.5) / size - 0.5, (grid_y + 0.5) / size - 0.5) / 0.30
    ring = known & (rho_all >= WHITE_RING[0]) & (rho_all <= WHITE_RING[1])
    white = np.median(colour[ring], axis=0) if ring.any() else np.array([0.85, 0.83, 0.8])
    shaded_white = white.copy()
    white = white * (1 - WHITE_GREY) + white.mean() * WHITE_GREY
    white = white * (WHITE_TARGET / max(float(white.max()), 1e-3))
    # The iris in rings around its middle.
    radii = np.linspace(0.0, IRIS_BLEND[1] * 1.02, IRIS_RINGS)
    angles = np.linspace(0.0, 2 * np.pi, IRIS_ANGLES, endpoint=False)
    polar = np.zeros((IRIS_RINGS, IRIS_ANGLES, 3), dtype=np.float32)
    seen = np.zeros((IRIS_RINGS, IRIS_ANGLES), dtype=bool)
    for i, r in enumerate(radii):
        u = 0.5 + 0.30 * r * np.cos(angles)
        v = 0.5 + 0.30 * r * np.sin(angles)
        cx = np.clip((u * size).astype(int), 0, size - 1)
        cy = np.clip((v * size).astype(int), 0, size - 1)
        seen[i] = known[cy, cx]
        polar[i] = colour[cy, cx]
    points_read = int(seen.sum())
    filled = fill_iris(polar, seen)
    # Put the rings back onto the square, and blend the iris's edge into the white.
    angle_all = np.arctan2((grid_y + 0.5) / size - 0.5, (grid_x + 0.5) / size - 0.5) % (2 * np.pi)
    ri = np.clip(rho_all / radii[-1] * (IRIS_RINGS - 1), 0, IRIS_RINGS - 1)
    r0 = np.floor(ri).astype(int)
    r1 = np.minimum(r0 + 1, IRIS_RINGS - 1)
    fr = (ri - r0)[..., None]
    ai = np.round(angle_all / (2 * np.pi) * IRIS_ANGLES).astype(int) % IRIS_ANGLES
    iris = polar[r0, ai] * (1 - fr) + polar[r1, ai] * fr
    blend = np.clip((rho_all - IRIS_BLEND[0]) / (IRIS_BLEND[1] - IRIS_BLEND[0]), 0.0, 1.0)[..., None]
    darken = 1.0 - WHITE_DARKEN * np.clip((rho_all - WHITE_RING[1]) / (1 / 0.30 * 0.5 - WHITE_RING[1]), 0.0, 1.0)
    out = iris * (1 - blend) + (white[None, None, :] * darken[..., None]) * blend
    info = {"texels_read": int(known.sum()), "iris_points_filled": int(filled),
            "iris_points_read": points_read, "white_srgb": [round(float(c), 3) for c in white],
            "sculpt_white_srgb": [round(float(c), 3) for c in shaded_white],
            "sclera_mm": round(eye["sclera"] * 1000, 2), "iris_mm": round(eye["iris"] * 1000, 2)}
    return out.astype(np.float32), info


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--game", required=True)
    parser.add_argument("--body", required=True)
    parser.add_argument("--detail", required=True)
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--size", type=int, default=4096)
    parser.add_argument("--texture", default="p_bastilah04")
    parser.add_argument("--samples", type=int, default=16)
    parser.add_argument("--ao-samples", type=int, default=64)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.game).resolve()))
    scene = bpy.context.scene
    names = [SKIN, *EYES, *LIDS, *TEETH, TONGUE]
    targets = [bpy.data.objects[n] for n in names]
    report: dict = {"game": str(Path(args.game).resolve()), "size": args.size, "texture": args.texture}

    # Hang the head on the body's headhook.
    head_names = {o.name for o in bpy.data.objects}
    root = next(o for o in bpy.data.objects if o.parent is None and o.type == "EMPTY" and o.name.lower() == "p_bastilah")
    body_objects = pose_guides.import_model(Path(args.body).resolve())
    hook = next(o for o in body_objects if o.name.lower().split(".")[0] == "headhook")
    root.parent = hook
    root.matrix_parent_inverse = Matrix.Identity(4)
    root.matrix_basis = Matrix.Identity(4)
    bpy.context.view_layer.update()
    for obj in body_objects:
        obj.hide_render = True

    for obj in targets:
        uv_layer_named(obj)
        obj.kb.bitmap = args.texture
    before = {n: loop_uvs(bpy.data.objects[n]) for n in EYES}
    eyes = {n: eye_geometry(bpy.data.objects[n]) for n in EYES}
    report["eyes"] = {n: {"sclera_mm": round(e["sclera"] * 1000, 2), "iris_mm": round(e["iris"] * 1000, 2)} for n, e in eyes.items()}
    report["layout"] = layout(targets, eyes)
    print(f"[head_bake] layout {json.dumps(report['layout'])}", flush=True)

    face = load_part(Path(args.detail).resolve(), f"{args.sculpt}-face")
    bpy.context.view_layer.update()
    surface = head_eyes.Surface([face])

    # The Cycles bakes.
    scene.render.engine = "CYCLES"
    report["device"] = game_bake.use_gpu()
    scene.cycles.samples = args.samples
    maps = {"colour": ("DIFFUSE", True), "normal": ("NORMAL", False), "roughness": ("ROUGHNESS", False)}
    images = {key: game_bake.new_image(f"{args.name}-{key}", args.size, colour) for key, (_, colour) in maps.items()}
    for obj in scene.objects:
        if obj.type == "MESH" and obj not in targets and obj is not face:
            obj.hide_render = True
    for key, (kind, _) in maps.items():
        for target, cage, reach in [(bpy.data.objects[SKIN], SKIN_CAGE, SKIN_REACH)] + \
                                   [(bpy.data.objects[n], LID_CAGE, LID_REACH) for n in LIDS]:
            game_bake.bake_node(target, images[key])
            t = time.time()
            with game_bake.edit([target, face]):
                bpy.context.view_layer.objects.active = target
                kwargs = {"type": kind, "use_selected_to_active": True, "cage_extrusion": cage, "max_ray_distance": reach,
                          "margin": 0, "use_clear": False, "target": "IMAGE_TEXTURES"}
                if kind == "DIFFUSE":
                    kwargs["pass_filter"] = {"COLOR"}
                if kind == "NORMAL":
                    kwargs["normal_space"] = "TANGENT"
                bpy.ops.object.bake(**kwargs)
            print(f"[head_bake] {key} {target.name}: {time.time() - t:.1f} s", flush=True)

    # Ambient occlusion on the skin, the teeth and the tongue, with the eyes, the blink sheets and the sculpt hidden.
    face.hide_render = True
    for n in (*EYES, *LIDS):
        bpy.data.objects[n].hide_render = True
    scene.cycles.samples = args.ao_samples
    images["ao"] = game_bake.new_image(f"{args.name}-ao", args.size, False)
    for n in (SKIN, *TEETH, TONGUE):
        target = bpy.data.objects[n]
        game_bake.bake_node(target, images["ao"])
        with game_bake.edit([target]):
            bpy.ops.object.bake(type="AO", use_selected_to_active=False, margin=0, use_clear=False, target="IMAGE_TEXTURES")
        print(f"[head_bake] ao {n}", flush=True)
    for n in (*EYES, *LIDS):
        bpy.data.objects[n].hide_render = False

    size = args.size
    colour = game_bake.read(images["colour"], size)
    normal = game_bake.read(images["normal"], size)
    rough = game_bake.read(images["roughness"], size)
    ao = game_bake.read(images["ao"], size)
    baked = colour[..., 3] > 0.5
    report["texels_baked_by_cycles"] = round(float(baked.mean()), 4)
    vec = normal[..., :3] * 2 - 1
    keep = np.clip((vec[..., 2] - NORMAL_FADE[0]) / (NORMAL_FADE[1] - NORMAL_FADE[0]), 0.0, 1.0)
    report["normal_texels_faded"] = int(((keep < 1) & baked).sum())
    vec = vec * keep[..., None] + np.array([0.0, 0.0, 1.0]) * (1 - keep[..., None])
    vec /= np.maximum(np.linalg.norm(vec, axis=-1, keepdims=True), 1e-6)
    normal[..., :3] = vec * 0.5 + 0.5
    del vec, keep

    # Which part lies under each texel.
    parts = []
    for obj in targets:
        loops, tri_face = triangles(obj)
        parts.append((obj, loops, tri_face))
    all_uv = np.concatenate([loop_uvs(obj)[loops] for obj, loops, _ in parts])
    owner, share = uv_raster.cover(size, all_uv)
    firsts = np.cumsum([0] + [len(loops) for _, loops, _ in parts])
    part_of = np.searchsorted(firsts, owner, side="right") - 1
    part_of[owner < 0] = -1
    covered = owner >= 0
    report["texels_covered"] = round(float(covered.mean()), 4)

    def paint(mask: np.ndarray, rgb, roughness: float, cavity: float | None = None) -> None:
        colour[mask, :3] = rgb if np.ndim(rgb) == 1 else rgb[mask]
        colour[mask, 3] = 1.0
        normal[mask] = (0.5, 0.5, 1.0, 1.0)
        rough[mask] = (roughness, roughness, roughness, 1.0)
        if cavity is not None:
            ao[mask] = (cavity, cavity, cavity, 1.0)
        ao[mask, 3] = 1.0

    # The skin's flat parts, and the skin the sculpt does not cover.
    skin_index = names.index(SKIN)
    on_skin = part_of == skin_index
    skin_kinds = face_kinds(bpy.data.objects[SKIN])
    tri_kind = skin_kinds[parts[skin_index][2]]
    texel_kind = np.full(owner.shape, -1)
    texel_kind[on_skin] = tri_kind[owner[on_skin] - firsts[skin_index]]
    paint(texel_kind == KIND_MOUTH, FLAT["mouth"][0], FLAT["mouth"][1])
    paint(np.isin(texel_kind, LINING_KINDS), FLAT["lining"][0], FLAT["lining"][1])
    scalp = on_skin & ~baked & np.isin(texel_kind, SKIN_KINDS)
    report["scalp_texels"] = int(scalp.sum())
    if scalp.any():
        from mathutils.kdtree import KDTree
        corner = world_corners(bpy.data.objects[SKIN])[parts[skin_index][1]]  # (T, 3, 3)
        found = on_skin & baked & np.isin(texel_kind, SKIN_KINDS)

        def places(mask: np.ndarray) -> np.ndarray:
            tri = owner[mask] - firsts[skin_index]
            return np.einsum("nk,nkj->nj", share[mask], corner[tri])

        rows, cols = np.nonzero(found)
        step = max(1, len(rows) // SCALP_SOURCES)
        rows, cols = rows[::step], cols[::step]
        pick = np.zeros_like(found)
        pick[rows, cols] = True
        source_rgb = colour[pick, :3]
        tree = KDTree(int(pick.sum()))
        for i, q in enumerate(places(pick)):
            tree.insert(q, i)
        tree.balance()
        nearest = np.array([tree.find(q)[1] for q in places(scalp)])
        fill = np.zeros(colour.shape[:2] + (3,), dtype=np.float32)
        fill[scalp] = source_rgb[nearest]
        paint(scalp, fill, SCALP_ROUGHNESS)
    # The strip of forehead that the removed lock covered. Only the skin triangles near it are measured.
    skin_obj = bpy.data.objects[SKIN]
    skin_corner = world_corners(skin_obj)[parts[skin_index][1]]  # (T, 3, 3)
    eye_y = float(np.mean([bpy.data.objects[n].matrix_world.translation.y for n in EYES]))
    eye_z = float(np.mean([bpy.data.objects[n].matrix_world.translation.z for n in EYES]))
    sm = np.array(skin_obj.matrix_world)
    skin_co = np.array([v.co for v in skin_obj.data.vertices]) @ sm[:3, :3].T + sm[:3, 3]
    middle_x = float(skin_co[:, 0].mean())
    centre = skin_corner.mean(1)
    (x1, z1), (x2, z2) = LOCK_LINE
    line = np.array([x2 - x1, z2 - z1]) / math.hypot(x2 - x1, z2 - z1)
    flat = np.stack([centre[:, 0] - middle_x - x1, centre[:, 2] - eye_z - z1], 1)
    near_tri = ((centre[:, 1] > eye_y - BAND_BEHIND - 0.01) & (flat @ line > BAND_ALONG[0] - 0.03)
                & (flat @ line < BAND_ALONG[1] + 0.03) & (np.abs(flat @ np.array([-line[1], line[0]])) < 0.04))
    band_mask = on_skin & baked & np.isin(texel_kind, SKIN_KINDS)
    band_mask[band_mask] = near_tri[owner[band_mask] - firsts[skin_index]]
    band_tri = owner[band_mask] - firsts[skin_index]
    band_place = np.einsum("nk,nkj->nj", share[band_mask].astype(np.float64), skin_corner[band_tri])
    report["forehead_strip"] = even_lock_band(colour, band_mask, band_place, middle_x, eye_y, eye_z)
    print(f"[head_bake] forehead strip {json.dumps(report['forehead_strip'])}", flush=True)
    del band_place, band_tri, band_mask

    # The teeth: darker toward the back of the arch and the gum, with a thin line between teeth.
    teeth_co = np.concatenate([world_corners(bpy.data.objects[n]) for n in TEETH])
    front_y = float(teeth_co[:, 1].max())
    middle_x = float((teeth_co[:, 0].min() + teeth_co[:, 0].max()) / 2)
    arch_y = front_y - TEETH_ARCH
    report["teeth_shading"] = {}
    for n in TEETH:
        index = names.index(n)
        mask = part_of == index
        corner = world_corners(bpy.data.objects[n])[parts[index][1]]  # (T, 3, 3)
        place = np.einsum("nk,nkj->nj", share[mask], corner[owner[mask] - firsts[index]])
        along = TEETH_ARCH * np.arctan2(place[:, 0] - middle_x, place[:, 1] - arch_y)
        shade = 1.0 - (1.0 - TEETH_BACK) * np.clip((np.abs(along) - TEETH_FRONT) / TEETH_FADE, 0.0, 1.0)
        gap = np.abs(along - np.round(along / TEETH_WIDTH) * TEETH_WIDTH)
        shade *= 1.0 - TEETH_GAP_DARK * np.exp(-(gap / TEETH_GAP) ** 2)
        z = place[:, 2]
        upper = n == TEETH[0]
        gum = float(corner[..., 2].max() if upper else corner[..., 2].min())
        shade *= 1.0 - TEETH_ROOT_DARK * np.clip(1.0 - np.abs(z - gum) / TEETH_ROOT, 0.0, 1.0)
        fill = np.zeros(colour.shape[:2] + (3,), dtype=np.float32)
        fill[mask] = np.array(FLAT["teeth"][0]) * shade[:, None]
        paint(mask, fill, FLAT["teeth"][1])
        report["teeth_shading"][n] = {"texels": int(mask.sum()),
                                      "shade_10_50_90": np.percentile(shade, [10, 50, 90]).round(2).tolist()}
    paint(part_of == names.index(TONGUE), FLAT["tongue"][0], FLAT["tongue"][1])
    lid_mask = np.isin(part_of, [names.index(n) for n in LIDS])
    ao[lid_mask] = (1.0, 1.0, 1.0, 1.0)

    # The eyes.
    report["eye_texture"] = {}
    for n in EYES:
        obj = bpy.data.objects[n]
        picture, info = eye_texture(obj, before[n], eyes[n], surface)
        report["eye_texture"][n] = info
        if n == EYES[0]:
            game_bake.write_png(out / f"{args.texture}_eye.png", np.dstack([picture, np.ones(picture.shape[:2])]), True)
        index = names.index(n)
        mask = part_of == index
        loops = parts[index][1]
        old = before[n][loops]  # (T, 3, 2)
        tri = owner[mask] - firsts[index]
        old_uv = np.einsum("nk,nkj->nj", share[mask], old[tri])
        rgb = np.zeros(colour.shape[:2] + (3,), dtype=np.float32)
        rgb[mask] = uv_raster.sample(picture, old_uv)
        paint(mask, rgb, EYE_ROUGHNESS, 1.0)
        print(f"[head_bake] eye {n} {json.dumps(info)}", flush=True)

    grown = {key: game_bake.grow(pixels, GROW) for key, pixels in
             (("colour", colour), ("normal", normal), ("roughness", rough), ("ao", ao))}
    # The colour image holds 8-bit sRGB values, which Blender's pixel array gives and takes as they are.
    stem = args.texture
    game_bake.write_png(out / f"{stem}.png", grown["colour"], True)
    game_bake.write_png(out / f"{stem}_n.png", grown["normal"], False)
    rm = np.zeros_like(grown["roughness"])
    rm[..., 0] = grown["roughness"][..., 0]
    rm[..., 1] = 0.0
    # kjk multiplies all diffuse light by the cavity, so it is softened as game_paint.py softens the body's.
    rm[..., 2] = 1.0 - CAVITY_KEEP * (1.0 - np.maximum(grown["ao"][..., 0], CAVITY_FLOOR))
    rm[..., 3] = 1.0
    game_bake.write_png(out / f"{stem}_rm.png", rm, False)

    # Free the head again and save it with its new layout.
    for obj in targets:
        for mat in obj.data.materials:
            node = mat.node_tree.nodes.get("bake-target") if mat and mat.use_nodes else None
            if node is not None:
                mat.node_tree.nodes.remove(node)
    bpy.data.objects.remove(face, do_unlink=True)
    root.parent = None
    root.matrix_basis = Matrix.Identity(4)
    for obj in body_objects:
        if obj.name not in head_names:
            bpy.data.objects.remove(obj, do_unlink=True)
    for image in images.values():
        bpy.data.images.remove(image)
    blend = out / f"{args.name}-head-baked.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend))
    report["blend"] = str(blend)
    report["seconds"] = round(time.time() - started, 1)
    (out / f"{args.name}-head-bake.json").write_text(json.dumps(report, indent=2, default=float), encoding="utf-8")
    print(f"[head_bake] done in {report['seconds']} s", flush=True)


if __name__ == "__main__":
    main()
