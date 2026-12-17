"""Step 2.3, part 6: clean copies of Meshy's texture maps.

The input is the split sculpt from sculpt_parts.py and Meshy's returned
folder. Meshy's own files are never changed. The script writes new files with
`_clean` in their names, and it repairs two places.

The two collar patches
    sculpt_parts.py fills the two slits that the hair tails left in the yoke,
    and gives each patch its own small area of the texture. That area lies in
    the islands of the head, the hair or the hands, which no kept face uses any
    more. This script paints each patch the way a texture artist would with a
    clone brush.
    1. A flat canvas looks straight at the patch, at 2 pixels per millimetre,
       and shows 2 cm of the surface around it. Each pixel takes Meshy's colour
       from the kept face that a ray along the patch's normal hits first.
    2. The hole on the canvas is the patch itself and the kept surface within
       3 mm of it, so the ragged outline of the old slit is painted over too.
    3. The hole is filled with Criminisi's method. The pixels on the edge of
       the hole come first where the surrounding pixels are most trusted and
       where a stitch line or a seam runs into the hole. Each time, the 9 by 9
       pixel square around that pixel is compared with every square that lies
       wholly on leather outside the hole, and the best match is copied in.
       The stitch rows of the collar and the yoke therefore run on across the
       patch.
    4. Each texel of the patch takes its colour from the filled canvas. The
       kept surface within 3 mm of the patch takes the filled colour too,
       fully up to 1.5 mm from the patch and fading out to Meshy's own colour
       at 3 mm.
    5. A smooth blend of the colours around the rim stays underneath, for any
       texel of the patch that the canvas does not see. Each rim vertex takes
       the median colour of the kept faces with the same label between 1.5 mm
       and 7 mm from it, and the colour spreads over the patch the way heat
       spreads over a plate whose edge is held at fixed temperatures.
    6. The patch's area of the normal map becomes flat, and its areas of the
       roughness and metal maps take the median of the kept faces around it.
    The review picture `<name>-patch-check.png` shows each patch's canvas with
    the hole in black, and the same canvas filled.

The outer pouch on her right hip
    Meshy painted dark smudges over the outer pouch, and its two buckle frames
    came out blurred. The approved right-side painting of step 1.3 shows the
    pouch clearly, so the script projects that painting onto the pouch.
    1. A kept leather or metal face counts when its centre projects onto the
       pouch through the right guide camera, the camera sees it, and it faces
       the camera.
    2. The sculpt's pouch is 11 pixels shorter and 7 pixels narrower in that
       view than the painted pouch, and it sits a few pixels higher. Below the
       flap it is 16 pixels shorter, and its flap is 5 pixels taller. Its edges,
       read off a grey render of the sculpt, are mapped onto the painted
       pouch's edges, linearly in between. The bottom of the flap is one of
       the matched rows, so the flap of the painting lands on the flap of the
       sculpt.
    3. The painting is lit, and Meshy's texture is darker and flatter. Each
       colour channel of the painting is scaled so that its median matches the
       median of Meshy's texture over the pouch.
    4. The new colour fades in over 5 pixels across the edge of the pouch, and
       over the faces that turn away from the camera. Pixels that the right
       view's skin mask marks are skipped, so the hand is never painted onto
       the pouch.
    Each texel of the pouch's faces gets its colour from the point of the face
    that it covers, so the painting lands on the 3D surface and not on a flat
    picture. The review picture `<name>-pouch-check.png` shows the stretched
    painting, Meshy's colours and the new colours side by side, as the right
    camera sees them.

Run through run_blender.py:
    python run_blender.py sculpt_texture.py -- --parts body-75-1-parts.blend --meshy <returned folder> \
        --sheet right.png --guides <guides folder> --masks <masks folder> --out <folder> --name body-75-1
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402
from mathutils.kdtree import KDTree  # noqa: E402

import kb_common  # noqa: E402

LEATHER, METAL = 4, 5
MAPS = ("texture_0", "texture_0_normal", "texture_0_roughness", "texture_0_metallic")
RIM_NEAR, RIM_FAR = 0.0015, 0.007
SPREAD_ROUNDS = 4000
# The collar patches are painted on a flat canvas that looks straight at each
# patch, at 2 pixels per millimetre, with 2 cm of the surface around it. The
# kept surface within 3 mm of a patch is painted again too, so that the ragged
# outline of the old hole does not show. The squares copied into the hole are
# 9 by 9 pixels, which is 4.5 mm across. NEARBY is a small preference for
# squares close to the place being filled.
CANVAS_PER_M = 2000.0
CANVAS_MARGIN = 0.02
CANVAS_DEPTH = 0.04
CANVAS_FACING = 0.2
RING = 0.003
WINDOW = 4
NEARBY = 1.0e-4
# The outer pouch as the right guide camera sees the sculpt, and as the
# approved painting shows it, both on the painting's 2,000 pixel grid. The
# edges were read off a grey render of the sculpt from that camera and off the
# painting. The columns are the left and right edges of the pouch's body. The
# rows are the top of the flap, the bottom of the flap and the bottom of the
# pouch. The sculpt's pouch is 11 pixels shorter than the painted one. Below
# the flap it is 16 pixels shorter, and its flap is 5 pixels taller.
SCULPT_COLUMNS = (1001.0, 1069.0)
PAINTED_COLUMNS = (1008.0, 1083.0)
SCULPT_ROWS = (793.0, 828.0, 868.0)
PAINTED_ROWS = (800.0, 830.0, 886.0)
FADE_OUT, FADE_IN = 2.0, 3.0
SKIN_GROW = 4
FACING_LOW, FACING_HIGH = 0.15, 0.45
SEEN_TOLERANCE = 0.001


def load_image(path: Path) -> np.ndarray:
    """An image as a float array with the bottom row first, as Blender stores it, and 4 channels."""
    image = bpy.data.images.load(str(path), check_existing=False)
    image.colorspace_settings.name = "Non-Color"
    w, h = image.size
    pixels = np.empty(w * h * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    return pixels.reshape(h, w, 4)


def save_image(array: np.ndarray, path: Path) -> None:
    h, w = array.shape[:2]
    image = bpy.data.images.new(path.stem, w, h, alpha=False)
    image.colorspace_settings.name = "Non-Color"
    image.pixels.foreach_set(np.ascontiguousarray(array, dtype=np.float32).ravel())
    image.filepath_raw = str(path)
    image.file_format = "PNG"
    image.save()
    bpy.data.images.remove(image)


def sample(image: np.ndarray, uv: np.ndarray) -> np.ndarray:
    """Bilinear samples of an image at texture coordinates."""
    h, w = image.shape[:2]
    x = np.clip(uv[:, 0] * w - 0.5, 0, w - 1.001)
    y = np.clip(uv[:, 1] * h - 0.5, 0, h - 1.001)
    x0, y0 = np.floor(x).astype(np.int64), np.floor(y).astype(np.int64)
    fx, fy = (x - x0)[:, None], (y - y0)[:, None]
    return (image[y0, x0] * (1 - fx) * (1 - fy) + image[y0, x0 + 1] * fx * (1 - fy)
            + image[y0 + 1, x0] * (1 - fx) * fy + image[y0 + 1, x0 + 1] * fx * fy)


def mesh_data(obj: bpy.types.Object) -> dict:
    mesh = obj.data
    count = len(mesh.polygons)
    sizes = np.empty(count, dtype=np.int64)
    mesh.polygons.foreach_get("loop_total", sizes)
    if not (sizes == 3).all():
        raise RuntimeError("the whole mesh must be made of triangles")
    co = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    corner_vert = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", corner_vert)
    uv = np.empty(len(mesh.loops) * 2)
    mesh.uv_layers.active.data.foreach_get("uv", uv)
    normal = np.empty(count * 3)
    mesh.polygons.foreach_get("normal", normal)
    data = {"co": co.reshape(-1, 3), "tri": corner_vert.reshape(-1, 3), "uv": uv.reshape(-1, 3, 2),
            "normal": normal.reshape(-1, 3)}
    for name in ("label", "cut", "patch"):
        values = np.empty(count, dtype=np.int8)
        mesh.attributes[name].data.foreach_get("value", values)
        data[name] = values.astype(np.int64)
    data["centre"] = data["co"][data["tri"]].mean(1)
    data["uv_centre"] = data["uv"].mean(1)
    return data


def raster(uv_tri: np.ndarray, size: tuple[int, int]):
    """The texels whose centres lie in a triangle in texture space, with their barycentric weights."""
    h, w = size
    p = uv_tri * np.array([w, h]) - 0.5
    low = np.floor(p.min(0)).astype(int)
    high = np.ceil(p.max(0)).astype(int)
    xs, ys = np.meshgrid(np.arange(max(low[0], 0), min(high[0], w - 1) + 1), np.arange(max(low[1], 0), min(high[1], h - 1) + 1))
    xs, ys = xs.ravel(), ys.ravel()
    if not len(xs):
        return xs, ys, np.empty((0, 3))
    a, b, c = p
    det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1])
    if abs(det) < 1e-12:
        return xs[:0], ys[:0], np.empty((0, 3))
    l1 = ((b[1] - c[1]) * (xs - c[0]) + (c[0] - b[0]) * (ys - c[1])) / det
    l2 = ((c[1] - a[1]) * (xs - c[0]) + (a[0] - c[0]) * (ys - c[1])) / det
    l3 = 1 - l1 - l2
    inside = (l1 >= -1e-6) & (l2 >= -1e-6) & (l3 >= -1e-6)
    return xs[inside], ys[inside], np.stack([l1, l2, l3], 1)[inside]


def barycentric(points: np.ndarray, corners: np.ndarray) -> np.ndarray:
    """The barycentric weights of points in triangles, one triangle per point."""
    a, b, c = corners[:, 0], corners[:, 1], corners[:, 2]
    v0, v1, v2 = b - a, c - a, points - a
    d00, d01, d11 = (v0 * v0).sum(1), (v0 * v1).sum(1), (v1 * v1).sum(1)
    d20, d21 = (v2 * v0).sum(1), (v2 * v1).sum(1)
    det = np.maximum(d00 * d11 - d01 * d01, 1e-20)
    v = (d11 * d20 - d01 * d21) / det
    w = (d00 * d21 - d01 * d20) / det
    return np.stack([1 - v - w, v, w], 1)


def grow_mask(mask: np.ndarray) -> np.ndarray:
    """The mask grown by one pixel in all 8 directions."""
    out = mask.copy()
    out[1:] |= mask[:-1]
    out[:-1] |= mask[1:]
    side = out.copy()
    out[:, 1:] |= side[:, :-1]
    out[:, :-1] |= side[:, 1:]
    return out


def box_sum(values: np.ndarray, size: int) -> np.ndarray:
    """The sum of each size by size square around each pixel, with zeros outside the image."""
    r = size // 2
    padded = np.pad(values, r)
    total = np.pad(padded.cumsum(0).cumsum(1), ((1, 0), (1, 0)))
    h, w = values.shape
    return total[size:size + h, size:size + w] - total[:h, size:size + w] - total[size:size + h, :w] + total[:h, :w]


def patch_canvas(data: dict, colour: np.ndarray, number: int) -> dict:
    """A flat view straight at a collar patch, with Meshy's colours on the kept surface around it."""
    faces = np.nonzero(data["patch"] == number)[0]
    corners = data["co"][data["tri"][faces]]
    normal = np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]).sum(0)
    normal /= np.linalg.norm(normal)
    centre = corners.reshape(-1, 3).mean(0)
    up = np.array([0.0, 0.0, 1.0]) - normal[2] * normal
    up /= np.linalg.norm(up)
    side = np.cross(up, normal)
    rel = corners.reshape(-1, 3) - centre
    a0, a1 = (rel @ side).min() - CANVAS_MARGIN, (rel @ side).max() + CANVAS_MARGIN
    b0, b1 = (rel @ up).min() - CANVAS_MARGIN, (rel @ up).max() + CANVAS_MARGIN
    width, height = int(np.ceil((a1 - a0) * CANVAS_PER_M)), int(np.ceil((b1 - b0) * CANVAS_PER_M))

    # The kept faces near the patch, including the patch itself.
    near = np.nonzero((data["cut"] == 0) & (np.linalg.norm(data["centre"] - centre, axis=1) < 0.12))[0]
    used, local = np.unique(data["tri"][near], return_inverse=True)
    tree = BVHTree.FromPolygons([Vector(v) for v in data["co"][used]], local.reshape(-1, 3).tolist(), all_triangles=True)
    face = np.full((height, width), -1, dtype=np.int64)
    where = np.zeros((height, width, 3))
    direction = Vector(-normal)
    for row in range(height):
        b = b1 - (row + 0.5) / CANVAS_PER_M
        for col in range(width):
            a = a0 + (col + 0.5) / CANVAS_PER_M
            origin = Vector(centre + side * a + up * b + normal * CANVAS_DEPTH)
            location, _n, index, _d = tree.ray_cast(origin, direction, 2 * CANVAS_DEPTH)
            if index is not None:
                face[row, col] = near[index]
                where[row, col] = location
    hit = face >= 0
    facing = np.zeros_like(hit)
    facing[hit] = data["normal"][face[hit]] @ normal > CANVAS_FACING
    in_patch = hit & (data["patch"][np.maximum(face, 0)] == number)
    known = facing & ~in_patch & (data["patch"][np.maximum(face, 0)] == 0)
    image = np.zeros((height, width, 3))
    weights = barycentric(where[hit], data["co"][data["tri"][face[hit]]])
    uv = (weights[:, :, None] * data["uv"][face[hit]]).sum(1)
    image[hit] = sample(colour, uv)[:, :3]
    return {"faces": faces, "centre": centre, "side": side, "up": up, "a0": a0, "b1": b1,
            "face": face, "known": known, "in_patch": in_patch, "image": image}


def clone_fill(image: np.ndarray, valid: np.ndarray, hole: np.ndarray, source: np.ndarray) -> tuple[np.ndarray, int]:
    """Fill the hole by copying squares from the rest of the canvas, in the order of Criminisi's method.

    The pixels on the edge of the hole are filled first where the surrounding
    pixels are most trusted and where a stripe or a seam runs into the hole.
    Each time, the square around that pixel is compared with every square that
    lies wholly on the source pixels, and the best match is copied into the
    hole's pixels in the square.
    """
    r = WINDOW
    k = 2 * r + 1
    img = np.pad(image, ((r, r), (r, r), (0, 0)))
    hole = np.pad(hole & valid, r)
    source = np.pad(source & valid, r) & ~hole
    valid = np.pad(valid, r)
    trust = (valid & ~hole).astype(np.float64)
    whole = np.lib.stride_tricks.sliding_window_view(source, (k, k)).all(axis=(2, 3))
    ci, cj = np.nonzero(whole)
    squares = np.moveaxis(np.lib.stride_tricks.sliding_window_view(img, (k, k), axis=(0, 1))[ci, cj], 1, -1).astype(np.float32)
    places = np.stack([ci + r, cj + r], 1).astype(np.float64)
    copies = 0
    while hole.any():
        known = valid & ~hole
        front = np.argwhere(hole & grow_mask(known))
        if not len(front):
            break
        grey = img.mean(2)
        gy = np.zeros_like(grey)
        gx = np.zeros_like(grey)
        gy[1:-1] = (grey[2:] - grey[:-2]) / 2
        gx[:, 1:-1] = (grey[:, 2:] - grey[:, :-2]) / 2
        both = known.copy()
        both[1:-1] &= known[2:] & known[:-2]
        both[:, 1:-1] &= known[:, 2:] & known[:, :-2]
        gy[~both] = 0
        gx[~both] = 0
        shape = box_sum(hole.astype(np.float64), 3)
        ny = np.zeros_like(shape)
        nx = np.zeros_like(shape)
        ny[1:-1] = shape[2:] - shape[:-2]
        nx[:, 1:-1] = shape[:, 2:] - shape[:, :-2]
        confidence = box_sum(trust, k) / (k * k)
        best, best_p = -1.0, None
        for i, j in front:
            wy, wx = gy[i - r:i + r + 1, j - r:j + r + 1], gx[i - r:i + r + 1, j - r:j + r + 1]
            m = np.argmax(wy * wy + wx * wx)
            iso = np.array([-wy.flat[m], wx.flat[m]])
            n = np.array([nx[i, j], ny[i, j]])
            n /= max(np.linalg.norm(n), 1e-9)
            priority = confidence[i, j] * (abs(iso @ n) + 1e-3)
            if priority > best:
                best, best_p = priority, (i, j)
        i, j = best_p
        target = img[i - r:i + r + 1, j - r:j + r + 1]
        mask = known[i - r:i + r + 1, j - r:j + r + 1]
        cost = (((squares - target.astype(np.float32)) ** 2) * mask[None, :, :, None]).sum(axis=(1, 2, 3))
        cost += NEARBY * ((places - (i, j)) ** 2).sum(1)
        pick = squares[np.argmin(cost)]
        fill = hole[i - r:i + r + 1, j - r:j + r + 1].copy()
        target[fill] = pick[fill]
        trust[i - r:i + r + 1, j - r:j + r + 1][fill] = confidence[i, j]
        hole[i - r:i + r + 1, j - r:j + r + 1][fill] = False
        copies += 1
    return img[r:-r, r:-r], copies


def canvas_sample(canvas: dict, image: np.ndarray, ok: np.ndarray, points: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Bilinear samples of a canvas at 3D points, using only the pixels marked ok, and whether any were found."""
    rel = points - canvas["centre"]
    x = (rel @ canvas["side"] - canvas["a0"]) * CANVAS_PER_M - 0.5
    y = (canvas["b1"] - rel @ canvas["up"]) * CANVAS_PER_M - 0.5
    h, w = ok.shape
    x0 = np.clip(np.floor(x).astype(np.int64), 0, w - 2)
    y0 = np.clip(np.floor(y).astype(np.int64), 0, h - 2)
    fx, fy = np.clip(x - x0, 0, 1), np.clip(y - y0, 0, 1)
    total = np.zeros((len(points), image.shape[2]))
    weight = np.zeros(len(points))
    for dy, dx, wgt in ((0, 0, (1 - fx) * (1 - fy)), (0, 1, fx * (1 - fy)), (1, 0, (1 - fx) * fy), (1, 1, fx * fy)):
        good = ok[y0 + dy, x0 + dx]
        total += (image[y0 + dy, x0 + dx] * (wgt * good)[:, None])
        weight += wgt * good
    found = weight > 1e-6
    return total / np.maximum(weight, 1e-6)[:, None], found


def paint_patches(data: dict, maps: dict, areas: list[list[float]], out: Path, name: str) -> list[dict]:
    """Paint each collar patch by copying the leather around it, over a smooth blend of the colours at its rim."""
    colour = maps["texture_0"]
    h, w = colour.shape[:2]
    kept_old = (data["cut"] == 0) & (data["patch"] == 0)
    original = colour.copy()
    report = []
    checks = []
    for number in range(1, data["patch"].max() + 1):
        faces = np.nonzero(data["patch"] == number)[0]
        tri = data["tri"][faces]
        verts = np.unique(tri)
        index = {v: i for i, v in enumerate(verts.tolist())}
        local = np.vectorize(index.get)(tri)
        centre = data["co"][verts].mean(0)
        # Each vertex takes the most common label of its patch faces.
        votes = np.zeros((len(verts), 16), dtype=np.int64)
        np.add.at(votes, (local.ravel(), np.repeat(data["label"][faces], 3)), 1)
        vert_label = votes.argmax(1)

        near = np.nonzero(kept_old & (np.linalg.norm(data["centre"] - centre, axis=1) < 0.10))[0]
        rim_faces = np.isin(data["tri"][near], verts).any(1)
        on_rim = np.zeros(len(verts), dtype=bool)
        on_rim[np.unique(local[np.isin(tri, data["tri"][near][rim_faces])])] = True
        tree = KDTree(len(near))
        for i, f in enumerate(near):
            tree.insert(Vector(data["centre"][f]), i)
        tree.balance()
        source_colour = sample(colour, data["uv_centre"][near])
        value = np.zeros((len(verts), 4), dtype=np.float64)
        fixed = np.zeros(len(verts), dtype=bool)
        for i in np.nonzero(on_rim)[0]:
            found = [j for _p, j, d in tree.find_range(Vector(data["co"][verts[i]]), RIM_FAR) if d > RIM_NEAR]
            same = [j for j in found if data["label"][near[j]] == vert_label[i]]
            pick = same or found
            if pick:
                value[i] = np.median(source_colour[pick], axis=0)
                fixed[i] = True
        # Vertices start at the median of their label's rim colours, then the
        # colour spreads between neighbours with the same label.
        for lab in np.unique(vert_label):
            group = (vert_label == lab)
            start = value[group & fixed]
            value[group & ~fixed] = np.median(start, axis=0) if len(start) else np.median(value[fixed], axis=0)
        pairs = np.concatenate([local[:, [0, 1]], local[:, [1, 2]], local[:, [2, 0]]])
        pairs = pairs[vert_label[pairs[:, 0]] == vert_label[pairs[:, 1]]]
        degree = np.bincount(pairs.ravel(), minlength=len(verts)).astype(np.float64)[:, None]
        free = ~fixed & (degree[:, 0] > 0)
        for _ in range(SPREAD_ROUNDS):
            total = np.zeros_like(value)
            np.add.at(total, pairs[:, 0], value[pairs[:, 1]])
            np.add.at(total, pairs[:, 1], value[pairs[:, 0]])
            value[free] = (total / np.maximum(degree, 1.0))[free]

        # The patch's area, with a margin, is filled first with its mean colour,
        # so that filtering at the edge of the patch never pulls in hair colours.
        x0, y0, sw, sh = areas[number - 1]
        cols = slice(int(x0 * w), int(np.ceil((x0 + sw) * w)))
        rows = slice(int(y0 * h), int(np.ceil((y0 + sh) * h)))
        colour[rows, cols] = value.mean(0)
        maps["texture_0_normal"][rows, cols] = (0.5, 0.5, 1.0, 1.0)
        for stem in ("texture_0_roughness", "texture_0_metallic"):
            image = maps[stem]
            ih, iw = image.shape[:2]
            image[int(y0 * ih):int(np.ceil((y0 + sh) * ih)), int(x0 * iw):int(np.ceil((x0 + sw) * iw))] = \
                np.median(sample(image, data["uv_centre"][near[rim_faces]]), axis=0)
        # The clone fill on a flat view of the patch and the surface around it.
        canvas = patch_canvas(data, original, number)
        in_patch, known, face = canvas["in_patch"], canvas["known"], canvas["face"]
        steps = int(round(RING * CANVAS_PER_M))
        distance = np.full(in_patch.shape, steps + 1.0)
        distance[in_patch] = 0.0
        grown = in_patch.copy()
        for step in range(1, steps + 1):
            ring_step = grow_mask(grown) & ~grown
            distance[ring_step] = step
            grown |= ring_step
        ring = grown & known
        valid = known | in_patch
        patch_label = np.bincount(data["label"][faces]).argmax()
        source = known & (data["label"][np.maximum(face, 0)] == patch_label)
        filled, copies = clone_fill(canvas["image"], valid, in_patch | ring, source)
        checks.append((canvas["image"] * ~(in_patch | ring)[..., None], filled))

        texels = cloned = 0
        for k, f in enumerate(faces):
            xs, ys, weights = raster(data["uv"][f], (h, w))
            smooth = weights @ value[local[k]]
            painted, found = canvas_sample(canvas, filled, valid, weights @ data["co"][data["tri"][f]])
            smooth[found, :3] = painted[found]
            colour[ys, xs] = smooth
            texels += len(xs)
            cloned += int(found.sum())

        # The kept surface within 3 mm of the patch blends into the clone fill.
        ring_texels = 0
        for f in np.unique(face[ring]):
            xs, ys, weights = raster(data["uv"][f], (h, w))
            points = weights @ data["co"][data["tri"][f]]
            painted, found = canvas_sample(canvas, filled, valid, points)
            near_patch, _ = canvas_sample(canvas, distance[..., None], np.ones_like(valid), points)
            blend = np.clip((steps - near_patch[:, 0]) / (steps / 2), 0.0, 1.0) * found
            colour[ys, xs, :3] = original[ys, xs, :3] * (1 - blend[:, None]) + painted * blend[:, None]
            ring_texels += int((blend > 0).sum())

        report.append({"patch": number, "faces": int(len(faces)), "vertices": int(len(verts)),
                       "rim_vertices_with_colour": int(fixed.sum()), "texels": texels,
                       "texels_from_clone_fill": cloned, "canvas_pixels": [int(in_patch.shape[1]), int(in_patch.shape[0])],
                       "hole_pixels": int((in_patch | ring).sum()), "squares_copied": copies,
                       "kept_texels_blended": ring_texels,
                       "labels": {int(lab): int((vert_label == lab).sum()) for lab in np.unique(vert_label)},
                       "mean_colour": [round(float(c), 3) for c in value.mean(0)[:3]]})
        print(f"[texture] patch {number}: {report[-1]}", flush=True)

    # A picture for the review: each patch's canvas with the hole left black, and filled.
    if checks:
        rows = []
        tall = max(c[0].shape[0] for c in checks)
        for before, after in checks:
            pad = ((0, tall - before.shape[0]), (0, 8), (0, 0))
            rows.append(np.concatenate([np.pad(before, pad), np.pad(after, pad)], axis=1))
        view = np.concatenate(rows, axis=1)
        big = np.repeat(np.repeat(view, 3, axis=0), 3, axis=1)
        save_image(np.concatenate([big, np.ones(big.shape[:2] + (1,))], axis=2)[::-1], out / f"{name}-patch-check.png")
    return report


def camera(record: dict) -> tuple[np.ndarray, np.ndarray, dict]:
    cam = np.array(record["camera_to_world_opencv"])
    return cam[:3, :3], cam[:3, 3], record["intrinsics"]


def project(points: np.ndarray, rot: np.ndarray, centre: np.ndarray, k: dict) -> np.ndarray:
    local = (points - centre) @ rot
    return np.stack([k["fx"] * local[:, 0] / local[:, 2] + k["cx"], k["fy"] * local[:, 1] / local[:, 2] + k["cy"]], 1)


def stretch(x: np.ndarray, source: tuple, target: tuple) -> np.ndarray:
    """Map values through matching points, linearly between them and beyond the ends."""
    source, target = np.asarray(source), np.asarray(target)
    y = np.interp(x, source, target)
    low, high = x < source[0], x > source[-1]
    y[low] = target[0] + (x[low] - source[0]) * (target[1] - target[0]) / (source[1] - source[0])
    y[high] = target[-1] + (x[high] - source[-1]) * (target[-1] - target[-2]) / (source[-1] - source[-2])
    return y


def outer_pouch(centres: np.ndarray, normals: np.ndarray, record: dict) -> np.ndarray:
    """The faces on the outer pouch: inside the pouch as the right camera sees the sculpt, and facing out.

    Only faces between 5 cm and 25 cm out from her middle count. The pouch's
    surface lies about 10 cm to 18 cm out, and the forearm in front of it lies
    30 cm or more out. record is the right guide camera's record.
    sculpt_parts.py uses this to turn the pouch's metal faces into leather.
    """
    rot, centre, k = camera(record)
    pixel = project(centres, rot, centre, k) * (2000.0 / k["width"])
    inside = (pixel[:, 0] > SCULPT_COLUMNS[0] - 3) & (pixel[:, 0] < SCULPT_COLUMNS[-1] + 3)
    inside &= (pixel[:, 1] > SCULPT_ROWS[0] - 3) & (pixel[:, 1] < SCULPT_ROWS[-1] + 3)
    return inside & (centres[:, 0] > 0.05) & (centres[:, 0] < 0.25) & (normals[:, 0] > 0.0)


def ramp(x: np.ndarray, low: float, high: float) -> np.ndarray:
    t = np.clip((x - low) / (high - low), 0.0, 1.0)
    return t * t * (3 - 2 * t)


def paint_pouch(data: dict, maps: dict, sheet: np.ndarray, skin: np.ndarray, record: dict, out: Path, name: str) -> dict:
    """Project the approved right-side painting onto the outer pouch."""
    colour = maps["texture_0"]
    h, w = colour.shape[:2]
    rot, centre, k = camera(record)
    scale = sheet.shape[1] / k["width"]
    kept = data["cut"] == 0
    candidates = np.nonzero(kept & np.isin(data["label"], [LEATHER, METAL]))[0]
    pixel = project(data["centre"][candidates], rot, centre, k) * scale
    grow = FADE_OUT + 2
    inside = (pixel[:, 0] > SCULPT_COLUMNS[0] - grow) & (pixel[:, 0] < SCULPT_COLUMNS[-1] + grow)
    inside &= (pixel[:, 1] > SCULPT_ROWS[0] - grow) & (pixel[:, 1] < SCULPT_ROWS[-1] + grow)
    candidates = candidates[inside]
    to_camera = centre - data["centre"][candidates]
    distance = np.linalg.norm(to_camera, axis=1)
    facing = (data["normal"][candidates] * to_camera).sum(1) / distance
    candidates, facing, distance = candidates[facing > FACING_LOW], facing[facing > FACING_LOW], distance[facing > FACING_LOW]

    # What the camera can see: kept faces only, because the head and hands are cut.
    box = kept & (data["centre"][:, 0] > 0.05) & (data["centre"][:, 2] > 0.75) & (data["centre"][:, 2] < 1.25)
    tree = BVHTree.FromPolygons([Vector(p) for p in data["co"]], data["tri"][box].tolist(), all_triangles=True)
    origin = Vector(centre)
    seen = np.zeros(len(candidates), dtype=bool)
    for i, f in enumerate(candidates):
        target = Vector(data["centre"][f])
        hit = tree.ray_cast(origin, (target - origin).normalized(), distance[i] + 0.01)
        seen[i] = hit[0] is not None and (hit[0] - target).length < SEEN_TOLERANCE
    faces, facing = candidates[seen], facing[seen]

    # The texels of the pouch's faces, the 3D point each one covers, and where that point lies in the painting.
    texel_x, texel_y, points, face_of = [], [], [], []
    for f in faces:
        xs, ys, weights = raster(data["uv"][f], (h, w))
        texel_x.append(xs)
        texel_y.append(ys)
        points.append(weights @ data["co"][data["tri"][f]])
        face_of.append(np.full(len(xs), f))
    texel_x, texel_y = np.concatenate(texel_x), np.concatenate(texel_y)
    points, face_of = np.concatenate(points), np.concatenate(face_of)
    where = project(points, rot, centre, k) * scale
    meshy = colour[texel_y, texel_x, :3].astype(np.float64)

    # Each texel's place in the painting: the sculpt's pouch edges map onto
    # the painted pouch's edges, linearly between them.
    at = np.stack([stretch(where[:, 0], SCULPT_COLUMNS, PAINTED_COLUMNS), stretch(where[:, 1], SCULPT_ROWS, PAINTED_ROWS)], 1)
    sheet_rgb = np.ascontiguousarray(sheet[:, :, :3]).astype(np.float64)
    sheet_alpha = np.ascontiguousarray(sheet[:, :, 3:4])

    def from_sheet(image: np.ndarray, xy: np.ndarray) -> np.ndarray:
        return sample(image, np.stack([xy[:, 0] / sheet.shape[1], 1 - xy[:, 1] / sheet.shape[0]], 1))

    painted = from_sheet(sheet_rgb, at)
    alpha = from_sheet(sheet_alpha, at)[:, 0]
    skin_grown = skin.copy()
    for _ in range(SKIN_GROW):
        skin_grown[1:] |= skin_grown[:-1].copy()
        skin_grown[:-1] |= skin_grown[1:].copy()
        skin_grown[:, 1:] |= skin_grown[:, :-1].copy()
        skin_grown[:, :-1] |= skin_grown[:, 1:].copy()
    mask_xy = np.clip((at / scale).astype(int), 0, skin.shape[0] - 1)
    on_skin = skin_grown[mask_xy[:, 1], mask_xy[:, 0]]

    # The new colour fades in across the edge of the sculpt's pouch, and over faces that turn away from the camera.
    (c0, c1), (r0, r1) = (SCULPT_COLUMNS[0], SCULPT_COLUMNS[-1]), (SCULPT_ROWS[0], SCULPT_ROWS[-1])
    weight = ramp(where[:, 0], c0 - FADE_OUT, c0 + FADE_IN) * ramp(c1 + FADE_OUT - where[:, 0], 0, FADE_OUT + FADE_IN)
    weight *= ramp(where[:, 1], r0 - FADE_OUT, r0 + FADE_IN) * ramp(r1 + FADE_OUT - where[:, 1], 0, FADE_OUT + FADE_IN)
    face_facing = dict(zip(faces.tolist(), facing.tolist()))
    weight *= ramp(np.array([face_facing[f] for f in face_of.tolist()]), FACING_LOW, FACING_HIGH)
    weight *= (alpha > 0.5) & ~on_skin
    core = weight > 0.5
    gain = np.median(meshy[core], axis=0) / np.maximum(np.median(painted[core], axis=0), 1e-4)
    new = np.clip(painted * gain, 0.0, 1.0)
    colour[texel_y, texel_x, :3] = meshy * (1 - weight[:, None]) + new * weight[:, None]

    # A picture for the review, as the right camera sees the sculpt: the
    # stretched painting, Meshy's colours, and the new colours.
    g0, g1 = int(c0 - 8), int(c1 + 8)
    h0, h1 = int(r0 - 8), int(r1 + 8)
    gx = np.floor(where[:, 0] - g0).astype(int)
    gy = np.floor(where[:, 1] - h0).astype(int)
    ok = (gx >= 0) & (gx < g1 - g0) & (gy >= 0) & (gy < h1 - h0)

    def splat(values: np.ndarray) -> np.ndarray:
        total = np.zeros((h1 - h0, g1 - g0, 3))
        hits = np.zeros((h1 - h0, g1 - g0))
        np.add.at(total, (gy[ok], gx[ok]), values[ok])
        np.add.at(hits, (gy[ok], gx[ok]), 1)
        return np.where(hits[..., None] > 0, total / np.maximum(hits, 1)[..., None], 0.0)

    ys, xs = np.mgrid[h0:h1, g0:g1] + 0.5
    grid_at = np.stack([stretch(xs.ravel(), SCULPT_COLUMNS, PAINTED_COLUMNS), stretch(ys.ravel(), SCULPT_ROWS, PAINTED_ROWS)], 1)
    stretched = np.clip(from_sheet(sheet_rgb, grid_at) * gain, 0, 1).reshape(h1 - h0, g1 - g0, 3)
    view = np.concatenate([stretched, splat(meshy), splat(colour[texel_y, texel_x, :3].astype(np.float64))], axis=1)
    big = np.repeat(np.repeat(view, 4, axis=0), 4, axis=1)
    save_image(np.concatenate([big, np.ones(big.shape[:2] + (1,))], axis=2)[::-1], out / f"{name}-pouch-check.png")
    return {"faces": int(len(faces)), "faces_hidden_or_turned_away": int(len(candidates) - len(faces)),
            "texels": int(len(texel_x)), "texels_fully_replaced": int((weight > 0.999).sum()),
            "texels_partly_replaced": int(((weight > 0.001) & (weight <= 0.999)).sum()),
            "texels_on_skin_skipped": int(on_skin.sum()), "gain": [round(float(g), 3) for g in gain]}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--parts", required=True)
    parser.add_argument("--meshy", required=True)
    parser.add_argument("--sheet", required=True)
    parser.add_argument("--guides", required=True)
    parser.add_argument("--masks", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    meshy = Path(args.meshy).resolve()
    parts_path = Path(args.parts).resolve()
    parts_report = json.loads(parts_path.with_name(f"{args.name}-parts.json").read_text())
    areas = [slit["texture_area"] for slit in parts_report["collar"]["fill"]["slits"] if "texture_area" in slit]

    bpy.ops.wm.open_mainfile(filepath=str(parts_path))
    data = mesh_data(bpy.data.objects[f"{args.name}-whole"])
    maps = {stem: load_image(meshy / f"{stem}.png") for stem in MAPS}
    report: dict = {"source": str(meshy), "maps": {}}

    # No kept face outside a patch may use a patch's area of the texture.
    for number, (x0, y0, sw, sh) in enumerate(areas, start=1):
        others = (data["cut"] == 0) & (data["patch"] != number)
        uv = data["uv"][others]
        overlap = ((uv[..., 0].max(1) > x0) & (uv[..., 0].min(1) < x0 + sw) & (uv[..., 1].max(1) > y0) & (uv[..., 1].min(1) < y0 + sh)).sum()
        if overlap:
            raise RuntimeError(f"{overlap} kept faces use the texture area of collar patch {number}")
    report["patches"] = paint_patches(data, maps, areas, out, args.name)

    record = json.loads((Path(args.guides).resolve() / "body-270.json").read_text())
    sheet = load_image(Path(args.sheet).resolve())
    skin = load_image(Path(args.masks).resolve() / "labels-right-skin.png")[::-1, :, 0] >= 0.5
    report["pouch"] = paint_pouch(data, maps, sheet, skin, record, out, args.name)
    print(f"[texture] pouch: {report['pouch']}", flush=True)

    for stem, image in maps.items():
        path = out / f"{stem}_clean.png"
        save_image(image, path)
        report["maps"][stem] = path.name
    (out / f"{args.name}-texture.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[texture] wrote {', '.join(report['maps'].values())}", flush=True)


if __name__ == "__main__":
    main()
