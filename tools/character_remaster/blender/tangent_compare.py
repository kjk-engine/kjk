"""Step 0.5: measure how far kjk's tangents disagree with Blender's on a baked normal map.

Blender bakes a normal map in MikkTSpace tangent space. To read the map back,
Blender takes the tangent stored at each corner of a triangle, blends it across
the triangle, and sets the bitangent to the cross product of the normal and the
tangent, turned by the corner's sign.

kjk stores no tangents. Its shader works out a frame at each pixel from how
the position and the texture coordinates change across the screen
(`compute_shading_normal` in crates/game/src/odyssey.wesl). Across one triangle
those changes are constant, so the frame is the gradient of U and the gradient
of V in the plane at right angles to the pixel's normal. kjk then scales both by
the larger of their lengths. This script rebuilds that frame from each
triangle's three corners. It does not need the screen.

For many points inside every triangle, the script reads the baked map there,
builds the normal both ways, and measures the angle between the two. Where the
map is flat both ways give the pixel's own normal, so the angle is 0. Where the
map tilts the normal, the angle is the error that kjk would draw.

It writes `tangent_compare.json` with the angles for each mesh, and an image of
the largest error in each texel of the map, in the map's own layout.

Run through run_blender.py:
    python run_blender.py tangent_compare.py -- --body p_bastilabb.mdl --texture p_bastilabb01 --map p_bastilabb01_n.tga --out <folder>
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

import kb_common  # noqa: E402
import pose_guides  # noqa: E402

# Points per triangle side; the samples are the barycentric grid inside it.
GRID = 8


def normalize(v: np.ndarray) -> np.ndarray:
    length = np.linalg.norm(v, axis=-1, keepdims=True)
    return v / np.maximum(length, 1e-20)


def sample(image: np.ndarray, uv: np.ndarray) -> np.ndarray:
    """Bilinear samples of an image whose row 0 is the bottom, as Blender stores it, with wrapping."""
    height, width = image.shape[:2]
    x = uv[:, 0] * width - 0.5
    y = uv[:, 1] * height - 0.5
    x0 = np.floor(x).astype(int)
    y0 = np.floor(y).astype(int)
    fx = (x - x0)[:, None]
    fy = (y - y0)[:, None]
    x0 %= width
    y0 %= height
    x1 = (x0 + 1) % width
    y1 = (y0 + 1) % height
    top = image[y0, x0] * (1 - fx) + image[y0, x1] * fx
    bottom = image[y1, x0] * (1 - fx) + image[y1, x1] * fx
    return top * (1 - fy) + bottom * fy


def barycentric_grid(n: int) -> np.ndarray:
    points = []
    for i in range(n + 1):
        for j in range(n + 1 - i):
            k = n - i - j
            points.append((i / n, j / n, k / n))
    weights = np.array(points, dtype=np.float64)
    # Pull the points slightly inward, so that no sample sits exactly on an edge.
    return weights * 0.98 + 0.02 / 3


def compare_mesh(obj: bpy.types.Object, uv_name: str, normal_map: np.ndarray, error_map: np.ndarray) -> dict:
    mesh = obj.data
    mesh.calc_tangents(uvmap=uv_name)
    loops = len(mesh.loops)
    tangents = np.empty(loops * 3)
    mesh.loops.foreach_get("tangent", tangents)
    signs = np.empty(loops)
    mesh.loops.foreach_get("bitangent_sign", signs)
    normals = np.empty(loops * 3)
    mesh.corner_normals.foreach_get("vector", normals)
    uvs = np.empty(loops * 2)
    mesh.uv_layers[uv_name].data.foreach_get("uv", uvs)
    vertex_of_loop = np.empty(loops, dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", vertex_of_loop)
    positions = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", positions)
    tangents = tangents.reshape(-1, 3)
    normals = normals.reshape(-1, 3)
    uvs = uvs.reshape(-1, 2)
    positions = positions.reshape(-1, 3)[vertex_of_loop]

    mesh.calc_loop_triangles()
    tris = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
    mesh.loop_triangles.foreach_get("loops", tris)
    tris = tris.reshape(-1, 3)
    weights = barycentric_grid(GRID)  # (S, 3)

    p = positions[tris]  # (T, 3, 3)
    t = uvs[tris]
    e1 = p[:, 1] - p[:, 0]
    e2 = p[:, 2] - p[:, 0]
    du1 = t[:, 1, 0] - t[:, 0, 0]
    du2 = t[:, 2, 0] - t[:, 0, 0]
    dv1 = t[:, 1, 1] - t[:, 0, 1]
    dv2 = t[:, 2, 1] - t[:, 0, 1]
    uv_area = du1 * dv2 - du2 * dv1
    keep = np.abs(uv_area) > 1e-12
    angles = []
    flipped = 0
    inward = 0
    frame = []
    for s in weights:
        n = normalize(np.einsum("k,tkj->tj", s, normals[tris]))
        uv = np.einsum("k,tkj->tj", s, t)
        texel = sample(normal_map, uv)[:, :3] * 2.0 - 1.0
        # Blender's frame: the blended tangent, the bitangent from the normal.
        tangent = normalize(np.einsum("k,tkj->tj", s, tangents[tris]))
        sign = signs[tris[:, 0]][:, None]
        bitangent = sign * np.cross(n, tangent)
        mikk = normalize(texel[:, 0:1] * tangent + texel[:, 1:2] * bitangent + texel[:, 2:3] * n)
        # kjk's frame: the gradients of U and V at right angles to the normal,
        # both scaled by the larger of their lengths.
        perp2 = np.cross(e2, n)
        perp1 = np.cross(n, e1)
        grad_u = perp2 * du1[:, None] + perp1 * du2[:, None]
        grad_v = perp2 * dv1[:, None] + perp1 * dv2[:, None]
        scale = 1.0 / np.sqrt(np.maximum(np.maximum((grad_u**2).sum(1), (grad_v**2).sum(1)), 1e-24))
        nz = np.maximum(texel[:, 2:3], 0.05)
        kjk = normalize((texel[:, 0:1] * grad_u + texel[:, 1:2] * grad_v) * scale[:, None] + n * nz)
        low = (kjk * n).sum(1) < 0.15
        kjk[low] = normalize(0.5 * (n[low] + kjk[low]))
        angle = np.degrees(np.arccos(np.clip((mikk * kjk).sum(1), -1.0, 1.0)))
        tilt = np.degrees(np.arccos(np.clip((mikk * n).sum(1), -1.0, 1.0)))
        # A texel that points into the surface (blue under 128) cannot be
        # drawn by kjk, which keeps every normal in front of the surface. The
        # bake writes such texels where the original mesh's normals point
        # away from their faces. They are counted and left out.
        behind = texel[:, 2] < 0.05
        inward += int((behind & keep).sum())
        keep_here = keep & ~behind
        angle = np.where(keep_here, angle, np.nan)
        # The frames themselves: how far kjk's U direction turns from
        # Blender's tangent, and how unequal kjk's U and V lengths are.
        u_dir = normalize(grad_u - n * (grad_u * n).sum(1, keepdims=True))
        turn = np.degrees(np.arccos(np.clip((u_dir * tangent).sum(1), -1.0, 1.0)))
        len_u = np.sqrt((grad_u**2).sum(1))
        len_v = np.sqrt((grad_v**2).sum(1))
        ratio = np.minimum(len_u, len_v) / np.maximum(np.maximum(len_u, len_v), 1e-20)
        skew = np.degrees(np.arccos(np.clip((normalize(grad_u) * normalize(grad_v)).sum(1), -1.0, 1.0)))
        frame.append(np.stack([np.where(keep, turn, np.nan), np.where(keep, ratio, np.nan), np.where(keep, skew, np.nan)], 1))
        angles.append(np.stack([angle, tilt], 1))
        # The error image, in the map's layout.
        height, width = error_map.shape
        xs = np.clip((uv[:, 0] % 1.0 * width).astype(int), 0, width - 1)
        ys = np.clip((uv[:, 1] % 1.0 * height).astype(int), 0, height - 1)
        np.maximum.at(error_map, (ys[keep_here], xs[keep_here]), angle[keep_here])
        # A bump that faces the wrong way: the two normals lean to opposite sides.
        lean_mikk = mikk - n * (mikk * n).sum(1, keepdims=True)
        lean_kjk = kjk - n * (kjk * n).sum(1, keepdims=True)
        strong = (tilt > 10) & keep_here
        flipped += int(((lean_mikk * lean_kjk).sum(1) < 0)[strong].sum())
    data = np.concatenate(angles)
    errors, tilts = data[:, 0], data[:, 1]
    valid = ~np.isnan(errors)
    tilted = valid & (tilts > 5)
    mirrored = int((signs[tris[:, 0]] < 0).sum())
    frames = np.concatenate(frame)
    turn, ratio, skew = frames[:, 0], frames[:, 1], frames[:, 2]
    return {
        "triangles": int(len(tris)),
        "triangles_on_mirrored_islands": mirrored,
        "samples": int(valid.sum()),
        "samples_where_the_map_tilts_over_5_degrees": int(tilted.sum()),
        "error_deg_mean_where_tilted": round(float(np.mean(errors[tilted])), 3) if tilted.any() else 0.0,
        "error_deg_p95_where_tilted": round(float(np.percentile(errors[tilted], 95)), 3) if tilted.any() else 0.0,
        "error_deg_max": round(float(np.nanmax(errors)), 3) if valid.any() else 0.0,
        "tilt_deg_mean_where_tilted": round(float(np.mean(tilts[tilted])), 3) if tilted.any() else 0.0,
        "samples_leaning_the_wrong_way": flipped,
        "samples_left_out_because_the_map_points_into_the_surface": inward,
        "tangent_turn_deg_mean": round(float(np.nanmean(turn)), 3),
        "tangent_turn_deg_max": round(float(np.nanmax(turn)), 3),
        "uv_scale_ratio_mean": round(float(np.nanmean(ratio)), 3),
        "uv_scale_ratio_p5": round(float(np.nanpercentile(ratio, 5)), 3),
        "uv_skew_deg_mean": round(float(np.nanmean(np.abs(skew - 90.0))), 3),
        "uv_skew_deg_p95": round(float(np.nanpercentile(np.abs(skew - 90.0), 95)), 3),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--body", required=True)
    parser.add_argument("--texture", required=True)
    parser.add_argument("--map", required=True, help="the baked normal map")
    parser.add_argument("--out", required=True)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    version = kb_common.enable_kotorblender()
    kb_common.empty_scene()
    objects = pose_guides.import_model(Path(args.body).resolve())
    texture = args.texture.lower()
    sources = [o for o in objects if pose_guides.drawn(o) and o.kb.bitmap.lower() == texture]
    image = bpy.data.images.load(str(Path(args.map).resolve()))
    image.colorspace_settings.name = "Non-Color"
    width, height = image.size
    pixels = np.empty(width * height * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    normal_map = pixels.reshape(height, width, 4).astype(np.float64)
    error_map = np.zeros((height, width), dtype=np.float64)
    meshes = {}
    for obj in sources:
        meshes[obj.name] = compare_mesh(obj, obj.data.uv_layers.active.name, normal_map, error_map)
        print(f"[tangent_compare] {obj.name}: {meshes[obj.name]}")
    # The error image: black for no error, white for 20 degrees or more.
    shade = np.clip(error_map / 20.0, 0.0, 1.0).astype(np.float32)
    rgba = np.ones((height, width, 4), dtype=np.float32)
    rgba[..., 0] = rgba[..., 1] = rgba[..., 2] = shade
    picture = bpy.data.images.new("tangent-error", width, height, alpha=False)
    picture.pixels.foreach_set(rgba.ravel())
    picture.filepath_raw = str(out / "tangent-error.png")
    picture.file_format = "PNG"
    picture.save()
    weights = {name: m["samples_where_the_map_tilts_over_5_degrees"] for name, m in meshes.items()}
    total = sum(weights.values()) or 1
    record = {
        "kotorblender": version,
        "blender": bpy.app.version_string,
        "map": str(Path(args.map).resolve()),
        "samples_per_triangle": len(barycentric_grid(GRID)),
        "error_deg_mean_where_tilted": round(sum(m["error_deg_mean_where_tilted"] * weights[n] for n, m in meshes.items()) / total, 3),
        "error_deg_max": max(m["error_deg_max"] for m in meshes.values()),
        "samples_leaning_the_wrong_way": sum(m["samples_leaning_the_wrong_way"] for m in meshes.values()),
        "samples_left_out_because_the_map_points_into_the_surface": sum(m["samples_left_out_because_the_map_points_into_the_surface"] for m in meshes.values()),
        "meshes": meshes,
        "error_image": "tangent-error.png, black for no error and white for 20 degrees or more",
    }
    (out / "tangent_compare.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
    print(f"[tangent_compare] mean {record['error_deg_mean_where_tilted']} max {record['error_deg_max']}")


if __name__ == "__main__":
    main()
