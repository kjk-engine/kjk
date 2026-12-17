"""Step H2, part 4: fine detail on the head sculpt, and its turntable renders.

This is the head's version of sculpt_detail.py (step 2.4). The input is the
split head from head_parts.py, with the face, hair, gold and lashes as four
objects. Every part shows the clean colour texture from head_texture.py and
Meshy's normal map through Meshy's texture coordinates.

- The face is skin. It gets subsurface scattering, a roughness of
  SKIN_ROUGHNESS, and a fine pore pattern as bump shading. The pores are a
  Voronoi pattern in object space with cells PORE_CELL metres wide, mixed with
  a noise pattern, at a relief of PORE_HEIGHT metres. The pattern is made in
  Blender, so it needs no download.
- The hair gets a roughness of HAIR_ROUGHNESS. Step H4 rebuilds it as hair
  cards, so it gets no extra detail here.
- The gold gets the CC0 material Metal038 from ambientCG, projected from 6
  sides, as the body's metal did in step 2.4. It is fully metallic.
- The lashes keep only their colour. Step H3 rebuilds them.

The detail is shading only, and the vertices do not move.

The script saves the result as `<name>-detail.blend` and renders the head
from 8 directions, 45 degrees apart, at eye height, with Cycles on the GPU.
Then it renders close views of the face from the front, at three-quarter and
in profile, of the eyes, the mouth, her left ear, and the back of the head
with the tail ties. Each view is rendered in colour and in plain grey. With
--views, only the named views are rendered.

Run through run_blender.py:
    python run_blender.py head_detail.py -- --parts head-75-3-parts.blend --textures <ambientcg folder>
        --colour texture_0_clean.png --out <folder> --name head-75-3 [--samples 128] [--views ...]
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
from mathutils import Vector  # noqa: E402

import kb_common  # noqa: E402
import sculpt_detail  # noqa: E402

SKIN_ROUGHNESS = 0.45
HAIR_ROUGHNESS = 0.40
PORE_CELL = 0.0008
PORE_HEIGHT = 0.00006
SUBSURFACE = 0.25
SUBSURFACE_RADIUS = (1.0, 0.35, 0.2)
SUBSURFACE_SCALE = 0.003
GOLD = {"asset": "Metal038", "tile": 0.03, "height": 0.00003, "roughness": 0.35}
CLAY = (0.30, 0.30, 0.30, 1.0)

# The turntable looks at the middle of the head from eye height.
TARGET = (0.0, 0.0, 1.56)
FRAME = 0.46
# Close views: the point looked at, the direction (degrees around her, turning
# to her left, so 90 shows her left side), and the distance in metres.
CLOSE = {
    "face": ((0.0, 0.06, 1.56), 0, 0.75),
    "face-45": ((0.0, 0.05, 1.56), 45, 0.75),
    "profile": ((0.0, 0.03, 1.56), 90, 0.75),
    "eyes": ((0.0, 0.07, 1.597), 0, 0.32),
    "mouth": ((0.0, 0.09, 1.53), 20, 0.30),
    "ear": ((-0.07, -0.01, 1.58), 90, 0.32),
    "back": ((0.0, -0.05, 1.52), 180, 0.75),
}


def base(name: str, colour: bpy.types.Image, normal: bpy.types.Image | None, uv: str, clay: bool):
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
    bump.inputs["Distance"].default_value = 0.0
    links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    if normal is not None:
        ntex = nodes.new("ShaderNodeTexImage")
        ntex.image = normal
        links.new(uvmap.outputs["UV"], ntex.inputs["Vector"])
        nmap = nodes.new("ShaderNodeNormalMap")
        nmap.space = "TANGENT"
        nmap.uv_map = uv
        links.new(ntex.outputs["Color"], nmap.inputs["Color"])
        links.new(nmap.outputs["Normal"], bump.inputs["Normal"])
    return mat, nodes, links, bsdf, bump


def skin(name, colour, normal, uv, clay):
    mat, nodes, links, bsdf, bump = base(name, colour, normal, uv, clay)
    bsdf.inputs["Roughness"].default_value = SKIN_ROUGHNESS
    if not clay:
        bsdf.inputs["Subsurface Weight"].default_value = SUBSURFACE
        bsdf.inputs["Subsurface Radius"].default_value = SUBSURFACE_RADIUS
        bsdf.inputs["Subsurface Scale"].default_value = SUBSURFACE_SCALE
    coords = nodes.new("ShaderNodeTexCoord")
    pores = nodes.new("ShaderNodeTexVoronoi")
    pores.feature = "F1"
    pores.inputs["Scale"].default_value = 1.0 / PORE_CELL
    links.new(coords.outputs["Object"], pores.inputs["Vector"])
    noise = nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 1.0 / (PORE_CELL * 4)
    noise.inputs["Detail"].default_value = 4.0
    links.new(coords.outputs["Object"], noise.inputs["Vector"])
    mix = nodes.new("ShaderNodeMath")
    mix.operation = "MULTIPLY_ADD"
    mix.inputs[1].default_value = 0.35
    links.new(noise.outputs["Fac"], mix.inputs[0])
    links.new(pores.outputs["Distance"], mix.inputs[2])
    links.new(mix.outputs["Value"], bump.inputs["Height"])
    bump.inputs["Distance"].default_value = PORE_HEIGHT
    return mat


def hair(name, colour, normal, uv, clay):
    mat, _nodes, _links, bsdf, _bump = base(name, colour, normal, uv, clay)
    bsdf.inputs["Roughness"].default_value = HAIR_ROUGHNESS
    return mat


def gold(name, colour, normal, uv, clay, textures: Path):
    mat, nodes, links, bsdf, bump = base(name, colour, normal, uv, clay)
    folder = textures / GOLD["asset"]
    stem = f"{GOLD['asset']}_2K-PNG"
    coords = nodes.new("ShaderNodeTexCoord")
    scale = nodes.new("ShaderNodeVectorMath")
    scale.operation = "SCALE"
    scale.inputs["Scale"].default_value = 1.0 / GOLD["tile"]
    links.new(coords.outputs["Object"], scale.inputs[0])

    def tiled(file: str) -> bpy.types.Node:
        node = nodes.new("ShaderNodeTexImage")
        node.image = sculpt_detail.load(folder / f"{stem}_{file}.png", "Non-Color")
        node.projection = "BOX"
        node.projection_blend = 0.25
        links.new(scale.outputs["Vector"], node.inputs["Vector"])
        return node

    links.new(tiled("Displacement").outputs["Color"], bump.inputs["Height"])
    bump.inputs["Distance"].default_value = GOLD["height"]
    rough = tiled("Roughness")
    vary = nodes.new("ShaderNodeMath")
    vary.operation = "MULTIPLY_ADD"
    vary.inputs[1].default_value = 0.3
    vary.inputs[2].default_value = GOLD["roughness"] - 0.15
    vary.use_clamp = True
    links.new(rough.outputs["Color"], vary.inputs[0])
    links.new(vary.outputs["Value"], bsdf.inputs["Roughness"])
    bsdf.inputs["Metallic"].default_value = 0.0 if clay else 1.0
    return mat


def studio(scene: bpy.types.Scene, centre: Vector) -> bpy.types.Object:
    world = bpy.data.worlds.new("studio")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.18, 0.18, 0.19, 1.0)
    bg.inputs["Strength"].default_value = 0.3
    scene.world = world
    rig = bpy.data.objects.new("light-rig", None)
    scene.collection.objects.link(rig)
    rig.location = centre
    for name, energy, size, angle, height, distance in (
        ("key", 60.0, 0.6, math.radians(-35), 0.5, 1.2),
        ("fill", 20.0, 0.9, math.radians(50), 0.1, 1.3),
        ("rim", 50.0, 0.4, math.radians(160), 0.4, 1.1),
    ):
        data = bpy.data.lights.new(name, "AREA")
        data.energy = energy
        data.size = size
        light = bpy.data.objects.new(name, data)
        scene.collection.objects.link(light)
        light.parent = rig
        position = Vector((math.sin(angle) * distance, math.cos(angle) * distance, height))
        light.location = position
        light.rotation_euler = (-position).to_track_quat("-Z", "Y").to_euler()
    return rig


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--parts", required=True)
    parser.add_argument("--textures", required=True)
    parser.add_argument("--colour", required=True, help="the clean colour texture from head_texture.py")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--samples", type=int, default=128)
    parser.add_argument("--size", type=int, default=1200)
    parser.add_argument("--views", nargs="*")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    textures = Path(args.textures).resolve()

    bpy.ops.wm.open_mainfile(filepath=str(Path(args.parts).resolve()))
    scene = bpy.context.scene
    face = bpy.data.objects[f"{args.name}-face"]
    _colour, normal = sculpt_detail.meshy_images(face.data.materials[0])
    colour = sculpt_detail.load(Path(args.colour).resolve(), "sRGB")
    if normal is not None:
        normal.colorspace_settings.name = "Non-Color"
    builders = {
        "face": skin,
        "hair": hair,
        "lashes": hair,
        "gold": lambda n, c, nm, uv, clay: gold(n, c, nm, uv, clay, textures),
    }
    parts = {}
    for part, build in builders.items():
        obj = bpy.data.objects.get(f"{args.name}-{part}")
        if obj is None:
            continue
        uv = obj.data.uv_layers.active.name
        mats = {clay: build(f"{args.name}-{part}{'-clay' if clay else ''}", colour, normal, uv, clay) for clay in (False, True)}
        obj.data.materials.clear()
        obj.data.materials.append(mats[False])
        obj.data.polygons.foreach_set("material_index", [0] * len(obj.data.polygons))
        obj.data.polygons.foreach_set("use_smooth", [True] * len(obj.data.polygons))
        parts[part] = (obj, mats)
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-detail.blend"), compress=True)
    print(f"[head_detail] saved {args.name}-detail.blend", flush=True)

    scene.render.engine = "CYCLES"
    device = sculpt_detail.use_gpu()
    print(f"[head_detail] device {device}", flush=True)
    scene.cycles.samples = args.samples
    scene.cycles.use_denoising = True
    scene.render.resolution_x = args.size
    scene.render.resolution_y = args.size
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "None"
    target = Vector(TARGET)
    rig = studio(scene, target)
    cam_data = bpy.data.cameras.new("turntable")
    cam_data.lens = 85.0
    cam_data.sensor_fit = "VERTICAL"
    cam_data.sensor_height = 24.0
    cam_data.clip_start = 0.02
    cam = bpy.data.objects.new("turntable", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    distance = FRAME / (24.0 / 85.0)
    shots: list[str] = []

    def shoot(stem: str, look_at: Vector, angle: int, away: float) -> None:
        a = math.radians(angle)
        position = Vector((look_at.x - math.sin(a) * away, look_at.y + math.cos(a) * away, look_at.z))
        cam.location = position
        cam.rotation_euler = (look_at - position).to_track_quat("-Z", "Y").to_euler()
        rig.location = look_at
        rig.rotation_euler = (0.0, 0.0, a)
        for clay in (False, True):
            for obj, mats in parts.values():
                obj.data.materials[0] = mats[clay]
            path = out / f"{args.name}-{'clay' if clay else 'colour'}-{stem}.png"
            scene.render.filepath = str(path)
            bpy.ops.render.render(write_still=True)
            shots.append(path.name)
            print(f"[head_detail] {path.name}", flush=True)

    def wanted(stem: str) -> bool:
        return not args.views or stem in args.views

    for angle in range(0, 360, 45):
        if wanted(f"{angle:03d}"):
            shoot(f"{angle:03d}", target, angle, distance)
    for stem, (point, angle, away) in CLOSE.items():
        if wanted(stem):
            shoot(stem, Vector(point), angle, away)
    for obj, mats in parts.values():
        obj.data.materials[0] = mats[False]
    record = {"parts": list(parts), "device": device, "samples": args.samples, "size": args.size,
              "skin": {"roughness": SKIN_ROUGHNESS, "pore_cell_m": PORE_CELL, "pore_height_m": PORE_HEIGHT,
                       "subsurface": SUBSURFACE, "subsurface_radius": SUBSURFACE_RADIUS,
                       "subsurface_scale": SUBSURFACE_SCALE},
              "hair_roughness": HAIR_ROUGHNESS, "gold": GOLD, "camera": {"lens_mm": 85.0, "distance_m": round(distance, 3)},
              "colour": str(Path(args.colour).resolve()), "renders": shots}
    (out / f"{args.name}-detail.json").write_text(json.dumps(record, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
