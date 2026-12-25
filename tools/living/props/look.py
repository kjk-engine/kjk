"""Pictures of the finished props, from the files that the game reads and the
sheets that `build.py --pictures` wrote.

    Blender -b --factory-startup -P look.py -- SHARED PICTURES OUT [--only a,b]
        [--views 25,205] [--size 560] [--far] [--clay]

Each model gets one picture for each view, `OUT/<name>_<view>.png`."""
import argparse
import json
import math
import os
import struct
import sys

import bpy
import numpy as np
from mathutils import Vector


def read(path):
    data = open(path, "rb").read()
    size = struct.unpack("<I", data[12:16])[0]
    doc, binary = json.loads(data[20:20 + size]), data[28 + size:]

    def rows(index):
        entry = doc["accessors"][index]
        view = doc["bufferViews"][entry["bufferView"]]
        kind = {5126: "<f4", 5125: "<u4"}[entry["componentType"]]
        return np.frombuffer(binary, kind, view["byteLength"] // 4, view["byteOffset"]).reshape(entry["count"], -1)

    for mesh in doc["meshes"]:
        first = mesh["primitives"][0]
        yield mesh["name"], mesh["extras"], doc["materials"][first["material"]]["name"], {k: rows(v) for k, v in first["attributes"].items()}, rows(first["indices"]).reshape(-1, 3)


def material(sheet, folder, clay):
    made = bpy.data.materials.get(sheet)
    if made:
        return made
    made = bpy.data.materials.new(sheet)
    made.use_nodes = True
    made.use_backface_culling = True
    tree = made.node_tree
    shader = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")

    def picture(suffix, colour):
        path = os.path.join(folder, sheet + suffix + ".png")
        if clay or not os.path.exists(path):
            return None
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = bpy.data.images.load(path)
        node.image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
        return node.outputs[0]

    base, numbers, normal, glow = picture("", True), picture("_rm", False), picture("_n", False), picture("_e", True)
    if base:
        split = tree.nodes.new("ShaderNodeSeparateColor")
        tree.links.new(numbers, split.inputs[0])
        tree.links.new(split.outputs[0], shader.inputs["Roughness"])
        tree.links.new(split.outputs[1], shader.inputs["Metallic"])
        bump = tree.nodes.new("ShaderNodeNormalMap")
        tree.links.new(normal, bump.inputs["Color"])
        tree.links.new(bump.outputs[0], shader.inputs["Normal"])
        tree.links.new(base, shader.inputs["Base Color"])
    if glow:
        tree.links.new(glow, shader.inputs["Emission Color"])
        shader.inputs["Emission Strength"].default_value = 6
    return made


def lamp(place, size, power, colour, target):
    light = bpy.data.lights.new("lamp", "AREA")
    light.size, light.energy, light.color = size, power, colour
    o = bpy.data.objects.new("lamp", light)
    o.location = place
    o.rotation_euler = (Vector(target) - Vector(place)).to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.collection.objects.link(o)
    return o


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("shared")
    ask.add_argument("pictures")
    ask.add_argument("out")
    ask.add_argument("--only", default="")
    ask.add_argument("--views", default="25,205")
    ask.add_argument("--size", type=int, default=560)
    ask.add_argument("--rise", type=float, default=18)
    ask.add_argument("--near", type=float, default=1.0)
    ask.add_argument("--at", default="")
    ask.add_argument("--far", action="store_true")
    ask.add_argument("--clay", action="store_true")
    said = ask.parse_args(sys.argv[sys.argv.index("--") + 1:])
    os.makedirs(said.out, exist_ok=True)
    names = [n for n in said.only.split(",") if n] or sorted(f[:-4] for f in os.listdir(said.shared) if f.endswith(".glb"))
    for name in names:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        scene = bpy.context.scene
        scene.render.engine = "CYCLES"
        settings = bpy.context.preferences.addons["cycles"].preferences
        settings.compute_device_type = "METAL"
        settings.get_devices()
        scene.cycles.device, scene.cycles.samples, scene.cycles.use_denoising = "GPU", 48, True
        scene.render.resolution_x = scene.render.resolution_y = said.size
        scene.view_settings.view_transform = "AgX"
        scene.world = bpy.data.worlds.new("night")
        scene.world.use_nodes = True
        scene.world.node_tree.nodes["Background"].inputs[0].default_value = (0.05, 0.06, 0.075, 1)
        every = []
        for mesh_name, extras, sheet, corners, triangles in read(os.path.join(said.shared, name + ".glb")):
            if bool(extras.get("kjk_lod")) != said.far and (said.far is False or name + "-far" == mesh_name):
                continue
            if said.far and not extras.get("kjk_lod"):
                continue
            mesh = bpy.data.meshes.new(mesh_name)
            mesh.from_pydata(corners["POSITION"].tolist(), [], triangles.tolist())
            layer = mesh.uv_layers.new(name="UVMap")
            layer.data.foreach_set("uv", corners["TEXCOORD_0"][triangles.reshape(-1)].ravel())
            mesh.shade_smooth()
            mesh.normals_split_custom_set_from_vertices(corners["NORMAL"].tolist())
            mesh.materials.append(material(sheet.split("|")[0], said.pictures, said.clay))
            scene.collection.objects.link(bpy.data.objects.new(mesh_name, mesh))
            every.append(corners["POSITION"])
        points = np.concatenate(every)
        low, high = points.min(0), points.max(0)
        middle = Vector([float(v) for v in said.at.split(",")] if said.at else ((low + high) / 2).tolist())
        reach = float(np.linalg.norm(high - low)) / 2 / said.near
        if low[2] > -0.05:
            floor = bpy.data.meshes.new("floor")
            floor.from_pydata([(-20, -20, 0), (20, -20, 0), (20, 20, 0), (-20, 20, 0)], [], [(0, 1, 2, 3)])
            ground = bpy.data.materials.new("ground")
            ground.use_nodes = True
            shader = next(n for n in ground.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
            shader.inputs["Base Color"].default_value, shader.inputs["Roughness"].default_value = (0.05, 0.05, 0.05, 1), 0.35
            floor.materials.append(ground)
            scene.collection.objects.link(bpy.data.objects.new("floor", floor))
        camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
        camera.data.lens, camera.data.clip_start = 60, reach / 50
        scene.collection.objects.link(camera)
        scene.camera = camera
        for view in said.views.split(","):
            a, rise = math.radians(float(view)), math.radians(said.rise)
            way = Vector((-math.sin(a) * math.cos(rise), -math.cos(a) * math.cos(rise), math.sin(rise)))
            camera.location = middle + way * reach * 3.55
            camera.rotation_euler = (-way).to_track_quat("-Z", "Y").to_euler()
            side = Vector((-way.y, way.x, 0)).normalized()
            power = reach ** 2 * 160
            lamps = [lamp(middle + way * reach * 1.6 + side * reach * 2.2 + Vector((0, 0, reach * 2.0)), reach * 0.9, power, (1.0, 0.93, 0.82), middle),
                     lamp(middle - way * reach * 2.0 - side * reach * 1.8 + Vector((0, 0, reach * 1.6)), reach * 1.4, power * 0.7, (0.65, 0.8, 1.0), middle)]
            scene.render.filepath = os.path.join(said.out, f"{name}_{view}.png")
            bpy.ops.render.render(write_still=True)
            for o in lamps:
                bpy.data.objects.remove(o)


main()
