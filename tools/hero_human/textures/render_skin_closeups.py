"""Renders tight close-up guide pictures with exact cameras for high-resolution skin generation.

Usage:
  blender -b --factory-startup -P render_skin_closeups.py -- <shape.npz> <out folder> [size]

Writes `guide_<view>.png` and `cameras.json` in the exact same coordinate convention as
`render_guides.py` (Blender axes: x left, y back, z up, metres; matrix is world-to-camera;
camera looks along its own -Z).
"""
import json
import math
import os
import sys
from pathlib import Path

import bpy
import mathutils
import numpy as np

args = sys.argv[sys.argv.index("--") + 1:]
shape_path = Path(args[0]).resolve()
out = os.path.abspath(args[1])
size = int(args[2]) if len(args) > 2 else 1536
os.makedirs(out, exist_ok=True)

# Load GNM vertex group masks so framing adapts automatically to any character shape.
REPO_HERO = Path(__file__).resolve().parents[1]
WORK = Path(os.environ.get("MPFB_WORK_DIR", REPO_HERO.parents[1] / "tools/mpfb_mannequin/work_mpfb")).resolve()
gnm_npz = np.load(WORK / "head_sources/cache/v4_0/gnm_head.npz", allow_pickle=True)
groups = {str(n): g > 0.5 for n, g in zip(gnm_npz["vertex_group_names"], gnm_npz["vertex_groups"])}

data = np.load(shape_path)
v_npz = data["v"]
# Convert npz (x left, y up, z fwd) to Blender (x left, y back, z up).
v = np.stack([v_npz[:, 0], -v_npz[:, 2], v_npz[:, 1]], 1)


def center(name: str, extra_mask=None) -> mathutils.Vector:
    m = groups[name]
    if extra_mask is not None:
        m = m & extra_mask
    return mathutils.Vector(v[m].mean(axis=0).tolist())


bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for dev in prefs.devices:
    dev.use = dev.type == "OPTIX"
sc.cycles.device = "GPU"
sc.cycles.samples = 32
sc.cycles.use_denoising = True
sc.render.resolution_x = sc.render.resolution_y = size
sc.view_settings.view_transform = "Standard"

world = bpy.data.worlds.new("w")
sc.world = world
world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0.75, 0.75, 0.75, 1)
world.node_tree.nodes["Background"].inputs[1].default_value = 0.9


def make_material(name, colour, rough):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*colour, 1)
    bsdf.inputs["Roughness"].default_value = rough
    return mat


me = bpy.data.meshes.new("head")
me.from_pydata(v.tolist(), [], data["quads"].tolist())
for mat in (
    make_material("skin", (0.62, 0.42, 0.33), 0.6),
    make_material("eye", (0.8, 0.8, 0.8), 0.2),
    make_material("mouth", (0.6, 0.3, 0.28), 0.4),
    make_material("iris", (0.10, 0.12, 0.10), 0.3),
):
    me.materials.append(mat)
me.polygons.foreach_set("material_index", data["part"].astype(np.int32))
me.polygons.foreach_set("use_smooth", np.ones(len(data["quads"]), bool))
ob = bpy.data.objects.new("head", me)
sc.collection.objects.link(ob)
sub = ob.modifiers.new("s", "SUBSURF")
sub.levels = sub.render_levels = 2

light = bpy.data.lights.new("l", "AREA")
light.energy = 9
light.size = 1.2
light_obj = bpy.data.objects.new("l", light)
sc.collection.objects.link(light_obj)

cam = bpy.data.cameras.new("c")
cam.lens_unit = "FOV"
cam_obj = bpy.data.objects.new("c", cam)
sc.collection.objects.link(cam_obj)
sc.camera = cam_obj

p_nose = center("nose_region")
p_eyes = 0.5 * (center("left_eye") + center("right_eye"))
p_lips = 0.5 * (center("upper_lip") + center("lower_lip"))
p_chin = center("chin_region")
p_forehead = center("forehead_region")
p_cheek_l = center("left_cheek_region")
p_cheek_r = center("right_cheek_region")
p_ear_l = center("ears", groups["left"])
p_ear_r = center("ears", groups["right"])

# Each entry: (target_vec, yaw_deg, pitch_deg, dist_m, frame_width_m)
views = {
    "closeup_face": (mathutils.Vector((0.0, p_nose.y + 0.02, 0.5 * (p_eyes.z + p_lips.z) + 0.005)), 0.0, 0.0, 0.90, 0.175),
    "closeup_cheek_l": (mathutils.Vector((p_cheek_l.x + 0.004, p_cheek_l.y + 0.005, 0.5 * (p_eyes.z + p_lips.z) - 0.005)), 32.0, -2.0, 0.80, 0.110),
    "closeup_cheek_r": (mathutils.Vector((p_cheek_r.x - 0.004, p_cheek_r.y + 0.005, 0.5 * (p_eyes.z + p_lips.z) - 0.005)), -32.0, -2.0, 0.80, 0.110),
    "closeup_nose": (mathutils.Vector((0.0, p_nose.y, p_nose.z - 0.003)), 0.0, -4.0, 0.80, 0.095),
    "closeup_lips": (mathutils.Vector((0.0, p_lips.y, 0.7 * p_lips.z + 0.3 * p_chin.z + 0.004)), 0.0, 0.0, 0.80, 0.100),
    "closeup_eyes": (mathutils.Vector((0.0, p_eyes.y - 0.005, p_eyes.z + 0.004)), 0.0, 0.0, 0.85, 0.130),
    "closeup_forehead": (mathutils.Vector((0.0, p_forehead.y, p_forehead.z - 0.002)), 0.0, 12.0, 0.85, 0.155),
    "closeup_ear_l": (mathutils.Vector((p_ear_l.x, p_ear_l.y, p_ear_l.z)), 88.0, 0.0, 0.80, 0.100),
    "closeup_ear_r": (mathutils.Vector((p_ear_r.x, p_ear_r.y, p_ear_r.z)), -88.0, 0.0, 0.80, 0.100),
}

cameras = {}
for name, (target, yaw, pitch, dist, width_m) in views.items():
    y_rad, p_rad = math.radians(yaw), math.radians(pitch)
    cam.angle = 2.0 * math.atan((0.5 * width_m) / dist)
    cam_obj.location = target + dist * mathutils.Vector(
        (math.sin(y_rad) * math.cos(p_rad), -math.cos(y_rad) * math.cos(p_rad), math.sin(p_rad))
    )
    cam_obj.rotation_euler = (target - cam_obj.location).to_track_quat("-Z", "Y").to_euler()
    light_obj.location = cam_obj.location + mathutils.Vector((0.0, 0.0, 0.25))
    light_obj.rotation_euler = cam_obj.rotation_euler
    bpy.context.view_layer.update()
    cameras[name] = {
        "matrix": [list(row) for row in cam_obj.matrix_world.inverted()],
        "fov": float(cam.angle),
        "size": size,
        "frame_width_m": width_m,
    }
    sc.render.filepath = os.path.join(out, f"guide_{name}.png")
    bpy.ops.render.render(write_still=True)

with open(os.path.join(out, "cameras.json"), "w", encoding="utf-8") as f:
    json.dump({"axes": "x left, y back, z up (metres)", "views": cameras}, f, indent=1)
print("Rendered", len(cameras), "close-up guides to", out, flush=True)
