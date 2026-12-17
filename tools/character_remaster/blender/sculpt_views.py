"""Step 2.2: render a sculpt from the cameras of the pose guides.

Meshy returns a model in its own position and size. glTF files are +Y up and
face +Z, which Blender's importer turns into +Z up, facing -Y. KOTOR models
face +Y. The script therefore turns the sculpt half a turn around the
vertical axis, and then scales and moves it so that its bounding box has the
height, the floor and the centre of the box in the guide's camera file. This
rough fit is enough to compare outlines. Step 2.3 fits the sculpt to the
original model's surface.

For each guide camera the script writes `<name>-<angle>.png`, with flat
lighting and a transparent background, and `<name>-<angle>-mask.png`. It also
writes `<name>-fit.json` with the transform it used.

Run through run_blender.py:
    python run_blender.py sculpt_views.py -- --model result.glb --guides <guides folder> --out <folder> --name body-75-1
        [--angles 0 90 180 270] [--no-turn] [--clay] [--guide-set body] [--as-is]

The model can be a .glb, .obj or .blend file. With --texture, the views show
that colour texture in place of the model's own, for example a cleaned copy. With --as-is, the script skips
the rough fit and renders the model where it stands. Use it for a sculpt that
sculpt_align.py has already fitted.

With --guide-set head and --angles 0 45 90, the script uses the head guides
(`head-000.json`, `head-045.json` and `head-090.json`) instead of the body
guides. Phase H uses this for the head sculpt.

With --clay, the surfaces are plain grey under studio light, which shows the
shape of the sculpt without its colours. These pictures are named
`<name>-clay-<angle>.png`.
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
from mathutils import Matrix, Vector  # noqa: E402

import kb_common  # noqa: E402
import pose_guides  # noqa: E402


def import_sculpt(path: Path) -> list[bpy.types.Object]:
    before = set(bpy.data.objects)
    suffix = path.suffix.lower()
    if suffix in (".glb", ".gltf"):
        bpy.ops.import_scene.gltf(filepath=str(path))
    elif suffix == ".blend":
        with bpy.data.libraries.load(str(path)) as (source, target):
            target.objects = list(source.objects)
        for obj in target.objects:
            if obj is not None:
                bpy.context.scene.collection.objects.link(obj)
    elif suffix == ".obj":
        bpy.ops.wm.obj_import(filepath=str(path), forward_axis="NEGATIVE_Z", up_axis="Y")
    else:
        raise ValueError(f"cannot import {path.name}")
    return [obj for obj in bpy.data.objects if obj not in before and obj.type == "MESH"]


def show_base_colour(objects: list[bpy.types.Object]) -> None:
    """Make the workbench show each material's base colour texture."""
    for obj in objects:
        for slot in obj.material_slots:
            material = slot.material
            if material is None or not material.use_nodes:
                continue
            tree = material.node_tree
            for node in tree.nodes:
                if node.type == "BSDF_PRINCIPLED":
                    links = node.inputs["Base Color"].links
                    if links and links[0].from_node.type == "TEX_IMAGE":
                        tree.nodes.active = links[0].from_node


def swap_texture(objects: list[bpy.types.Object], path: Path) -> None:
    """Show another colour texture in place of each material's base colour texture."""
    image = bpy.data.images.load(str(path))
    for obj in objects:
        for slot in obj.material_slots:
            material = slot.material
            if material is None or not material.use_nodes:
                continue
            for node in material.node_tree.nodes:
                if node.type == "BSDF_PRINCIPLED":
                    links = node.inputs["Base Color"].links
                    if links and links[0].from_node.type == "TEX_IMAGE":
                        links[0].from_node.image = image


def fit(objects: list[bpy.types.Object], guide: dict, turn: bool) -> dict:
    holder = bpy.data.objects.new("sculpt-fit", None)
    bpy.context.scene.collection.objects.link(holder)
    for obj in objects:
        world = obj.matrix_world.copy()
        obj.parent = holder
        obj.matrix_parent_inverse = Matrix.Identity(4)
        obj.matrix_world = world
    if turn:
        holder.matrix_world = Matrix.Rotation(math.pi, 4, "Z")
    bpy.context.view_layer.update()
    low, high = pose_guides.world_box(objects)
    want_low, want_high = Vector(guide["box_low"]), Vector(guide["box_high"])
    scale = (want_high.z - want_low.z) / (high.z - low.z)
    centre = (low + high) / 2
    want_centre = (want_low + want_high) / 2
    offset = Vector((want_centre.x - centre.x * scale, want_centre.y - centre.y * scale, want_low.z - low.z * scale))
    holder.matrix_world = Matrix.Translation(offset) @ Matrix.Scale(scale, 4) @ holder.matrix_world
    bpy.context.view_layer.update()
    new_low, new_high = pose_guides.world_box(objects)
    return {
        "turned_half_a_turn": turn,
        "scale": scale,
        "offset": list(offset),
        "box_before": [list(low), list(high)],
        "box_after": [list(new_low), list(new_high)],
        "guide_box": [list(want_low), list(want_high)],
    }


def camera_from(record: dict) -> bpy.types.Object:
    data = bpy.data.cameras.new("guide-camera")
    data.lens_unit = "FOV"
    data.sensor_fit = "AUTO"
    data.angle = math.radians(record["fov_deg"])
    data.clip_start = 0.05
    data.clip_end = 100.0
    cam = bpy.data.objects.new("guide-camera", data)
    bpy.context.scene.collection.objects.link(cam)
    cam.matrix_world = Matrix(record["camera_to_world_blender"])
    return cam


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--guides", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--angles", type=int, nargs="+", default=[0, 90, 180, 270])
    parser.add_argument("--no-turn", action="store_true")
    parser.add_argument("--texture", help="a colour texture to show in place of the model's own")
    parser.add_argument("--as-is", action="store_true",
                        help="render the model where it stands, for a sculpt that is already fitted")
    parser.add_argument("--clay", action="store_true", help="grey surfaces with studio light, to judge the shape")
    parser.add_argument("--guide-set", default="body", choices=["body", "head"],
                        help="which guide cameras to use")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    guides = Path(args.guides).resolve()
    kb_common.empty_scene()
    objects = import_sculpt(Path(args.model).resolve())
    if not objects:
        raise RuntimeError("the model has no meshes")
    show_base_colour(objects)
    if args.texture:
        swap_texture(objects, Path(args.texture).resolve())
    records = {a: json.loads((guides / f"{args.guide_set}-{a:03d}.json").read_text()) for a in args.angles}
    if args.as_is:
        info = {"fitted": "as is"}
    else:
        info = fit(objects, records[args.angles[0]], not args.no_turn)
    info["meshes"] = len(objects)
    info["faces"] = sum(len(o.data.polygons) for o in objects)
    pose_guides.setup_render(records[args.angles[0]]["intrinsics"]["width"])
    # A sculpt is one closed surface, so both sides of each face are drawn.
    bpy.context.scene.display.shading.show_backface_culling = False
    if args.clay:
        shading = bpy.context.scene.display.shading
        shading.light = "STUDIO"
        shading.color_type = "SINGLE"
        shading.single_color = (0.62, 0.62, 0.62)
        shading.show_cavity = True
        shading.cavity_type = "BOTH"
    for angle, record in records.items():
        cam = camera_from(record)
        bpy.context.scene.camera = cam
        stem = f"{args.name}-{'clay-' if args.clay else ''}{angle:03d}"
        png = out / f"{stem}.png"
        bpy.context.scene.render.filepath = str(png)
        bpy.ops.render.render(write_still=True)
        pose_guides.write_mask(png, out / f"{stem}-mask.png")
        print(f"[sculpt_views] {stem}")
    (out / f"{args.name}-fit.json").write_text(json.dumps(info, indent=2), encoding="utf-8")
    print(f"[sculpt_views] scale {info.get('scale', 1.0):.4f}, faces {info['faces']}")


if __name__ == "__main__":
    main()
