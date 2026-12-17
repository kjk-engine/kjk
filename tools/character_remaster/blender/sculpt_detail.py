"""Step 2.4: fine detail on the sculpt, and the turntable renders of milestone M2.

The input is the split sculpt from sculpt_parts.py. Each part gets its own
material.
- The colour is Meshy's colour texture, through Meshy's texture coordinates.
  With --colour, the clean copy from sculpt_texture.py replaces it.
- Meshy's normal map adds the small seams and folds that Meshy baked into it.
  With --normal, the clean copy from sculpt_texture.py replaces it.
- The fine detail comes from a CC0 tiling material from ambientCG. Its height
  map is projected onto the part from 6 sides (Blender's box projection), so
  the seams between Meshy's texture islands do not show in it. A Bump node
  turns the height into shading, on top of Meshy's normal map.
- Each part has its own roughness, and the CC0 material's roughness map varies
  it.

The detail is shading only, and the vertices do not move. The mesh's edges are
about 1.4 mm long on average, and the weave of a fabric or the grain of a
leather is finer than that. Moving the vertices would sample the pattern too
coarsely and turn it into noise. The bump shading keeps all of it, and the
normal map bake of step A4 picks it up from the same material.

The script saves the result as `<name>-detail.blend` and renders the parts
from 8 directions, 45 degrees apart, at chest height, with Cycles on the GPU.
Each direction is rendered in colour and in plain grey. Then it renders close
views of the chest, the right hip pouch from the front and from the side, the
boots, and the back of the collar from 135, 180 and 225 degrees. With --views,
only the named views are rendered, such as `--views pouch collar-back`.

Run through run_blender.py:
    python run_blender.py sculpt_detail.py -- --parts body-75-1-parts.blend --textures <ambientcg folder> \
        --out <folder> --name body-75-1 [--colour texture_0_clean.png] [--normal texture_0_normal_clean.png] \
        [--samples 128] [--views ...] [--no-render]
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

# For each part: the ambientCG material, the size of one tile of it in metres,
# the height of its relief in metres, the part's roughness, and its metalness.
DETAIL = {
    "soft-cloth": {"asset": "Fabric035", "tile": 0.10, "height": 0.00030, "roughness": 0.85, "metallic": 0.0},
    "padded-cloth": {"asset": "Fabric041", "tile": 0.10, "height": 0.00030, "roughness": 0.80, "metallic": 0.0},
    "leather": {"asset": "Leather037", "tile": 0.08, "height": 0.00025, "roughness": 0.50, "metallic": 0.0},
    "rubber": {"asset": "Rubber004", "tile": 0.10, "height": 0.00030, "roughness": 0.90, "metallic": 0.0},
    "metal": {"asset": "Metal038", "tile": 0.10, "height": 0.00005, "roughness": 0.35, "metallic": 1.0},
}
ROUGHNESS_VARIATION = 0.3
CLAY = (0.30, 0.30, 0.30, 1.0)

# Close views for judging the fine detail: the point looked at, the direction
# (in the turntable's angles), and the distance in metres.
CLOSE = {
    "chest": ((0.0, 0.10, 1.22), 0, 0.95),
    "pouch": ((0.17, 0.02, 0.95), 315, 0.80),
    "pouch-side": ((0.20, 0.04, 0.99), 270, 0.55),
    "boots": ((0.0, 0.0, 0.22), 30, 1.10),
    "collar-135": ((0.0, -0.04, 1.45), 135, 0.70),
    "collar-back": ((0.0, -0.04, 1.45), 180, 0.70),
    "collar-225": ((0.0, -0.04, 1.45), 225, 0.70),
}


def meshy_images(material: bpy.types.Material) -> tuple[bpy.types.Image, bpy.types.Image | None]:
    """The colour and normal map images of the material that the glTF importer made."""
    colour = normal = None
    for node in material.node_tree.nodes:
        if node.type != "TEX_IMAGE" or node.image is None:
            continue
        for link in node.outputs["Color"].links:
            target = link.to_node
            if target.type == "BSDF_PRINCIPLED" and link.to_socket.name == "Base Color":
                colour = node.image
            elif target.type == "NORMAL_MAP":
                normal = node.image
    if colour is None:
        raise RuntimeError(f"no base colour texture in {material.name}")
    return colour, normal


def load(path: Path, colour_space: str) -> bpy.types.Image:
    image = bpy.data.images.load(str(path), check_existing=True)
    image.colorspace_settings.name = colour_space
    return image


def build_material(name: str, part: str, textures: Path, colour: bpy.types.Image, normal: bpy.types.Image | None, uv: str, clay: bool) -> bpy.types.Material:
    spec = DETAIL[part]
    folder = textures / spec["asset"]
    stem = f"{spec['asset']}_2K-PNG"
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    nodes.clear()
    out = nodes.new("ShaderNodeOutputMaterial")
    bsdf = nodes.new("ShaderNodeBsdfPrincipled")
    links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    uvmap = nodes.new("ShaderNodeUVMap")
    uvmap.uv_map = uv
    if clay:
        bsdf.inputs["Base Color"].default_value = CLAY
    else:
        tex = nodes.new("ShaderNodeTexImage")
        tex.image = colour
        links.new(uvmap.outputs["UV"], tex.inputs["Vector"])
        links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Distance"].default_value = spec["height"]
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    if normal is not None:
        ntex = nodes.new("ShaderNodeTexImage")
        ntex.image = normal
        normal.colorspace_settings.name = "Non-Color"
        links.new(uvmap.outputs["UV"], ntex.inputs["Vector"])
        nmap = nodes.new("ShaderNodeNormalMap")
        nmap.space = "TANGENT"
        nmap.uv_map = uv
        links.new(ntex.outputs["Color"], nmap.inputs["Color"])
        links.new(nmap.outputs["Normal"], bump.inputs["Normal"])

    # The tiling detail, projected from 6 sides in object space. The parts have
    # no transform, so object space is in metres.
    coords = nodes.new("ShaderNodeTexCoord")
    scale = nodes.new("ShaderNodeVectorMath")
    scale.operation = "SCALE"
    scale.inputs["Scale"].default_value = 1.0 / spec["tile"]
    links.new(coords.outputs["Object"], scale.inputs[0])

    def tiled(file: str, colour_space: str) -> bpy.types.Node:
        node = nodes.new("ShaderNodeTexImage")
        node.image = load(folder / f"{stem}_{file}.png", colour_space)
        node.projection = "BOX"
        node.projection_blend = 0.25
        links.new(scale.outputs["Vector"], node.inputs["Vector"])
        return node

    height = tiled("Displacement", "Non-Color")
    links.new(height.outputs["Color"], bump.inputs["Height"])

    rough = tiled("Roughness", "Non-Color")
    vary = nodes.new("ShaderNodeMath")
    vary.operation = "MULTIPLY_ADD"
    vary.inputs[1].default_value = ROUGHNESS_VARIATION
    vary.inputs[2].default_value = spec["roughness"] - ROUGHNESS_VARIATION * 0.5
    vary.use_clamp = True
    links.new(rough.outputs["Color"], vary.inputs[0])
    links.new(vary.outputs["Value"], bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0 if clay else spec["metallic"]
    return mat


def use_gpu() -> str:
    prefs = bpy.context.preferences.addons["cycles"].preferences
    for kind in ("OPTIX", "CUDA"):
        try:
            prefs.compute_device_type = kind
        except TypeError:
            continue
        prefs.get_devices()
        devices = [d for d in prefs.devices if d.type == kind]
        if devices:
            for d in prefs.devices:
                d.use = d.type == kind
            bpy.context.scene.cycles.device = "GPU"
            return f"{kind}: {', '.join(d.name for d in devices)}"
    return "CPU"


def studio(scene: bpy.types.Scene) -> bpy.types.Object:
    world = bpy.data.worlds.new("studio")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.18, 0.18, 0.19, 1.0)
    bg.inputs["Strength"].default_value = 0.3
    scene.world = world
    # A key light, a fill light and a rim light, which turn with the camera.
    rig = bpy.data.objects.new("light-rig", None)
    scene.collection.objects.link(rig)
    for name, energy, size, angle, height, distance in (
        ("key", 320.0, 1.6, math.radians(-35), 2.4, 3.2),
        ("fill", 110.0, 2.5, math.radians(50), 1.4, 3.5),
        ("rim", 260.0, 1.2, math.radians(160), 2.2, 3.0),
    ):
        data = bpy.data.lights.new(name, "AREA")
        data.energy = energy
        data.size = size
        light = bpy.data.objects.new(name, data)
        scene.collection.objects.link(light)
        light.parent = rig
        position = Vector((math.sin(angle) * distance, math.cos(angle) * distance, height))
        light.location = position
        direction = Vector((0.0, 0.0, 0.9)) - position
        light.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    return rig


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--parts", required=True)
    parser.add_argument("--textures", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--samples", type=int, default=128)
    parser.add_argument("--width", type=int, default=1200)
    parser.add_argument("--height", type=int, default=1800)
    parser.add_argument("--colour", help="a colour texture to use instead of Meshy's")
    parser.add_argument("--normal", help="a normal map to use instead of Meshy's")
    parser.add_argument("--views", nargs="*", help="render only these views, such as 000 or pouch")
    parser.add_argument("--no-render", action="store_true")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    textures = Path(args.textures).resolve()

    bpy.ops.wm.open_mainfile(filepath=str(Path(args.parts).resolve()))
    scene = bpy.context.scene
    whole = bpy.data.objects[f"{args.name}-whole"]
    colour, normal = meshy_images(whole.data.materials[0])
    if args.colour:
        colour = load(Path(args.colour).resolve(), "sRGB")
    if args.normal:
        normal = load(Path(args.normal).resolve(), "Non-Color")
    whole.hide_render = True
    whole.hide_viewport = True

    parts = {}
    for part in DETAIL:
        obj = bpy.data.objects.get(f"{args.name}-{part}")
        if obj is None:
            continue
        uv = obj.data.uv_layers.active.name
        mats = {clay: build_material(f"{args.name}-{part}{'-clay' if clay else ''}", part, textures, colour, normal, uv, clay) for clay in (False, True)}
        obj.data.materials.clear()
        obj.data.materials.append(mats[False])
        obj.data.polygons.foreach_set("material_index", [0] * len(obj.data.polygons))
        obj.data.polygons.foreach_set("use_smooth", [True] * len(obj.data.polygons))
        parts[part] = (obj, mats)
    record = {"parts": {p: DETAIL[p] for p in parts}, "detail": "bump node over Meshy's normal map",
              "colour": colour.filepath, "normal": normal.filepath if normal is not None else None}
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-detail.blend"), compress=True)
    print(f"[detail] saved {args.name}-detail.blend", flush=True)
    if args.no_render:
        return

    scene.render.engine = "CYCLES"
    record["device"] = use_gpu()
    print(f"[detail] device {record['device']}", flush=True)
    scene.cycles.samples = args.samples
    scene.cycles.use_denoising = True
    scene.render.resolution_x = args.width
    scene.render.resolution_y = args.height
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "None"
    rig = studio(scene)

    cam_data = bpy.data.cameras.new("turntable")
    cam_data.lens = 85.0
    cam_data.sensor_fit = "VERTICAL"
    cam_data.sensor_height = 24.0
    cam = bpy.data.objects.new("turntable", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    target = Vector((0.0, 0.0, 0.76))
    eye_height = 1.25
    # The view is 24 mm high at 85 mm, so the distance that fits 1.7 m of height.
    distance = 1.7 / (24.0 / 85.0) * 1.08
    record["camera"] = {"lens_mm": 85.0, "eye_height_m": eye_height, "distance_m": round(distance, 3), "target": list(target)}

    def shoot(stem: str, look_at: Vector, angle: int, away: float, height: float) -> None:
        # Angles turn to her left, as in the guide cameras. 90 shows her left side.
        a = math.radians(angle)
        position = Vector((look_at.x - math.sin(a) * away, look_at.y + math.cos(a) * away, height))
        cam.location = position
        cam.rotation_euler = (look_at - position).to_track_quat("-Z", "Y").to_euler()
        rig.rotation_euler = (0.0, 0.0, a)
        for clay in (False, True):
            for obj, mats in parts.values():
                obj.data.materials[0] = mats[clay]
            path = out / f"{args.name}-{'clay' if clay else 'colour'}-{stem}.png"
            scene.render.filepath = str(path)
            bpy.ops.render.render(write_still=True)
            shots.append(path.name)
            print(f"[detail] {path.name}", flush=True)

    shots: list[str] = []

    def wanted(stem: str) -> bool:
        return not args.views or stem in args.views

    for angle in range(0, 360, 45):
        if wanted(f"{angle:03d}"):
            shoot(f"{angle:03d}", target, angle, distance, eye_height)
    scene.render.resolution_y = args.width
    for stem, (point, angle, away) in CLOSE.items():
        if wanted(stem):
            shoot(stem, Vector(point), angle, away, point[2])
    for obj, mats in parts.values():
        obj.data.materials[0] = mats[False]
    record["renders"] = shots
    (out / f"{args.name}-detail.json").write_text(json.dumps(record, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
