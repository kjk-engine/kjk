"""Renders guide pictures of a head, with exact cameras, for painting or generating skin.

blender -b --factory-startup -P render_guides.py -- <shape.npz> <out folder> [size]
The npz holds `v` (points), `quads`, `part` (one number per quad: 0 skin, 1 eye, 2 teeth and tongue).
Writes `guide_<view>.png` and `cameras.json`.
"""
import json
import math
import os
import sys

import bpy
import mathutils
import numpy as np

args = sys.argv[sys.argv.index("--") + 1:]
data = np.load(args[0])
out = os.path.abspath(args[1])
size = int(args[2]) if len(args) > 2 else 2048
os.makedirs(out, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
p = bpy.context.preferences.addons["cycles"].preferences
p.compute_device_type = "OPTIX"
p.get_devices()
for d in p.devices:
    d.use = d.type == "OPTIX"
sc.cycles.device = "GPU"
sc.cycles.samples = 40
sc.cycles.use_denoising = True
sc.render.resolution_x = sc.render.resolution_y = size
sc.view_settings.view_transform = "Standard"
w = bpy.data.worlds.new("w")
sc.world = w
w.use_nodes = True
w.node_tree.nodes["Background"].inputs[0].default_value = (0.75, 0.75, 0.75, 1)
w.node_tree.nodes["Background"].inputs[1].default_value = 0.9


def material(name, colour, rough):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*colour, 1)
    b.inputs["Roughness"].default_value = rough
    return m


v = data["v"]
v = np.stack([v[:, 0], -v[:, 2], v[:, 1]], 1)
me = bpy.data.meshes.new("head")
me.from_pydata(v.tolist(), [], data["quads"].tolist())
for m in (material("skin", (0.62, 0.42, 0.33), 0.6), material("eye", (0.8, 0.8, 0.8), 0.2), material("mouth", (0.6, 0.3, 0.28), 0.4),
          material("iris", (0.10, 0.12, 0.10), 0.3)):
    me.materials.append(m)
me.polygons.foreach_set("material_index", data["part"].astype(np.int32))
me.polygons.foreach_set("use_smooth", np.ones(len(data["quads"]), bool))
ob = bpy.data.objects.new("head", me)
sc.collection.objects.link(ob)
s = ob.modifiers.new("s", "SUBSURF")
s.levels = s.render_levels = 2
l = bpy.data.lights.new("l", "AREA")
l.energy = 9
l.size = 1.2
lo = bpy.data.objects.new("l", l)
sc.collection.objects.link(lo)
top = v[:, 2].max()
target = mathutils.Vector((0, -0.012, top - 0.125))
cam = bpy.data.cameras.new("c")
cam.lens_unit = "FOV"
cam.angle = math.radians(17)
co = bpy.data.objects.new("c", cam)
sc.collection.objects.link(co)
sc.camera = co
views = {"front": (0, 0), "left45": (45, 0), "left90": (90, 0), "right45": (-45, 0), "right90": (-90, 0), "back": (180, 0), "below": (0, -38), "above": (0, 50)}
cameras = {}
for name, (yaw, pitch) in views.items():
    y, q = math.radians(yaw), math.radians(pitch)
    dist = 1.15
    co.location = target + dist * mathutils.Vector((math.sin(y) * math.cos(q), -math.cos(y) * math.cos(q), math.sin(q)))
    co.rotation_euler = (target - co.location).to_track_quat("-Z", "Y").to_euler()
    lo.location = co.location + mathutils.Vector((0, 0, 0.25))
    lo.rotation_euler = co.rotation_euler
    bpy.context.view_layer.update()
    cameras[name] = {"matrix": [list(r) for r in co.matrix_world.inverted()], "fov": cam.angle, "size": size}
    sc.render.filepath = f"{out}/guide_{name}.png"
    bpy.ops.render.render(write_still=True)
json.dump({"axes": "x left, y back, z up (metres)", "views": cameras}, open(f"{out}/cameras.json", "w"), indent=1)
