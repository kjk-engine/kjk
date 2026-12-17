"""Step 0.5: bake a test normal map onto the original body.

The test asks whether kjk's tangents, which it works out for each pixel from
screen-space derivatives, agree with the MikkTSpace tangents that Blender bakes
normal maps for. The script makes the map that the test needs.

The bumps are small round domes laid out as a grid of dots in texture space.
They therefore cross the edges of the texture islands and sit on the mirrored
islands too. Each dome is up to --height metres high.

How the bumps are made differs from the first idea in the plan. The plan
subdivides a copy of the body, raises the bumps on the copy's vertices, and
bakes from the copy onto the body. A subdivision that keeps the body's shape
also keeps its flat facets. The copy's normals then differ from the body's
smooth normals all over, and the map fills with those facets instead of the
bumps. A first run showed exactly that. The script therefore puts the bumps in
a bump node of each mesh's material, and Cycles bakes the shading normal of
each original mesh in its own tangent space. The meshes keep the normals that
the model file stores, which are the normals kjk draws with.

The map is written as a 24-bit TGA named after the diffuse texture with `_n`
added, in tangent space with Blender's default axes (red +U, green +V). kjk
loads a texture's `_n` map when a mod's override folder holds it.

Run through run_blender.py:
    python run_blender.py tangent_test.py -- --body p_bastilabb.mdl --texture p_bastilabb01 --out <folder>
        [--size 1024] [--dots 24] [--height 0.005] [--unwrap]

With --unwrap the script first gives the meshes a new texture layout, as a new
model would have: Blender's Smart UV Project cuts them into islands, and each
island is flattened again by the angle-based method, which keeps angles and
scale even. The layout has no mirrored islands. The script then measures, as
tangent_compare.py does, how far kjk's tangents would differ from Blender's on
this layout, and writes tangent_compare.json beside the map.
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

import bpy  # noqa: E402
import numpy as np  # noqa: E402

import kb_common  # noqa: E402
import pose_guides  # noqa: E402  (shares the import and draw rules)
import tangent_compare  # noqa: E402


def dot_grid(size: int, dots: int) -> np.ndarray:
    """A square image of round domes on black, `dots` across, as floats from 0 to 1."""
    cell = size / dots
    radius = cell * 0.32
    ys, xs = np.mgrid[0:size, 0:size].astype(np.float32) + 0.5
    dx = (xs % cell) - cell / 2
    dy = (ys % cell) - cell / 2
    r2 = (dx * dx + dy * dy) / (radius * radius)
    return np.sqrt(np.clip(1.0 - r2, 0.0, 1.0))


def image_from(array: np.ndarray, path: Path) -> bpy.types.Image:
    """The array saved as a 16-bit PNG and loaded again. Cycles does not see
    pixels that were only written into an image made in memory."""
    height, width = array.shape
    image = bpy.data.images.new(path.stem, width, height, alpha=False, float_buffer=True)
    rgba = np.ones((height, width, 4), dtype=np.float32)
    rgba[..., 0] = rgba[..., 1] = rgba[..., 2] = array
    image.pixels.foreach_set(rgba.ravel())
    image.filepath_raw = str(path)
    image.file_format = "PNG"
    bpy.context.scene.render.image_settings.color_depth = "16"
    image.save()
    bpy.data.images.remove(image)
    loaded = bpy.data.images.load(str(path))
    loaded.colorspace_settings.name = "Non-Color"
    return loaded


def bake_material(dots: bpy.types.Image, target: bpy.types.Image, height: float, uv_name: str) -> bpy.types.Material:
    """A material whose normal is bumped by the dots, and whose active node is the bake target."""
    material = bpy.data.materials.new("tangent-test")
    material.use_nodes = True
    nodes = material.node_tree.nodes
    links = material.node_tree.links
    shader = next(n for n in nodes if n.type == "BSDF_PRINCIPLED")
    coords = nodes.new("ShaderNodeUVMap")
    coords.uv_map = uv_name
    heights = nodes.new("ShaderNodeTexImage")
    heights.image = dots
    heights.interpolation = "Cubic"
    links.new(coords.outputs["UV"], heights.inputs["Vector"])
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = height
    links.new(heights.outputs["Color"], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], shader.inputs["Normal"])
    out = nodes.new("ShaderNodeTexImage")
    out.image = target
    nodes.active = out
    return material


def unwrap(sources: list) -> None:
    """A new texture layout on a new UV layer of every mesh, packed together into one square."""
    for obj in sources:
        layer = obj.data.uv_layers.new(name="flat")
        obj.data.uv_layers.active = layer
        layer.active_render = True
    for obj in bpy.context.scene.objects:
        obj.select_set(obj in sources)
    bpy.context.view_layer.objects.active = sources[0]
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.01)
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.seams_from_islands()
    bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=0.01)
    bpy.ops.uv.pack_islands(margin=0.01)
    bpy.ops.object.mode_set(mode="OBJECT")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--body", required=True)
    parser.add_argument("--texture", required=True, help="the diffuse texture whose normal map this is")
    parser.add_argument("--out", required=True)
    parser.add_argument("--size", type=int, default=1024)
    parser.add_argument("--dots", type=int, default=24, help="bumps across the texture")
    parser.add_argument("--height", type=float, default=0.005, help="the bumps' height in metres")
    parser.add_argument("--unwrap", action="store_true", help="give the meshes a new, even texture layout first")
    args = parser.parse_args(kb_common.script_args())
    # Blender reads a relative output path from the drive's root, not from
    # the working folder, so the path is made absolute first.
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    version = kb_common.enable_kotorblender()
    kb_common.empty_scene()
    objects = pose_guides.import_model(Path(args.body).resolve())
    texture = args.texture.lower()
    sources = [o for o in objects if pose_guides.drawn(o) and o.kb.bitmap.lower() == texture]
    if not sources:
        raise RuntimeError(f"no drawn mesh uses {args.texture}")
    if args.unwrap:
        unwrap(sources)
    uv_names = {o.name: o.data.uv_layers.active.name for o in sources if o.data.uv_layers.active}
    missing = [o.name for o in sources if o.name not in uv_names]
    if missing:
        raise RuntimeError(f"meshes without texture coordinates: {missing}")

    target = bpy.data.images.new(f"{texture}_n", args.size, args.size, alpha=False)
    target.colorspace_settings.name = "Non-Color"
    target.generated_color = (0.5, 0.5, 1.0, 1.0)
    dots = image_from(dot_grid(2048, args.dots), out / "bump-dots.png")
    materials = {}
    for obj in sources:
        uv_name = uv_names[obj.name]
        if uv_name not in materials:
            materials[uv_name] = bake_material(dots, target, args.height, uv_name)
        obj.data.materials.clear()
        obj.data.materials.append(materials[uv_name])

    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 1
    bake = scene.render.bake
    bake.use_selected_to_active = False
    # Blender bakes each selected mesh in turn into the shared image. It must
    # not clear the image before each one, or only the last mesh would remain.
    bake.use_clear = False
    bake.margin = 16
    bake.margin_type = "EXTEND"
    bake.normal_space = "TANGENT"
    bake.normal_r = "POS_X"
    bake.normal_g = "POS_Y"
    bake.normal_b = "POS_Z"
    for obj in scene.objects:
        obj.select_set(False)
        obj.hide_render = obj not in sources
    for obj in sources:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = sources[0]
    bpy.ops.object.bake(type="NORMAL")

    tga = out / f"{texture}_n.tga"
    target.filepath_raw = str(tga)
    target.file_format = "TARGA_RAW"
    target.save()
    png = out / f"{texture}_n-preview.png"
    target.filepath_raw = str(png)
    target.file_format = "PNG"
    target.save()
    compared = None
    if args.unwrap:
        width, height = target.size
        pixels = np.empty(width * height * 4, dtype=np.float32)
        target.pixels.foreach_get(pixels)
        normal_map = pixels.reshape(height, width, 4).astype(np.float64)
        error_map = np.zeros((height, width), dtype=np.float64)
        compared = {o.name: tangent_compare.compare_mesh(o, uv_names[o.name], normal_map, error_map) for o in sources}
        weights = {n: m["samples_where_the_map_tilts_over_5_degrees"] for n, m in compared.items()}
        total = sum(weights.values()) or 1
        summary = {
            "layout": "Smart UV Project islands, each flattened again by the angle-based method",
            "error_deg_mean_where_tilted": round(sum(m["error_deg_mean_where_tilted"] * weights[n] for n, m in compared.items()) / total, 3),
            "error_deg_max": max(m["error_deg_max"] for m in compared.values()),
            "samples_leaning_the_wrong_way": sum(m["samples_leaning_the_wrong_way"] for m in compared.values()),
            "meshes": compared,
        }
        (out / "tangent_compare.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
        print(f"[tangent_test] compared: mean {summary['error_deg_mean_where_tilted']} max {summary['error_deg_max']}")
    record = {
        "kotorblender": version,
        "blender": bpy.app.version_string,
        "body": str(Path(args.body).resolve()),
        "texture": texture,
        "meshes": sorted(o.name for o in sources),
        "custom_normals": sorted(o.name for o in sources if o.data.has_custom_normals),
        "bumps_across": args.dots,
        "bump_height_m": args.height,
        "map_size": args.size,
        "method": "a bump node in each mesh's material, baked as the shading normal of the original mesh",
        "normal_space": "tangent, MikkTSpace, red +U, green +V, blue out of the surface",
        "file": tga.name,
        "new_layout": args.unwrap,
        "seconds": round(time.time() - started, 1),
    }
    (out / "tangent_test.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
    print(f"[tangent_test] {record}")


if __name__ == "__main__":
    main()
