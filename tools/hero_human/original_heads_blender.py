"""Draws an original head from several sides. `original_heads.py` runs it inside Blender."""
import json
import sys
from pathlib import Path

import bpy
import mathutils
import numpy as np

job = json.loads(Path(sys.argv[sys.argv.index("--") + 1]).read_text(encoding="utf8"))
folder = Path(job["folder"])
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
bpy.ops.import_scene.gltf(filepath=job["glb"])
keep = {}
for o in list(scene.objects):
    if o.type != "MESH":
        continue
    if o.name.split(".")[0] in job["parts"]:
        keep[o.name] = o
    else:
        bpy.data.objects.remove(o)
images = {p.stem.lower(): p for p in folder.glob("*.png")}
for name, o in keep.items():
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    t = m.node_tree
    b = t.nodes["Principled BSDF"]
    b.inputs["Roughness"].default_value = 0.8
    b.inputs["Specular IOR Level"].default_value = 0.15
    path = images.get(job["parts"][name.split(".")[0]].lower())
    if path:
        i = t.nodes.new("ShaderNodeTexImage")
        i.image = bpy.data.images.load(str(path))
        t.links.new(i.outputs["Color"], b.inputs["Base Color"])
        if name.split(".")[0].startswith("hair"):
            t.links.new(i.outputs["Alpha"], b.inputs["Alpha"])
    o.data.materials.clear()
    o.data.materials.append(m)
    for p in o.data.polygons:
        p.use_smooth = True
for a in bpy.data.actions:
    bpy.data.actions.remove(a)
bpy.context.view_layer.update()
eyes = [o for n, o in keep.items() if n.startswith(("eyel", "eyer")) and "lid" not in n]
box = [o.matrix_world @ mathutils.Vector(v) for o in (eyes or keep.values()) for v in o.bound_box]
centre = sum(box, mathutils.Vector()) / len(box)
centre.z -= 0.025
scene.render.engine = "BLENDER_EEVEE"
scene.render.resolution_x = scene.render.resolution_y = job["size"]
scene.view_settings.view_transform = "Standard"
world = bpy.data.worlds.new("w")
scene.world = world
world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0.62, 0.62, 0.64, 1)
world.node_tree.nodes["Background"].inputs[1].default_value = 0.75
light = bpy.data.objects.new("l", bpy.data.lights.new("l", "SUN"))
light.data.energy, light.data.angle = 1.6, 0.6
scene.collection.objects.link(light)
cam = bpy.data.objects.new("c", bpy.data.cameras.new("c"))
scene.collection.objects.link(cam)
scene.camera = cam
cam.data.sensor_width = 36
cam.data.lens = job["focal"] / job["size"] * 36
turns, moves = [], []
# Blender's axes to the head model's axes: x to the character's left, y up, z forward.
to_head = np.array([[-1.0, 0, 0], [0, 0, 1], [0, 1, 0]])
for (yaw, pitch), out in zip(job["views"], job["out"]):
    y, p = np.radians(yaw), np.radians(pitch)
    d = mathutils.Vector((-np.sin(y) * np.cos(p), np.cos(y) * np.cos(p), np.sin(p)))
    cam.location = centre + d * job["far"]
    cam.rotation_euler = (centre - cam.location).to_track_quat("-Z", "Y").to_euler()
    light.rotation_euler = (centre - (cam.location + mathutils.Vector((0, 0, 0.7)))).to_track_quat("-Z", "Y").to_euler()
    bpy.context.view_layer.update()
    scene.render.filepath = out
    bpy.ops.render.render(write_still=True)
    m = np.array(cam.matrix_world)
    # From the head model's axes to picture axes: x right, y down, z into the picture.
    r = np.diag([1.0, -1, -1]) @ m[:3, :3].T
    turns.append(r @ to_head.T)
    moves.append(-r @ m[:3, 3])
np.savez(folder / "cameras.npz", turns=np.array(turns), moves=np.array(moves), focal=job["focal"], centre=to_head @ np.array(centre))
