"""
render_mocap_vs_carth_87_reel.py — Renders ALL 87 polished male animations side-by-side:
  LEFT  (640x540): Mocap Character (passive_marker_man.fbx, Polished v1)
  RIGHT (640x540): Vanilla Carth Onasi (p_carthbb + p_carthh driven by KOTOR s_female02.glb,
                   with real KOTOR lightsaber/blaster/baton props on g1..g6!)

100% frame-synchronized, identical camera angle/lens/distance, fixed Z=0.0 checkerboard floor,
plain-English descriptions in the HUD banner, and automatic 2-pass <= 20 MB Discord encode.
"""

import argparse
import json
import math
import shutil
import struct
import subprocess
import sys
import tomllib
from pathlib import Path

import bpy
import mathutils

_THIS_DIR = str(Path(__file__).resolve().parent)
if _THIS_DIR not in sys.path:
    sys.path.insert(0, _THIS_DIR)
import arm_ik_solver as iks

LIB_MALE = Path(r"C:\RGBMoCap\library\male")
POL_ROOT = LIB_MALE / "pmm_polished_v6"
QA_87 = POL_ROOT / "qa_report_87.json"

CARTH_KIT = Path(r"C:\RGBMoCap\kotor_carth_test\carth_jacket_kit")
CARTH_ASSETS = Path(r"C:\RGBMoCap\kotor_carth_test\carth_assets")
SMOCAP_GLB = Path(r"C:\RGBMoCap\kotor_carth_test\build_smocap\s_female02.glb")

WORK_DIR = Path(r"C:\RGBMoCap\kotor_carth_test\_reel87_v6_work")
OUT_MASTER = LIB_MALE / "male_all_87_mocap_vs_carth_v6_master.mp4"
OUT_DISCORD = LIB_MALE / "male_all_87_mocap_vs_carth_v6_discord.mp4"
OUT_MOD_MASTER = LIB_MALE / "male_v6_fixes_mocap_vs_carth_master.mp4"
OUT_MOD_DISCORD = LIB_MALE / "male_v6_fixes_mocap_vs_carth_discord.mp4"

# Focused turn + g4w1 fix verification sets
TURNS_FIX_CLIPS = {"hturnl_90", "hturnl_180", "hturnr_90", "hturnr_180"}
G4W1_FIX_CLIPS = {"g4w1"}

# The final clip refined in v6.1!
V6_FIX_CLIPS = {"g5w1_cross"}

V5_FIX_CLIPS = V6_FIX_CLIPS | {
    "walkinj", "runinj", "pauseinj",
    "pointdown", "choke", "meditatestand",
}

V4_FIX_CLIPS = V5_FIX_CLIPS | {
    "kdtlksad", "horror", "meditate",
    "animloop02", "animloop03",
    "g2w1", "g4w1", "g6w1",
}

V3_FIX_CLIPS = V4_FIX_CLIPS | {
    "pointloop", "kdtlkangry", "point", "uppoint", "salute",
    "animloop01", "animloop01_front", "b11a3", "g5w1",
}

# All 43 clips upgraded across v2 + v3 + v4
MODIFIED_CLIPS = V3_FIX_CLIPS | {
    "strafe_left", "strafe_left_run", "vertical_jump", "forward_jump",
    "pause3", "persuade", "shrug", "offhood", "onhood", "victory",
    "inject", "weld", "forcecrush", "g1w1", "g2r1", "g5r1", "g6r1", "g8r1",
}

# Holster-to-hand draw choreography: (holster_side, cross_grip_fwd, lift_f, grab_f, ign_f)
# When lift_f < grab_f, weapon smoothly Force-flies & rotates 180 deg upright from belt clip into the hand!
DRAW_HOLSTER_SPEC = {
    "g1w1":       {"R": ("L", False, 0.21, 0.21, None)},
    "g2w1":       {"R": ("L", False, 0.12, 0.27, 0.35)},  # Force-pull from left belt-to-thigh clip -> smooth upright catch -> ignite!
    "g4w1":       {"R": ("L", False, 0.04, 0.17, 0.40), "L": ("R", False, 0.04, 0.17, 0.46)},  # Raw mocap cross-draw: open-palm Force-pull (0.04..0.17) -> clutch -> ignite mid-spin!
    "g5w1":       {"R": ("R", False, 0.22, 0.22, None)},
    "g5w1_cross": {"R": ("L", True,  0.51, 0.51, None)},
    "g6w1":       {"R": ("R", False, 0.06, 0.06, None), "L": ("L", False, 0.06, 0.06, None)},
}

CARTH_OFFSET_X = 24.0  # Keep Carth and its floor completely isolated from Mocap frustum

CATALOG = [
    # --- LOCOMOTION (11) ---
    ("walk",             "Locomotion", 2, "Forward Walk Cycle"),
    ("run",              "Locomotion", 2, "Forward Run Cycle"),
    ("walk_backward",    "Locomotion", 2, "Backward Walk Cycle"),
    ("run_backward",     "Locomotion", 2, "Backward Run Cycle"),
    ("strafe_left",      "Locomotion", 2, "Strafe Walk Left"),
    ("strafe_left_run",  "Locomotion", 2, "Strafe Run Left"),
    ("strafe_right",     "Locomotion", 2, "Strafe Walk Right"),
    ("strafe_right_run", "Locomotion", 2, "Strafe Run Right"),
    ("walkinj",          "Locomotion", 2, "Injured Limping Walk"),
    ("runinj",           "Locomotion", 2, "Injured Urgent Run"),
    ("walkstlh",         "Locomotion", 2, "Stealth Crouched Walk"),
    # --- TURNS & JUMPS (6) ---
    ("hturnl_90",        "Turns & Jumps", 1, "Turn In Place Left 90 deg"),
    ("hturnl_180",       "Turns & Jumps", 1, "Turn In Place Left 180 deg"),
    ("hturnr_90",        "Turns & Jumps", 1, "Turn In Place Right 90 deg"),
    ("hturnr_180",       "Turns & Jumps", 1, "Turn In Place Right 180 deg"),
    ("vertical_jump",    "Turns & Jumps", 1, "Vertical Jump & Land"),
    ("forward_jump",     "Turns & Jumps", 1, "Forward Running Leap"),
    # --- BASE IDLES (8) ---
    ("pause1",           "Base Idles", 1, "Neutral Standing Idle"),
    ("pause2",           "Base Idles", 1, "Alternate Casual Idle"),
    ("pause3",           "Base Idles", 1, "Arms-Crossed Relaxed Idle"),
    ("pausebrd",         "Base Idles", 1, "Bored Weight-Shift Idle"),
    ("pauseinj",         "Base Idles", 1, "Injured Standing Idle"),
    ("pausepsn",         "Base Idles", 1, "Poisoned / Dazed Swaying Idle"),
    ("pausestlh",        "Base Idles", 1, "Stealth Crouched Ready Idle"),
    ("standstill",       "Base Idles", 1, "Standing At Attention"),
    # --- DIALOGUE LOOPS (10) ---
    ("tlknorm",          "Dialogue Loops", 1, "Normal Conversational Talking"),
    ("listen",           "Dialogue Loops", 1, "Attentive Listening Idle"),
    ("tlkplead",         "Dialogue Loops", 1, "Pleading / Bargaining Talk"),
    ("tlkforce",         "Dialogue Loops", 1, "Forceful / Commanding Talk"),
    ("tlksad",           "Dialogue Loops", 1, "Sad / Solemn Talking"),
    ("talkinj",          "Dialogue Loops", 1, "Injured Talking Loop"),
    ("listeninj",        "Dialogue Loops", 1, "Injured Listening Loop"),
    ("pointloop",        "Dialogue Loops", 1, "Sustained Pointing Loop"),
    ("kdtlkangry",       "Dialogue Loops", 1, "Kneeling Angry / Defiant Talk"),
    ("kdtlksad",         "Dialogue Loops", 1, "Kneeling Sad / Defeated Talk"),
    # --- GESTURES, EMOTES & STATUS (24) ---
    ("persuade",         "Gestures & Emotes", 1, "Jedi Mind-Trick Hand Wave"),
    ("nodyes",           "Gestures & Emotes", 1, "Head Nod Yes"),
    ("nodno",            "Gestures & Emotes", 1, "Head Shake No"),
    ("shrug",            "Gestures & Emotes", 1, "Shoulder Shrug"),
    ("rolleyes",         "Gestures & Emotes", 1, "Exasperated Eye-Roll Reaction"),
    ("touchheart",       "Gestures & Emotes", 1, "Hand Over Heart Gesture"),
    ("point",            "Gestures & Emotes", 1, "Point Forward Gesture"),
    ("pointdown",        "Gestures & Emotes", 1, "Point Downward Gesture"),
    ("uppoint",          "Gestures & Emotes", 1, "Raise Arm & Point Up"),
    ("scanning",         "Gestures & Emotes", 1, "Look Around / Scan Area"),
    ("offhood",          "Gestures & Emotes", 1, "Pull Hood Off Head"),
    ("onhood",           "Gestures & Emotes", 1, "Pull Hood Up Over Head"),
    ("greeting",         "Gestures & Emotes", 1, "Friendly Greeting Wave"),
    ("bow",              "Gestures & Emotes", 1, "Respectful Jedi Bow"),
    ("salute",           "Gestures & Emotes", 1, "Military Salute"),
    ("taunt",            "Gestures & Emotes", 1, "Combat Taunt / Beckon"),
    ("victory",          "Gestures & Emotes", 1, "Victory Celebration"),
    ("flirt",            "Gestures & Emotes", 1, "Flirtatious Posture Loop"),
    ("horror",           "Gestures & Emotes", 1, "Fear / Cowering Recoil"),
    ("choke",            "Gestures & Emotes", 1, "Force Choke Clutching Throat"),
    ("paralyzed",        "Gestures & Emotes", 1, "Paralyzed / Stasis Freeze"),
    ("spasm",            "Gestures & Emotes", 1, "Force Lightning Shock Twitch"),
    ("cuthand",          "Gestures & Emotes", 1, "Cutscene Hand-Severing Slash"),
    ("lhandchop",        "Gestures & Emotes", 1, "Left Hand Chopped Off Reaction"),
    # --- INTERACTIONS, MEDITATION & SEATED (13) ---
    ("usecomp",          "World & Seated", 1, "Use Console / Computer (One-Shot)"),
    ("usecomplp",        "World & Seated", 1, "Typing At Console (Loop)"),
    ("unlockdr",         "World & Seated", 1, "Security Panel / Unlock Door"),
    ("open",             "World & Seated", 1, "Reach Forward & Open Panel"),
    ("getfromtbl",       "World & Seated", 1, "Pick Up Item From Table"),
    ("inject",           "World & Seated", 1, "Inject Medpac / Stim Into Thigh"),
    ("weld",             "World & Seated", 1, "Repair / Welding Tool Loop"),
    ("meditatestand",    "World & Seated", 1, "Standing Meditation Loop"),
    ("meditate",         "World & Seated", 1, "Cross-Legged Floor Meditation"),
    ("animloop01",       "World & Seated", 1, "Seated Neutral Chair Idle"),
    ("animloop01_front", "World & Seated", 1, "Seated Chair Idle (Front View)"),
    ("animloop02",       "World & Seated", 1, "Seated Drinking Loop"),
    ("animloop03",       "World & Seated", 1, "Seated Playing Pazaak Cards"),
    # --- FORCE & LAUNCHER (3) ---
    ("forcecrush",       "Force & Launcher", 1, "Force Crush Reach & Clench"),
    ("forcerage",        "Force & Launcher", 1, "Force Rage / Scream Power-Up"),
    ("b11a3",            "Force & Launcher", 1, "Wrist Rocket / Launcher Fire"),
    # --- WEAPON READY STANCES & DRAWS (12) ---
    ("g1r1",             "Weapons Ready & Draw", 1, "Stun Baton Ready Guard"),
    ("g1w1",             "Weapons Ready & Draw", 1, "Stun Baton Draw"),
    ("g2r1",             "Weapons Ready & Draw", 1, "Single Lightsaber Ready Guard"),
    ("g2w1",             "Weapons Ready & Draw", 1, "Single Lightsaber Draw & Ignite"),
    ("g4r1",             "Weapons Ready & Draw", 1, "Dual Lightsabers Ready Guard"),
    ("g4w1",             "Weapons Ready & Draw", 1, "Dual Lightsabers Draw"),
    ("g5r1",             "Weapons Ready & Draw", 1, "Single Blaster Pistol Ready Aim"),
    ("g5w1",             "Weapons Ready & Draw", 1, "Single Pistol Holster Draw"),
    ("g5w1_cross",       "Weapons Ready & Draw", 1, "Single Pistol Cross-Draw"),
    ("g6r1",             "Weapons Ready & Draw", 1, "Dual Blaster Pistols Ready Aim"),
    ("g6w1",             "Weapons Ready & Draw", 1, "Dual Pistols Holster Draw"),
    ("g8r1",             "Weapons Ready & Draw", 1, "Unarmed / Martial Arts Guard"),
]

# Weapon props automatically attached to Carth's rhand / lhand during weapon clips
WEAPON_LOADOUT = {
    "g1r1": ("baton", None),
    "g1w1": ("baton", None),
    "g2r1": ("saber", None),
    "g2w1": ("saber", None),
    "g4r1": ("saber", "saber"),
    "g4w1": ("saber", "saber"),
    "g5r1": ("blaster", None),
    "g5w1": ("blaster", None),
    "g5w1_cross": ("blaster", None),
    "g6r1": ("blaster", "blaster"),
    "g6w1": ("blaster", "blaster"),
}

LOW_CLIPS = {"kdtlkangry", "kdtlksad", "meditate", "animloop01", "animloop01_front", "animloop02", "animloop03"}
FOLLOW_ONESHOTS = {"forward_jump"}


def load_glb_animations(glb_path: Path):
    raw = glb_path.read_bytes()
    j_len = struct.unpack("<I", raw[12:16])[0]
    gltf = json.loads(raw[20:20 + j_len].decode("utf-8"))
    b_off = 20 + j_len
    b_len = struct.unpack("<I", raw[b_off:b_off + 4])[0]
    bin_buf = raw[b_off + 8:b_off + 8 + b_len]

    def read_acc(idx):
        acc = gltf["accessors"][idx]
        bv = gltf["bufferViews"][acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        cnt = acc["count"]
        ncomp = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[acc["type"]]
        vals = struct.unpack_from(f"<{cnt * ncomp}f", bin_buf, off)
        if ncomp == 1:
            return list(vals)
        return [vals[i:i + ncomp] for i in range(0, len(vals), ncomp)]

    rest_pos = {}
    for n in gltf["nodes"]:
        t = n.get("translation", [0.0, 0.0, 0.0])
        rest_pos[n["name"]] = mathutils.Vector((t[0], -t[2], t[1]))

    anims = {}
    for a in gltf.get("animations", []):
        tracks = {}
        times = None
        for ch in a["channels"]:
            ni = ch["target"].get("node")
            if ni is None:
                continue
            nname = gltf["nodes"][ni]["name"]
            path = ch["target"]["path"]
            samp = a["samplers"][ch["sampler"]]
            if times is None:
                times = read_acc(samp["input"])
            vals = read_acc(samp["output"])
            if path == "translation":
                tracks[(nname, "pos")] = [mathutils.Vector((v[0], -v[2], v[1])) for v in vals]
            elif path == "rotation":
                tracks[(nname, "rot")] = [mathutils.Quaternion((v[3], v[0], -v[2], v[1])).normalized() for v in vals]
        anims[a["name"]] = {"times": times or [0.0], "tracks": tracks}
    return rest_pos, anims


def load_kotor_node_rest(toml_path: Path):
    data = tomllib.loads(toml_path.read_text(encoding="utf-8"))
    nodes = {}
    for n in data["nodes"]:
        nodes[n["name"]] = {
            "parent": n.get("parent"),
            "pos": mathutils.Vector(n["position"]),
            "rot": mathutils.Quaternion(n["orientation"]).normalized().to_matrix(),
        }
    vis = {m["node"] for m in data["meshes"] if m.get("render")}
    anim_scale = float(data["model"].get("anim_scale", 1.0))

    # Precompute rest world rotations
    rest_rot = {}
    def eval_rest(name):
        if name in rest_rot:
            return
        nd = nodes[name]
        p = nd["parent"]
        if p and p in nodes:
            eval_rest(p)
            pr = rest_rot[p]
        else:
            pr = mathutils.Matrix.Identity(3)
        rest_rot[name] = (pr @ nd["rot"]).normalized()
    for nm in nodes:
        eval_rest(nm)
    return nodes, rest_rot, vis, anim_scale


def make_tex_mat(name: str, png_path: Path):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Roughness"].default_value = 0.72
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = bpy.data.images.load(str(png_path), check_existing=True)
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_solid_mat(name: str, rgba):
    mat = bpy.data.materials.new(name)
    mat.diffuse_color = rgba
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Roughness"].default_value = 0.25
    return mat


def build_studio_floor(scene, cx, cy, prefix="Floor"):
    tile_size = 0.5
    half = 10
    for is_light, col_rgba, tag in (
        (False, (0.16, 0.17, 0.20, 1.0), "Dark"),
        (True,  (0.22, 0.24, 0.28, 1.0), "Light"),
    ):
        name = f"{prefix}{tag}"
        mesh = bpy.data.meshes.new(name)
        verts, faces = [], []
        idx = 0
        for ix in range(-half, half):
            for iy in range(-half, half):
                if ((ix + iy) % 2 == 0) != is_light:
                    continue
                x0, x1 = cx + ix * tile_size, cx + (ix + 1) * tile_size
                y0, y1 = cy + iy * tile_size, cy + (iy + 1) * tile_size
                verts.extend([(x0, y0, 0.0), (x1, y0, 0.0), (x1, y1, 0.0), (x0, y1, 0.0)])
                faces.append((idx, idx + 1, idx + 2, idx + 3))
                idx += 4
        mesh.from_pydata(verts, [], faces)
        obj = bpy.data.objects.new(name, mesh)
        mat = bpy.data.materials.new(name + "_Mat")
        mat.diffuse_color = col_rgba
        mat.use_nodes = True
        bsdf = mat.node_tree.nodes.get("Principled BSDF")
        if bsdf:
            bsdf.inputs["Base Color"].default_value = col_rgba
            bsdf.inputs["Roughness"].default_value = 0.85
        obj.data.materials.append(mat)
        scene.collection.objects.link(obj)


def setup_workbench(scene):
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = 640
    scene.render.resolution_y = 540
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = 88
    scene.render.fps = 30
    if not scene.world:
        scene.world = bpy.data.worlds.new("StudioWorld")
    scene.world.use_nodes = False
    scene.world.color = (0.11, 0.12, 0.15)
    sh = scene.display.shading
    sh.light = "STUDIO"
    sh.studio_light = "studio.sl"
    sh.color_type = "TEXTURE"
    sh.show_shadows = True
    sh.shadow_intensity = 0.45
    sh.show_cavity = True
    sh.cavity_type = "SCREEN"


def make_camera(name, loc, target, lens=38.0):
    bpy.ops.object.camera_add(location=loc)
    cam = bpy.context.active_object
    cam.name = name
    cam.data.lens = lens
    d = mathutils.Vector(target) - mathutils.Vector(loc)
    cam.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    return cam


def spawn_weapon(kind: str, tag: str):
    """Imports a KOTOR weapon GLB in clean rest pose and returns (root_obj, all_objs)."""
    if kind == "saber":
        glb = CARTH_ASSETS / "weapons" / "w_lghtsbr_001.glb"
        toml = CARTH_ASSETS / "weapons" / "w_lghtsbr_001.kjkmdl.toml"
        tex = CARTH_ASSETS / "tex" / "w_lghtsbr_001.png"
    elif kind == "blaster":
        glb = CARTH_ASSETS / "weapons" / "w_blstrpstl_001.glb"
        toml = CARTH_ASSETS / "weapons" / "w_blstrpstl_001.kjkmdl.toml"
        tex = CARTH_ASSETS / "tex" / "w_blstrpstl_001.png"
    else:
        glb = CARTH_ASSETS / "weapons2" / "w_stunbaton_001.glb"
        toml = CARTH_ASSETS / "weapons2" / "w_stunbaton_001.kjkmdl.toml"
        tex = CARTH_ASSETS / "tex" / "w_stunbaton_001.png"

    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(glb))
    objs = list(set(bpy.data.objects) - before)
    w_nodes, _, _, _ = load_kotor_node_rest(toml)
    mat = make_tex_mat(f"Mat_{kind}_{tag}", tex)
    root = [o for o in objs if o.parent is None][0]
    handle_obj = None
    for o in objs:
        o.animation_data_clear()
        base_n = o.name.split(".")[0]
        if base_n in w_nodes and o.parent is not None:
            o.location = w_nodes[base_n]["pos"]
            o.rotation_mode = "QUATERNION"
            o.rotation_quaternion = w_nodes[base_n]["rot"].to_quaternion()
        if o.type == "MESH":
            if kind == "saber" and ("plane" in o.name.lower() or "blade" in o.name.lower()):
                o.hide_viewport = True
                o.hide_render = True
            else:
                o.data.materials.clear()
                o.data.materials.append(mat)
                if kind == "saber" and "handle" in o.name.lower():
                    handle_obj = o

    # Add a sleek cyan lightsaber blade cylinder out of emitter (+Z from 0.18m) so blade direction is crystal clear!
    if kind == "saber" and handle_obj is not None:
        bpy.ops.mesh.primitive_cylinder_add(vertices=12, radius=0.014, depth=0.92, location=(0.0, 0.0, 0.18 + 0.46))
        blade = bpy.context.active_object
        blade.name = f"SaberBlade_{tag}"
        blade.parent = handle_obj
        bmat = make_solid_mat(f"BladeMat_{tag}", (0.28, 0.78, 1.0, 1.0))
        blade.data.materials.append(bmat)
        objs.append(blade)

    return root, objs


def set_objs_visible(objs, visible: bool, blade_visible: bool = True):
    for o in objs:
        if o.type == "MESH":
            # Keep hidden KOTOR blade planes hidden
            if "plane" in o.name.lower() and "blade" not in o.name.lower():
                continue
            if "saberblade" in o.name.lower():
                v = visible and blade_visible
                o.hide_viewport = not v
                o.hide_render = not v
                continue
            o.hide_viewport = not visible
            o.hide_render = not visible


def compute_holster_matrix(b_pos, b_rot, holster_side: str, kind: str, cross_grip_fwd: bool):
    """
    Uses the EXACT SAME `arm_ik_solver.get_holster_pose()` geometry as the Arm IK solver,
    so weapon ownership transfers from holster -> rhand/lhand with ZERO teleport and ZERO snap!
    """
    hips = b_pos["rootdummy"]
    hip_line = 0.5 * (b_pos["lthigh_g"] + b_pos["rthigh_g"])
    lr = (b_pos["rthigh_g"] - b_pos["lthigh_g"])
    lr.z = 0.0
    right = lr.normalized() if lr.length > 1e-4 else mathutils.Vector((1.0, 0.0, 0.0))
    up = mathutils.Vector((0.0, 0.0, 1.0))
    fwd = up.cross(right).normalized()

    pos, axis_main, axis_sec = iks.get_holster_pose(
        hips, fwd, right, up, iks.CARTH_RIG_PROFILE, holster_side, kind, cross_grip_fwd, hip_line=hip_line
    )
    if kind == "blaster":
        # Blaster local +Y = barrel (axis_main), +Z = sights/top (axis_sec)
        R_w = iks.build_frame_mat3(axis_main, axis_sec)
    else:
        # Saber / baton local +Z = emitter (axis_main), +Y = axis_sec
        z = axis_main.normalized()
        x = axis_sec.cross(z)
        if x.length < 1e-5:
            x = right.cross(z)
        x.normalize()
        y = z.cross(x).normalized()
        R_w = mathutils.Matrix((
            (x.x, y.x, z.x),
            (x.y, y.y, z.y),
            (x.z, y.z, z.z),
        ))
    M = R_w.to_4x4()
    M.translation = pos
    return M


def build_carth_stage(scene, body_nodes, head_nodes, body_vis, head_vis):
    """Builds Carth (body + head + all toggleable weapons) once at X = CARTH_OFFSET_X."""
    before_b = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(CARTH_KIT / "p_carthbb.glb"))
    body_objs = set(bpy.data.objects) - before_b
    body_arm = [o for o in body_objs if o.type == "ARMATURE"][0]
    body_arm.animation_data_clear()
    body_arm.location = (CARTH_OFFSET_X, 0.0, 0.0)
    mat_body = make_tex_mat("CarthBodyMat", CARTH_ASSETS / "tex" / "p_carthbb01.png")
    for o in body_objs:
        if o.type == "MESH":
            base_n = o.name.split(".")[0]
            if base_n in body_vis:
                o.data.materials.clear()
                o.data.materials.append(mat_body)
            else:
                o.hide_viewport = True
                o.hide_render = True
        elif o.type == "ARMATURE":
            o.hide_viewport = True
            o.hide_render = True

    before_h = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(CARTH_KIT / "p_carthh.glb"))
    head_objs = set(bpy.data.objects) - before_h
    head_arm = [o for o in head_objs if o.type == "ARMATURE"][0]
    head_arm.animation_data_clear()
    mat_head = make_tex_mat("CarthHeadMat", CARTH_ASSETS / "tex" / "p_carthh01.png")
    for o in head_objs:
        if o.type == "MESH":
            base_n = o.name.split(".")[0]
            if base_n in head_vis:
                o.data.materials.clear()
                o.data.materials.append(mat_head)
            else:
                o.hide_viewport = True
                o.hide_render = True
        elif o.type == "ARMATURE":
            o.hide_viewport = True
            o.hide_render = True

    # Pre-spawn weapon props (R & L) and hide them until active clip needs them
    weapons = {}
    for side in ("R", "L"):
        for kind in ("saber", "blaster", "baton"):
            if side == "L" and kind == "baton":
                continue
            r_obj, all_w = spawn_weapon(kind, f"{side}_{kind}")
            set_objs_visible(all_w, False)
            weapons[(side, kind)] = (r_obj, all_w)

    return body_arm, head_arm, weapons


def pose_kotor_armature(arm, k_nodes, k_rest_rot, anim_tracks, frame_idx: int,
                        s_root_rest: mathutils.Vector, anim_scale: float,
                        offset_vec: mathutils.Vector, only_bones=None):
    k_world_pos = {}
    k_world_rot = {}

    def eval_node(name):
        if name in k_world_pos:
            return
        nd = k_nodes[name]
        p = nd["parent"]
        if p and p in k_nodes:
            eval_node(p)
            pp, pr = k_world_pos[p], k_world_rot[p]
        else:
            pp, pr = mathutils.Vector((0, 0, 0)), mathutils.Matrix.Identity(3)

        allow = (only_bones is None) or (name in only_bones)
        lpos = nd["pos"].copy()
        if allow and (name, "pos") in anim_tracks:
            p_anim = anim_tracks[(name, "pos")][frame_idx]
            lpos = nd["pos"] + (p_anim - s_root_rest) * anim_scale

        if allow and (name, "rot") in anim_tracks:
            lrot = anim_tracks[(name, "rot")][frame_idx].to_matrix()
        else:
            lrot = nd["rot"]

        k_world_pos[name] = pp + (pr @ lpos)
        k_world_rot[name] = (pr @ lrot).normalized()

    for n in k_nodes:
        eval_node(n)

    # Set bones in armature local space (arm.location == offset_vec, rotation == Identity)
    M_target = {}
    for pb in arm.pose.bones:
        bn = pb.name
        if bn in k_world_rot:
            R_b_rest = pb.bone.matrix_local.to_3x3().normalized()
            R_delta_k = k_world_rot[bn] @ k_rest_rot[bn].transposed()
            R_t = (R_delta_k @ R_b_rest).normalized()
            M_t = R_t.to_4x4()
            M_t.translation = k_world_pos[bn]
            M_target[bn] = M_t
        else:
            M_target[bn] = pb.bone.matrix_local.copy()

    for pb in arm.pose.bones:
        bn = pb.name
        if pb.parent is not None:
            M_par_t = M_target[pb.parent.name]
            M_rest_rel = pb.parent.bone.matrix_local.inverted() @ pb.bone.matrix_local
            M_expected = M_par_t @ M_rest_rel
        else:
            M_expected = pb.bone.matrix_local
        pb.matrix_basis = M_expected.inverted() @ M_target[bn]

    # Return world positions shifted by offset_vec
    world_pos_shifted = {k: v + offset_vec for k, v in k_world_pos.items()}
    return world_pos_shifted, k_world_rot


def esc_dt(s: str) -> str:
    return s.replace("\\", "\\\\").replace(":", "\\:").replace("'", "\\'")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--test", action="store_true", help="Render quick 4-clip test")
    ap.add_argument("--turns", action="store_true", help="Render focused 4-clip turn fix verification reel")
    ap.add_argument("--g4w1", action="store_true", help="Render focused g4w1 dual saber cross-draw verification clip")
    ap.add_argument("--v6fixes", action="store_true", help="Render focused 2-clip v6 final verification reel")
    ap.add_argument("--v5fixes", action="store_true", help="Render focused 8-clip v5+v6 verification reel")
    ap.add_argument("--v4fixes", action="store_true", help="Render 16-clip v4..v6 verification reel")
    ap.add_argument("--v3fixes", action="store_true", help="Render 25-clip v3..v6 verification reel")
    ap.add_argument("--modified", action="store_true", help="Render all 43 modified v2..v6 clips")
    args = ap.parse_args(argv)

    if args.g4w1:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_g4w1_fix_work")
    elif args.turns:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_turns_fixes_work")
    elif args.v6fixes:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_v6_fixes_work")
    elif args.v5fixes:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_v5_fixes_work")
    elif args.v4fixes:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_v4_fixes_work")
    elif args.v3fixes:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_v3_fixes_work")
    elif args.modified:
        work_dir = Path(r"C:\RGBMoCap\kotor_carth_test\_reel_v6_mod_work")
    else:
        work_dir = WORK_DIR
    work_dir.mkdir(parents=True, exist_ok=True)
    seg_dir = work_dir / "segments"
    seg_dir.mkdir(parents=True, exist_ok=True)

    qa_map = {r["clip"]: r for r in json.loads(QA_87.read_text(encoding="utf-8"))}
    s_rest_pos, kotor_anims = load_glb_animations(SMOCAP_GLB)
    body_nodes, body_rest_rot, body_vis, body_scale = load_kotor_node_rest(CARTH_KIT / "p_carthbb.kjkmdl.toml")
    head_nodes, head_rest_rot, head_vis, head_scale = load_kotor_node_rest(CARTH_KIT / "p_carthh.kjkmdl.toml")

    if args.test:
        catalog = [c for c in CATALOG if c[0] in ("walkinj", "salute", "g5w1", "g6w1")]
    elif args.g4w1:
        catalog = [c for c in CATALOG if c[0] in G4W1_FIX_CLIPS]
    elif args.turns:
        catalog = [c for c in CATALOG if c[0] in TURNS_FIX_CLIPS]
    elif args.v6fixes:
        catalog = [c for c in CATALOG if c[0] in V6_FIX_CLIPS]
    elif args.v5fixes:
        catalog = [c for c in CATALOG if c[0] in V5_FIX_CLIPS]
    elif args.v4fixes:
        catalog = [c for c in CATALOG if c[0] in V4_FIX_CLIPS]
    elif args.v3fixes:
        catalog = [c for c in CATALOG if c[0] in V3_FIX_CLIPS]
    elif args.modified:
        catalog = [c for c in CATALOG if c[0] in MODIFIED_CLIPS]
    else:
        catalog = CATALOG
    total = len(catalog)

    # Build persistent base scene ONCE (floors + Carth + weapons + cameras)!
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    setup_workbench(scene)
    build_studio_floor(scene, 0.0, 0.0, prefix="FloorMocap")
    build_studio_floor(scene, CARTH_OFFSET_X, 0.0, prefix="FloorCarth")
    body_arm, head_arm, weapons = build_carth_stage(scene, body_nodes, head_nodes, body_vis, head_vis)

    cam_mocap = make_camera("CamMocap", (1.2, 3.0, 1.2), (0.0, 0.0, 0.95), lens=38.0)
    cam_carth = make_camera("CamCarth", (CARTH_OFFSET_X + 1.2, 3.0, 1.2), (CARTH_OFFSET_X, 0.0, 0.95), lens=38.0)

    # Persistent parent empty rotated 180 deg around world Z so FBX-imported Mocap Character
    # ALWAYS faces +Y in world space (100% identical facing, camera, floor & shadows as Carth!)
    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0.0, 0.0, 0.0))
    mocap_rot_root = bpy.context.active_object
    mocap_rot_root.name = "MocapRotRoot"
    mocap_rot_root.rotation_euler = (0.0, 0.0, math.pi)

    carth_offset = mathutils.Vector((CARTH_OFFSET_X, 0.0, 0.0))
    # Both characters face +Y forward; camera sits 24 deg right of front (+Y -> +X,+Y)
    ang = math.radians(24.0)
    cam_dir = mathutils.Vector((math.sin(ang), math.cos(ang), 0.0)).normalized()

    segments = []
    total_out_frames = 0
    mocap_objs = []

    for idx, (name, section, loops, desc) in enumerate(catalog, 1):
        qa = qa_map.get(name, {})
        is_loop = bool(qa.get("is_loop"))
        seg_mp4 = seg_dir / f"vs_{idx:02d}_{name}.mp4"
        if not args.test and seg_mp4.exists() and seg_mp4.stat().st_size > 15000:
            segments.extend([seg_mp4] * loops)
            total_out_frames += qa.get("exported_frames", 90) * loops
            print(f"SKIP [{idx:02d}/{total}] {name} (exists)", flush=True)
            continue

        # Remove previous mocap character objects cleanly
        for o in mocap_objs:
            if o.name in bpy.data.objects:
                bpy.data.objects.remove(o, do_unlink=True)
        mocap_objs = []

        # Use in_place for loops (matching KOTOR s_female02 loops!) and root_motion for one-shots
        ip_fbx = POL_ROOT / "in_place" / f"{name}.fbx"
        rm_fbx = POL_ROOT / "root_motion" / f"{name}.fbx"
        fbx_path = ip_fbx if (is_loop and ip_fbx.exists()) else rm_fbx

        before_m = set(bpy.data.objects)
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        mocap_objs = list(set(bpy.data.objects) - before_m)
        m_arm = [o for o in mocap_objs if o.type == "ARMATURE"][0]
        m_arm.hide_viewport = True
        m_arm.hide_render = True
        # Parent all top-level imported mocap objects to mocap_rot_root (180 deg Z) so scene.frame_set
        # can NEVER overwrite the +Y world facing!
        for o in mocap_objs:
            if o.parent is None:
                o.parent = mocap_rot_root
        act = m_arm.animation_data.action
        f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
        full_len = f1 - f0 + 1
        cam_dir_m = cam_dir

        k_tracks = kotor_anims[name]["tracks"]
        k_n = len(kotor_anims[name]["times"])

        # Toggle Carth weapon loadout for this clip
        w_r, w_l = WEAPON_LOADOUT.get(name, (None, None))
        for (side, kind), (_, w_objs) in weapons.items():
            want = (side == "R" and kind == w_r) or (side == "L" and kind == w_l)
            set_objs_visible(w_objs, want)

        # Camera parameters (identical relative framing for Mocap and Carth!)
        if name in LOW_CLIPS:
            z_tgt = 0.62 if name == "meditate" else 0.78
            z_cam = z_tgt + 0.28
            dist = 2.65 if name == "meditate" else 3.05
        elif name == "vertical_jump":
            z_tgt = 1.08
            z_cam = 1.30
            dist = 3.90
        else:
            z_tgt = 0.96
            z_cam = 1.18
            dist = 3.50

        # Smooth dolly only on forward_jump (all loops are in-place!)
        follow = name in FOLLOW_ONESHOTS
        if follow:
            scene.frame_set(f0); bpy.context.view_layer.update()
            mp0 = (m_arm.matrix_world @ m_arm.pose.bones["mixamorig:Hips"].head).copy()
            scene.frame_set(f1); bpy.context.view_layer.update()
            mp1 = (m_arm.matrix_world @ m_arm.pose.bones["mixamorig:Hips"].head).copy()
            denom = max(1, full_len - 1)
            m_dolly = [mp0.lerp(mp1, k / denom) for k in range(full_len)]
        else:
            m_dolly = None

        d_left = work_dir / "tmp_left"
        d_right = work_dir / "tmp_right"
        if d_left.exists(): shutil.rmtree(d_left)
        if d_right.exists(): shutil.rmtree(d_right)
        d_left.mkdir(parents=True, exist_ok=True)
        d_right.mkdir(parents=True, exist_ok=True)

        draw_spec = DRAW_HOLSTER_SPEC.get(name, {})

        for k, fr in enumerate(range(f0, f1 + 1)):
            scene.frame_set(fr)
            kf = min(k, k_n - 1)
            f_prog = k / max(1.0, float(full_len - 1))

            # Pose Carth body + head + active weapons at exact synced frame kf
            b_pos, b_rot = pose_kotor_armature(
                body_arm, body_nodes, body_rest_rot, k_tracks, kf,
                s_rest_pos["rootdummy"], body_scale, carth_offset,
            )
            pose_kotor_armature(
                head_arm, head_nodes, head_rest_rot, k_tracks, kf,
                s_rest_pos["rootdummy"], head_scale, mathutils.Vector((0, 0, 0)),
                only_bones={"neck_g", "head_g"},
            )
            M_hh = b_rot["headhook"].to_4x4()
            M_hh.translation = b_pos["headhook"]
            head_arm.matrix_world = M_hh

            # Attach active weapons (holstered on belt/thigh BEFORE lift_f, Force-pull flight lift_f..grab_f, in hand AFTER grab_f!)
            for w_side, w_kind, sock_name in (("R", w_r, "rhand"), ("L", w_l, "lhand")):
                if not w_kind or (w_side, w_kind) not in weapons or sock_name not in b_pos:
                    continue
                w_root, w_objs = weapons[(w_side, w_kind)]
                if w_side in draw_spec:
                    h_side, cross_fwd, lift_f, grab_f, ign_f = draw_spec[w_side]
                    blade_on = True if ign_f is None else (f_prog >= ign_f)
                    set_objs_visible(w_objs, True, blade_visible=blade_on)
                    M_hand = b_rot[sock_name].to_4x4()
                    M_hand.translation = b_pos[sock_name]
                    if f_prog >= grab_f:
                        w_root.matrix_world = M_hand
                    elif f_prog <= lift_f or grab_f <= lift_f:
                        w_root.matrix_world = compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                    else:
                        # Smooth Force-pull arc + 180-deg upright quaternion SLERP straight into the waiting palm!
                        M_hol = compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                        u = iks.cos_step((f_prog - lift_f) / (grab_f - lift_f))
                        p0 = M_hol.translation
                        p1 = M_hand.translation
                        # Sleek outward-forward Force-pull curve
                        lr_v = (b_pos["rthigh_g"] - b_pos["lthigh_g"]); lr_v.z = 0.0
                        r_v = lr_v.normalized() if lr_v.length > 1e-4 else mathutils.Vector((1.0, 0.0, 0.0))
                        u_v = mathutils.Vector((0.0, 0.0, 1.0))
                        f_v = u_v.cross(r_v).normalized()
                        s_out = +1.0 if h_side == "R" else -1.0
                        if name == "g4w1":
                            # Direct hip-to-palm Force-pull entering cleanly from the underside/palm side (ZERO knuckle clipping!)
                            mid_p = p0.lerp(p1, 0.5) + f_v * 0.02 + r_v * (s_out * 0.04) - u_v * 0.02
                        else:
                            mid_p = p0.lerp(p1, 0.5) + f_v * 0.14 + r_v * (s_out * 0.07) + u_v * 0.06
                        p_fly = (1.0 - u) ** 2 * p0 + 2.0 * (1.0 - u) * u * mid_p + (u ** 2) * p1
                        R_fly = iks.slerp_mat3(M_hol.to_3x3(), M_hand.to_3x3(), u)
                        M_fly = R_fly.to_4x4()
                        M_fly.translation = p_fly
                        w_root.matrix_world = M_fly
                else:
                    set_objs_visible(w_objs, True, blade_visible=True)
                    M_s = b_rot[sock_name].to_4x4()
                    M_s.translation = b_pos[sock_name]
                    w_root.matrix_world = M_s

            bpy.context.view_layer.update()

            # Camera positions (identical relative offset for both!)
            if follow and m_dolly is not None:
                cx_m, cy_m = m_dolly[k].x, m_dolly[k].y
                cx_c, cy_c = CARTH_OFFSET_X + (b_pos["rootdummy"].x - CARTH_OFFSET_X), b_pos["rootdummy"].y
            else:
                cx_m, cy_m = 0.0, 0.0
                cx_c, cy_c = CARTH_OFFSET_X, 0.0

            cam_mocap.location = mathutils.Vector((cx_m, cy_m, z_cam)) + cam_dir_m * dist
            cam_mocap.rotation_euler = (mathutils.Vector((cx_m, cy_m, z_tgt)) - cam_mocap.location).to_track_quat("-Z", "Y").to_euler()
            cam_carth.location = mathutils.Vector((cx_c, cy_c, z_cam)) + cam_dir * dist
            cam_carth.rotation_euler = (mathutils.Vector((cx_c, cy_c, z_tgt)) - cam_carth.location).to_track_quat("-Z", "Y").to_euler()

            scene.camera = cam_mocap
            scene.render.filepath = str(d_left / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

            scene.camera = cam_carth
            scene.render.filepath = str(d_right / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

        kind_lbl = f"Loop x{loops}" if (is_loop and loops > 1) else ("Loop" if is_loop else "One-Shot")
        title_txt = esc_dt(f"[{idx:02d}/{total}]  {name}  -  {desc}")
        sub_txt = esc_dt(f"{section}  |  {kind_lbl}  |  {full_len} frames ({full_len/30:.2f}s)  |  Mocap vs Vanilla Carth")
        font_b = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_r = "C\\:/Windows/Fonts/segoeui.ttf"

        fc = (
            f"[0:v][1:v]hstack=inputs=2,"
            f"drawbox=x=639:y=56:w=2:h=484:color=white@0.25:t=fill,"
            f"drawbox=x=0:y=0:w=1280:h=56:color=black@0.76:t=fill,"
            f"drawtext=fontfile='{font_b}':text='{title_txt}':x=18:y=9:fontsize=21:fontcolor=white,"
            f"drawtext=fontfile='{font_r}':text='{sub_txt}':x=18:y=35:fontsize=13:fontcolor=0x94a3b8,"
            f"drawbox=x=14:y=506:w=230:h=24:color=0x0f172a@0.78:t=fill,"
            f"drawtext=fontfile='{font_b}':text='MOCAP CHARACTER (Polished v6)':x=22:y=511:fontsize=12:fontcolor=0x38bdf8,"
            f"drawbox=x=654:y=506:w=275:h=24:color=0x0f172a@0.78:t=fill,"
            f"drawtext=fontfile='{font_b}':text='VANILLA CARTH (KOTOR s_female02 v6)':x=662:y=511:fontsize=12:fontcolor=0xfbbf24"
        )
        subprocess.run([
            "ffmpeg", "-y", "-loglevel", "error",
            "-framerate", "30", "-i", str(d_left / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_right / "f_%04d.jpg"),
            "-filter_complex", fc,
            "-c:v", "libx264", "-preset", "fast", "-crf", "19", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ], check=True)
        segments.extend([seg_mp4] * loops)
        total_out_frames += full_len * loops
        print(f"RENDERED [{idx:02d}/{total}] {name} ({full_len}f x{loops}) -> {seg_mp4.name}", flush=True)

    out_master = (work_dir / "test_vs_carth.mp4") if args.test else (
        (LIB_MALE / "male_g4w1_fix_mocap_vs_carth_master.mp4") if args.g4w1 else (
            (LIB_MALE / "male_turns_fix_mocap_vs_carth_master.mp4") if args.turns else (
                OUT_MOD_MASTER if (args.v6fixes or args.v5fixes or args.v4fixes or args.v3fixes or args.modified) else OUT_MASTER
            )
        )
    )
    out_discord = (LIB_MALE / "male_g4w1_fix_mocap_vs_carth_discord.mp4") if args.g4w1 else (
        (LIB_MALE / "male_turns_fix_mocap_vs_carth_discord.mp4") if args.turns else (
            OUT_MOD_DISCORD if (args.v6fixes or args.v5fixes or args.v4fixes or args.v3fixes or args.modified) else OUT_DISCORD
        )
    )
    concat_txt = work_dir / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        "ffmpeg", "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(out_master),
    ], check=True)

    master_mb = out_master.stat().st_size / (1024 * 1024)
    try:
        dur = float(subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "format=duration",
            "-of", "default=nw=1:nk=1", str(out_master),
        ], text=True).strip())
    except Exception:
        dur = max(1.0, total_out_frames / 30.0)
    print(f"MASTER READY: {out_master} ({master_mb:.2f} MB, {dur:.1f}s, {len(catalog)} clips)", flush=True)

    if not args.test:
        if master_mb <= 18.8:
            shutil.copy2(out_master, out_discord)
            print(f"DISCORD READY (direct copy): {out_discord} ({master_mb:.2f} MB)", flush=True)
        else:
            target_kbps = max(200, int((18.2 * 8192.0) / dur))
            maxrate_kbps = int(target_kbps * 1.5)
            bufsize_kbps = int(target_kbps * 3.0)
            passlog = str(work_dir / "x264_2pass")
            print(f"Encoding 2-pass Discord MP4 at {target_kbps} kbps (target ~18.2 MB)...", flush=True)
            subprocess.run([
                "ffmpeg", "-y", "-loglevel", "error", "-i", str(out_master),
                "-c:v", "libx264", "-preset", "slow", "-b:v", f"{target_kbps}k",
                "-maxrate", f"{maxrate_kbps}k", "-bufsize", f"{bufsize_kbps}k",
                "-pix_fmt", "yuv420p", "-an",
                "-pass", "1", "-passlogfile", passlog, "-f", "null", "NUL",
            ], check=True)
            subprocess.run([
                "ffmpeg", "-y", "-loglevel", "error", "-i", str(out_master),
                "-c:v", "libx264", "-preset", "slow", "-b:v", f"{target_kbps}k",
                "-maxrate", f"{maxrate_kbps}k", "-bufsize", f"{bufsize_kbps}k",
                "-pix_fmt", "yuv420p", "-an", "-movflags", "+faststart",
                "-pass", "2", "-passlogfile", passlog, str(out_discord),
            ], check=True)
            disc_mb = out_discord.stat().st_size / (1024 * 1024)
            print(f"DISCORD READY (2-pass): {out_discord} ({disc_mb:.2f} MB)", flush=True)
        shutil.rmtree(work_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
