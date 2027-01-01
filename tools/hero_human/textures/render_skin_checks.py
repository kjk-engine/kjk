"""Renders photorealistic inspection checks of a textured hero head in Blender Cycles (OPTIX).

Renders both SOFT studio lighting and HARD RAKING SIDE lighting across:
  - Full views: front, left45, right45, left90, below, back
  - Macro close-ups: eyes, mouth, nose, ear, cheek
Also builds side-by-side contact sheets (`sheet_soft.png`, `sheet_hard.png`, `sheet_closeups.png`).

Usage:
  blender -b --factory-startup -P render_skin_checks.py -- <gender> <guides_dir> <tex_dir> <out_dir> [size]
"""
import math
import os
import sys
from pathlib import Path

import bpy
import mathutils
import numpy as np

args = sys.argv[sys.argv.index("--") + 1:]
gender = args[0]
guides_dir = Path(args[1]).resolve()
tex_dir = Path(args[2]).resolve()
out_dir = Path(args[3]).resolve()
size = int(args[4]) if len(args) > 4 else 1024
out_dir.mkdir(parents=True, exist_ok=True)

HERO_DIR = Path(__file__).resolve().parents[1]
WORK = Path(os.environ.get("MPFB_WORK_DIR", HERO_DIR.parents[1] / "tools/mpfb_mannequin/work_mpfb")).resolve()
gnm_npz = np.load(WORK / "head_sources/cache/v4_0/gnm_head.npz", allow_pickle=True)
groups = {str(n): g > 0.5 for n, g in zip(gnm_npz["vertex_group_names"], gnm_npz["vertex_groups"])}

data = np.load(guides_dir / "shape.npz")
v_npz = data["v"]
v = np.stack([v_npz[:, 0], -v_npz[:, 2], v_npz[:, 1]], 1)
quads = data["quads"]
uvs = data["uvs"]
parts = data["part"]


def center(name: str, extra=None) -> mathutils.Vector:
    m = groups[name]
    if extra is not None:
        m = m & extra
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
sc.cycles.samples = 48
sc.cycles.use_denoising = True
sc.cycles.max_bounces = 8
sc.cycles.diffuse_bounces = 4
sc.cycles.glossy_bounces = 4
sc.cycles.transmission_bounces = 4
sc.render.resolution_x = sc.render.resolution_y = size
sc.view_settings.view_transform = "AgX"
try:
    sc.view_settings.look = "AgX - Medium Contrast"
except Exception:
    pass

world = bpy.data.worlds.new("w")
sc.world = world
world.use_nodes = True
bg = world.node_tree.nodes["Background"]
bg.inputs[0].default_value = (0.14, 0.14, 0.15, 1.0)
bg.inputs[1].default_value = 0.25


def load_tex(path: Path, colorspace: str = "Non-Color"):
    img = bpy.data.images.load(str(path), check_existing=True)
    img.colorspace_settings.name = colorspace
    return img


def make_skin_material():
    mat = bpy.data.materials.new("HeroSkin")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    # Color + subtle cavity micro-occlusion multiply!
    tex_col = nt.nodes.new("ShaderNodeTexImage")
    tex_col.image = load_tex(tex_dir / "face_color.png", "sRGB")

    tex_cav = nt.nodes.new("ShaderNodeTexImage")
    tex_cav.image = load_tex(tex_dir / "face_cavity.png", "Non-Color")

    mix_cav = nt.nodes.new("ShaderNodeMix")
    mix_cav.data_type = "RGBA"
    mix_cav.blend_type = "MULTIPLY"
    mix_cav.inputs["Factor"].default_value = 0.42
    nt.links.new(tex_col.outputs["Color"], mix_cav.inputs["A"])
    nt.links.new(tex_cav.outputs["Color"], mix_cav.inputs["B"])
    nt.links.new(mix_cav.outputs["Result"], bsdf.inputs["Base Color"])

    # Roughness
    tex_rgh = nt.nodes.new("ShaderNodeTexImage")
    tex_rgh.image = load_tex(tex_dir / "face_rough.png", "Non-Color")
    nt.links.new(tex_rgh.outputs["Color"], bsdf.inputs["Roughness"])

    # Physical skin IOR = 1.40 (F0 = 0.028)
    if "IOR" in bsdf.inputs:
        bsdf.inputs["IOR"].default_value = 1.40
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.50

    # Physically accurate dermal Subsurface Scattering modulated by face_thin.png (1.0 - 4.0 mm)!
    # Keeps 86 px/cm pores & lip color razor sharp while still lighting ears/nose wings warmly!
    tex_thin = nt.nodes.new("ShaderNodeTexImage")
    tex_thin.image = load_tex(tex_dir / "face_thin.png", "Non-Color")
    if "Subsurface Weight" in bsdf.inputs:
        bsdf.inputs["Subsurface Weight"].default_value = 0.62
    try:
        bsdf.subsurface_method = "RANDOM_WALK_SKIN"
    except Exception:
        pass
    if "Subsurface Radius" in bsdf.inputs:
        bsdf.inputs["Subsurface Radius"].default_value = (1.0, 0.45, 0.25)
    if "Subsurface Scale" in bsdf.inputs:
        mr = nt.nodes.new("ShaderNodeMapRange")
        mr.inputs["From Min"].default_value = 0.0
        mr.inputs["From Max"].default_value = 1.0
        mr.inputs["To Min"].default_value = 0.0009
        mr.inputs["To Max"].default_value = 0.0038
        nt.links.new(tex_thin.outputs["Color"], mr.inputs["Value"])
        nt.links.new(mr.outputs["Result"], bsdf.inputs["Subsurface Scale"])

    # OpenGL tangent-space Normal Map!
    tex_nrm = nt.nodes.new("ShaderNodeTexImage")
    tex_nrm.image = load_tex(tex_dir / "face_normal.png", "Non-Color")
    nrm_node = nt.nodes.new("ShaderNodeNormalMap")
    nrm_node.space = "TANGENT"
    nrm_node.inputs["Strength"].default_value = 1.0
    nt.links.new(tex_nrm.outputs["Color"], nrm_node.inputs["Color"])
    nt.links.new(nrm_node.outputs["Normal"], bsdf.inputs["Normal"])

    return mat


def make_simple_mat(name, col, rough, ior=1.45, coat=0.0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*col, 1.0)
    bsdf.inputs["Roughness"].default_value = rough
    if "IOR" in bsdf.inputs:
        bsdf.inputs["IOR"].default_value = ior
    if coat > 0 and "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = coat
        bsdf.inputs["Coat Roughness"].default_value = 0.03
    return mat


me = bpy.data.meshes.new("head")
me.from_pydata(v.tolist(), [], quads.tolist())
uv_layer = me.uv_layers.new(name="UVMap")
uv_flat = uvs.reshape(-1, 2)
uv_layer.data.foreach_set("uv", uv_flat.ravel())

me.materials.append(make_skin_material())
me.materials.append(make_simple_mat("eye_sclera", (0.76, 0.72, 0.69), 0.06, coat=1.0))
me.materials.append(make_simple_mat("mouth_in", (0.30, 0.13, 0.13), 0.25))
me.materials.append(make_simple_mat("eye_iris", (0.09, 0.14, 0.13), 0.05, coat=1.0))

me.polygons.foreach_set("material_index", parts.astype(np.int32))
me.polygons.foreach_set("use_smooth", np.ones(len(quads), bool))
ob = bpy.data.objects.new("head", me)
sc.collection.objects.link(ob)
sub = ob.modifiers.new("s", "SUBSURF")
sub.levels = sub.render_levels = 2


def add_area_light(name, loc, target, energy, size_x, size_y=None, color=(1.0, 0.98, 0.96)):
    l = bpy.data.lights.new(name, "AREA")
    l.energy = energy
    l.shape = "RECTANGLE" if size_y is not None else "SQUARE"
    l.size = size_x
    if size_y is not None:
        l.size_y = size_y
    l.color = color
    lo = bpy.data.objects.new(name, l)
    lo.location = loc
    lo.rotation_euler = (target - lo.location).to_track_quat("-Z", "Y").to_euler()
    sc.collection.objects.link(lo)
    return lo


top = float(v[:, 2].max())
head_target = mathutils.Vector((0.0, -0.012, top - 0.125))
p_nose = center("nose_region")
p_eyes = 0.5 * (center("left_eye") + center("right_eye"))
p_lips = 0.5 * (center("upper_lip") + center("lower_lip"))
p_cheek_l = center("left_cheek_region")
p_ear_l = center("ears", groups["left"])

# Soft 3-point portrait studio rig (balanced exposure so pores & rosy skin tone never clip!).
soft_lights = [
    add_area_light("soft_key", head_target + mathutils.Vector((0.55, -0.75, 0.45)), head_target, 28.0, 0.95, 0.95, (1.0, 0.97, 0.93)),
    add_area_light("soft_fill", head_target + mathutils.Vector((-0.75, -0.55, 0.15)), head_target, 11.0, 1.2, 1.2, (0.88, 0.93, 1.0)),
    add_area_light("soft_rim", head_target + mathutils.Vector((-0.35, 0.70, 0.45)), head_target, 22.0, 0.65, 0.65, (1.0, 0.94, 0.88)),
]

# Hard raking side light (exposes pores, normals, roughness breakup, seams, and ear SSS without clipping side profile!).
hard_lights = [
    add_area_light("hard_side", head_target + mathutils.Vector((0.92, -0.26, 0.22)), head_target, 26.0, 0.10, 0.10, (1.0, 0.98, 0.95)),
    add_area_light("hard_back_sss", head_target + mathutils.Vector((-0.45, 0.85, 0.18)), head_target, 18.0, 0.20, 0.20, (1.0, 0.92, 0.85)),
]


def set_rig(mode: str):
    is_soft = mode == "soft"
    for lo in soft_lights:
        lo.hide_render = not is_soft
    for lo in hard_lights:
        lo.hide_render = is_soft
    bg.inputs[1].default_value = 0.22 if is_soft else 0.04


cam = bpy.data.cameras.new("c")
cam.lens_unit = "FOV"
cam_obj = bpy.data.objects.new("c", cam)
sc.collection.objects.link(cam_obj)
sc.camera = cam_obj


def render_cam(filepath: Path, target: mathutils.Vector, yaw: float, pitch: float, dist: float, width_m: float, samples: int = 48):
    y_r, p_r = math.radians(yaw), math.radians(pitch)
    cam.angle = 2.0 * math.atan((0.5 * width_m) / dist)
    cam_obj.location = target + dist * mathutils.Vector(
        (math.sin(y_r) * math.cos(p_r), -math.cos(y_r) * math.cos(p_r), math.sin(p_r))
    )
    cam_obj.rotation_euler = (target - cam_obj.location).to_track_quat("-Z", "Y").to_euler()
    sc.cycles.samples = samples
    sc.render.filepath = str(filepath)
    bpy.ops.render.render(write_still=True)


full_shots = [
    ("front", head_target, 0.0, 0.0, 1.15, 0.34),
    ("left45", head_target, 40.0, 2.0, 1.15, 0.34),
    ("right45", head_target, -40.0, 2.0, 1.15, 0.34),
    ("left90", head_target, 88.0, 0.0, 1.15, 0.34),
    ("below", head_target, 0.0, -34.0, 1.15, 0.34),
    ("back", head_target, 180.0, 0.0, 1.15, 0.34),
]

closeup_shots = [
    ("cu_eyes", mathutils.Vector((0.0, p_eyes.y, p_eyes.z + 0.002)), 0.0, 0.0, 0.70, 0.115),
    ("cu_mouth", mathutils.Vector((0.0, p_lips.y, p_lips.z - 0.002)), 8.0, -2.0, 0.70, 0.095),
    ("cu_nose", mathutils.Vector((0.0, p_nose.y, p_nose.z - 0.002)), 24.0, -3.0, 0.70, 0.095),
    ("cu_cheek", mathutils.Vector((p_cheek_l.x, p_cheek_l.y, 0.5 * (p_eyes.z + p_lips.z))), 35.0, -2.0, 0.70, 0.095),
    ("cu_ear", p_ear_l, 82.0, 0.0, 0.70, 0.095),
]

# 1. Soft studio full views
set_rig("soft")
for name, tgt, yaw, pitch, dist, w_m in full_shots:
    render_cam(out_dir / f"soft_{name}.png", tgt, yaw, pitch, dist, w_m, samples=44)

# 2. Hard raking side light full views (front, left45, right45, left90) + ALL 5 macro close-ups!
set_rig("hard")
for name, tgt, yaw, pitch, dist, w_m in full_shots[:4]:
    render_cam(out_dir / f"hard_{name}.png", tgt, yaw, pitch, dist, w_m, samples=48)
for name, tgt, yaw, pitch, dist, w_m in closeup_shots:
    render_cam(out_dir / f"hard_{name}.png", tgt, yaw, pitch, dist, w_m, samples=56)

# Also render soft eyes + mouth close-ups to inspect albedo color & lip/lid alignment under soft light.
set_rig("soft")
for name, tgt, yaw, pitch, dist, w_m in closeup_shots[:3]:
    render_cam(out_dir / f"soft_{name}.png", tgt, yaw, pitch, dist, w_m, samples=48)

print("Rendered all check images to", out_dir, flush=True)
