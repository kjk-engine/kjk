"""
retarget_to_kotor_carth.py (v2) — Retargets polished v2 Mixamo (passive_marker_man)
animations onto KOTOR 1's canonical `s_female02` supermodel skeleton (calibrated against
vanilla Carth `p_carthbb`), injects them bit-exact into `s_female02.glb` +
`s_female02.kjkmdl.toml`, and compiles a game-ready `s_female02.mdl`/`s_female02.mdx`
mod folder via `kjk.exe mdl pack`.

v2 Phase A + Phase B upgrades:
  1. Shoulder/collar calibration: damps lcollar_g/rcollar_g delta transfer (0.30) and aligns
     Mixamo rest arms to p_carthbb's standard humanoid drop (-55/-52 deg) + p_carthbb wrist
     rest frame (eliminates Carth's +12 cm / +5.6 deg upward arm bias and 18.6 deg wrist twist).
  2. Calibrated scalar 2-phalanx KOTOR finger & thumb mapper (replaces double-curling world
     deltas): maps Mixamo anatomical (f1, f2, f3, s1) + arm_ik_solver.CLIP_HAND_PRESETS
     directly onto KOTOR local -Y curl / +X splay with zero double-curl and p_carthbb thumb
     rest compensation (eliminates contorted flesh-claws, crooked pointers, extended thumbs).
  3. True root-Z scale (divides by p_carthbb anim_scale=1.06 to undo 1.19x vertical over-drop)
     + per-frame Carth boot-sole Z >= 0 floor clearance clamp (eliminates underground boots).
  4. Shared target-space 2-bone Arm IK contact & aim solver (arm_ik_solver.py) running directly
     in p_carthbb world space (locks ribs, temple salute, hood crown, neck choke, forearm wrap,
     thigh inject, knees meditate, thigh rest, mouth drinking, Pazaak deck tap, hip holsters,
     2-hand saber lower hilt, b11a3 wrist tap, g4w1 wrist twirl, and dead-straight blaster barrels).

Usage (via Blender 4.5):
  blender --background --python retarget_to_kotor_carth.py -- --sample
  blender --background --python retarget_to_kotor_carth.py -- --all
"""

import argparse
import json
import math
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

_REPO_ROOT = Path(__file__).resolve().parents[2]
KJK_EXE = _REPO_ROOT / "target" / "release" / "kjk.exe"
POLISHED_ROOT = Path(r"C:\RGBMoCap\library\male\pmm_polished_v11")
SFEMALE02_KIT = Path(r"C:\RGBMoCap\kotor_carth_test\sfemale02_kit")
STOCK_SUPERMODELS = Path(r"C:\RGBMoCap\kotor_carth_test\stock_supermodels")
CARTH_TOML = Path(r"C:\RGBMoCap\kotor_carth_test\carth_jacket_kit\p_carthbb.kjkmdl.toml")
WORK_OUT = Path(r"C:\RGBMoCap\kotor_carth_test\build_smocap_v11")
MOD_OUT = Path(r"C:\RGBMoCap\kotor_carth_test\mod_mocap_carth_v11")
# The name of the part of a .glb file that holds the numbers.
BIN_CHUNK = int.from_bytes(b"BIN\0", "little")

# G2: Map internal library names -> canonical K1/TSL animations.2da names
KOTOR_NAME_REMAP = {
    "pausestlh": "pausestl",
    "walkstlh":  "stealth",
}

# G2: Mixamo-only / alternate clips kept in Layer 1 (pmm_polished_v6) for modern/UE5 rigs,
# excluded from production s_female02.mdl by default so 100% of MDL clips are real K1/TSL animations.2da entries
NON_KOTOR_EXTRA_CLIPS = {
    "animloop01_front", "g5w1_cross",
    "forward_jump", "vertical_jump",
    "strafe_left", "strafe_left_run", "strafe_right", "strafe_right_run",
    "walk_backward", "run_backward",
    "hturnl_90", "hturnl_180", "hturnr_90", "hturnr_180",
}

# G1: Calibrated weapon-draw event cues (fractional time -> KOTOR event name)
# Matches exact holster/Force-pull grab frames + saber ignite/spin cues so draw_weapon fires bit-exact!
DRAW_EVENT_FRACS = {
    "g1w1": [(0.21, "draw_weapon")],
    "g2w1": [(0.27, "draw_weapon"), (0.35, "swingshort"), (0.55, "swingshort")],
    "g4w1": [
        (0.17, "draw_weapon"),
        (0.40, "swingshort"),
        (0.46, "swingtwirl"),
        (0.56, "swingshort"),
        (0.66, "swingtwirl"),
        (0.74, "swingshort"),
    ],
    "g5w1": [(0.22, "draw_weapon")],
    "g6w1": [(0.06, "draw_weapon")],
}

LOCO_FOOTSTEP_CLIPS = {"walk", "run", "walkinj", "runinj", "stealth"}

SAMPLE_CLIPS = [
    "strafe_left", "strafe_left_run", "salute", "choke", "point",
    "meditate", "animloop01", "animloop02", "g5r1", "g4w1", "b11a3",
]

# Mixamo bone -> KOTOR s_female02 body node mapping (fingers handled separately via 2-phalanx mapper!)
BODY_BONE_MAP = {
    "rootdummy":  "mixamorig:Hips",
    "torso_g":    "mixamorig:Spine",
    "torsoupr_g": "mixamorig:Spine2",
    "neck_g":     "mixamorig:Neck",
    "head_g":     "mixamorig:Head",
    # Legs
    "lthigh_g":   "mixamorig:LeftUpLeg",
    "lshin_g":    "mixamorig:LeftLeg",
    "lfoot_g":    "mixamorig:LeftFoot",
    "lfoott_g":   "mixamorig:LeftToeBase",
    "rthigh_g":   "mixamorig:RightUpLeg",
    "rshin_g":    "mixamorig:RightLeg",
    "rfoot_g":    "mixamorig:RightFoot",
    "rfoott_g":   "mixamorig:RightToeBase",
    # Arms
    "lcollar_g":  "mixamorig:LeftShoulder",
    "lbicep_g":   "mixamorig:LeftArm",
    "lforearm_g": "mixamorig:LeftForeArm",
    "lhand_g":    "mixamorig:LeftHand",
    "rcollar_g":  "mixamorig:RightShoulder",
    "rbicep_g":   "mixamorig:RightArm",
    "rforearm_g": "mixamorig:RightForeArm",
    "rhand_g":    "mixamorig:RightHand",
}

FINGER_PAIRS = [
    ("Left",  "Index",  "lafngrb_g", "lafngrt_g"),
    ("Left",  "Middle", "lbfngrb_g", "lbfngrt_g"),
    ("Left",  "Ring",   "lcfngrb_g", "lcfngrt_g"),
    ("Left",  "Pinky",  "ldfngrb_g", "ldfngrt_g"),
    ("Right", "Index",  "rafngrb_g", "rafngrt_g"),
    ("Right", "Middle", "rbfngrb_g", "rbfngrt_g"),
    ("Right", "Ring",   "rcfngrb_g", "rcfngrt_g"),
    ("Right", "Pinky",  "rdfngrb_g", "rdfngrt_g"),
]

THUMB_PAIRS = [
    ("Left",  "lthumbb_g", "lthumbt_g"),
    ("Right", "rthumbb_g", "rthumbt_g"),
]

ALL_ANIM_KOTOR_BONES = (
    list(BODY_BONE_MAP.keys())
    + [b for _, _, b, _ in FINGER_PAIRS]
    + [t for _, _, _, t in FINGER_PAIRS]
    + [b for _, b, _ in THUMB_PAIRS]
    + [t for _, _, t in THUMB_PAIRS]
)

# Structural carrier bones keyed by Stock s_male02 pause1 and/or posed by KJK's JA retargeter.
# KJK's `held_nodes(ir, pause1)` marks any node NOT keyed by `pause1` as `held=true`, so
# `at_rest()` never resets it after JA BOTH_STAND1 or another clip rotates it. Keying `pelvis_g`
# and its structural carrier siblings at canonical `p_carthbb` rest ensures JA's tilted/twisted
# sideways BOTH_STAND1 pelvis never stays frozen onto our mocap legs & planted boots.
CANONICAL_REST_CARRIER_BONES = (
    "cutscenedummy",
    "pelvis_g",
    "hturn_g",
    "lcollar_dum",
    "rcollar_dum",
    "lbicepl_g",
    "rbicepl_g",
)

# Arms/hands align full 3D bone direction (Mixamo T-pose -> KOTOR A-pose slope).
KOTOR_DIR_CHILD = {
    "lcollar_g": "lbicep_g", "lbicep_g": "lforearm_g", "lforearm_g": "lhand_g",
    "rcollar_g": "rbicep_g", "rbicep_g": "rforearm_g", "rforearm_g": "rhand_g",
    "lhand_g": "lbfngrb_g", "rhand_g": "rbfngrb_g",
}

# Legs align ONLY in the coronal XZ plane (pure Y-axis roll): cancels p_carthbb's ±6 deg
# outward A-frame rest splay without introducing ANY sagittal pitch offset (+5 cm boot shift)!
KOTOR_CORONAL_DIR_CHILD = {
    "lthigh_g": "lshin_g", "lshin_g": "lfoot_g",
    "rthigh_g": "rshin_g", "rshin_g": "rfoot_g",
}

# Feet & toes align ONLY in the horizontal XY plane (pure Z-axis yaw): cancels p_carthbb's baked ±7.5 deg
# outward duck-foot rest splay identically across BOTH foot AND toe-box so toe-box NEVER banana-twists!
KOTOR_YAW_DIR_CHILD = {
    "lfoot_g": ("lfoot_g", "lfoott_g"),
    "lfoott_g": ("lfoot_g", "lfoott_g"),
    "rfoot_g": ("rfoot_g", "rfoott_g"),
    "rfoott_g": ("rfoot_g", "rfoott_g"),
}

LEFT_ARM_BONES = {"mixamorig:LeftShoulder", "mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand"}
RIGHT_ARM_BONES = {"mixamorig:RightShoulder", "mixamorig:RightArm", "mixamorig:RightForeArm", "mixamorig:RightHand"}

# Clips using canonical KOTOR +Y forward for aiming
CANONICAL_FWD_AIM_CLIPS = {
    "point", "pointloop", "forcecrush", "b11a3",
    "g5r1", "g5w1", "g5w1_cross", "g6r1", "g6w1",
}

ARM_IK_CLIPS = {
    "walkinj", "runinj", "pauseinj",
    "point", "pointloop", "pointdown",
    "kdtlkangry", "kdtlksad",
    "offhood", "onhood",
    "salute", "horror", "choke", "lhandchop", "inject",
    "meditatestand", "meditate",
    "animloop01", "animloop01_front", "animloop02", "animloop03",
    "forcecrush", "b11a3",
    "g1w1", "g2r1", "g2w1", "g4w1",
    "g5r1", "g5w1", "g5w1_cross", "g6r1", "g6w1",
}

SEATED_FLOOR_CLIPS = {"meditate", "animloop01", "animloop01_front", "animloop02", "animloop03", "kdtlkangry", "kdtlksad"}

# v11 Standing clips where BOTH feet are planted flat on Z=0 (exact 0 deg roll/pitch, equalized L/R sole Z!)
STAND_PLANT_CLIPS = {
    "pause1", "pause2", "pause3", "pausebrd", "standstill", "listen",
    "tlknorm", "tlkplead", "tlkangry", "tlksad",
    "persuade", "shrug", "nodyes", "nodno", "rolleyes", "scanning",
    "touchheart", "flirt", "greeting",
    "salute", "point", "pointloop", "pointdown", "uppoint",
    "meditatestand", "offhood", "onhood", "victory", "taunt",
    "forcecrush", "forcerage", "b11a3", "cuthand", "lhandchop",
}
# v10 Calibrated anatomical segment-frame 1-DOF knee hinge clips (leaves run, seated, injured, stealth on exact v9 branch)
CALIBRATED_HINGE_CLIPS = STAND_PLANT_CLIPS | {"walk"}

def _knee_segment_frame_xz(v: mathutils.Vector) -> mathutils.Matrix:
    """Pure Y-axis coronal alignment so downward -Z follows child offset v in XZ plane."""
    return mathutils.Matrix.Rotation(math.atan2(-v.x, -v.z), 3, "Y")

# Blender canonical (-Y fwd, +Z up) -> KOTOR (+Y fwd, +Z up) is pure 180 deg around Z
R_B2K = mathutils.Matrix.Rotation(math.pi, 3, "Z")


def kotor_to_gltf_vec3(v):
    """Exact match to crates/odyssey_mdl/src/coord.rs: (x, y, z) -> (x, z, -y)."""
    return [float(v[0]), float(v[2]), float(-v[1])]


def kotor_wxyz_to_gltf_xyzw(q_wxyz):
    """Exact match to crates/odyssey_mdl/src/coord.rs."""
    q = mathutils.Quaternion(q_wxyz).normalized()
    vx, vy, vz = kotor_to_gltf_vec3((q.x, q.y, q.z))
    return [vx, vy, vz, float(q.w)]


def decompose_mixamo_ordinary_finger(q: mathutils.Quaternion):
    R = q.to_matrix()
    dx, dy, dz = R[0][1], R[1][1], R[2][1]
    f = math.atan2(dz, dy)
    s = math.atan2(-dx, math.hypot(dy, dz))
    return f, s


def load_kotor_skeleton(toml_path: Path):
    data = tomllib.loads(toml_path.read_text(encoding="utf-8"))
    anim_scale = float(data.get("model", {}).get("anim_scale", 1.0))
    nodes = {}
    order = []
    for n in data["nodes"]:
        name = n["name"]
        nodes[name] = {
            "name": name,
            "parent": n.get("parent"),
            "pos": mathutils.Vector(n["position"]),
            "rot_local": mathutils.Quaternion(n["orientation"]).normalized().to_matrix(),
            "q_local": mathutils.Quaternion(n["orientation"]).normalized(),
        }
        order.append(name)

    world_pos = {}
    world_rot = {}

    def resolve(name):
        if name in world_pos:
            return
        nd = nodes[name]
        p = nd["parent"]
        if p and p in nodes:
            resolve(p)
            world_pos[name] = world_pos[p] + (world_rot[p] @ nd["pos"])
            world_rot[name] = (world_rot[p] @ nd["rot_local"]).normalized()
        else:
            world_pos[name] = nd["pos"].copy()
            world_rot[name] = nd["rot_local"].copy()

    for name in order:
        resolve(name)

    topo = []
    visited = set()
    def visit(name):
        if name in visited:
            return
        p = nodes[name]["parent"]
        if p and p in nodes:
            visit(p)
        visited.add(name)
        topo.append(name)
    for name in order:
        visit(name)

    return data, nodes, topo, world_pos, world_rot, anim_scale


def precompute_kotor_finger_zeros(cb_nodes, cb_wpos, cb_wrot):
    """
    Precomputes zero-curl base orientation (q_base_zero) for all 8 ordinary fingers on p_carthbb
    so applying RotY(-curl_rad) @ RotX(splay_rad) yields exact visual mesh curl angles!
    """
    base_zeros = {}
    for side_full, _, b_name, t_name in FINGER_PAIRS:
        side = "l" if side_full == "Left" else "r"
        h = f"{side}hand_g"
        mid_b = f"{side}bfngrb_g"
        idx_b = f"{side}afngrb_g"
        pnk_b = f"{side}dfngrb_g"
        palm_dir = (cb_wpos[mid_b] - cb_wpos[h]).normalized()
        across = (cb_wpos[idx_b] - cb_wpos[pnk_b]).normalized()
        inward = (across.cross(palm_dir) if side == "r" else palm_dir.cross(across)).normalized()
        fdir = (cb_wpos[t_name] - cb_wpos[b_name]).normalized()
        curl_rest_rad = math.atan2(fdir.dot(inward), fdir.dot(palm_dir))
        # Local -Y curls inward; so +curl_rest_rad around local Y un-curls base bone to 0 deg flat!
        q_zero = (cb_nodes[b_name]["q_local"] @ mathutils.Quaternion((0.0, 1.0, 0.0), curl_rest_rad)).normalized()
        base_zeros[b_name] = q_zero
    return base_zeros


def build_mixamo_reference_in_kotor(kotor_world_pos, carth_world_pos):
    """
    Builds Mixamo->KOTOR rest orientation reference.
    Calibrates arm bone rest directions against p_carthbb's standard humanoid arm slope
    (-55/-52 deg) rather than s_female02's steep -60.7 deg female slope, removing Carth's
    +5.6 deg / +12 cm upward arm elevation bias!
    """
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=r"C:\RGBMoCap\characters\passive_marker_man.fbx")
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.view_layer.update()
    mw = arm.matrix_world

    # Standard humanoid A-pose drop (~54 deg around KOTOR +Y)
    R_drop_L = mathutils.Matrix.Rotation(math.radians(-54.0), 3, "Y")
    R_drop_R = mathutils.Matrix.Rotation(math.radians(+54.0), 3, "Y")
    R_col_L = mathutils.Matrix.Rotation(math.radians(-12.0), 3, "Y")
    R_col_R = mathutils.Matrix.Rotation(math.radians(+12.0), 3, "Y")

    mix_ref_world = {}
    for k_name, m_name in BODY_BONE_MAP.items():
        pb = arm.pose.bones[m_name]
        R_m_k = (R_B2K @ (mw @ pb.matrix).to_3x3().normalized())
        dir_m_k = (R_B2K @ ((mw @ pb.tail) - (mw @ pb.head))).normalized()

        if m_name == "mixamorig:LeftShoulder":
            R_base = R_col_L @ R_m_k
            dir_base = R_col_L @ dir_m_k
        elif m_name == "mixamorig:RightShoulder":
            R_base = R_col_R @ R_m_k
            dir_base = R_col_R @ dir_m_k
        elif m_name in LEFT_ARM_BONES:
            R_base = R_drop_L @ R_m_k
            dir_base = R_drop_L @ dir_m_k
        elif m_name in RIGHT_ARM_BONES:
            R_base = R_drop_R @ R_m_k
            dir_base = R_drop_R @ dir_m_k
        else:
            R_base = R_m_k
            dir_base = dir_m_k

        if k_name in KOTOR_DIR_CHILD:
            ch = KOTOR_DIR_CHILD[k_name]
            # Use p_carthbb/s_male02 canonical male geometry for arms so male humanoids have 0 deg arm pitch bias
            ref_pos = carth_world_pos
            if k_name in ref_pos and ch in ref_pos:
                k_dir = (ref_pos[ch] - ref_pos[k_name]).normalized()
                Q_corr = iks.shortest_arc_mat3(dir_base, k_dir)
                R_base = Q_corr @ R_base
        elif k_name in KOTOR_CORONAL_DIR_CHILD:
            ch = KOTOR_CORONAL_DIR_CHILD[k_name]
            ref_pos = carth_world_pos
            if k_name in ref_pos and ch in ref_pos:
                k_dir = (ref_pos[ch] - ref_pos[k_name]).normalized()
                # Project onto coronal XZ plane (pure roll around KOTOR +Y; ZERO sagittal pitch shift!)
                d_xz = mathutils.Vector((dir_base.x, 0.0, dir_base.z))
                k_xz = mathutils.Vector((k_dir.x, 0.0, k_dir.z))
                if d_xz.length > 1e-6 and k_xz.length > 1e-6:
                    Q_corr = iks.shortest_arc_mat3(d_xz.normalized(), k_xz.normalized())
                    R_base = Q_corr @ R_base
        elif k_name in KOTOR_YAW_DIR_CHILD:
            k_par, k_ch = KOTOR_YAW_DIR_CHILD[k_name]
            ref_pos = carth_world_pos
            if k_par in ref_pos and k_ch in ref_pos:
                k_dir = (ref_pos[k_ch] - ref_pos[k_par]).normalized()
                # For leaf toe-box, use its parent foot's Mixamo direction so both share the exact same ±7.5 deg XY alignment!
                if k_name in ("lfoott_g", "rfoott_g"):
                    p_m = BODY_BONE_MAP[k_par]
                    pb_p = arm.pose.bones[p_m]
                    d_ref = (R_B2K @ ((mw @ pb_p.tail) - (mw @ pb_p.head))).normalized()
                else:
                    d_ref = dir_base
                # Project onto horizontal XY plane (pure yaw around KOTOR +Z; ZERO pitch/roll distortion!)
                d_xy = mathutils.Vector((d_ref.x, d_ref.y, 0.0))
                k_xy = mathutils.Vector((k_dir.x, k_dir.y, 0.0))
                if d_xy.length > 1e-6 and k_xy.length > 1e-6:
                    Q_corr = iks.shortest_arc_mat3(d_xy.normalized(), k_xy.normalized())
                    R_base = Q_corr @ R_base

        mix_ref_world[m_name] = R_base

    # Freeze standing hips height to v9 pause1 so v10 pause1 re-grounding NEVER shifts run or untouched clips!
    p1 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v9\root_motion\pause1.fbx")
    if not p1.exists():
        p1 = POLISHED_ROOT / "root_motion" / "pause1.fbx"
    if not p1.exists():
        p1 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v1\root_motion\pause1.fbx")
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(p1))
    p_arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.scene.frame_set(2)
    bpy.context.view_layer.update()
    mix_stand_hips_z = (p_arm.matrix_world @ p_arm.pose.bones["mixamorig:Hips"].head).z
    return mix_ref_world, mix_stand_hips_z


def eval_carth_fk(cb_nodes, cb_topo, local_rots: dict, root_anim_k: mathutils.Vector,
                  s_root_rest: mathutils.Vector, cb_anim_scale: float):
    """Evaluates exact p_carthbb world positions & rotations given s_female02 animation tracks."""
    wpos = {}
    wrot = {}
    for nm in cb_topo:
        nd = cb_nodes[nm]
        par = nd["parent"]
        if par and par in wpos:
            pp, pr = wpos[par], wrot[par]
        else:
            pp, pr = mathutils.Vector((0.0, 0.0, 0.0)), mathutils.Matrix.Identity(3)

        lpos = nd["pos"].copy()
        if nm == "rootdummy":
            lpos = nd["pos"] + (root_anim_k - s_root_rest) * cb_anim_scale

        lrot = local_rots[nm].to_matrix() if nm in local_rots else nd["rot_local"]
        wpos[nm] = pp + (pr @ lpos)
        wrot[nm] = (pr @ lrot).normalized()
    return wpos, wrot


def retarget_clip(
    clip_name: str,
    is_loop: bool,
    mix_ref_world: dict,
    mix_stand_hips_z: float,
    k_nodes: dict,
    k_topo: list,
    k_world_pos: dict,
    k_world_rot: dict,
    cb_nodes: dict,
    cb_topo: list,
    cb_world_pos: dict,
    cb_world_rot: dict,
    cb_anim_scale: float,
    finger_base_zeros: dict,
):
    ip_path = POLISHED_ROOT / "in_place" / f"{clip_name}.fbx"
    rm_path = POLISHED_ROOT / "root_motion" / f"{clip_name}.fbx"
    fbx_path = ip_path if (is_loop and ip_path.exists()) else rm_path

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(fbx_path))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    act = arm.animation_data.action
    f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
    frames = list(range(f0, f1 + 1))
    eval_frames = frames + [f0] if (is_loop and len(frames) >= 4) else frames

    n_k = len(eval_frames)
    times = [k / 30.0 for k in range(n_k)]
    mw = arm.matrix_world

    # Undo p_carthbb's double anim_scale (1.06) multiplication!
    s_root_rest = k_world_pos["rootdummy"]
    scale_h_effective = (s_root_rest.z / max(0.5, mix_stand_hips_z)) / max(0.5, cb_anim_scale)

    bpy.context.scene.frame_set(eval_frames[0])
    bpy.context.view_layer.update()
    hips0_k = R_B2K @ (mw @ arm.pose.bones["mixamorig:Hips"].head)

    # G3: Pre-measure horizontal end-drift on standing one-shots (never on forward_jump)
    # so we smoothly remove linear XY drift and guarantee 0.0cm snap-back in KOTOR/KJK!
    remove_xy_drift = (not is_loop) and (clip_name != "forward_jump") and (n_k >= 2)
    if remove_xy_drift:
        bpy.context.scene.frame_set(eval_frames[-1])
        bpy.context.view_layer.update()
        hips_end_k = R_B2K @ (mw @ arm.pose.bones["mixamorig:Hips"].head)
        end_dx_raw = scale_h_effective * (hips_end_k.x - hips0_k.x)
        end_dy_raw = scale_h_effective * (hips_end_k.y - hips0_k.y)
    else:
        end_dx_raw = 0.0
        end_dy_raw = 0.0

    root_trans_gltf = []
    bone_quats_gltf = {k_name: [] for k_name in ALL_ANIM_KOTOR_BONES}
    prev_k_q = {}
    foot_trace = []  # (lfoot_y, lfoot_z, rfoot_y, rfoot_z) for exact snd_footstep detection!

    is_seated = clip_name in SEATED_FLOOR_CLIPS
    q_ident = mathutils.Quaternion((1.0, 0.0, 0.0, 0.0))

    # Use p_carthbb (= s_male02 = pmbam = pmbim 0.0 deg canonical male rest!) for ALL body bones!
    # Eliminates s_female02's baked female rest offsets: neck_g -10.0 deg forward hunch,
    # lthigh_g +3.3 deg / lshin_g -6.0 deg leg bend, rootdummy -1.2 deg yaw, and 18.6 deg wrist twist!
    USE_CARTH_REST_BONES = set(BODY_BONE_MAP.keys())
    COLLAR_BONES = {"lcollar_g", "rcollar_g"}
    use_calibrated_hinge = clip_name in CALIBRATED_HINGE_CLIPS
    is_stand_plant = clip_name in STAND_PLANT_CLIPS
    is_run_untouched = (clip_name == "run")
    knee_frames = {
        "lshin_g": (_knee_segment_frame_xz(cb_nodes["lshin_g"]["pos"]), _knee_segment_frame_xz(cb_nodes["lfoot_g"]["pos"]), "lfoot_g"),
        "rshin_g": (_knee_segment_frame_xz(cb_nodes["rshin_g"]["pos"]), _knee_segment_frame_xz(cb_nodes["rfoot_g"]["pos"]), "rfoot_g"),
    }
    # Precompute exact local horizontal forward axes for lfoot_g/rfoot_g from flat p_carthbb rest pose
    foot_fwd_local = {}
    for _fn, _tn in (("lfoot_g", "lfoott_g"), ("rfoot_g", "rfoott_g")):
        _fw = cb_world_pos[_tn] - cb_world_pos[_fn]
        _fw.z = 0.0
        _fw.normalize()
        foot_fwd_local[_fn] = (cb_world_rot[_fn].transposed() @ _fw).normalized()
    # Exact p_carthbb rest ankle-to-sole vertical thickness (lfoot_g.z=143.30mm, min_z=-2.06mm -> 145.36mm; rfoot_g -> 145.87mm)
    SOLE_OFFSET_Z = {"lfoot_g": 0.14536, "rfoot_g": 0.14587}

    for k_idx, fr in enumerate(eval_frames):
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()

        hips_k = R_B2K @ (mw @ arm.pose.bones["mixamorig:Hips"].head)
        u_lin = k_idx / max(1.0, float(n_k - 1))
        dx = scale_h_effective * (hips_k.x - hips0_k.x) - (end_dx_raw * u_lin if remove_xy_drift else 0.0)
        dy = scale_h_effective * (hips_k.y - hips0_k.y) - (end_dy_raw * u_lin if remove_xy_drift else 0.0)
        dz = scale_h_effective * (hips_k.z - mix_stand_hips_z)
        root_local_k = mathutils.Vector((s_root_rest.x + dx, s_root_rest.y + dy, s_root_rest.z + dz))

        # 1. Body FK retarget (calibrated to p_carthbb arms/wrists + damped collars!)
        frame_local_q = {}
        cur_world_rot = {}
        for k_name in k_topo:
            nd = k_nodes[k_name]
            p_name = nd["parent"]
            R_parent_w = cur_world_rot[p_name] if (p_name and p_name in cur_world_rot) else mathutils.Matrix.Identity(3)

            if k_name in BODY_BONE_MAP:
                m_name = BODY_BONE_MAP[k_name]
                R_mix_w_k = R_B2K @ (mw @ arm.pose.bones[m_name].matrix).to_3x3().normalized()
                D_world = (R_mix_w_k @ mix_ref_world[m_name].transposed()).normalized()

                R_rest_use = cb_world_rot[k_name] if (k_name in USE_CARTH_REST_BONES and k_name in cb_world_rot) else k_world_rot[k_name]
                R_target_w = (D_world @ R_rest_use).normalized()
                R_local = R_parent_w.transposed() @ R_target_w
                if k_name in COLLAR_BONES:
                    # Damp ONLY the parent-relative local collar shrug (0.30) — 100% invariant to 90/180-deg body turns!
                    R_local_rest = cb_nodes[k_name]["rot_local"] if k_name in cb_nodes else nd["rot_local"]
                    q_shrug = (R_local_rest.transposed() @ R_local).to_quaternion().normalized()
                    if q_shrug.w < 0.0:
                        q_shrug = -q_shrug
                    R_shrug_damped = q_ident.slerp(q_shrug, 0.30).normalized().to_matrix()
                    R_local = (R_local_rest @ R_shrug_damped).normalized()
                    R_target_w = (R_parent_w @ R_local).normalized()
                if k_name in ("lshin_g", "rshin_g"):
                    e_kn = R_local.to_euler("XYZ")
                    flex = e_kn.x
                    if is_stand_plant:
                        # v11: On standing poses, preserve p_carthbb's exact rest knee local Y (-1.5d L / +1.5d R,
                        # matching Stock s_male02 pause1 rshin_g=+1.54d!) so the skinned torso/legs knee-pad and boot-shaft
                        # meshes have ZERO sideways knock-knee step and drop straight into the flat planted boots!
                        rest_kn_y = cb_nodes[k_name]["q_local"].to_euler("XYZ").y
                        R_local = mathutils.Euler((flex, rest_kn_y, 0.0), "XYZ").to_matrix()
                        R_target_w = (R_parent_w @ R_local).normalized()
                    elif use_calibrated_hinge:
                        # v10: On walk, anatomical 1-DOF sagittal hinge in thigh/shin segment frames + 2-iter Newton
                        A_th, A_sh, foot_name = knee_frames[k_name]
                        f_pos = cb_nodes[foot_name]["pos"]
                        R_old_hinge = mathutils.Euler((flex, 0.0, 0.0), "XYZ").to_matrix()
                        F_mat = R_parent_w @ A_th
                        b_vec = A_sh.transposed() @ f_pos
                        v_old = R_parent_w @ R_old_hinge @ f_pos
                        theta = flex
                        for _ in range(2):
                            c_vec = mathutils.Matrix.Rotation(theta, 3, "X") @ b_vec
                            err_y = (F_mat @ c_vec).y - v_old.y
                            deriv_y = (F_mat @ mathutils.Vector((1.0, 0.0, 0.0)).cross(c_vec)).y
                            if abs(deriv_y) > 0.10:
                                theta -= err_y / deriv_y
                        theta = max(flex - math.radians(1.0), min(flex + math.radians(1.0), theta))
                        R_local = (A_th @ mathutils.Matrix.Rotation(theta, 3, "X") @ A_sh.transposed()).normalized()
                        R_target_w = (R_parent_w @ R_local).normalized()
                    else:
                        # Retain exact v9 1-DOF branch for run, seated, injured, and stealth clips
                        kz = max(math.radians(-6.0), min(math.radians(6.0), e_kn.z)) if is_seated else 0.0
                        R_local = mathutils.Euler((flex, 0.0, kz), "XYZ").to_matrix()
                        R_target_w = (R_parent_w @ R_local).normalized()
                if k_name in ("lfoott_g", "rfoott_g") and not is_run_untouched:
                    if is_stand_plant:
                        # Planted standing clips: exact coplanar flat toe-box (0 deg roll/pitch/twist)
                        R_local = cb_nodes[k_name]["rot_local"]
                    else:
                        # Locomotion/action clips: 1-DOF sagittal toe hinge only (eliminates ±9 deg banana-shoe twist!)
                        e_toe = R_local.to_euler("XYZ")
                        tx = max(math.radians(-25.0), min(math.radians(35.0), e_toe.x))
                        R_local = mathutils.Euler((tx, 0.0, 0.0), "XYZ").to_matrix()
                    R_target_w = (R_parent_w @ R_local).normalized()
                q_local = R_local.to_quaternion().normalized()
                cur_world_rot[k_name] = R_target_w
                frame_local_q[k_name] = q_local
            else:
                # Preserve exact p_carthbb static intermediate bone rotations if present (e.g. rbicepl_g)
                r_use = cb_nodes[k_name]["rot_local"] if k_name in cb_nodes else nd["rot_local"]
                cur_world_rot[k_name] = (R_parent_w @ r_use).normalized()

        # 2. Calibrated 2-Phalanx KOTOR Finger & Thumb Mapper (ZERO double-curl!)
        # For half-open loop closing frame (k_idx == n_k - 1), match frame 0 cleanly
        k_eff = 0 if (is_loop and k_idx == n_k - 1) else k_idx
        n_eff = len(frames)

        for side_full, fname, b_name, t_name in FINGER_PAIRS:
            q1 = arm.pose.bones[f"mixamorig:{side_full}Hand{fname}1"].rotation_quaternion.normalized()
            q2 = arm.pose.bones[f"mixamorig:{side_full}Hand{fname}2"].rotation_quaternion.normalized()
            q3 = arm.pose.bones[f"mixamorig:{side_full}Hand{fname}3"].rotation_quaternion.normalized()
            f1, s1 = decompose_mixamo_ordinary_finger(q1)
            f2, _ = decompose_mixamo_ordinary_finger(q2)
            f3, _ = decompose_mixamo_ordinary_finger(q3)

            preset_name, gw = iks.get_hand_preset_weight(clip_name, side_full, k_eff, n_eff)
            if clip_name == "lhandchop" and side_full == "Right" and preset_name == "forearm_wrap":
                preset_name = "forearm_wrap_bracer"  # Wider wrap clearing Carth's thick 5cm leather bracer!
            if preset_name is not None and gw > 1e-4:
                pf1, pf2, pf3 = [math.radians(x) for x in iks.HAND_PRESETS_DEG[preset_name][fname]]
                f1 = (1.0 - gw) * f1 + gw * pf1
                f2 = (1.0 - gw) * f2 + gw * pf2
                f3 = (1.0 - gw) * f3 + gw * pf3
                s1 *= (1.0 - gw)

            # Map Mixamo anatomical curls to exact KOTOR 2-phalanx curls (0 = ruler straight!)
            k_base_curl = max(math.radians(-8.0), min(math.radians(86.0), f1))
            k_tip_curl = max(math.radians(0.0), min(math.radians(90.0), 0.72 * f2 + 0.32 * f3))
            # Splay sign: Mixamo +Z splays Right toward pinky / Left toward index; KOTOR +X splays toward index
            s_sign = 1.0 if side_full == "Left" else -1.0
            k_splay = max(math.radians(-10.0), min(math.radians(10.0), s_sign * s1 * 0.50))

            q_b = (
                finger_base_zeros[b_name]
                @ mathutils.Quaternion((0.0, 1.0, 0.0), -k_base_curl)
                @ mathutils.Quaternion((1.0, 0.0, 0.0), k_splay)
            ).normalized()
            # Tip rest is pure RotY(-36..-46 deg), so outputting RotY(-k_tip_curl) directly cancels rest curl!
            q_t = mathutils.Quaternion((0.0, 1.0, 0.0), -k_tip_curl).normalized()

            frame_local_q[b_name] = q_b
            frame_local_q[t_name] = q_t

        # Thumbs: anchored to p_carthbb's exact rest frame (including rthumbt_g +24 deg X!)
        # Measured on p_carthbb: local +Y curls thumb INWARD across palm!
        for side_full, tb_name, tt_name in THUMB_PAIRS:
            q_tb_rest = cb_nodes[tb_name]["q_local"]
            q_tt_rest = cb_nodes[tt_name]["q_local"]

            preset_name, gw = iks.get_hand_preset_weight(clip_name, side_full, k_eff, n_eff)
            if clip_name == "lhandchop" and side_full == "Right" and preset_name == "forearm_wrap":
                preset_name = "forearm_wrap_bracer"
            # Extract smooth scalar flexion from Mixamo Thumb1/Thumb2 (+X = inward curl)
            m_t1 = arm.pose.bones[f"mixamorig:{side_full}HandThumb1"].rotation_quaternion.normalized().to_euler("XYZ")
            m_t2 = arm.pose.bones[f"mixamorig:{side_full}HandThumb2"].rotation_quaternion.normalized().to_euler("XYZ")
            # Rest KOTOR thumb base is already ~24 deg curled; map incremental curl cleanly
            raw_b_deg = max(8.0, min(55.0, 22.0 + math.degrees(m_t1.x) * 0.65))
            raw_t_deg = max(0.0, min(45.0, math.degrees(m_t2.x) * 0.70))

            if preset_name is not None and gw > 1e-4:
                pb_deg, pt_deg = iks.HAND_PRESETS_DEG[preset_name]["thumb"]
                b_deg = (1.0 - gw) * raw_b_deg + gw * pb_deg
                t_deg = (1.0 - gw) * raw_t_deg + gw * pt_deg
            else:
                b_deg = raw_b_deg
                t_deg = raw_t_deg

            delta_b_rad = math.radians(b_deg - 24.0)
            delta_t_rad = math.radians(t_deg)
            q_tb = (q_tb_rest @ mathutils.Quaternion((0.0, 1.0, 0.0), delta_b_rad)).normalized()
            q_tt = (q_tt_rest @ mathutils.Quaternion((0.0, 1.0, 0.0), delta_t_rad)).normalized()

            frame_local_q[tb_name] = q_tb
            frame_local_q[tt_name] = q_tt

        # 3. Evaluate exact p_carthbb FK + v11 Standing Flat-Boot Planting & Equalized Grounding!
        cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)

        if is_stand_plant:
            def _lock_standing_feet_flat(wp_cur, wr_cur):
                for _sh, _fn, _tn in (("lshin_g", "lfoot_g", "lfoott_g"), ("rshin_g", "rfoot_g", "rfoott_g")):
                    _fc = wr_cur[_fn] @ foot_fwd_local[_fn]
                    _fc.z = 0.0
                    _fr = cb_world_rot[_fn] @ foot_fwd_local[_fn]
                    _fr.z = 0.0
                    if _fc.length > 1e-6 and _fr.length > 1e-6:
                        _fc.normalize()
                        _fr.normalize()
                        _dyaw = math.atan2(_fr.x * _fc.y - _fr.y * _fc.x, _fr.x * _fc.x + _fr.y * _fc.y)
                    else:
                        _dyaw = 0.0
                    _R_flat_w = (mathutils.Matrix.Rotation(_dyaw, 3, "Z") @ cb_world_rot[_fn]).normalized()
                    frame_local_q[_fn] = (wr_cur[_sh].transposed() @ _R_flat_w).to_quaternion().normalized()
                    frame_local_q[_tn] = cb_nodes[_tn]["q_local"].copy()

            # 3A. Lock BOTH boots dead-flat (0.00 deg world roll, 0.00 deg world pitch, exact calibrated yaw)
            _lock_standing_feet_flat(cb_wp, cb_wr)
            cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)

            # 3B. Equalize planted L/R sole Z to < 0.2 mm by subtly flexing the lower leg while holding ankle Y fixed!
            sole_l = cb_wp["lfoot_g"].z - SOLE_OFFSET_Z["lfoot_g"]
            sole_r = cb_wp["rfoot_g"].z - SOLE_OFFSET_Z["rfoot_g"]
            dz_lr = sole_l - sole_r
            if abs(dz_lr) > 0.0003:
                # Flex the LOWER leg slightly to bring its sole UP to match the higher leg (never risks hyperextension!)
                if dz_lr < 0.0:
                    adj_th, adj_sh, adj_ft = "lthigh_g", "lshin_g", "lfoot_g"
                    dz_need = -dz_lr
                else:
                    adj_th, adj_sh, adj_ft = "rthigh_g", "rshin_g", "rfoot_g"
                    dz_need = +dz_lr

                R_pel_w = cb_wr["pelvis_g"]
                R_th0_l = frame_local_q[adj_th].to_matrix()
                R_sh0_l = frame_local_q[adj_sh].to_matrix()
                rest_kn_y_a = cb_nodes[adj_sh]["q_local"].to_euler("XYZ").y
                theta0 = R_sh0_l.to_euler("XYZ").x
                p_hip = cb_wp[adj_th]
                v_sh_loc = cb_nodes[adj_sh]["pos"]
                v_ft_loc = cb_nodes[adj_ft]["pos"]
                tgt_y = cb_wp[adj_ft].y
                tgt_z = cb_wp[adj_ft].z + min(0.025, dz_need)

                def _eval_leg_yz(d_th, d_sh):
                    R_th_w = (mathutils.Matrix.Rotation(d_th, 3, "X") @ (R_pel_w @ R_th0_l)).normalized()
                    R_sh_l = mathutils.Euler((theta0 + d_sh, rest_kn_y_a, 0.0), "XYZ").to_matrix()
                    R_sh_w = (R_th_w @ R_sh_l).normalized()
                    p_ft = p_hip + (R_th_w @ v_sh_loc) + (R_sh_w @ v_ft_loc)
                    return p_ft.y, p_ft.z, R_th_w, R_sh_l

                d_th, d_sh = 0.0, 0.0
                eps_j = 1e-4
                for _ in range(5):
                    cy, cz, _, _ = _eval_leg_yz(d_th, d_sh)
                    ey, ez = tgt_y - cy, tgt_z - cz
                    if abs(ey) < 5e-5 and abs(ez) < 5e-5:
                        break
                    y_t, z_t, _, _ = _eval_leg_yz(d_th + eps_j, d_sh)
                    y_s, z_s, _, _ = _eval_leg_yz(d_th, d_sh + eps_j)
                    j11, j12 = (y_t - cy) / eps_j, (y_s - cy) / eps_j
                    j21, j22 = (z_t - cz) / eps_j, (z_s - cz) / eps_j
                    # Damped 2x2 solve (Levenberg-Marquardt) for rock-solid convergence even near straight knees!
                    lam = 1e-4
                    a11 = j11 * j11 + j21 * j21 + lam
                    a12 = j11 * j12 + j21 * j22
                    a22 = j12 * j12 + j22 * j22 + lam
                    b1 = j11 * ey + j21 * ez
                    b2 = j12 * ey + j22 * ez
                    det = a11 * a22 - a12 * a12
                    if abs(det) < 1e-12:
                        break
                    step_t = (a22 * b1 - a12 * b2) / det
                    step_s = (-a12 * b1 + a11 * b2) / det
                    d_th = max(math.radians(-6.0), min(math.radians(8.0), d_th + step_t))
                    d_sh = max(math.radians(-14.0), min(math.radians(2.0), d_sh + step_s))
                    # Never hyperextend knee beyond -2.0 deg
                    if (theta0 + d_sh) > math.radians(-2.0):
                        d_sh = math.radians(-2.0) - theta0

                _, _, R_th_w_new, R_sh_l_new = _eval_leg_yz(d_th, d_sh)
                frame_local_q[adj_th] = (R_pel_w.transposed() @ R_th_w_new).to_quaternion().normalized()
                frame_local_q[adj_sh] = R_sh_l_new.to_quaternion().normalized()
                cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)
                _lock_standing_feet_flat(cb_wp, cb_wr)
                cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)

            # 3C. Seat BOTH equalized flat boot soles flush onto Z = -2.0 mm (matches p_carthbb rest -2.06 mm & Stock!)
            min_sole_exact = min(
                cb_wp["lfoot_g"].z - SOLE_OFFSET_Z["lfoot_g"],
                cb_wp["rfoot_g"].z - SOLE_OFFSET_Z["rfoot_g"],
            )
            z_delta_exact = (-0.0020 - min_sole_exact) / max(0.5, cb_anim_scale)
            root_local_k = mathutils.Vector((root_local_k.x, root_local_k.y, root_local_k.z + z_delta_exact))
            cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)
        elif clip_name == "meditate":
            boot_min_z = min(
                cb_wp["lfoott_g"].z - 0.042,
                cb_wp["rfoott_g"].z - 0.042,
                cb_wp["lfoot_g"].z - 0.105,
                cb_wp["rfoot_g"].z - 0.105,
            )
            butt_min_z = cb_wp["pelvis_g"].z - 0.155
            # Target grounding: never let boots go below 0.0, and lower toward 0.0 while both stay >= 0!
            lowest_safe = min(boot_min_z, butt_min_z)
            if lowest_safe < 0.0:
                lift_k = (-boot_min_z if boot_min_z < 0.0 else -lowest_safe) / max(0.5, cb_anim_scale)
                root_local_k = mathutils.Vector((root_local_k.x, root_local_k.y, root_local_k.z + lift_k))
                cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)
            elif lowest_safe > 0.008:
                drop_k = min(boot_min_z, butt_min_z) / max(0.5, cb_anim_scale)
                root_local_k = mathutils.Vector((root_local_k.x, root_local_k.y, root_local_k.z - drop_k))
                cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)
        else:
            ankle_clear = 0.115 if is_seated else 0.140
            toe_clear = 0.030
            min_sole_z = min(
                cb_wp["lfoott_g"].z - toe_clear,
                cb_wp["rfoott_g"].z - toe_clear,
                cb_wp["lfoot_g"].z - ankle_clear,
                cb_wp["rfoot_g"].z - ankle_clear,
            )
            if min_sole_z < 0.0:
                lift_k = (-min_sole_z) / max(0.5, cb_anim_scale)
                root_local_k = mathutils.Vector((root_local_k.x, root_local_k.y, root_local_k.z + lift_k))
                cb_wp, cb_wr = eval_carth_fk(cb_nodes, cb_topo, frame_local_q, root_local_k, s_root_rest, cb_anim_scale)

        # 4. Phase B: Shared Target-Space 2-Bone Arm IK directly in p_carthbb World Space!
        if clip_name in ARM_IK_CLIPS:
            head_up_local = cb_world_rot["head_g"].transposed() @ mathutils.Vector((0.0, 0.0, 1.0))
            pts = {
                "hips":     cb_wp["rootdummy"],
                "spine":    cb_wp["torso_g"],
                "chest":    cb_wp["torsoupr_g"],
                "neck":     cb_wp["neck_g"],
                "head":     cb_wp["head_g"],
                "head_top": cb_wp["head_g"] + (cb_wr["head_g"] @ head_up_local) * 0.16,
                "l_sh":     cb_wp["lbicep_g"],
                "l_el":     cb_wp["lforearm_g"],
                "l_wr":     cb_wp["lhand_g"],
                "r_sh":     cb_wp["rbicep_g"],
                "r_el":     cb_wp["rforearm_g"],
                "r_wr":     cb_wp["rhand_g"],
                "l_thigh":  cb_wp["lthigh_g"],
                "l_knee":   cb_wp["lshin_g"],
                "r_thigh":  cb_wp["rthigh_g"],
                "r_knee":   cb_wp["rshin_g"],
                "l_foot":   cb_wp["lfoot_g"],
                "r_foot":   cb_wp["rfoot_g"],
            }

            body_up = mathutils.Vector((0.0, 0.0, 1.0))
            if clip_name in CANONICAL_FWD_AIM_CLIPS:
                body_fwd = mathutils.Vector((0.0, 1.0, 0.0))
                body_right = mathutils.Vector((1.0, 0.0, 0.0))
            else:
                lr_h = pts["r_thigh"] - pts["l_thigh"]; lr_h.z = 0.0
                lr_s = pts["r_sh"] - pts["l_sh"]; lr_s.z = 0.0
                lr = lr_h.normalized() * 0.60 + lr_s.normalized() * 0.40
                lr.z = 0.0
                body_right = lr.normalized() if lr.length > 1e-4 else mathutils.Vector((1.0, 0.0, 0.0))
                body_fwd = body_up.cross(body_right).normalized()

            # Exact Carth weapon & hand direction vectors in KOTOR world space!
            r_hand_dir = (cb_wp["rbfngrb_g"] - cb_wp["rhand_g"]).normalized()
            l_hand_dir = (cb_wp["lbfngrb_g"] - cb_wp["lhand_g"]).normalized()
            # Blaster barrel = +Y of rhand/lhand socket; top of blaster = +Z of rhand/lhand socket!
            r_weapon_fwd = (cb_wr["rhand"] @ mathutils.Vector((0.0, 1.0, 0.0))).normalized()
            l_weapon_fwd = (cb_wr["lhand"] @ mathutils.Vector((0.0, 1.0, 0.0))).normalized()
            r_hand_up = (cb_wr["rhand"] @ mathutils.Vector((0.0, 0.0, 1.0))).normalized()
            l_hand_up = (cb_wr["lhand"] @ mathutils.Vector((0.0, 0.0, 1.0))).normalized()
            r_hilt_down = -(cb_wr["rhand"] @ mathutils.Vector((0.0, 0.0, 1.0))).normalized()
            r_fa_ax = (pts["r_wr"] - pts["r_el"]).normalized()
            l_fa_ax = (pts["l_wr"] - pts["l_el"]).normalized()
            r_palm_vec = cb_wp["rhand"] - cb_wp["rhand_g"]
            l_palm_vec = cb_wp["lhand"] - cb_wp["lhand_g"]

            cons = iks.compute_clip_arm_constraints(
                clip_name, k_eff, n_eff, pts, body_fwd, body_right, body_up,
                iks.CARTH_RIG_PROFILE,
                R_r_wr_w=cb_wr["rhand_g"],
                R_l_wr_w=cb_wr["lhand_g"],
                r_weapon_fwd=r_weapon_fwd,
                l_weapon_fwd=l_weapon_fwd,
                r_hilt_down=r_hilt_down,
                r_forearm_axis=r_fa_ax,
                l_forearm_axis=l_fa_ax,
                r_hand_dir=r_hand_dir,
                l_hand_dir=l_hand_dir,
                r_hand_up=r_hand_up,
                l_hand_up=l_hand_up,
                r_palm_vec=r_palm_vec,
                l_palm_vec=l_palm_vec,
                apply_additive_twirl=False,  # Layer 1 ALREADY baked ONE smooth 360-deg twirl on g4w1!
            )

            solved_el = {"Right": pts["r_el"].copy(), "Left": pts["l_el"].copy()}
            solved_wr = {"Right": pts["r_wr"].copy(), "Left": pts["l_wr"].copy()}
            solved_r_sock = cb_wp["rhand"].copy()
            solved_r_hilt_down = r_hilt_down.copy()

            side_bones = {
                "Right": ("rcollar_g", "rbicep_g", "rbicepl_g", "rforearm_g", "rhand_g"),
                "Left":  ("lcollar_g", "lbicep_g", "lbicepl_g", "lforearm_g", "lhand_g"),
            }

            for order_pass in (0, 1):
                for side in ("Right", "Left"):
                    c = cons.get(side)
                    if not c or c.get("order", 0) != order_pass:
                        continue
                    col_n, sh_n, shl_n, el_n, wr_n = side_bones[side]
                    p_sh = pts["r_sh" if side == "Right" else "l_sh"]
                    p_el = pts["r_el" if side == "Right" else "l_el"]
                    p_wr = pts["r_wr" if side == "Right" else "l_wr"]
                    R_sh = cb_wr[sh_n]
                    R_el = cb_wr[el_n]
                    R_wr = cb_wr[wr_n]

                    tgt_wr = c.get("target_wr")
                    w_align_from = c.get("wrist_align_from")
                    w_align_to = c.get("wrist_align_to")
                    w_align_w = c.get("wrist_align_w", 0.0)
                    t_wr_rot = c.get("target_wr_rot")
                    t_wr_rot_w = c.get("target_wr_rot_w", 0.0)
                    if "dynamic" in c:
                        dyn = c["dynamic"]
                        if dyn == "l_forearm_tap":
                            tgt_wr = iks.resolve_dynamic_target(
                                dyn, solved_el["Left"], solved_wr["Left"], body_up, body_right,
                                solved_r_hilt_down, iks.CARTH_RIG_PROFILE,
                            )
                            tap_pt = solved_el["Left"].lerp(solved_wr["Left"], 0.56) + body_up * (iks.CARTH_RIG_PROFILE["forearm_r"] + 0.015)
                            w_align_from = r_hand_dir
                            w_align_to = (tap_pt - tgt_wr).normalized()
                            w_align_w = 0.85 * c.get("weight", 1.0)
                        elif dyn == "l_wrist_cradle_carth":
                            l_el_s, l_wr_s = solved_el["Left"], solved_wr["Left"]
                            l_ax_s = (l_wr_s - l_el_s).normalized()
                            up_p = body_up - l_ax_s * body_up.dot(l_ax_s)
                            up_p = up_p.normalized() if up_p.length > 1e-4 else body_fwd.copy()
                            left_p = up_p.cross(l_ax_s).normalized()
                            l_cuff = l_el_s.lerp(l_wr_s, 0.86)
                            fing_wrap = (left_p * 0.96 + up_p * 0.28).normalized()
                            # Place right wrist cleanly under-right (-7.2cm up_p, -3.5cm left_p) so palm hugs underside & fingers wrap outer-left wall (ZERO bracer clip!)
                            tgt_wr = l_cuff - up_p * 0.072 - left_p * 0.035
                            t_wr_rot = iks.build_wrist_rot_for_socket(R_wr, r_hand_dir, r_hand_up, fing_wrap, l_ax_s)
                            t_wr_rot_w = 0.95 * c.get("weight", 1.0)
                        elif dyn == "r_saber_lower_hilt":
                            hilt_up = (-solved_r_hilt_down).normalized()
                            l_fing_raw = body_fwd * 0.72 + body_right * 0.68
                            l_fing_tgt = l_fing_raw - hilt_up * l_fing_raw.dot(hilt_up)
                            l_fing_tgt = l_fing_tgt.normalized() if l_fing_tgt.length > 1e-4 else body_fwd.copy()
                            R_l_grip = iks.build_wrist_rot_for_socket(R_wr, l_hand_dir, l_hand_up, l_fing_tgt, hilt_up)
                            l_palm_rot = R_l_grip @ cb_nodes["lhand"]["pos"]
                            tgt_wr = iks.resolve_dynamic_target(
                                dyn, solved_el["Right"], solved_wr["Right"], body_up, body_right,
                                solved_r_hilt_down, iks.CARTH_RIG_PROFILE,
                                p_prim_palm=solved_r_sock, sec_palm_vec=l_palm_rot,
                            )
                            t_wr_rot = R_l_grip
                            t_wr_rot_w = 0.94 * c.get("weight", 1.0)
                        else:
                            tgt_wr = iks.resolve_dynamic_target(
                                dyn, solved_el["Right"], solved_wr["Right"], body_up, body_right,
                                solved_r_hilt_down, iks.CARTH_RIG_PROFILE,
                                p_prim_palm=solved_r_sock, sec_palm_vec=l_palm_vec,
                            )

                    R_sh_o, R_el_o, R_wr_o, p_el_o, p_wr_o = iks.solve_two_bone_arm_ik(
                        p_sh, p_el, p_wr, tgt_wr, R_sh, R_el, R_wr,
                        pole_hint=c.get("pole_hint"),
                        pole_hint_w=c.get("pole_hint_w", 0.28),
                        weight=c.get("weight", 1.0),
                        wrist_delta_world=c.get("wrist_delta_world"),
                        wrist_align_from=w_align_from,
                        wrist_align_to=w_align_to,
                        wrist_align_w=w_align_w,
                        wrist_up_from=c.get("wrist_up_from"),
                        wrist_up_to=c.get("wrist_up_to"),
                        wrist_up_w=c.get("wrist_up_w", 0.0),
                        target_wr_rot=t_wr_rot,
                        target_wr_rot_w=t_wr_rot_w,
                    )

                    R_col_w = cb_wr[col_n]
                    frame_local_q[sh_n] = (R_col_w.transposed() @ R_sh_o).to_quaternion().normalized()
                    R_shl_w = (R_sh_o @ cb_nodes[shl_n]["rot_local"]).normalized()
                    frame_local_q[el_n] = (R_shl_w.transposed() @ R_el_o).to_quaternion().normalized()
                    frame_local_q[wr_n] = (R_el_o.transposed() @ R_wr_o).to_quaternion().normalized()

                    solved_el[side] = p_el_o
                    solved_wr[side] = p_wr_o
                    if side == "Right":
                        Q_wr_delta = R_wr_o @ R_wr.transposed()
                        solved_r_hilt_down = (Q_wr_delta @ r_hilt_down).normalized()
                        solved_r_sock = p_wr_o + (R_wr_o @ cb_nodes["rhand"]["pos"])

        # Store root translation & hemisphere-continuous bone quaternions in glTF coords
        foot_trace.append((cb_wp["lfoot_g"].y, cb_wp["lfoot_g"].z, cb_wp["rfoot_g"].y, cb_wp["rfoot_g"].z))
        root_trans_gltf.append(kotor_to_gltf_vec3(root_local_k))
        for k_name in ALL_ANIM_KOTOR_BONES:
            q_loc = frame_local_q[k_name].normalized()
            if k_name in prev_k_q and q_loc.dot(prev_k_q[k_name]) < 0.0:
                q_loc = -q_loc
            prev_k_q[k_name] = q_loc.copy()
            bone_quats_gltf[k_name].append(kotor_wxyz_to_gltf_xyzw(q_loc))

    # Emit canonical p_carthbb rest tracks for structural carrier bones (especially `pelvis_g`)
    # so KJK's `held_nodes(ir, pause1)` never freezes JA BOTH_STAND1's pelvis/carrier pose over us!
    n_out = len(times)
    for c_name in CANONICAL_REST_CARRIER_BONES:
        if c_name in cb_nodes and c_name not in bone_quats_gltf:
            q_rest = cb_nodes[c_name]["rot_local"].to_quaternion().normalized()
            if q_rest.w < 0.0:
                q_rest = -q_rest
            q_gltf = kotor_wxyz_to_gltf_xyzw(q_rest)
            bone_quats_gltf[c_name] = [q_gltf] * n_out

    out_name = KOTOR_NAME_REMAP.get(clip_name, clip_name)

    # G1: Auto-detect exact L & R flat-foot plant timestamps for locomotion snd_footstep events!
    footstep_times = []
    if out_name in LOCO_FOOTSTEP_CLIPS and len(foot_trace) >= 6:
        ly = [ft[0] for ft in foot_trace[:-1]]
        lz = [ft[1] for ft in foot_trace[:-1]]
        ry = [ft[2] for ft in foot_trace[:-1]]
        rz = [ft[3] for ft in foot_trace[:-1]]
        def detect_strike_t(ys, zs):
            zmin = min(zs)
            best_k, best_s = 0, -999.0
            for kk in range(len(ys)):
                s = ys[kk] - 2.5 * (zs[kk] - zmin)
                if s > best_s:
                    best_s = s
                    best_k = kk
            # +1 frame after heel touch = crisp flat-foot audible plant
            kk_plant = min(len(times) - 2, best_k + 1)
            return times[kk_plant]
        footstep_times = sorted([detect_strike_t(ly, lz), detect_strike_t(ry, rz)])

    return {
        "name": out_name,
        "src_clip": clip_name,
        "length": times[-1],
        "times": times,
        "root_trans_gltf": root_trans_gltf,
        "bone_quats_gltf": bone_quats_gltf,
        "footstep_times": footstep_times,
    }


def inject_animations_into_glb_and_toml(base_glb: Path, base_toml: Path, anim_records: list,
                                        out_glb: Path, out_toml: Path):
    """Losslessly injects new/overridden animations into s_female02.glb and s_female02.kjkmdl.toml."""
    raw = base_glb.read_bytes()
    magic, version, total_len = struct.unpack("<4sII", raw[:12])
    assert magic == b"glTF"
    j_len, j_type = struct.unpack("<II", raw[12:20])
    assert j_type == 0x4E4F534A
    gltf = json.loads(raw[20:20 + j_len].decode("utf-8"))
    b_off = 20 + j_len
    b_len, b_type = struct.unpack("<II", raw[b_off:b_off + 8])
    assert b_type == BIN_CHUNK
    bin_buf = bytearray(raw[b_off + 8:b_off + 8 + b_len])

    node_idx_by_name = {n["name"]: i for i, n in enumerate(gltf["nodes"]) if "name" in n}

    def append_buffer_data(raw_bytes: bytes, comp_type: int, acc_type: str, count: int,
                           min_vals=None, max_vals=None) -> int:
        while len(bin_buf) % 4 != 0:
            bin_buf.append(0)
        offset = len(bin_buf)
        bin_buf.extend(raw_bytes)
        bv_idx = len(gltf["bufferViews"])
        gltf["bufferViews"].append({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": len(raw_bytes),
        })
        acc = {
            "bufferView": bv_idx,
            "componentType": comp_type,
            "count": count,
            "type": acc_type,
        }
        if min_vals is not None:
            acc["min"] = min_vals
        if max_vals is not None:
            acc["max"] = max_vals
        acc_idx = len(gltf["accessors"])
        gltf["accessors"].append(acc)
        return acc_idx

    replace_names = {a["name"].lower() for a in anim_records}
    existing_anims = [a for a in gltf.get("animations", []) if a.get("name", "").lower() not in replace_names]

    for rec in anim_records:
        times = rec["times"]
        n_t = len(times)
        t_bytes = struct.pack(f"<{n_t}f", *times)
        t_acc = append_buffer_data(t_bytes, 5126, "SCALAR", n_t, [float(times[0])], [float(times[-1])])

        channels = []
        samplers = []

        if "rootdummy" in node_idx_by_name:
            flat_t = [c for v in rec["root_trans_gltf"] for c in v]
            v_bytes = struct.pack(f"<{len(flat_t)}f", *flat_t)
            v_acc = append_buffer_data(v_bytes, 5126, "VEC3", n_t)
            s_idx = len(samplers)
            samplers.append({"input": t_acc, "interpolation": "LINEAR", "output": v_acc})
            channels.append({
                "sampler": s_idx,
                "target": {"node": node_idx_by_name["rootdummy"], "path": "translation"},
            })

        for k_name, quats in rec["bone_quats_gltf"].items():
            if k_name not in node_idx_by_name:
                continue
            flat_q = [c for q in quats for c in q]
            q_bytes = struct.pack(f"<{len(flat_q)}f", *flat_q)
            q_acc = append_buffer_data(q_bytes, 5126, "VEC4", n_t)
            s_idx = len(samplers)
            samplers.append({"input": t_acc, "interpolation": "LINEAR", "output": q_acc})
            channels.append({
                "sampler": s_idx,
                "target": {"node": node_idx_by_name[k_name], "path": "rotation"},
            })

        existing_anims.append({
            "name": rec["name"],
            "channels": channels,
            "samplers": samplers,
        })

    gltf["animations"] = existing_anims
    while len(bin_buf) % 4 != 0:
        bin_buf.append(0)
    gltf["buffers"][0]["byteLength"] = len(bin_buf)

    j_bytes = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    while len(j_bytes) % 4 != 0:
        j_bytes += b" "

    total_out = 12 + 8 + len(j_bytes) + 8 + len(bin_buf)
    out_glb.parent.mkdir(parents=True, exist_ok=True)
    with out_glb.open("wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, total_out))
        f.write(struct.pack("<II", len(j_bytes), 0x4E4F534A))
        f.write(j_bytes)
        f.write(struct.pack("<II", len(bin_buf), BIN_CHUNK))
        f.write(bin_buf)

    # G1: Load stock animation metadata across the K1 humanoid supermodel chain
    # (s_female02 -> s_female01 -> s_male02 -> s_female03 -> s_male01) so we preserve exact
    # transition times, bone-level root_name (e.g. inject -> torso_g), and ZERO events are lost!
    stock_meta = {}
    stock_chain_names = ("s_female02", "s_female01", "s_male02", "s_female03", "s_male01")
    for sm in stock_chain_names:
        tp = STOCK_SUPERMODELS / sm / f"{sm}.kjkmdl.toml"
        if not tp.exists() and sm == "s_female02":
            tp = base_toml
        if not tp.exists():
            continue
        sd = tomllib.loads(tp.read_text(encoding="utf-8"))
        for a in sd.get("animations", []):
            an = a["name"].lower()
            if an not in stock_meta:
                stock_meta[an] = (sm, a)

    toml_text = base_toml.read_text(encoding="utf-8")
    lines = toml_text.splitlines()
    kept_lines = []
    i = 0
    while i < len(lines):
        if lines[i].strip() == "[[animations]]":
            block = [lines[i]]
            i += 1
            anim_n = ""
            while i < len(lines) and not lines[i].strip().startswith("[[") and not lines[i].strip().startswith("["):
                block.append(lines[i])
                if lines[i].strip().startswith("name = "):
                    anim_n = lines[i].split("=", 1)[1].strip().strip('"').lower()
                i += 1
            if anim_n not in replace_names:
                kept_lines.extend(block)
        else:
            kept_lines.append(lines[i])
            i += 1

    model_names_set = set(stock_chain_names)
    for rec in anim_records:
        an = rec["name"].lower()
        our_len = float(rec["length"])
        sm_src, sm_anim = stock_meta.get(an, (None, None))

        # Exact stock transition (written with the real sidecar key `transition`, NOT `transition_time`!)
        trans = float(sm_anim.get("transition", 0.25)) if sm_anim else 0.25

        # Preserve bone-level root_name (e.g. torso_g on inject); model-level root_name becomes s_female02
        if sm_anim and sm_anim.get("root_name") and sm_anim["root_name"].lower() not in model_names_set:
            root_nm = sm_anim["root_name"]
        else:
            root_nm = "s_female02"

        # Frame-synced events: calibrated draw cues > detected footsteps > scaled stock events!
        evs = []
        if an in DRAW_EVENT_FRACS:
            evs = [(round(max(0.0, min(our_len, fr * our_len)), 6), ev_n) for fr, ev_n in DRAW_EVENT_FRACS[an]]
        elif rec.get("footstep_times"):
            evs = [(round(max(0.0, min(our_len, t)), 6), "snd_footstep") for t in rec["footstep_times"]]
        elif sm_anim and sm_anim.get("events"):
            s_len = max(1e-4, float(sm_anim.get("length", our_len)))
            for ev in sm_anim["events"]:
                t_sc = max(0.0, min(our_len, float(ev["time"]) * (our_len / s_len)))
                evs.append((round(t_sc, 6), str(ev["name"])))

        kept_lines.extend([
            "",
            "[[animations]]",
            f'name = "{rec["name"]}"',
            f'length = {our_len:.6f}',
            f"transition = {trans:g}",
            f'root_name = "{root_nm}"',
        ])
        if evs:
            ev_str = ", ".join(f'{{ time = {t:.6f}, name = "{nm}" }}' for t, nm in evs)
            kept_lines.append(f"events = [{ev_str}]")

    out_toml.write_text("\n".join(kept_lines) + "\n", encoding="utf-8")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--sample", action="store_true", help="Retarget key clips for fast visual test")
    ap.add_argument("--all", action="store_true", help="Retarget all KOTOR-valid polished v6 clips (G2 clean)")
    ap.add_argument("--include-extra", action="store_true", help="Also include non-KOTOR Mixamo-only extra clips")
    ap.add_argument("--clips", nargs="*")
    args = ap.parse_args(argv)

    qa_path = POLISHED_ROOT / "qa_report_87.json"
    if not qa_path.exists():
        qa_path = Path(r"C:\RGBMoCap\library\male\pmm_polished_v1\qa_report_87.json")
    qa_87 = json.loads(qa_path.read_text(encoding="utf-8"))
    qa_map = {r["clip"]: r for r in qa_87}

    if args.clips:
        clips = args.clips
    elif args.all:
        clips = [r["clip"] for r in qa_87 if (args.include_extra or r["clip"] not in NON_KOTOR_EXTRA_CLIPS)]
    else:
        clips = SAMPLE_CLIPS

    base_glb = SFEMALE02_KIT / "s_female02.glb"
    base_toml = SFEMALE02_KIT / "s_female02.kjkmdl.toml"
    ref_mdl = SFEMALE02_KIT / "reference" / "s_female02.mdl"

    _, k_nodes, k_topo, k_world_pos, k_world_rot, _ = load_kotor_skeleton(base_toml)
    _, cb_nodes, cb_topo, cb_world_pos, cb_world_rot, cb_anim_scale = load_kotor_skeleton(CARTH_TOML)
    finger_base_zeros = precompute_kotor_finger_zeros(cb_nodes, cb_world_pos, cb_world_rot)
    mix_ref_world, mix_stand_hips_z = build_mixamo_reference_in_kotor(k_world_pos, cb_world_pos)

    anim_records = []
    for idx, c in enumerate(clips, 1):
        is_loop = bool(qa_map.get(c, {}).get("is_loop"))
        rec = retarget_clip(
            c, is_loop, mix_ref_world, mix_stand_hips_z,
            k_nodes, k_topo, k_world_pos, k_world_rot,
            cb_nodes, cb_topo, cb_world_pos, cb_world_rot, cb_anim_scale,
            finger_base_zeros,
        )
        anim_records.append(rec)
        ev_note = f" fs={[round(t,3) for t in rec['footstep_times']]}" if rec["footstep_times"] else ""
        print(f"RETARGETED_V2 [{idx:02d}/{len(clips)}] {c:16s} -> {rec['name']:14s} ({len(rec['times']):3d}k, {rec['length']:.2f}s, loop={is_loop}){ev_note}", flush=True)

    WORK_OUT.mkdir(parents=True, exist_ok=True)
    out_glb = WORK_OUT / "s_female02.glb"
    out_toml = WORK_OUT / "s_female02.kjkmdl.toml"
    inject_animations_into_glb_and_toml(base_glb, base_toml, anim_records, out_glb, out_toml)
    print(f"INJECTED_V2 {len(anim_records)} clips -> {out_glb} ({out_glb.stat().st_size/1e6:.2f} MB)", flush=True)

    MOD_OUT.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(KJK_EXE), "mdl", "pack",
        str(out_glb),
        "--meta", str(out_toml),
        "--reference", str(ref_mdl),
        "--out", str(MOD_OUT),
        "--json",
    ]
    res = subprocess.run(cmd, capture_output=True, text=True)
    print("KJK MDL PACK RC:", res.returncode, flush=True)
    if res.stdout:
        print(res.stdout[:2000], flush=True)
    if res.stderr:
        print(res.stderr[:2000], flush=True)
    res.check_returncode()


if __name__ == "__main__":
    main()
