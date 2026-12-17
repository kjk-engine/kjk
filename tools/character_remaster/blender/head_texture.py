"""Step H2, part 3: clean the colour texture of a fitted head sculpt.

Astra's review of the head sculpt named three faults in its colour texture.
The script fixes each one on the texture itself, so that every later bake
inherits the fix. Meshy's texture is cut into many small islands, so each fix
finds its texels by their place on the 3D head, not by their place on the
sheet.

1. Every texel gets its triangle and its place on the fitted sculpt
   (uv_raster.cover), its part from head_parts.py, and its colour label from
   head_labels.py.

2. Streaks on the cheeks. Meshy painted the dark colour of the fringe strands
   and the broad side locks onto the skin beside them. A texel is recoloured
   when it lies on the face part, has the hair colour, and lies in the cheek
   zone. The cheek zone is more than CHEEK_SIDE metres from the centre line,
   between CHEEK_LOW below and CHEEK_HIGH above the height of the eye centres,
   no more than CHEEK_BACK behind the eye centres, and more than CHEEK_EYE from
   the nearer eye centre. The back limit keeps the brown patch in front of each
   ear, which the design list asks for. The selection grows by GROW texels
   inside the zone, so that the soft edge of a streak goes too. Each texel then
   takes the mean colour of the skin-coloured face texels around it in 3D,
   from a grid of FILL_CELL metre cells blurred over FILL_REACH cells.

3. The lower lip. Astra found the lower lip too close in colour to the upper
   lip, while the approved front painting shows a lighter, dusty rose lower
   lip. The lips are the face texels with the lip colour inside the mouth box.
   The mouth box reaches MOUTH_SIDE metres past the mouth-corner bones
   (f_lmc_g and f_rmc_g) to each side, MOUTH_HEIGHT above and below their
   height, and MOUTH_DEPTH behind them. Without the box, the inner ears and
   other warm patches count as lips. The line between the
   lips is found in 2 mm wide columns across the mouth, as the height of the
   darkest 5% of lip texels in each column. The lower lip lies below that line.
   Each lower-lip texel is projected into the front painting through the front
   head camera. The lower lip's colour is then scaled, channel by channel in
   linear light, by the ratio of the painting's median colour to the texture's
   median colour over the same texels. Only the core of the lower lip is
   measured: texels at least CORE texels inside its edge and at least
   CORE_SEAM metres below the line between the lips. The painting and the
   sculpt can differ by 2 to 3 mm, so the edge of the lip could otherwise pick
   up the painting's cheek or upper lip. The change fades out over SEAM_FADE metres
   below the line between the lips. Gaps of up to CLOSE texels inside the lower
   lip, such as highlights that lost the lip colour, are closed first, inside a
   box around the mouth. The change also fades over 2 texels past the lip's
   outer edge.

4. Bright streaks on the gold. The clasp and the tail ties carry painted
   highlights, and Meshy's gold is brighter and more yellow than the antique
   gold of the paintings. First, every gold-coloured texel brighter than the
   GOLD_KNEE share of gold texels is darkened. Its brightness above the knee is
   kept at GOLD_KEEP of its size, and its hue is kept. Then the tail ties,
   which are the gold below the height of the eye centres, are matched to the
   side painting. The tie texels on her left side are projected into the side
   painting, and only painting pixels that also have the gold colour count.
   All tie texels are scaled, channel by channel in linear light, by the ratio
   of the painting's median gold to the texture's median gold.
   The crown clasp gets only the highlight cut. It is too small for a
   projection that can be 2 to 3 mm off, and on Bastila its matched pixels
   included brown hair that passes the gold rule. Meshy's clasp is already
   darker than the design list's pale gold.

The eye reflections are left alone, because step H3 rebuilds the eyes and
their texture is not baked.

The script writes `texture_0_clean.png`, a report, and a texel map in .npz
form, which holds each covered texel's row, column, place, part and colour
label for later steps.

Run through run_blender.py:
    python run_blender.py head_texture.py -- --sculpt aligned/head-75-3-aligned.blend
        --labels parts/head-75-3-vertex-labels.npz --original p_bastilah.mdl --body p_bastilabb.mdl
        --painting head-front-2048.png --camera guides/head-000.json
        --side-painting head-side-2048.png --side-camera guides/head-090.json --out <folder> --name head-75-3
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
import numpy as np  # noqa: E402

import head_labels  # noqa: E402
import head_parts  # noqa: E402
import kb_common  # noqa: E402
import sculpt_views  # noqa: E402
import uv_raster  # noqa: E402

CHEEK_SIDE = 0.045
CHEEK_LOW = 0.05
CHEEK_HIGH = 0.008
CHEEK_BACK = 0.045
CHEEK_EYE = 0.026
GROW = 2
FILL_CELL = 0.004
FILL_REACH = 2
SEAM_FADE = 0.0012
MOUTH_SIDE = 0.008
MOUTH_HEIGHT = 0.02
MOUTH_DEPTH = 0.01
CLOSE = 3
CORE = 3
CORE_SEAM = 0.0015
GOLD_KNEE = 0.70
GOLD_KEEP = 0.35


def to_linear(c: np.ndarray) -> np.ndarray:
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c: np.ndarray) -> np.ndarray:
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def box3(grid: np.ndarray, reach: int) -> np.ndarray:
    """A box blur of the given reach along the first three axes."""
    for axis in range(3):
        padded = np.pad(grid, [(reach, reach) if a == axis else (0, 0) for a in range(grid.ndim)])
        total = np.cumsum(padded, axis=axis)
        total = np.concatenate([np.zeros_like(np.take(total, [0], axis=axis)), total], axis=axis)
        n = grid.shape[axis]
        grid = np.take(total, np.arange(2 * reach + 1, n + 2 * reach + 1), axis=axis) - np.take(total, np.arange(n), axis=axis)
    return grid


def grid_fill(pos: np.ndarray, colour: np.ndarray, source: np.ndarray, target: np.ndarray) -> np.ndarray:
    """The mean colour of the source texels around each target texel in 3D."""
    low = pos.min(0)
    cell = np.floor((pos - low) / FILL_CELL).astype(np.int64)
    dims = cell.max(0) + 1
    sums = np.zeros(tuple(dims) + (4,))
    np.add.at(sums, tuple(cell[source].T), np.concatenate([colour[source], np.ones((source.sum(), 1))], 1))
    sums = box3(sums, FILL_REACH)
    picked = sums[tuple(cell[target].T)]
    return picked[:, :3] / np.maximum(picked[:, 3:4], 1e-9), picked[:, 3]


def grow(mask: np.ndarray, allowed: np.ndarray, steps: int) -> np.ndarray:
    for _ in range(steps):
        wider = mask.copy()
        wider[1:] |= mask[:-1]
        wider[:-1] |= mask[1:]
        wider[:, 1:] |= mask[:, :-1]
        wider[:, :-1] |= mask[:, 1:]
        mask = wider & allowed
    return mask


def feather(mask: np.ndarray, reach: int) -> np.ndarray:
    weight = mask.astype(np.float32)
    for _ in range(reach):
        soft = weight.copy()
        soft[1:] += weight[:-1]
        soft[:-1] += weight[1:]
        soft[:, 1:] += weight[:, :-1]
        soft[:, :-1] += weight[:, 1:]
        weight = np.maximum(weight, soft / 5.0)
    return weight


def project(record: dict, points: np.ndarray) -> np.ndarray:
    world_to_camera = np.linalg.inv(np.array(record["camera_to_world_opencv"]))
    q = points @ world_to_camera[:3, :3].T + world_to_camera[:3, 3]
    k = record["intrinsics"]
    return np.stack([k["fx"] * q[:, 0] / q[:, 2] + k["cx"], k["fy"] * q[:, 1] / q[:, 2] + k["cy"]], 1)


def read_png(path: Path) -> np.ndarray:
    """An RGBA image with rows from the top down, as values between 0 and 1."""
    image = bpy.data.images.load(str(path))
    pixels = head_labels.image_pixels(image)[::-1].copy()
    bpy.data.images.remove(image)
    return pixels


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--labels", required=True)
    parser.add_argument("--original", required=True)
    parser.add_argument("--body", required=True)
    parser.add_argument("--painting", required=True, help="the approved front painting at the guide's size")
    parser.add_argument("--camera", required=True, help="the front head camera record")
    parser.add_argument("--side-painting", required=True, help="the approved side painting at the guide's size")
    parser.add_argument("--side-camera", required=True, help="the side head camera record")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    began = time.time()
    kb_common.empty_scene()

    original = head_parts.attach_head(Path(args.original).resolve(), Path(args.body).resolve())
    eyes = head_parts.eye_centres(original)
    sculpt = sculpt_views.import_sculpt(Path(args.sculpt).resolve())[0]
    mesh = sculpt.data
    co = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    tri = np.empty(len(mesh.polygons) * 3, np.int64)
    mesh.polygons.foreach_get("vertices", tri)
    tri = tri.reshape(-1, 3)
    uv = np.empty(len(mesh.loops) * 2)
    mesh.uv_layers.active.data.foreach_get("uv", uv)
    uv = uv.reshape(-1, 3, 2) % 1.0
    source_image = head_labels.base_colour_image(sculpt)
    pixels = head_labels.image_pixels(source_image)
    size = pixels.shape[0]
    part = np.load(args.labels)["part"]

    owner, weights = uv_raster.cover(size, uv)
    rows, cols = np.nonzero(owner >= 0)
    t = owner[rows, cols]
    w = weights[rows, cols]
    pos = (w[:, :, None] * co[tri[t]]).sum(1)
    texel_part = part[tri[t]][np.arange(len(t)), np.argmax(w, 1)]
    colour = pixels[rows, cols, :3].astype(np.float64)
    label = head_labels.classify(colour)
    print(f"[head_texture] {len(t)} texels mapped after {time.time() - began:.0f} s", flush=True)
    new = colour.copy()
    report: dict = {"texels": int(len(t))}

    # Streaks on the cheeks.
    eye_z, eye_y = eyes[:, 2].mean(), eyes[:, 1].mean()
    near_eye = np.min(np.linalg.norm(pos[:, None, :] - eyes[None], axis=2), 1)
    face = texel_part == head_parts.FACE
    zone = (face & (np.abs(pos[:, 0]) > CHEEK_SIDE) & (pos[:, 2] > eye_z - CHEEK_LOW)
            & (pos[:, 2] < eye_z + CHEEK_HIGH) & (pos[:, 1] > eye_y - CHEEK_BACK) & (near_eye > CHEEK_EYE))
    streak = zone & (label == head_labels.HAIR)
    zone_map = np.zeros((size, size), bool)
    streak_map = np.zeros((size, size), bool)
    zone_map[rows, cols] = zone
    streak_map[rows, cols] = streak
    streak_map = grow(streak_map, zone_map, GROW)
    streak = streak_map[rows, cols]
    skin = face & (label == head_labels.SKIN) & ~streak
    fill, support = grid_fill(pos, to_linear(colour), skin, streak)
    filled = support > 0
    target = np.nonzero(streak)[0][filled]
    blend = feather(streak_map, 2)[rows, cols]
    new[target] = to_srgb(to_linear(colour[target]) * (1 - blend[target, None]) + fill[filled] * blend[target, None])
    report["cheek_streaks"] = {"texels": int(streak.sum()), "her_left": int((streak & (pos[:, 0] < 0)).sum()),
                               "her_right": int((streak & (pos[:, 0] > 0)).sum()), "filled": int(filled.sum())}
    print(f"[head_texture] cheek streaks {report['cheek_streaks']}", flush=True)

    # The lower lip.
    corners = np.array([bpy.data.objects[n].matrix_world.translation[:] for n in ("f_lmc_g", "f_rmc_g")])
    mouth_z = corners[:, 2].mean()
    mouth_box = ((np.abs(pos[:, 0]) < np.abs(corners[:, 0]).max() + MOUTH_SIDE)
                 & (np.abs(pos[:, 2] - mouth_z) < MOUTH_HEIGHT) & (pos[:, 1] > corners[:, 1].min() - MOUTH_DEPTH))
    lips = face & (label == head_labels.LIPS) & mouth_box
    lip_pos = pos[lips]
    lip_light = (to_linear(colour[lips]) @ head_labels_luminance()).ravel()
    columns = np.floor(lip_pos[:, 0] / 0.002).astype(np.int64)
    seam = {}
    for k in np.unique(columns):
        here = columns == k
        if here.sum() < 50:
            continue
        dark = lip_light[here] <= np.percentile(lip_light[here], 5)
        seam[int(k)] = float(np.median(lip_pos[here][dark, 2]))
    keys = np.array(sorted(seam))
    heights = np.array([seam[k] for k in keys])
    smooth = np.array([np.median(heights[max(0, i - 2):i + 3]) for i in range(len(heights))])
    seam_at = np.interp(pos[:, 0] / 0.002, keys + 0.5, smooth)
    below = seam_at - pos[:, 2]
    lower = lips & (below > 0)
    # The colours are measured on the core of the lower lip, at least CORE
    # texels inside its edge and at least CORE_SEAM metres below the line
    # between the lips, so that the cheek and the upper lip in the painting do
    # not count.
    lower_core_map = np.zeros((size, size), bool)
    lower_core_map[rows, cols] = lower
    lower_core_map = ~grow(~lower_core_map, np.ones_like(lower_core_map), CORE)
    core = lower_core_map[rows, cols] & lower & (below > CORE_SEAM)
    record = json.loads(Path(args.camera).read_text())
    painting = read_png(Path(args.painting).resolve())
    xy = np.round(project(record, pos[core])).astype(np.int64)
    inside = (xy[:, 0] >= 0) & (xy[:, 0] < painting.shape[1]) & (xy[:, 1] >= 0) & (xy[:, 1] < painting.shape[0])
    painted = painting[xy[inside, 1], xy[inside, 0]]
    seen = painted[:, 3] > 0.5
    painting_mean = np.median(to_linear(painted[seen, :3].astype(np.float64)), axis=0)
    texture_mean = np.median(to_linear(colour[core][inside][seen]), axis=0)
    gain = painting_mean / np.maximum(texture_mean, 1e-6)
    fade = np.clip(below / SEAM_FADE, 0.0, 1.0)
    # Close small gaps in the lower lip, such as highlights that lost the lip
    # colour, inside a box around the mouth, and soften the lip's outer edge.
    mouth = face & mouth_box & (below > 0)
    mouth_map = np.zeros((size, size), bool)
    lower_map = np.zeros((size, size), bool)
    mouth_map[rows, cols] = mouth
    lower_map[rows, cols] = lower
    wider = grow(lower_map, mouth_map, CLOSE)
    closed = ~grow(~wider, np.ones_like(wider), CLOSE) | lower_map
    region = feather(closed, 2)[rows, cols]
    amount = np.where(mouth, fade * region, 0.0)
    touched = amount > 0
    lin = to_linear(new[touched])
    new[touched] = to_srgb(lin * (1 + (gain - 1) * amount[touched, None]))
    upper = lips & (below < 0)
    report["lower_lip"] = {
        "lip_texels": int(lips.sum()), "lower_lip_texels": int(lower.sum()), "core_texels": int(core.sum()),
        "projected_into_painting": int(seen.sum()),
        "painting_mean_srgb": [round(float(v), 4) for v in to_srgb(painting_mean)],
        "texture_mean_srgb_before": [round(float(v), 4) for v in to_srgb(texture_mean)],
        "upper_lip_mean_srgb": [round(float(v), 4) for v in to_srgb(to_linear(colour[upper]).mean(0))],
        "gain_linear": [round(float(v), 4) for v in gain],
        "seam_columns": int(len(keys)),
        "seam_width_m": round(float(len(keys) * 0.002), 3),
        "texels_changed": int(touched.sum()),
    }
    print(f"[head_texture] lower lip {report['lower_lip']}", flush=True)

    # Bright streaks on the gold.
    gold = label == head_labels.GOLD
    light = 0.2126 * new[:, 0] + 0.7152 * new[:, 1] + 0.0722 * new[:, 2]
    knee = float(np.quantile(light[gold], GOLD_KNEE))
    bright = gold & (light > knee)
    scale = (knee + (light[bright] - knee) * GOLD_KEEP) / light[bright]
    new[bright] = new[bright] * scale[:, None]
    ties = gold & (pos[:, 2] < eye_z)
    clasp = gold & (pos[:, 2] >= eye_z)
    groups = {
        "ties": (ties, ties & (pos[:, 0] < 0), args.side_painting, args.side_camera),
    }
    report["gold"] = {"gold_texels": int(gold.sum()), "knee_brightness_srgb": round(knee, 4),
                      "texels_darkened": int(bright.sum()), "largest_cut": round(float(1 - scale.min()), 4),
                      "clasp_texels": int(clasp.sum())}
    for name, (members, measured, painting_path, camera_path) in groups.items():
        view = json.loads(Path(camera_path).read_text())
        picture = read_png(Path(painting_path).resolve())
        xy = np.round(project(view, pos[measured])).astype(np.int64)
        inside = (xy[:, 0] >= 0) & (xy[:, 0] < picture.shape[1]) & (xy[:, 1] >= 0) & (xy[:, 1] < picture.shape[0])
        painted = picture[xy[inside, 1], xy[inside, 0]].astype(np.float64)
        seen = (painted[:, 3] > 0.5) & (head_labels.classify(painted[:, :3]) == head_labels.GOLD)
        painting_gold = np.median(to_linear(painted[seen, :3]), axis=0)
        texture_gold = np.median(to_linear(new[measured][inside][seen]), axis=0)
        gold_gain = painting_gold / np.maximum(texture_gold, 1e-6)
        new[members] = to_srgb(to_linear(new[members]) * gold_gain)
        report["gold"][name] = {"texels": int(members.sum()), "matched_texels": int(seen.sum()),
                                "painting_median_srgb": [round(float(v), 4) for v in to_srgb(painting_gold)],
                                "texture_median_srgb_before": [round(float(v), 4) for v in to_srgb(texture_gold)],
                                "gain_linear": [round(float(v), 4) for v in gold_gain]}
    print(f"[head_texture] gold {report['gold']}", flush=True)

    result = pixels.copy()
    result[rows, cols, :3] = new.astype(np.float32)
    image = bpy.data.images.new("texture_0_clean", size, size, alpha=True)
    image.pixels.foreach_set(result.ravel())
    image.filepath_raw = str(out / "texture_0_clean.png")
    image.file_format = "PNG"
    image.save()
    np.savez_compressed(out / f"{args.name}-texels.npz", rows=rows.astype(np.int32), cols=cols.astype(np.int32),
                        pos=pos.astype(np.float32), part=texel_part, label=label)
    report["seconds"] = round(time.time() - began)
    report["source_texture"] = source_image.filepath or source_image.name
    (out / f"{args.name}-texture.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[head_texture] wrote texture_0_clean.png after {report['seconds']} s")


def head_labels_luminance() -> np.ndarray:
    return np.array([[0.2126], [0.7152], [0.0722]])


if __name__ == "__main__":
    main()
