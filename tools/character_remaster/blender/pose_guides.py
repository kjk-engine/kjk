"""Step 1.1: render the pose guides of a character.

The guides show the original model in its bind pose, with flat lighting and a
transparent background. Flat lighting means each pixel shows the texture's own
colour, with no shading. As in the game, only the faces that point toward the
camera are drawn, so a flap's dark inner lining never shows through its outer
side. The body guides show the body with its head attached
at the body's headhook, from 4 directions. The head guides show the head alone,
from the front, at three-quarter view and from the side.

Every camera looks level at the middle of what it shows. The plan asks for
the cameras "at eye level". A level camera at the character's real eye height
could not fit her whole body in a 20 degree field of view, so the cameras stand
level with the middle of her body instead. Elevation 0, the usual setup of
multi-view image-to-3D models, means the same thing.

Angles count around her from the front, turning to her left. 90 degrees looks
at her left side and 180 degrees at her back. KOTOR models face +Y with +Z up.

For each view the script writes:
- `<set>-<angle>.png`, the guide, with a transparent background;
- `<set>-<angle>-mask.png`, the silhouette, white where she is and black elsewhere;
- `<set>-<angle>.json`, the camera.

Run through run_blender.py:
    python run_blender.py pose_guides.py -- --body p_bastilabb.mdl --head p_bastilah.mdl --out <folder>
        [--size 2048] [--fov 20]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

import kb_common  # noqa: E402

BODY_ANGLES = (0, 90, 180, 270)
HEAD_ANGLES = (0, 45, 90)
VIEW_NAMES = {0: "front", 45: "three-quarter left", 90: "left side", 180: "back", 270: "right side"}
# How much room the guide leaves around her, as a share of her size.
MARGIN = 1.08


def import_model(path: Path) -> list[bpy.types.Object]:
    before = set(bpy.data.objects)
    bpy.ops.kb.mdlimport(filepath=str(path), import_animations=False, import_walkmeshes=False)
    return [obj for obj in bpy.data.objects if obj not in before]


def root_of(objects: list[bpy.types.Object]) -> bpy.types.Object:
    roots = [obj for obj in objects if obj.parent is None]
    if len(roots) != 1:
        raise RuntimeError(f"expected one root object, found {[o.name for o in roots]}")
    return roots[0]


def drawn(obj: bpy.types.Object) -> bool:
    """Whether the game draws this mesh: it has a texture and its render flag is on."""
    if obj.type != "MESH":
        return False
    kb = getattr(obj, "kb", None)
    if kb is None:
        return True
    bitmap = (kb.bitmap or "").strip().lower()
    return bool(kb.render) and bitmap not in ("", "null")


def world_box(objects: list[bpy.types.Object]) -> tuple[Vector, Vector]:
    depsgraph = bpy.context.evaluated_depsgraph_get()
    low = Vector((math.inf,) * 3)
    high = Vector((-math.inf,) * 3)
    for obj in objects:
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        for vertex in mesh.vertices:
            p = evaluated.matrix_world @ vertex.co
            low = Vector(map(min, low, p))
            high = Vector(map(max, high, p))
        evaluated.to_mesh_clear()
    return low, high


def setup_render(size: int) -> None:
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = size
    scene.render.resolution_y = size
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.look = "None"
    shading = scene.display.shading
    shading.light = "FLAT"
    shading.color_type = "TEXTURE"
    shading.show_shadows = False
    shading.show_cavity = False
    shading.show_object_outline = False
    shading.show_specular_highlight = False
    # KOTOR draws only the faces that point toward the camera, and so does
    # kjk. Bastila's flaps have two layers in the same place: an outer layer
    # with the leather's colours and an inner lining that is almost black.
    # With both sides drawn, the lining showed through the outer layer and
    # made the flaps look black. Culling the back faces shows what the game
    # shows.
    shading.show_backface_culling = True


def camera_record(cam: bpy.types.Object, target: Vector, angle: int, distance: float, fov: float, size: int) -> dict:
    world = cam.matrix_world
    # OpenCV's camera looks down +Z with +Y down; Blender's looks down -Z with +Y up.
    to_opencv = Matrix(((1, 0, 0, 0), (0, -1, 0, 0), (0, 0, -1, 0), (0, 0, 0, 1)))
    focal = (size / 2) / math.tan(math.radians(fov) / 2)
    return {
        "view": VIEW_NAMES.get(angle, f"{angle} degrees"),
        "azimuth_deg": angle,
        "azimuth_rule": "degrees around her from the front, turning to her left",
        "elevation_deg": 0.0,
        "fov_deg": fov,
        "fov_axis": "both, because the image is square",
        "distance_m": round(distance, 5),
        "target": [round(v, 5) for v in target],
        "position": [round(v, 5) for v in world.translation],
        "up": [0.0, 0.0, 1.0],
        "space": "KOTOR model space in metres, +Z up, the model faces +Y",
        "camera_to_world_blender": [[round(v, 6) for v in row] for row in world],
        "camera_to_world_opencv": [[round(v, 6) for v in row] for row in world @ to_opencv],
        "intrinsics": {"width": size, "height": size, "fx": round(focal, 4), "fy": round(focal, 4), "cx": size / 2, "cy": size / 2},
    }


def write_mask(png: Path, mask: Path) -> None:
    image = bpy.data.images.load(str(png))
    width, height = image.size
    pixels = np.empty(width * height * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    alpha = pixels.reshape(height, width, 4)[..., 3]
    out = np.zeros((height, width, 4), dtype=np.float32)
    inside = alpha > 0.5
    out[inside] = (1.0, 1.0, 1.0, 1.0)
    out[~inside] = (0.0, 0.0, 0.0, 1.0)
    mask_image = bpy.data.images.new(mask.stem, width, height, alpha=False)
    mask_image.pixels.foreach_set(out.ravel())
    mask_image.filepath_raw = str(mask)
    mask_image.file_format = "PNG"
    mask_image.save()
    bpy.data.images.remove(mask_image)
    bpy.data.images.remove(image)


def render_set(name: str, shown: list[bpy.types.Object], every: list[bpy.types.Object], angles, out: Path, size: int, fov: float) -> list[dict]:
    for obj in every:
        obj.hide_render = obj not in shown
    low, high = world_box(shown)
    target = (low + high) / 2
    half = (high - low) / 2
    # The same distance for every view, so that the views share one scale.
    reach = max(half.z, math.hypot(half.x, half.y)) * MARGIN
    distance = reach / math.tan(math.radians(fov) / 2) + math.hypot(half.x, half.y)
    camera_data = bpy.data.cameras.new(f"{name}-camera")
    camera_data.lens_unit = "FOV"
    camera_data.sensor_fit = "AUTO"
    camera_data.angle = math.radians(fov)
    camera_data.clip_start = 0.05
    camera_data.clip_end = 100.0
    cam = bpy.data.objects.new(f"{name}-camera", camera_data)
    bpy.context.scene.collection.objects.link(cam)
    bpy.context.scene.camera = cam
    records = []
    for angle in angles:
        bearing = math.radians(90 + angle)
        cam.location = target + Vector((math.cos(bearing), math.sin(bearing), 0.0)) * distance
        direction = target - cam.location
        cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        bpy.context.view_layer.update()
        stem = f"{name}-{angle:03d}"
        png = out / f"{stem}.png"
        bpy.context.scene.render.filepath = str(png)
        bpy.ops.render.render(write_still=True)
        write_mask(png, out / f"{stem}-mask.png")
        record = camera_record(cam, target, angle, distance, fov, size)
        record.update(guide=png.name, mask=f"{stem}-mask.png", box_low=[round(v, 5) for v in low], box_high=[round(v, 5) for v in high])
        (out / f"{stem}.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
        records.append(record)
        print(f"[pose_guides] {stem}: camera at {record['position']}, distance {distance:.3f} m")
    return records


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--body", required=True)
    parser.add_argument("--head", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--size", type=int, default=2048)
    parser.add_argument("--fov", type=float, default=20.0)
    args = parser.parse_args(kb_common.script_args())
    # Blender reads a relative output path from the drive's root, not from
    # the working folder, so the path is made absolute first.
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    version = kb_common.enable_kotorblender()
    kb_common.empty_scene()
    body_objects = import_model(Path(args.body).resolve())
    head_objects = import_model(Path(args.head).resolve())
    hooks = [o for o in body_objects if o.name.lower().split(".")[0] == "headhook"]
    if not hooks:
        raise RuntimeError("the body has no headhook")
    head_root = root_of(head_objects)
    head_root.parent = hooks[0]
    head_root.matrix_parent_inverse = Matrix.Identity(4)
    head_root.matrix_basis = Matrix.Identity(4)
    bpy.context.view_layer.update()
    setup_render(args.size)
    every = [o for o in bpy.data.objects if o.type == "MESH"]
    body_drawn = [o for o in body_objects + head_objects if drawn(o)]
    head_drawn = [o for o in head_objects if drawn(o)]
    records = {
        "kotorblender": version,
        "blender": bpy.app.version_string,
        "body_model": str(Path(args.body).resolve()),
        "head_model": str(Path(args.head).resolve()),
        "drawn_meshes": sorted(o.name for o in body_drawn),
        "body": render_set("body", body_drawn, every, BODY_ANGLES, out, args.size, args.fov),
        "head": render_set("head", head_drawn, every, HEAD_ANGLES, out, args.size, args.fov),
    }
    (out / "guides.json").write_text(json.dumps(records, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
