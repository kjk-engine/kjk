"""Fast copy of render_guides.py in tools/hero_human/textures/skins/.

Identical cameras, geometry, materials, and lighting, but supports lower sample count (default 16)
and 1024x1024 default resolution (matching align_and_project.py ALIGN_RES=1024) for 10x faster guide renders.

Usage:
  blender -b --factory-startup -P render_guides_fast.py -- <shape.npz> <out folder> [size] [samples] [comma_views]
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
size = int(args[2]) if len(args) > 2 else 1024
samples = int(args[3]) if len(args) > 3 else 16
only_views = set(args[4].split(",")) if len(args) > 4 and args[4] else None

os.makedirs(out, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = samples
sc.cycles.max_bounces = 2
sc.cycles.diffuse_bounces = 1
sc.cycles.glossy_bounces = 1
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
for m in (
    material("skin", (0.62, 0.42, 0.33), 0.6),
    material("eye", (0.8, 0.8, 0.8), 0.2),
    material("mouth", (0.6, 0.3, 0.28), 0.4),
    material("iris", (0.10, 0.12, 0.10), 0.3),
):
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
views = {
    "front": (0, 0),
    "left45": (45, 0),
    "left90": (90, 0),
    "right45": (-45, 0),
    "right90": (-90, 0),
    "back": (180, 0),
    "below": (0, -38),
    "above": (0, 50),
}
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
    if only_views is None or name in only_views:
        sc.render.filepath = f"{out}/guide_{name}.png"
        bpy.ops.render.render(write_still=True)
with open(f"{out}/cameras.json", "w", encoding="utf-8") as f:
    json.dump({"axes": "x left, y back, z up (metres)", "views": cameras}, f, indent=1)
