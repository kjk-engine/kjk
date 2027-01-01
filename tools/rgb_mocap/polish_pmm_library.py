"""
polish_pmm_library.py (v2) — Non-destructive, contact-preserving Blender 4.5 finishing
pipeline for ALL 87 male passive_marker_man.fbx (Mixamo 65-bone) RGB MoCap animations.

v2 Phase A + Phase B upgrades (shared Layer 1 improvements benefiting Mixamo, KOTOR, and MHR/UE5):
  1. Preserves RGB MoCap's native target-space foot contact solve (0.1-0.4mm accuracy).
  2. Additional A-pose trims: persuade (22), shrug (22), g6w1 (14).
  3. Strafe-left travel yaw fix (strafe_left -35 deg, strafe_left_run -42 deg lower-body
     rotation with exact distributed upper-body counter-yaw so legs move pure left while
     chest/head face straight forward).
  4. Upgraded per-class head gaze calibration (34 deg cap, lock_forward on jumps & blasters,
     victory late-drop damping, weld exact look-at RightHand, meditatestand upright chest + level gaze).
  5. Unified 13-preset anatomical finger & thumb reconstruction from arm_ik_solver.py
     (flat_salute, point_index, O_mudra, cup_grip, fist_bicep, fist_tight, throat_grip,
     forearm_wrap, flat_meditate, relaxed_open, saber, pistol).
  6. Shared analytical 2-bone Arm IK contact & forward-aim pass (arm_ik_solver.py) solving
     ribs, temple salute, hood crown, neck choke, forearm wrap, thigh inject, knees meditate,
     thigh rest, mouth drinking, Pazaak deck tap, hip holster draws, 2-hand saber hilt lock,
     b11a3 wrist rocket tap, g4w1 counter-rotating wrist twirl, and level forward aiming.
  7. Symmetric cosine-windowed half-open cyclic loop fitting + independent FBX round-trip QA.

Outputs strictly to: C:\\RGBMoCap\\library\\male\\pmm_polished_v2\\
Raw PMM FBXs, SMPL-H archives, and pmm_polished_v1 are NEVER modified.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
import mathutils

# Ensure local tools_custom modules (arm_ik_solver.py) are importable inside Blender Python
_THIS_DIR = str(Path(__file__).resolve().parent)
if _THIS_DIR not in sys.path:
    sys.path.insert(0, _THIS_DIR)

import arm_ik_solver as iks

LIB_MALE = Path(r"C:\RGBMoCap\library\male")
OUT_ROOT = LIB_MALE / "pmm_polished_v11"
ANALYSIS_PATH = LIB_MALE / "pmm_polished_v1" / "analysis_87.json"

ORDINARY_FINGERS = ("Index", "Middle", "Ring", "Pinky")
SIDES = ("Left", "Right")

PILOT_CLIPS = [
    "walkinj", "point", "pointdown", "uppoint", "kdtlksad", "salute",
    "horror", "choke", "lhandchop", "meditatestand", "meditate",
    "animloop01", "animloop02", "animloop03", "b11a3",
    "g2w1", "g4w1", "g5w1", "g5w1_cross", "g6w1",
]

# Mixamo calibrated thumb presets: ((x1, z1), (x2, z2), (x3, z3)) in degrees
# Verified on passive_marker_man.fbx: -X closes thumb UP against index (9.4cm->4.9cm);
# +Z sweeps across palm on Right, -Z sweeps across palm on Left!
MIXAMO_THUMB_PRESETS_DEG = {
    "relaxed":       ((10.0, 12.0), (6.0, 8.0),   (4.0, 6.0)),
    "relaxed_open":  ((12.0,  8.0), (6.0, 4.0),   (2.0, 2.0)),
    "flat_salute":   ((18.0, 18.0), (8.0, 8.0),   (2.0, 4.0)),
    "flat_meditate": ((16.0, 16.0), (8.0, 8.0),   (4.0, 4.0)),
    "point_index":   ((14.0, 34.0), (10.0, 26.0), (8.0, 18.0)),
    "fist_tight":    ((12.0, 36.0), (10.0, 28.0), (8.0, 22.0)),
    "fist_bicep":    ((12.0, 30.0), (8.0, 22.0),  (6.0, 16.0)),
    "cup_grip":      ((10.0, 32.0), (10.0, 26.0), (8.0, 20.0)),
    "O_mudra":       ((8.0,  34.0), (12.0, 26.0), (14.0, 24.0)),
    "throat_grip":   ((10.0, 24.0), (8.0, 18.0),  (6.0, 14.0)),
    "forearm_wrap":  ((12.0, 30.0), (8.0, 24.0),  (8.0, 18.0)),
    "saber":         ((12.0, 32.0), (10.0, 26.0), (8.0, 20.0)),
    "pistol":        ((14.0, 26.0), (8.0, 20.0),  (6.0, 14.0)),
}

# Explicit gaze class sets (v2)
ZERO_GAZE_CLIPS = {"meditate", "choke", "paralyzed", "spasm"}
LOOK_AT_RHAND_CLIPS = {"weld"}
VICTORY_LEVEL_CLIPS = {"victory"}
LOCK_FORWARD_GAZE_CLIPS = {
    "vertical_jump": 4.0,
    "forward_jump":  5.0,
    "g5r1":          2.5,
    "g5w1":          2.5,
    "g5w1_cross":    2.5,
    "g6r1":          2.5,
    "g6w1":          2.5,
}
ATTENUATED_DEEP_CLIPS = {
    "bow", "usecomp", "usecomplp", "unlockdr", "getfromtbl", "inject",
    "lhandchop", "horror", "pausepsn",
}
DOWNCAST_CLIPS = {
    "pauseinj": 18.0,
    "walkinj":  18.0,
    "runinj":   18.0,
    "talkinj":  15.0,
    "listeninj":15.0,
    "tlksad":   16.0,
    "kdtlksad": 24.0,
    "animloop03": 14.0,
}
WALK_CLIPS = {
    "walk", "run", "walk_backward", "run_backward",
    "strafe_left", "strafe_left_run", "strafe_right", "strafe_right_run",
    "walkstlh", "pausestlh",
}
COMBAT_GUARD_CLIPS = {"g1r1", "g2r1", "g4r1", "g8r1"}
QUIET_IDLE_CLIPS = {
    "pause1", "pause2", "pause3", "pausebrd", "standstill", "listen",
    "animloop01", "animloop01_front", "meditatestand",
}
RELAX_ARMS_EMOTES = {"nodyes", "nodno", "rolleyes"}

# v7 Global GVHMR Upright Posture Calibration classes (eliminates monocular thoracic hunch + tech-neck!)
POSTURE_EXEMPT_SPINE = {
    "meditate", "kdtlksad", "kdtlkangry", "walkstlh", "pausestlh", "bow",
    "dead", "dead1", "sleep", "paralyzed", "spasm", "choke", "horror",
    "pausepsn", "getfromtbl", "usecomp", "usecomplp", "unlockdr", "weld",
    "animloop01", "animloop01_front", "animloop02", "animloop03",
}
POSTURE_LIGHT_SPINE = {
    "pauseinj", "walkinj", "runinj", "talkinj", "listeninj", "tlksad",
    "inject", "lhandchop", "run", "run_backward", "strafe_left_run",
    "strafe_right_run", "forward_jump",
}
POSTURE_EXEMPT_NECK = {
    "meditate", "dead", "dead1", "sleep", "paralyzed", "spasm", "choke",
    "bow", "kdtlksad",
}
POSTURE_LIGHT_NECK = {
    "pauseinj", "walkinj", "runinj", "talkinj", "listeninj", "tlksad",
    "inject", "lhandchop", "walkstlh", "pausestlh", "usecomp", "usecomplp",
    "unlockdr", "getfromtbl", "weld", "horror", "pausepsn",
}
# Relaxed standing idles/talks: staggered contrapposto balance (right foot planted back behind plumb-line,
# left foot comfortably forward -> matches Stock KOTOR's rock-solid fore-aft triangle of support!).
STAGGERED_STANDING_CLIPS = {
    "pause1", "pause2", "pause3", "pausebrd", "standstill", "listen",
    "tlknorm", "tlkplead", "tlkangry", "tlksad",
    "persuade", "shrug", "nodyes", "nodno", "rolleyes", "scanning",
    "touchheart", "flirt", "greeting",
}
# Upright bilateral standing clips where excess forward thigh/knee jut & heel-lean get re-centered over arches
STANDING_PLUMB_CLIPS = STAGGERED_STANDING_CLIPS | {
    "salute", "point", "pointloop", "pointdown", "uppoint",
    "meditatestand", "offhood", "onhood", "victory", "taunt",
    "forcecrush", "forcerage", "b11a3", "cuthand", "lhandchop",
}
# v10 Upper-body coronal leveling & proud shoulder retraction (excludes pause3 crossed arms, gestures, combat, injured)
POSTURE_V10 = {"pause1", "pause2", "pausebrd", "standstill", "listen", "walk"}
# v10 Relaxed hanging-arm coronal symmetry & clearance (excludes pause3 crossed arms and walk swing)
ARM_HANG_V10 = {"pause1", "pause2", "pausebrd", "standstill", "listen"}

# Strafe travel yaw fixes (lower-body world Z rotation deg; negative rotates back-left -> pure left +X)
STRAFE_YAW_FIX_DEG = {
    "strafe_left":     -35.0,
    "strafe_left_run": -42.0,
}

# Clips that aim straight down canonical forward (-Y in Blender) rather than following body skew
CANONICAL_FWD_AIM_CLIPS = {
    "point", "pointloop", "forcecrush", "b11a3",
    "g5r1", "g5w1", "g5w1_cross", "g6r1", "g6w1",
}

# Clips with Phase B Arm IK constraints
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

# Verified explicit trim overrides (v2 adds persuade=22, shrug=22, g6w1=14)
TRIM_OVERRIDES = {
    "bow":       (21, None),
    "nodyes":    (14, None),
    "nodno":     (6,  None),
    "g2w1":      (5,  None),
    "forcerage": (15, None),
    "salute":    (19, None),
    "rolleyes":  (9,  None),
    "shrug":     (22, None),
    "persuade":  (22, None),
    "g6w1":      (14, None),
}


def build_profile(clip: str, loco_qa: dict, port_qa: dict, analysis_map: dict) -> dict:
    src_group = "loco" if clip in loco_qa else "port"
    qa_rec = (loco_qa if src_group == "loco" else port_qa).get(clip, {})
    an = analysis_map.get(clip, {})
    is_loop = bool(qa_rec.get("loop"))

    # Gaze policy
    if clip in ZERO_GAZE_CLIPS:
        gaze_mode, gaze_target = "zero", None
    elif clip in LOOK_AT_RHAND_CLIPS:
        gaze_mode, gaze_target = "look_at_rhand", 36.0
    elif clip in VICTORY_LEVEL_CLIPS:
        gaze_mode, gaze_target = "victory_level", 4.0
    elif clip in LOCK_FORWARD_GAZE_CLIPS:
        gaze_mode, gaze_target = "lock_forward", LOCK_FORWARD_GAZE_CLIPS[clip]
    elif clip in ATTENUATED_DEEP_CLIPS:
        gaze_mode, gaze_target = "attenuated", 5.0
    elif clip in DOWNCAST_CLIPS:
        gaze_mode, gaze_target = "neutral", DOWNCAST_CLIPS[clip]
    elif clip == "meditatestand":
        gaze_mode, gaze_target = "neutral", 1.5
    elif clip in WALK_CLIPS:
        gaze_mode, gaze_target = "walk", 8.0
    elif clip in COMBAT_GUARD_CLIPS:
        gaze_mode, gaze_target = "neutral", 6.5
    elif clip == "uppoint":
        gaze_mode, gaze_target = "gesture_head", 4.5
    elif not is_loop:
        gaze_mode, gaze_target = "gesture_head", 5.0
    else:
        gaze_mode, gaze_target = "neutral", 5.0

    # Finger smoothing & relaxed hand blend
    if clip in QUIET_IDLE_CLIPS and clip not in iks.CLIP_HAND_PRESETS:
        finger_sigma, relaxed_blend = 2.0, 0.32
    elif clip in WALK_CLIPS or clip in ("walkinj", "runinj"):
        finger_sigma, relaxed_blend = 1.8, 0.28
    elif clip in iks.CLIP_HAND_PRESETS or clip in ("usecomp", "usecomplp", "unlockdr", "weld", "animloop03", "persuade"):
        finger_sigma, relaxed_blend = 1.5, 0.0
    else:
        finger_sigma, relaxed_blend = 1.6, 0.15

    prof = {
        "src_group": src_group,
        "is_loop": is_loop,
        "gaze_mode": gaze_mode,
        "gaze_target_deg": gaze_target,
        "finger_sigma": finger_sigma,
        "relaxed_hand_blend": relaxed_blend,
        "relax_arms_from_apose": clip in RELAX_ARMS_EMOTES,
    }

    if clip in TRIM_OVERRIDES:
        prof["trim_override"] = TRIM_OVERRIDES[clip]
    elif not is_loop and an.get("apose_detected") and an.get("cand_start", 1) > 1:
        prof["trim_override"] = (int(an["cand_start"]), None)

    return prof


def quat_ang_deg(q1: mathutils.Quaternion, q2: mathutils.Quaternion) -> float:
    dot = abs(max(-1.0, min(1.0, q1.dot(q2))))
    return math.degrees(2.0 * math.acos(dot))


def ensure_continuity(quats):
    out = [q.normalized() for q in quats]
    for i in range(1, len(out)):
        if out[i].dot(out[i - 1]) < 0.0:
            out[i] = -out[i]
    return out


def slerp_safe(q1: mathutils.Quaternion, q2: mathutils.Quaternion, t: float) -> mathutils.Quaternion:
    q2c = q2 if q1.dot(q2) >= 0.0 else -q2
    return q1.slerp(q2c, t).normalized()


def soft_clamp(val: float, lo: float, hi: float, knee: float = 0.08) -> float:
    span = hi - lo
    if span <= 1e-6:
        return 0.5 * (lo + hi)
    k = min(knee, span * 0.25)
    if val < lo + k:
        return lo + k * (1.0 - math.tanh((lo + k - val) / max(k, 1e-5)))
    if val > hi - k:
        return hi - k * (1.0 - math.tanh((val - (hi - k)) / max(k, 1e-5)))
    return val


def decompose_ordinary_finger(q: mathutils.Quaternion):
    R = q.to_matrix()
    dx, dy, dz = R[0][1], R[1][1], R[2][1]
    f = math.atan2(dz, dy)
    s = math.atan2(-dx, math.hypot(dy, dz))
    Rfz = mathutils.Matrix.Rotation(f, 3, "X") @ mathutils.Matrix.Rotation(s, 3, "Z")
    R_twist = Rfz.transposed() @ R
    tau = math.atan2(R_twist[0][2], R_twist[0][0])
    return f, s, tau


def compose_ordinary_finger(f: float, s: float, tau: float) -> mathutils.Quaternion:
    R = (
        mathutils.Matrix.Rotation(f, 3, "X")
        @ mathutils.Matrix.Rotation(s, 3, "Z")
        @ mathutils.Matrix.Rotation(tau, 3, "Y")
    )
    return R.to_quaternion().normalized()


def compose_mixamo_thumb_preset(side: str, x_deg: float, across_deg: float) -> mathutils.Quaternion:
    """Verified on passive_marker_man.fbx: -X closes thumb up against index; +Z(R)/-Z(L) sweeps across palm."""
    z_deg = across_deg if side == "Right" else -across_deg
    R = mathutils.Matrix.Rotation(math.radians(-x_deg), 3, "X") @ mathutils.Matrix.Rotation(math.radians(z_deg), 3, "Z")
    return R.to_quaternion().normalized()


def gaussian_smooth_quats(quats, sigma: float, cyclic: bool = False):
    n = len(quats)
    if n < 3 or sigma <= 0.1:
        return list(quats)
    rad = max(1, int(math.ceil(sigma * 2.5)))
    weights = [math.exp(-0.5 * (k / sigma) ** 2) for k in range(-rad, rad + 1)]
    out = []
    for i in range(n):
        ref = quats[i]
        acc = mathutils.Vector((0.0, 0.0, 0.0, 0.0))
        wsum = 0.0
        for idx_k, k in enumerate(range(-rad, rad + 1)):
            j = (i + k) % n if cyclic else max(0, min(n - 1, i + k))
            q = quats[j]
            if q.dot(ref) < 0.0:
                q = -q
            w = weights[idx_k]
            acc.x += w * q.w
            acc.y += w * q.x
            acc.z += w * q.y
            acc.w += w * q.z
            wsum += w
        if wsum > 1e-8:
            q_out = mathutils.Quaternion((acc.x / wsum, acc.y / wsum, acc.z / wsum, acc.w / wsum)).normalized()
        else:
            q_out = ref.copy()
        out.append(q_out)
    return ensure_continuity(out)


def repair_finger_discontinuities(quats, jump_thresh_deg: float = 14.0, spike_thresh_deg: float = 10.0):
    q = ensure_continuity(quats)
    n = len(q)
    if n < 5:
        return q, 0, 0
    spikes_fixed = 0
    boundaries_fixed = 0

    for _ in range(2):
        res = [0.0] * n
        for i in range(1, n - 1):
            mid = slerp_safe(q[i - 1], q[i + 1], 0.5)
            res[i] = quat_ang_deg(q[i], mid)
        med = sorted(res)[n // 2]
        mad = sorted(abs(r - med) for r in res)[n // 2]
        thresh = max(spike_thresh_deg, med + 4.0 * max(mad, 1.5))
        for i in range(1, n - 1):
            if res[i] > thresh:
                d_nb = quat_ang_deg(q[i - 1], q[i + 1])
                d_prev = quat_ang_deg(q[i - 1], q[i])
                d_next = quat_ang_deg(q[i], q[i + 1])
                if d_nb < 0.85 * max(d_prev, d_next):
                    q[i] = slerp_safe(q[i - 1], q[i + 1], 0.5)
                    spikes_fixed += 1

    i = 1
    while i < n:
        step = quat_ang_deg(q[i - 1], q[i])
        if step > jump_thresh_deg:
            island_end = None
            for j in range(i + 1, min(n - 1, i + 14)):
                if quat_ang_deg(q[i - 1], q[j]) < 12.0 and quat_ang_deg(q[j - 1], q[j]) > jump_thresh_deg:
                    island_end = j
                    break
            if island_end is not None:
                span = island_end - (i - 1)
                for k in range(i, island_end):
                    t = (k - (i - 1)) / span
                    q[k] = slerp_safe(q[i - 1], q[island_end], t)
                boundaries_fixed += 1
                i = island_end + 1
                continue
            else:
                a = max(0, i - 4)
                b = min(n - 1, i + 4)
                span = max(1, b - a)
                qa = q[a].copy()
                qb = q[b].copy()
                for k in range(a + 1, b):
                    t = 0.5 * (1.0 - math.cos(math.pi * (k - a) / span))
                    q[k] = slerp_safe(qa, qb, t)
                boundaries_fixed += 1
                i = b + 1
                continue
        i += 1

    return ensure_continuity(q), spikes_fixed, boundaries_fixed


def get_head_downward_pitch_deg(arm, bind_head_mat3: mathutils.Matrix) -> float:
    pb = arm.pose.bones["mixamorig:Head"]
    R_w = (arm.matrix_world @ pb.matrix).to_3x3().normalized()
    D = R_w @ bind_head_mat3.transposed()
    return math.degrees(math.asin(max(-1.0, min(1.0, D[2][1]))))


def measure_mesh_min_z(mesh_objs, depsgraph) -> float:
    min_z = 1e9
    for obj in mesh_objs:
        ev = obj.evaluated_get(depsgraph)
        me = ev.to_mesh()
        mw = ev.matrix_world
        for v in me.vertices:
            z = (mw @ v.co).z
            if z < min_z:
                min_z = z
        ev.to_mesh_clear()
    return min_z


def measure_max_finger_step(arm, frames) -> float:
    f_bones = [
        b.name for b in arm.pose.bones
        if any(tag in b.name for tag in ("Thumb", "Index", "Middle", "Ring", "Pinky"))
    ]
    prev = {}
    max_step = 0.0
    for fr in frames:
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        for bn in f_bones:
            q = arm.pose.bones[bn].rotation_quaternion.normalized()
            if bn in prev:
                ang = quat_ang_deg(prev[bn], q)
                if ang > max_step:
                    max_step = ang
            prev[bn] = q.copy()
    return max_step


def measure_loop_seam(arm, f_start: int, f_end: int):
    bpy.context.scene.frame_set(f_start)
    bpy.context.view_layer.update()
    q0 = {b.name: b.rotation_quaternion.normalized() for b in arm.pose.bones}
    bpy.context.scene.frame_set(f_end)
    bpy.context.view_layer.update()
    max_body, max_finger = 0.0, 0.0
    for b in arm.pose.bones:
        ang = quat_ang_deg(q0[b.name], b.rotation_quaternion.normalized())
        if any(tag in b.name for tag in ("Thumb", "Index", "Middle", "Ring", "Pinky")):
            max_finger = max(max_finger, ang)
        else:
            max_body = max(max_body, ang)
    return max_body, max_finger


def get_canonical_heading(arm, fr: int):
    bpy.context.scene.frame_set(fr)
    bpy.context.view_layer.update()
    mw = arm.matrix_world
    hips = mw @ arm.pose.bones["mixamorig:Hips"].head
    lh = mw @ arm.pose.bones["mixamorig:LeftUpLeg"].head
    rh = mw @ arm.pose.bones["mixamorig:RightUpLeg"].head
    ls = mw @ arm.pose.bones["mixamorig:LeftArm"].head
    rs = mw @ arm.pose.bones["mixamorig:RightArm"].head
    lr = rh - lh
    lr.z = 0.0
    lrs = rs - ls
    lrs.z = 0.0
    lr = lr.normalized() * 0.65 + lrs.normalized() * 0.35
    lr.z = 0.0
    lr.normalize()
    fwd = mathutils.Vector((0.0, 0.0, 1.0)).cross(lr).normalized()
    return hips, fwd


def find_best_loop_window(arm, t0_init: int, t1_init: int, f_min: int, f_max: int):
    body_bones = [
        b.name for b in arm.pose.bones
        if not any(tag in b.name for tag in ("Thumb", "Index", "Middle", "Ring", "Pinky"))
    ]
    lo = max(f_min + 1, t0_init - 4)
    hi = min(f_max - 1, t1_init + 4)
    cache = {}
    for fr in range(lo - 1, hi + 2):
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        cache[fr] = {bn: arm.pose.bones[bn].rotation_quaternion.normalized() for bn in body_bones}

    best = (t0_init, t1_init)
    best_cost = 1e9
    orig_len = t1_init - t0_init
    for a in range(max(f_min + 1, t0_init - 3), min(f_max - 10, t0_init + 4)):
        for b in range(max(a + max(16, orig_len - 4), t1_init - 3), min(f_max - 1, t1_init + 4)):
            if a not in cache or b not in cache:
                continue
            pose_err = 0.0
            vel_err = 0.0
            for bn in body_bones:
                pose_err += quat_ang_deg(cache[a][bn], cache[b][bn])
                da = quat_ang_deg(cache[a - 1][bn], cache[a + 1][bn])
                db = quat_ang_deg(cache[b - 1][bn], cache[b + 1][bn])
                vel_err += abs(da - db)
            cost = pose_err + 0.5 * vel_err
            if cost < best_cost:
                best_cost = cost
                best = (a, b)
    return best


def bake_keyframes(arm, bone_quats, hips_locs, n_frames: int, action_name: str):
    if arm.animation_data is None:
        arm.animation_data_create()
    ad = arm.animation_data
    for old_act in list(bpy.data.actions):
        bpy.data.actions.remove(old_act)

    act = bpy.data.actions.new(name=action_name)
    ad.action = act

    if hasattr(act, "slots"):
        slot = act.slots.new(id_type="OBJECT", name=arm.name)
        ad.action_slot = slot
        layer = act.layers.new(name="Base")
        strip = layer.strips.new(type="KEYFRAME")
        fcurves = strip.channelbag(slot, ensure=True).fcurves
    else:
        fcurves = act.fcurves

    hips_dp_loc = 'pose.bones["mixamorig:Hips"].location'
    loc_fcs = [fcurves.new(data_path=hips_dp_loc, index=axis) for axis in range(3)]
    for axis in range(3):
        fc = loc_fcs[axis]
        fc.keyframe_points.add(n_frames)
        for k in range(n_frames):
            kp = fc.keyframe_points[k]
            kp.co = (k + 1, hips_locs[k][axis])
            kp.interpolation = "LINEAR"

    for bname, quats in bone_quats.items():
        pb = arm.pose.bones[bname]
        pb.rotation_mode = "QUATERNION"
        dp = f'pose.bones["{bname}"].rotation_quaternion'
        fcs = [fcurves.new(data_path=dp, index=axis) for axis in range(4)]
        for axis in range(4):
            fc = fcs[axis]
            fc.keyframe_points.add(n_frames)
            for k in range(n_frames):
                kp = fc.keyframe_points[k]
                kp.co = (k + 1, quats[k][axis])
                kp.interpolation = "LINEAR"

    bpy.context.scene.frame_start = 1
    bpy.context.scene.frame_end = n_frames
    bpy.context.scene.render.fps = 30
    return act


def set_pose_bone_world_rot(arm, pb, R_target_w: mathutils.Matrix) -> mathutils.Quaternion:
    """Computes exact pose_bone.rotation_quaternion to hit R_target_w given current parent pose."""
    mw3 = arm.matrix_world.to_3x3().normalized()
    if pb.parent is not None:
        R_par_w = (arm.matrix_world @ pb.parent.matrix).to_3x3().normalized()
        R_rest_rel = (pb.parent.bone.matrix_local.inverted() @ pb.bone.matrix_local).to_3x3().normalized()
        R_expected = (R_par_w @ R_rest_rel).normalized()
    else:
        R_expected = (mw3 @ pb.bone.matrix_local.to_3x3()).normalized()
    q_basis = (R_expected.transposed() @ R_target_w).to_quaternion().normalized()
    pb.rotation_quaternion = q_basis
    return q_basis


def apply_world_z_spine_rotation(arm, bone_quats, hips_locs, n_raw: int, bone_weights: list, total_deg: float, tag: str):
    """Distributes a smooth world-Z rotation across a spine chain top-down."""
    bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_spz_{tag}")
    new_qs = {bn: [] for bn, _ in bone_weights}
    for k in range(n_raw):
        bpy.context.scene.frame_set(k + 1)
        bpy.context.view_layer.update()
        # Capture original world rotations of chain before modifying parent
        orig_Rw = {
            bn: (arm.matrix_world @ arm.pose.bones[bn].matrix).to_3x3().normalized()
            for bn, _ in bone_weights
        }
        cum_deg = 0.0
        for bn, w in bone_weights:
            cum_deg += total_deg * w
            Rz = mathutils.Matrix.Rotation(math.radians(cum_deg), 3, "Z")
            R_tgt = (Rz @ orig_Rw[bn]).normalized()
            q_new = set_pose_bone_world_rot(arm, arm.pose.bones[bn], R_tgt)
            bpy.context.view_layer.update()
            new_qs[bn].append(q_new)
    for bn, _ in bone_weights:
        bone_quats[bn] = ensure_continuity(new_qs[bn])


def export_fbx(out_path: Path):
    out_path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.fbx(
        filepath=str(out_path),
        use_selection=False,
        path_mode="COPY",
        embed_textures=True,
        bake_anim=True,
        bake_anim_use_all_bones=True,
        bake_anim_use_nla_strips=False,
        bake_anim_use_all_actions=False,
        bake_anim_force_startend_keying=True,
        bake_anim_step=1.0,
        bake_anim_simplify_factor=0.0,
        add_leaf_bones=False,
        axis_forward="-Z",
        axis_up="Y",
    )


def validate_reimport(fbx_path: Path, bind_head_mat3: mathutils.Matrix, is_loop: bool, orig_bone_lengths: dict):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(fbx_path))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    mesh_objs = [o for o in bpy.data.objects if o.type == "MESH"]
    act = arm.animation_data.action
    f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
    frames = list(range(f0, f1 + 1))

    pitches = []
    min_zs = []
    deps = bpy.context.evaluated_depsgraph_get()
    for fr in frames:
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        pitches.append(get_head_downward_pitch_deg(arm, bind_head_mat3))
        if fr == f0 or fr == f1 or (fr - f0) % 6 == 0:
            min_zs.append(measure_mesh_min_z(mesh_objs, deps))

    max_f_step = measure_max_finger_step(arm, frames)

    bpy.context.scene.frame_set(frames[len(frames) // 2])
    bpy.context.view_layer.update()
    mw = arm.matrix_world
    max_len_err_mm = 0.0
    for bn, orig_len in orig_bone_lengths.items():
        pb = arm.pose.bones[bn]
        cur_len = ((mw @ pb.tail) - (mw @ pb.head)).length
        max_len_err_mm = max(max_len_err_mm, abs(cur_len - orig_len) * 1000.0)

    seam_body, seam_finger = (0.0, 0.0)
    if is_loop and len(frames) >= 4:
        seam_body, seam_finger = measure_loop_seam(arm, f0, f1)

    pitches_sorted = sorted(pitches)
    return {
        "reimport_frames": [f0, f1],
        "n_frames": len(frames),
        "head_pitch_median_deg": round(pitches_sorted[len(pitches_sorted) // 2], 2),
        "head_pitch_min_deg": round(min(pitches), 2),
        "head_pitch_max_deg": round(max(pitches), 2),
        "max_finger_step_deg": round(max_f_step, 2),
        "mesh_min_z_min_mm": round(min(min_zs) * 1000.0, 2),
        "mesh_min_z_max_mm": round(max(min_zs) * 1000.0, 2),
        "max_bone_len_err_mm": round(max_len_err_mm, 3),
        "loop_wrap_step_body_deg": round(seam_body, 2),
        "loop_wrap_step_finger_deg": round(seam_finger, 2),
    }


def polish_clip(
    clip_name: str,
    loco_qa: dict,
    port_qa: dict,
    analysis_map: dict,
    bind_head_mat3: mathutils.Matrix,
    orig_bone_lengths: dict,
    relaxed_arm_quats: dict,
):
    prof = build_profile(clip_name, loco_qa, port_qa, analysis_map)
    src_group = prof["src_group"]
    qa_rec = (loco_qa if src_group == "loco" else port_qa).get(clip_name, {})
    in_fbx = LIB_MALE / ("locomotion" if src_group == "loco" else "portrait") / "passive_marker_man" / f"{clip_name}.fbx"
    if not in_fbx.exists():
        raise FileNotFoundError(in_fbx)

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(in_fbx))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    mesh_objs = [o for o in bpy.data.objects if o.type == "MESH"]
    act = arm.animation_data.action
    f_min, f_max = int(round(act.frame_range[0])), int(round(act.frame_range[1]))

    is_loop = bool(prof.get("is_loop"))
    if "trim_override" in prof:
        to0, to1 = prof["trim_override"]
        t0 = f_min if to0 is None else max(f_min, min(f_max, to0))
        t1 = f_max if to1 is None else max(t0, min(f_max, to1))
    elif qa_rec and "trimmed_range" in qa_rec:
        t0, t1 = qa_rec["trimmed_range"]
        t0 = max(f_min, min(f_max, t0))
        t1 = max(t0, min(f_max, t1))
    else:
        t0, t1 = f_min, f_max

    if is_loop:
        t0, t1 = find_best_loop_window(arm, t0, t1, f_min, f_max)
    raw_frames = list(range(t0, t1 + 1))

    before_pitches = []
    before_min_zs = []
    deps = bpy.context.evaluated_depsgraph_get()
    for idx_f, fr in enumerate(raw_frames):
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        before_pitches.append(get_head_downward_pitch_deg(arm, bind_head_mat3))
        if idx_f == 0 or idx_f == len(raw_frames) - 1 or idx_f % 6 == 0:
            before_min_zs.append(measure_mesh_min_z(mesh_objs, deps))
    before_max_f_step = measure_max_finger_step(arm, raw_frames)
    before_seam_body, before_seam_finger = measure_loop_seam(arm, raw_frames[0], raw_frames[-1]) if is_loop else (0.0, 0.0)

    all_bones = [b.name for b in arm.pose.bones]
    bone_quats = {bn: [] for bn in all_bones}
    hips_locs = []
    foot_min_zs = []
    mw_init = arm.matrix_world
    for fr in raw_frames:
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        hips_locs.append(arm.pose.bones["mixamorig:Hips"].location.copy())
        lfz = (mw_init @ arm.pose.bones["mixamorig:LeftToeBase"].head).z
        rfz = (mw_init @ arm.pose.bones["mixamorig:RightToeBase"].head).z
        foot_min_zs.append(min(lfz, rfz))
        for bn in all_bones:
            bone_quats[bn].append(arm.pose.bones[bn].rotation_quaternion.normalized())
    for bn in all_bones:
        bone_quats[bn] = ensure_continuity(bone_quats[bn])

    n_raw = len(raw_frames)

    # Canonical yaw alignment (-Y Blender forward) + starting planar origin (0,0)
    # On forward locomotion loops, align to ACTUAL horizontal travel displacement so crab-walk skew is 0 deg!
    _, fwd_ref = get_canonical_heading(arm, raw_frames[0])
    cur_yaw = math.atan2(fwd_ref.x, -fwd_ref.y)
    if clip_name in ("walk", "walkinj", "walkstlh") and n_raw >= 6:
        _mw0 = arm.matrix_world
        _hr0 = arm.pose.bones["mixamorig:Hips"].bone.matrix_local
        _d_tr = (_mw0 @ (_hr0 @ hips_locs[-1])) - (_mw0 @ (_hr0 @ hips_locs[0]))
        if math.hypot(_d_tr.x, _d_tr.y) > 0.20:
            cur_yaw = math.atan2(_d_tr.x, -_d_tr.y)
    strafe_delta_deg = STRAFE_YAW_FIX_DEG.get(clip_name, 0.0)
    Rz_world = mathutils.Matrix.Rotation(-cur_yaw + math.radians(strafe_delta_deg), 3, "Z")

    arm_mw = arm.matrix_world
    arm_mw_inv = arm_mw.inverted()
    hips_pb = arm.pose.bones["mixamorig:Hips"]
    hips_rest_mat = hips_pb.bone.matrix_local
    hips_rest_inv = hips_rest_mat.inverted()
    hips_rest_rot3 = (arm_mw @ hips_rest_mat).to_3x3().normalized()

    p0_w = arm_mw @ (hips_rest_mat @ hips_locs[0])
    p0_rot = Rz_world @ p0_w
    planar_shift = mathutils.Vector((-p0_rot.x, -p0_rot.y, 0.0))

    # Optional subtle airborne apex lift on vertical_jump (only when both feet > 3cm off ground)
    air_boost = [0.0] * n_raw
    if clip_name == "vertical_jump":
        base_fz = min(foot_min_zs)
        air_idx = [k for k, z in enumerate(foot_min_zs) if (z - base_fz) > 0.025]
        if len(air_idx) >= 4:
            a0, a1 = air_idx[0], air_idx[-1]
            span = max(1, a1 - a0)
            for k in range(a0, a1 + 1):
                u = (k - a0) / float(span)
                air_boost[k] = 0.075 * math.sin(math.pi * u) ** 2

    new_hips_locs = []
    new_hips_quats = []
    for k in range(n_raw):
        pw = arm_mw @ (hips_rest_mat @ hips_locs[k])
        pw_new = (Rz_world @ pw) + planar_shift + mathutils.Vector((0.0, 0.0, air_boost[k]))
        new_hips_locs.append(hips_rest_inv @ (arm_mw_inv @ pw_new))

        R_w = hips_rest_rot3 @ bone_quats["mixamorig:Hips"][k].to_matrix()
        R_w_new = Rz_world @ R_w
        new_hips_quats.append((hips_rest_rot3.transposed() @ R_w_new).to_quaternion().normalized())

    hips_locs = new_hips_locs
    bone_quats["mixamorig:Hips"] = ensure_continuity(new_hips_quats)

    # Counter-rotate upper body on strafe_left / strafe_left_run so chest & head stay facing straight forward!
    if abs(strafe_delta_deg) > 0.1:
        apply_world_z_spine_rotation(
            arm, bone_quats, hips_locs, n_raw,
            [
                ("mixamorig:Spine",  0.30),
                ("mixamorig:Spine1", 0.30),
                ("mixamorig:Spine2", 0.25),
                ("mixamorig:Neck",   0.15),
            ],
            -strafe_delta_deg,
            clip_name,
        )

    # Square upper torso slightly forward on g5r1 (blaster ready aim was rotated left)
    if clip_name == "g5r1":
        apply_world_z_spine_rotation(
            arm, bone_quats, hips_locs, n_raw,
            [
                ("mixamorig:Spine",  0.35),
                ("mixamorig:Spine1", 0.35),
                ("mixamorig:Spine2", 0.30),
            ],
            -8.5,
            "g5r1_sq",
        )

    # Gently lift chest posture upright on meditatestand (fixes downward slouch on Carth & Mocap)
    if clip_name == "meditatestand":
        for bn, lift_deg in (("mixamorig:Spine1", -1.5), ("mixamorig:Spine2", -2.2)):
            R_ext = mathutils.Matrix.Rotation(math.radians(lift_deg), 3, "X")
            bone_quats[bn] = ensure_continuity([
                (q.to_matrix() @ R_ext).to_quaternion().normalized()
                for q in bone_quats[bn]
            ])

    # Ground cross-legged meditate cleanly: flex thighs +13 deg upward so ankles/feet sit level with pelvis,
    # then drop Hips.z smoothly so BOTH buttocks and crossed feet rest squarely on Z = 0!
    if clip_name == "meditate":
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, "_tmp_med_legs")
        R_lift_legs = mathutils.Matrix.Rotation(math.radians(+13.0), 3, "X")
        for bn in ("mixamorig:LeftUpLeg", "mixamorig:RightUpLeg"):
            new_lq = []
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                pb = arm.pose.bones[bn]
                Rw = (arm.matrix_world @ pb.matrix).to_3x3().normalized()
                # World +X (lateral in Mixamo) rotates forward-extended thighs UP toward +Z!
                # Check: thigh extends toward -Y; RotX(-theta) maps (0,-1,0) -> (0, -cos, +sin) = UP!
                R_tgt = (mathutils.Matrix.Rotation(math.radians(-18.5), 3, "X") @ Rw).normalized()
                new_lq.append(set_pose_bone_world_rot(arm, pb, R_tgt))
            bone_quats[bn] = ensure_continuity(new_lq)
        # Measure lowest mesh vertex after flexing thighs and drop pelvis smoothly to Z = 0.002m!
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, "_tmp_med_z")
        deps_m = bpy.context.evaluated_depsgraph_get()
        bpy.context.scene.frame_set(max(1, n_raw // 2))
        bpy.context.view_layer.update()
        cur_min_z = measure_mesh_min_z(mesh_objs, deps_m)
        z_drop = cur_min_z - 0.002
        if abs(z_drop) > 0.003:
            grounded_locs = []
            for k in range(n_raw):
                pw = arm_mw @ (hips_rest_mat @ hips_locs[k])
                pw_g = mathutils.Vector((pw.x, pw.y, pw.z - z_drop))
                grounded_locs.append(hips_rest_inv @ (arm_mw_inv @ pw_g))
            hips_locs = grounded_locs

    # Optional arm relaxation on head-only emotes where A-pose arm drop overlapped gesture
    if prof.get("relax_arms_from_apose") and relaxed_arm_quats:
        for bn, q_relax in relaxed_arm_quats.items():
            for k in range(n_raw):
                bone_quats[bn][k] = slerp_safe(bone_quats[bn][k], q_relax, 0.72)
            bone_quats[bn] = ensure_continuity(bone_quats[bn])

    # v9 Pass 1A: Standing Plumb-Line & Balanced Fore-Aft Foot Grounding Calibration
    # Plants the base of support squarely beneath the torso's center of gravity (matching Stock KOTOR!):
    # - Relaxed idles/talks: natural contrapposto stagger (Right anchor foot planted back behind plumb-line
    #   at thR=-3.5d / shR=-11.5d -> Carth RftY=-0.085m, Left balance foot at thL=+2.0d / shL=-3.5d -> LftY=+0.015m)
    # - Attention/gesture clips: symmetric grounded heel-back stance (th=-2.5d, sh=-8.0d -> heels behind plumb-line)
    if clip_name in STANDING_PLUMB_CLIPS:
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_plumb_meas_{clip_name}")
        mw_p = arm.matrix_world
        is_staggered = clip_name in STAGGERED_STANDING_CLIPS
        leg_stats = {}
        for side in SIDES:
            th_a, sh_a = [], []
            for k in range(0, n_raw, max(1, n_raw // 20)):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                p_th = mw_p @ arm.pose.bones[f"mixamorig:{side}UpLeg"].head
                p_kn = mw_p @ arm.pose.bones[f"mixamorig:{side}Leg"].head
                p_ft = mw_p @ arm.pose.bones[f"mixamorig:{side}Foot"].head
                # Mixamo forward is -Y, down is -Z (+ angle = limb forward, - angle = limb backward)
                th_a.append(math.degrees(math.atan2(-(p_kn.y - p_th.y), -(p_kn.z - p_th.z))))
                sh_a.append(math.degrees(math.atan2(-(p_ft.y - p_kn.y), -(p_ft.z - p_kn.z))))
            m_th = sum(th_a) / len(th_a)
            m_sh = sum(sh_a) / len(sh_a)

            if is_staggered:
                if side == "Right":
                    # Right anchor leg planted cleanly BACK behind torso plumb-line (matches Stock RftY=-0.085m, RshA=-16.7d!)
                    th_target = -3.8
                    sh_target = -11.5
                else:
                    # Left balance leg comfortably forward (matches Stock LftY=+0.02m, LshA=-7d!)
                    th_target = +2.2
                    sh_target = -3.5
            else:
                # Symmetric attention/action stance: both heels cleanly grounded beneath torso plumb-line
                th_target = -1.2
                sh_target = -5.8

            # Only shift backward (or softly toward staggered target) within natural anatomical limits
            rot_th = max(-8.0, min(14.0, 0.92 * (m_th - th_target)))
            rot_sh = max(-10.0, min(14.0, 0.92 * (m_sh - sh_target)))
            # Guard against knee hyperextension: ensure new thigh_fwd - new shin_fwd >= 3.0 deg
            new_th_est = m_th - rot_th
            new_sh_est = m_sh - rot_sh
            if (new_th_est - new_sh_est) < 3.0:
                rot_sh = m_sh - (new_th_est - 3.0)
            leg_stats[side] = (rot_th, rot_sh)

        if any(abs(rt) > 0.3 or abs(rs) > 0.3 for rt, rs in leg_stats.values()):
            new_leg_qs = {}
            for side in SIDES:
                for part in ("UpLeg", "Leg", "Foot", "ToeBase"):
                    new_leg_qs[f"mixamorig:{side}{part}"] = []
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                for side in SIDES:
                    rot_th, rot_sh = leg_stats[side]
                    pb_th = arm.pose.bones[f"mixamorig:{side}UpLeg"]
                    pb_sh = arm.pose.bones[f"mixamorig:{side}Leg"]
                    pb_ft = arm.pose.bones[f"mixamorig:{side}Foot"]
                    pb_tb = arm.pose.bones[f"mixamorig:{side}ToeBase"]
                    R_th_o = (arm.matrix_world @ pb_th.matrix).to_3x3().normalized()
                    R_sh_o = (arm.matrix_world @ pb_sh.matrix).to_3x3().normalized()
                    R_ft_o = (arm.matrix_world @ pb_ft.matrix).to_3x3().normalized()
                    R_tb_o = (arm.matrix_world @ pb_tb.matrix).to_3x3().normalized()

                    # World +X rotation swings downward limbs BACKWARD (+Y in Mixamo), -X swings FORWARD (-Y)
                    R_th_t = (mathutils.Matrix.Rotation(math.radians(rot_th), 3, "X") @ R_th_o).normalized()
                    q_th = set_pose_bone_world_rot(arm, pb_th, R_th_t)
                    bpy.context.view_layer.update()

                    R_sh_t = (mathutils.Matrix.Rotation(math.radians(rot_sh), 3, "X") @ R_sh_o).normalized()
                    q_sh = set_pose_bone_world_rot(arm, pb_sh, R_sh_t)
                    bpy.context.view_layer.update()

                    # Preserve dead-flat foot & toe world orientation!
                    q_ft = set_pose_bone_world_rot(arm, pb_ft, R_ft_o)
                    bpy.context.view_layer.update()
                    q_tb = set_pose_bone_world_rot(arm, pb_tb, R_tb_o)
                    bpy.context.view_layer.update()

                    new_leg_qs[f"mixamorig:{side}UpLeg"].append(q_th)
                    new_leg_qs[f"mixamorig:{side}Leg"].append(q_sh)
                    new_leg_qs[f"mixamorig:{side}Foot"].append(q_ft)
                    new_leg_qs[f"mixamorig:{side}ToeBase"].append(q_tb)
            for bn, qs_l in new_leg_qs.items():
                bone_quats[bn] = ensure_continuity(qs_l)

        # v10 Pass 1A-Coronal: Balanced A-frame coronal stance + midpoint recentering (preserves v9 fore-aft & flat soles!)
        n_cyc_stand = max(1, n_raw - 1) if is_loop else n_raw
        def _coronal_deg_mix(v: mathutils.Vector) -> float:
            return math.degrees(math.atan2(v.x, -v.z))

        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_coronal_meas_{clip_name}")
        mw_c = arm.matrix_world
        cor_deltas = {}
        for side in SIDES:
            s_sign = 1.0 if side == "Left" else -1.0
            th_cs, sh_cs = [], []
            for k in range(n_cyc_stand):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                p_th = mw_c @ arm.pose.bones[f"mixamorig:{side}UpLeg"].head
                p_kn = mw_c @ arm.pose.bones[f"mixamorig:{side}Leg"].head
                p_ft = mw_c @ arm.pose.bones[f"mixamorig:{side}Foot"].head
                th_cs.append(_coronal_deg_mix(p_kn - p_th))
                sh_cs.append(_coronal_deg_mix(p_ft - p_kn))
            th_cs.sort()
            sh_cs.sort()
            med_th = th_cs[len(th_cs) // 2]
            med_sh = sh_cs[len(sh_cs) // 2]
            if is_staggered:
                if side == "Left":
                    tgt_th, tgt_sh = 4.60, 2.20
                else:
                    tgt_th, tgt_sh = 5.20, 1.50
            elif clip_name == "salute":
                tgt_th, tgt_sh = 3.20, 1.20
            else:
                tgt_th, tgt_sh = 3.60, 1.40
            d_th = max(-7.0, min(7.0, med_th - s_sign * tgt_th))
            d_sh = max(-7.0, min(7.0, med_sh - s_sign * tgt_sh))
            cor_deltas[side] = (d_th, d_sh)

        if any(abs(dt) > 0.15 or abs(ds) > 0.15 for dt, ds in cor_deltas.values()):
            new_cor_qs = {
                f"mixamorig:{side}{part}": []
                for side in SIDES
                for part in ("UpLeg", "Leg", "Foot", "ToeBase")
            }
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                for side in SIDES:
                    d_th, d_sh = cor_deltas[side]
                    pb_th = arm.pose.bones[f"mixamorig:{side}UpLeg"]
                    pb_sh = arm.pose.bones[f"mixamorig:{side}Leg"]
                    pb_ft = arm.pose.bones[f"mixamorig:{side}Foot"]
                    pb_tb = arm.pose.bones[f"mixamorig:{side}ToeBase"]
                    R_th_o = (arm.matrix_world @ pb_th.matrix).to_3x3().normalized()
                    R_sh_o = (arm.matrix_world @ pb_sh.matrix).to_3x3().normalized()
                    R_ft_o = (arm.matrix_world @ pb_ft.matrix).to_3x3().normalized()
                    R_tb_o = (arm.matrix_world @ pb_tb.matrix).to_3x3().normalized()

                    # World +Y rotation reduces +X coronal angle while preserving Y fore-aft geometry
                    q_th = set_pose_bone_world_rot(arm, pb_th, (mathutils.Matrix.Rotation(math.radians(d_th), 3, "Y") @ R_th_o).normalized())
                    bpy.context.view_layer.update()
                    q_sh = set_pose_bone_world_rot(arm, pb_sh, (mathutils.Matrix.Rotation(math.radians(d_sh), 3, "Y") @ R_sh_o).normalized())
                    bpy.context.view_layer.update()
                    q_ft = set_pose_bone_world_rot(arm, pb_ft, R_ft_o)
                    bpy.context.view_layer.update()
                    q_tb = set_pose_bone_world_rot(arm, pb_tb, R_tb_o)
                    bpy.context.view_layer.update()

                    new_cor_qs[f"mixamorig:{side}UpLeg"].append(q_th)
                    new_cor_qs[f"mixamorig:{side}Leg"].append(q_sh)
                    new_cor_qs[f"mixamorig:{side}Foot"].append(q_ft)
                    new_cor_qs[f"mixamorig:{side}ToeBase"].append(q_tb)
            for bn, qs_c in new_cor_qs.items():
                bone_quats[bn] = ensure_continuity(qs_c)

        # Midpoint refinement: recenter ankle midpoint beneath true hip-bar center (preserves symmetrical / \ stance!)
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_coronal_mid_{clip_name}")
        mids, hts = [], []
        for k in range(n_cyc_stand):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            p_lh = mw_c @ arm.pose.bones["mixamorig:LeftUpLeg"].head
            p_rh = mw_c @ arm.pose.bones["mixamorig:RightUpLeg"].head
            p_lf = mw_c @ arm.pose.bones["mixamorig:LeftFoot"].head
            p_rf = mw_c @ arm.pose.bones["mixamorig:RightFoot"].head
            mids.append(0.5 * (p_lf.x + p_rf.x) - 0.5 * (p_lh.x + p_rh.x))
            hts.append(max(0.4, 0.5 * (p_lh.z + p_rh.z) - 0.5 * (p_lf.z + p_rf.z)))
        mean_mid = sum(mids) / len(mids)
        mean_ht = sum(hts) / len(hts)
        if abs(mean_mid) > 0.015:
            common_roll = max(-0.8, min(0.8, math.degrees(math.atan2(mean_mid, mean_ht))))
            R_mid = mathutils.Matrix.Rotation(math.radians(common_roll), 3, "Y")
            new_mid_qs = {
                f"mixamorig:{side}{part}": []
                for side in SIDES
                for part in ("UpLeg", "Leg", "Foot", "ToeBase")
            }
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                for side in SIDES:
                    pb_th = arm.pose.bones[f"mixamorig:{side}UpLeg"]
                    pb_sh = arm.pose.bones[f"mixamorig:{side}Leg"]
                    pb_ft = arm.pose.bones[f"mixamorig:{side}Foot"]
                    pb_tb = arm.pose.bones[f"mixamorig:{side}ToeBase"]
                    R_th_o = (arm.matrix_world @ pb_th.matrix).to_3x3().normalized()
                    R_sh_o = (arm.matrix_world @ pb_sh.matrix).to_3x3().normalized()
                    R_ft_o = (arm.matrix_world @ pb_ft.matrix).to_3x3().normalized()
                    R_tb_o = (arm.matrix_world @ pb_tb.matrix).to_3x3().normalized()
                    q_th = set_pose_bone_world_rot(arm, pb_th, (R_mid @ R_th_o).normalized())
                    bpy.context.view_layer.update()
                    q_sh = set_pose_bone_world_rot(arm, pb_sh, (R_mid @ R_sh_o).normalized())
                    bpy.context.view_layer.update()
                    q_ft = set_pose_bone_world_rot(arm, pb_ft, R_ft_o)
                    bpy.context.view_layer.update()
                    q_tb = set_pose_bone_world_rot(arm, pb_tb, R_tb_o)
                    bpy.context.view_layer.update()
                    new_mid_qs[f"mixamorig:{side}UpLeg"].append(q_th)
                    new_mid_qs[f"mixamorig:{side}Leg"].append(q_sh)
                    new_mid_qs[f"mixamorig:{side}Foot"].append(q_ft)
                    new_mid_qs[f"mixamorig:{side}ToeBase"].append(q_tb)
            for bn, qs_m in new_mid_qs.items():
                bone_quats[bn] = ensure_continuity(qs_m)

        # v11 Pass 1A-KneeYaw: Align standing knee/shin heading cleanly over each planted foot's outward yaw!
        # Prevents twisted ankles (e.g. knee pointing 0 deg straight while planted boot points 14 deg outward).
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_knee_yaw_{clip_name}")
        mw_ky = arm.matrix_world
        mw3_ky = mw_ky.to_3x3().normalized()
        ky_deltas = {}
        for side in SIDES:
            s_sign = 1.0 if side == "Left" else -1.0
            pb_th = arm.pose.bones[f"mixamorig:{side}UpLeg"]
            R_b_th = (mw3_ky @ pb_th.bone.matrix_local.to_3x3()).normalized()
            v_lat_loc = R_b_th.transposed() @ mathutils.Vector((1.0, 0.0, 0.0))
            yaws = []
            for k in range(n_cyc_stand):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                Rw = (mw_ky @ pb_th.matrix).to_3x3().normalized()
                vl = Rw @ v_lat_loc
                fh = vl.cross(mathutils.Vector((0.0, 0.0, 1.0)))
                fh.z = 0.0
                if fh.length > 1e-5:
                    fh.normalize()
                    yaws.append(math.degrees(math.atan2(fh.x, -fh.y)))
            if yaws:
                yaws.sort()
                med_y = yaws[len(yaws) // 2]
                tgt_ky = s_sign * (6.0 if side == "Left" else 8.5) if is_staggered else s_sign * 5.0
                ky_deltas[side] = max(-12.0, min(12.0, 0.80 * (tgt_ky - med_y)))
            else:
                ky_deltas[side] = 0.0
        if any(abs(dy) > 0.3 for dy in ky_deltas.values()):
            upd_ky = {f"mixamorig:{side}{part}": [] for side in SIDES for part in ("UpLeg", "Leg")}
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                for side in SIDES:
                    Rz_ky = mathutils.Matrix.Rotation(math.radians(ky_deltas[side]), 3, "Z")
                    pb_th = arm.pose.bones[f"mixamorig:{side}UpLeg"]
                    pb_sh = arm.pose.bones[f"mixamorig:{side}Leg"]
                    R_th_o = (arm.matrix_world @ pb_th.matrix).to_3x3().normalized()
                    R_sh_o = (arm.matrix_world @ pb_sh.matrix).to_3x3().normalized()
                    q_th = set_pose_bone_world_rot(arm, pb_th, (Rz_ky @ R_th_o).normalized())
                    bpy.context.view_layer.update()
                    q_sh = set_pose_bone_world_rot(arm, pb_sh, (Rz_ky @ R_sh_o).normalized())
                    bpy.context.view_layer.update()
                    upd_ky[f"mixamorig:{side}UpLeg"].append(q_th)
                    upd_ky[f"mixamorig:{side}Leg"].append(q_sh)
            for bn, qsk in upd_ky.items():
                bone_quats[bn] = ensure_continuity(qsk)

        # v11 Pass 1A-Feet: Plant standing feet dead-flat (0 deg roll, 0 deg pitch) with balanced natural outward yaw!
        # Removes raw GVHMR ankle roll/eversion, upturned toes, and asymmetric left-skewed foot yaw on ALL standing clips.
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_feet_flat_{clip_name}")
        mw_f = arm.matrix_world
        mw3_f = mw_f.to_3x3().normalized()
        foot_flat_info = {}
        for side in SIDES:
            s_sign = 1.0 if side == "Left" else -1.0  # +X = Left, -Y = Fwd -> +Z rot turns toes Left (+X)
            pb_ft = arm.pose.bones[f"mixamorig:{side}Foot"]
            pb_tb = arm.pose.bones[f"mixamorig:{side}ToeBase"]
            R_bind_ft = (mw3_f @ pb_ft.bone.matrix_local.to_3x3()).normalized()
            R_bind_tb = (mw3_f @ pb_tb.bone.matrix_local.to_3x3()).normalized()
            raw_out_yaws = []
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                v_toe = (mw_f @ pb_tb.tail) - (mw_f @ pb_tb.head)
                yaw_deg = math.degrees(math.atan2(v_toe.x, -v_toe.y))
                raw_out_yaws.append(s_sign * yaw_deg)
            cyc_yaws = sorted(raw_out_yaws[:n_cyc_stand])
            med_out_yaw = cyc_yaws[len(cyc_yaws) // 2]
            if is_staggered:
                tgt_out_yaw = 8.5 if side == "Left" else 13.0
            else:
                tgt_out_yaw = 7.5
            foot_flat_info[side] = (s_sign, R_bind_ft, R_bind_tb, raw_out_yaws, med_out_yaw, tgt_out_yaw)

        new_ft_qs = {
            f"mixamorig:{side}{part}": []
            for side in SIDES
            for part in ("Foot", "ToeBase")
        }
        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            for side in SIDES:
                s_sign, R_bind_ft, R_bind_tb, raw_out_yaws, med_out_yaw, tgt_out_yaw = foot_flat_info[side]
                out_yaw_k = tgt_out_yaw + max(-2.5, min(2.5, 0.15 * (raw_out_yaws[k] - med_out_yaw)))
                Rz_ft = mathutils.Matrix.Rotation(math.radians(s_sign * out_yaw_k), 3, "Z")
                pb_ft = arm.pose.bones[f"mixamorig:{side}Foot"]
                pb_tb = arm.pose.bones[f"mixamorig:{side}ToeBase"]
                q_ft = set_pose_bone_world_rot(arm, pb_ft, (Rz_ft @ R_bind_ft).normalized())
                bpy.context.view_layer.update()
                q_tb = set_pose_bone_world_rot(arm, pb_tb, (Rz_ft @ R_bind_tb).normalized())
                bpy.context.view_layer.update()
                new_ft_qs[f"mixamorig:{side}Foot"].append(q_ft)
                new_ft_qs[f"mixamorig:{side}ToeBase"].append(q_tb)
        for bn, qs_ft in new_ft_qs.items():
            bone_quats[bn] = ensure_continuity(qs_ft)

        # Re-ground Hips.z across ALL frames so soles stay flush at Z = +0.002 m after sagittal + coronal + flat-foot balance
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_plumb_z_{clip_name}")
        deps_p = bpy.context.evaluated_depsgraph_get()
        z_samples = []
        for sk in range(n_raw):
            bpy.context.scene.frame_set(sk + 1)
            bpy.context.view_layer.update()
            z_samples.append(measure_mesh_min_z(mesh_objs, deps_p))
        z_shift = min(z_samples) - 0.002
        if abs(z_shift) > 0.001:
            hips_locs = [
                hips_rest_inv @ (arm_mw_inv @ (arm_mw @ (hips_rest_mat @ hl) - mathutils.Vector((0.0, 0.0, z_shift))))
                for hl in hips_locs
            ]

    # v7 Pass 1B: Global GVHMR Upright Thoracic + Cervical Posture Calibration
    # Removes systematic monocular forward spine hunch + tech-neck BEFORE gaze calibration
    w_spine = 0.0 if clip_name in POSTURE_EXEMPT_SPINE else (0.35 if clip_name in POSTURE_LIGHT_SPINE else 1.0)
    w_neck = 0.0 if clip_name in POSTURE_EXEMPT_NECK else (0.55 if clip_name in POSTURE_LIGHT_NECK else 1.0)
    # On walk, raw indoor mocap has an extra +4 deg forward lean; pause1/pause2 sit ~1 deg forward of Stock shoulders
    extra_walk_spine = -1.3 if clip_name == "walk" else (-0.45 if clip_name in ("pause1", "pause2") else 0.0)
    if w_spine > 0.0 or w_neck > 0.0:
        for bn, ext_deg in (
            ("mixamorig:Spine",  -1.6 * w_spine + extra_walk_spine),
            ("mixamorig:Spine1", -1.6 * w_spine + extra_walk_spine),
            ("mixamorig:Spine2", -1.6 * w_spine + extra_walk_spine),
            ("mixamorig:Neck",   -4.5 * w_neck),
        ):
            if abs(ext_deg) > 0.05:
                R_ext = mathutils.Matrix.Rotation(math.radians(ext_deg), 3, "X")
                bone_quats[bn] = ensure_continuity([
                    (q.to_matrix() @ R_ext).to_quaternion().normalized()
                    for q in bone_quats[bn]
                ])

    # v8 Pass 1C: Athletic Walk Biomechanics (balanced centerline stride, straight-ahead boots, zero toe-drag!)
    # Fixes indoor slow-walk short bent-knee stride, forward lean, outward left-foot splay, and mid-swing foot drop.
    if clip_name in ("walk", "walkinj", "walkstlh", "walk_backward"):
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_walk_v8_{clip_name}")
        mw_w = arm.matrix_world
        mw3_w = mw_w.to_3x3().normalized()
        is_main_walk = (clip_name == "walk")

        # Precompute exact bind-pose local anatomical axes (+X Left, -Y Forward, +Z Up) for legs & feet
        bind_axes = {}
        for side in SIDES:
            for part in ("UpLeg", "Leg", "Foot"):
                bn = f"mixamorig:{side}{part}"
                R_b = (mw3_w @ arm.pose.bones[bn].bone.matrix_local.to_3x3()).normalized()
                bind_axes[bn] = (
                    R_b.transposed() @ mathutils.Vector((1.0, 0.0, 0.0)),   # lat (+X Left)
                    R_b.transposed() @ mathutils.Vector((0.0, -1.0, 0.0)),  # fwd (-Y Fwd)
                    R_b.transposed() @ mathutils.Vector((0.0, 0.0, 1.0)),   # up  (+Z Up)
                )

        # Measure cyclic per-frame kinematics BEFORE modifying any leg bones
        kin = {side: {"th_fwd": [], "sh_fwd": [], "th_lat": [], "ft_rx": [], "ft_ry": [], "ft_z": []} for side in SIDES}
        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            p_hips = mw_w @ arm.pose.bones["mixamorig:Hips"].head
            for side in SIDES:
                p_th = mw_w @ arm.pose.bones[f"mixamorig:{side}UpLeg"].head
                p_kn = mw_w @ arm.pose.bones[f"mixamorig:{side}Leg"].head
                p_ft = mw_w @ arm.pose.bones[f"mixamorig:{side}Foot"].head
                kin[side]["th_fwd"].append(math.degrees(math.atan2(-(p_kn.y - p_th.y), -(p_kn.z - p_th.z))))
                kin[side]["sh_fwd"].append(math.degrees(math.atan2(-(p_ft.y - p_kn.y), -(p_ft.z - p_kn.z))))
                kin[side]["th_lat"].append(math.degrees(math.atan2(p_kn.x - p_th.x, -(p_kn.z - p_th.z))))
                kin[side]["ft_rx"].append(p_ft.x - p_hips.x)
                kin[side]["ft_ry"].append(-(p_ft.y - p_hips.y))  # + = foot ahead of hips
                kin[side]["ft_z"].append(p_ft.z)

        # Cyclic forward velocity of foot relative to hips (> 0 = swinging forward, < 0 = stance pushing back)
        n_cyc = max(1, n_raw - 1) if is_loop else n_raw
        vel_fwd = {side: [] for side in SIDES}
        min_az = {side: min(kin[side]["ft_z"]) for side in SIDES}
        for side in SIDES:
            ry = kin[side]["ft_ry"]
            for k in range(n_raw):
                if is_loop:
                    kp = (k + 1) % n_cyc
                    km = (k - 1) % n_cyc
                else:
                    kp = min(n_raw - 1, k + 1)
                    km = max(0, k - 1)
                vel_fwd[side].append(0.5 * (ry[kp] - ry[km]))

        def _sstep(edge0: float, edge1: float, x: float) -> float:
            t = max(0.0, min(1.0, (x - edge0) / (edge1 - edge0)))
            return t * t * (3.0 - 2.0 * t)

        def _singularity_free_yaw_deg(R_w: mathutils.Matrix, v_lat_loc: mathutils.Vector) -> float:
            v_lat_w = R_w @ v_lat_loc
            fwd_h = v_lat_w.cross(mathutils.Vector((0.0, 0.0, 1.0)))
            fwd_h.z = 0.0
            if fwd_h.length < 1e-5:
                return 0.0
            fwd_h.normalize()
            return math.degrees(math.atan2(fwd_h.x, -fwd_h.y))  # + = Left (+X), - = Right (-X)

        new_walk_qs = {
            f"mixamorig:{side}{part}": []
            for side in SIDES
            for part in ("UpLeg", "Leg", "Foot", "ToeBase")
        }

        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            for side in SIDES:
                s_sign = +1.0 if side == "Left" else -1.0  # +X is Left, -X is Right in Mixamo Blender space
                bn_th = f"mixamorig:{side}UpLeg"
                bn_sh = f"mixamorig:{side}Leg"
                bn_ft = f"mixamorig:{side}Foot"
                bn_tb = f"mixamorig:{side}ToeBase"
                pb_th = arm.pose.bones[bn_th]
                pb_sh = arm.pose.bones[bn_sh]
                pb_ft = arm.pose.bones[bn_ft]
                pb_tb = arm.pose.bones[bn_tb]

                R_th_o = (mw_w @ pb_th.matrix).to_3x3().normalized()
                R_sh_o = (mw_w @ pb_sh.matrix).to_3x3().normalized()
                R_ft_o = (mw_w @ pb_ft.matrix).to_3x3().normalized()
                R_tb_o = (mw_w @ pb_tb.matrix).to_3x3().normalized()

                if is_main_walk:
                    th_f = kin[side]["th_fwd"][k]
                    sh_f = kin[side]["sh_fwd"][k]
                    ft_rx = kin[side]["ft_rx"][k]
                    ft_ry = kin[side]["ft_ry"][k]
                    ft_z = kin[side]["ft_z"][k]
                    vf = vel_fwd[side][k]
                    knee_flex = th_f - sh_f

                    # 1. Thigh: symmetric balanced stride expansion (0 deg forward bias -> centered under pelvis!)
                    # Boosts front reach to ~+0.35m AND rear push-off to ~-0.32m so pelY-ankY lands at Stock -0.015m!
                    d_th_fwd = 0.24 * th_f
                    new_th_f = th_f + d_th_fwd

                    # Pull wide outward coronal foot flare smoothly onto a crisp symmetric track (<= 13cm on Carth!)
                    outward_m = s_sign * ft_rx  # > 0 means outward from centerline
                    excess_lat_m = max(0.0, outward_m - 0.092)
                    pull_in_deg = min(7.5, math.degrees(math.atan2(1.05 * excess_lat_m, 0.82)))
                    rot_y_deg = s_sign * pull_in_deg  # +Y pulls Left (+X) inward toward -X; -Y pulls Right (-X) inward!

                    # Remove excess hip external twist so knee hinge drives straight forward in sagittal plane
                    th_yaw = _singularity_free_yaw_deg(R_th_o, bind_axes[bn_th][0])
                    d_th_yaw = max(-22.0, min(22.0, -0.85 * th_yaw))

                    # Apply world Z yaw -> world Y adduction -> world X sagittal pitch (RotX(-deg) swings forward!)
                    R_th_t = (
                        mathutils.Matrix.Rotation(math.radians(-d_th_fwd), 3, "X")
                        @ mathutils.Matrix.Rotation(math.radians(rot_y_deg), 3, "Y")
                        @ mathutils.Matrix.Rotation(math.radians(d_th_yaw), 3, "Z")
                        @ R_th_o
                    ).normalized()
                    q_th = set_pose_bone_world_rot(arm, pb_th, R_th_t)
                    bpy.context.view_layer.update()

                    # Direct 3D thigh outward-flare guard: never let knee flare outside hip track at any pitch!
                    p_th_now = mw_w @ pb_th.head
                    p_kn_now = mw_w @ pb_sh.head
                    v_th_now = p_kn_now - p_th_now
                    if s_sign * v_th_now.x > 0.012:
                        u_th = v_th_now.normalized()
                        u_th_t = mathutils.Vector((s_sign * (0.012 + 0.18 * (s_sign * v_th_now.x - 0.012)), v_th_now.y, v_th_now.z)).normalized()
                        R_th_t = (iks.shortest_arc_mat3(u_th, u_th_t) @ R_th_t).normalized()
                        q_th = set_pose_bone_world_rot(arm, pb_th, R_th_t)
                        bpy.context.view_layer.update()

                    # 2. Shin: natural athletic heel-strike extension (no goose-step!) + crisp mid-swing lift clearance
                    w_reach = _sstep(5.0, 16.0, th_f) * _sstep(-8.0, 6.0, sh_f)
                    d_sh_extend = w_reach * 0.36 * max(0.0, knee_flex - 9.5)
                    w_swing = (
                        _sstep(0.014, 0.052, ft_z - min_az[side])
                        * _sstep(0.002, 0.018, vf)
                        * _sstep(10.0, -4.0, sh_f)
                    )
                    d_sh_lift = 5.0 * w_swing
                    # Also carry rear push-off extension smoothly into trailing shin so back foot reaches ~-0.32m!
                    d_sh_rear = 0.20 * min(0.0, sh_f) if vf < 0.0 else 0.0
                    new_sh_f = sh_f + d_th_fwd + d_sh_extend - d_sh_lift + d_sh_rear
                    # Strict hyperextension guard: knee flexion >= 6.0 deg
                    if (new_th_f - new_sh_f) < 6.0:
                        new_sh_f = new_th_f - 6.0
                    d_sh_fwd_total = new_sh_f - sh_f

                    # Also align shin yaw into clean sagittal plane
                    sh_yaw = _singularity_free_yaw_deg(R_sh_o, bind_axes[bn_sh][0])
                    d_sh_yaw = max(-24.0, min(24.0, -0.88 * sh_yaw))
                    R_sh_t = (
                        mathutils.Matrix.Rotation(math.radians(-d_sh_fwd_total), 3, "X")
                        @ mathutils.Matrix.Rotation(math.radians(rot_y_deg * 0.85), 3, "Y")
                        @ mathutils.Matrix.Rotation(math.radians(d_sh_yaw), 3, "Z")
                        @ R_sh_o
                    ).normalized()
                    q_sh = set_pose_bone_world_rot(arm, pb_sh, R_sh_t)
                    bpy.context.view_layer.update()

                    # Direct 3D shin sagittal-plane alignment: works at EVERY knee flexion angle (eliminates rear-lift outward kick!)
                    p_kn_s = mw_w @ pb_sh.head
                    p_ft_s = mw_w @ pb_ft.head
                    v_sh_now = p_ft_s - p_kn_s
                    if v_sh_now.length > 1e-4:
                        u_sh = v_sh_now.normalized()
                        # Keep only 12% subtle lateral sway; eliminate outward hockey-stick kick completely!
                        u_sh_t = mathutils.Vector((v_sh_now.x * 0.12, v_sh_now.y, v_sh_now.z)).normalized()
                        R_sh_t = (iks.shortest_arc_mat3(u_sh, u_sh_t) @ R_sh_t).normalized()
                        q_sh = set_pose_bone_world_rot(arm, pb_sh, R_sh_t)
                        bpy.context.view_layer.update()

                    # 3. Foot & Toe: straight-ahead boot yaw (zero duck-foot!), crisp heel strike, zero mid-swing toe drag!
                    ft_yaw = _singularity_free_yaw_deg(R_ft_o, bind_axes[bn_ft][0])
                    base_yaw = s_sign * 1.5  # subtle 1.5 deg natural athletic toe alignment
                    tgt_yaw = base_yaw + 0.12 * (ft_yaw - base_yaw)
                    if side == "Left":
                        tgt_yaw = max(-1.5, min(3.5, tgt_yaw))
                    else:
                        tgt_yaw = max(-3.5, min(1.5, tgt_yaw))
                    d_ft_yaw = tgt_yaw - ft_yaw
                    R_ft_1 = (mathutils.Matrix.Rotation(math.radians(d_ft_yaw), 3, "Z") @ R_ft_o).normalized()

                    # Damp foot inversion/eversion roll by 75% so boot sole tracks square to the ground
                    v_lat_1 = R_ft_1 @ bind_axes[bn_ft][0]
                    ft_roll_deg = math.degrees(math.asin(max(-1.0, min(1.0, v_lat_1.z))))
                    # RotY(+phi) maps (+1,0,0) -> (+cos,0,-sin), so +ft_roll_deg zeroes +z tilt!
                    R_ft_2 = (mathutils.Matrix.Rotation(math.radians(0.75 * ft_roll_deg), 3, "Y") @ R_ft_1).normalized()

                    # Sagittal ankle pitch calibration (+ = toes UP dorsiflexion, - = toes DOWN plantarflexion)
                    v_fwd_2 = R_ft_2 @ bind_axes[bn_ft][1]
                    ft_pit_deg = math.degrees(math.asin(max(-1.0, min(1.0, v_fwd_2.z))))
                    d_ft_pit = 0.0
                    # (a) Natural heel-strike dorsiflexion (~ +11 deg toes up when reaching forward)
                    w_hs = _sstep(6.0, 16.0, th_f) * _sstep(0.08, 0.22, ft_ry)
                    if w_hs > 1e-3 and ft_pit_deg < 11.0:
                        d_ft_pit += w_hs * (11.0 - ft_pit_deg) * 0.55
                    # (b) Mid-swing anti-toe-drag: prevent toes drooping below -5 deg while swinging forward!
                    w_sw_toe = _sstep(0.002, 0.018, vf) * _sstep(-0.22, 0.05, ft_ry)
                    if w_sw_toe > 1e-3 and (ft_pit_deg + d_ft_pit) < -4.0:
                        d_ft_pit += w_sw_toe * (-4.0 - (ft_pit_deg + d_ft_pit)) * 0.85
                    # (c) Flat stance sole during flat-foot support (before push-off heel lift)
                    w_flat = _sstep(0.005, -0.008, vf) * _sstep(0.025, 0.008, ft_z - min_az[side]) * _sstep(-0.14, 0.08, ft_ry)
                    if w_flat > 1e-3:
                        d_ft_pit += w_flat * (0.0 - (ft_pit_deg + d_ft_pit)) * 0.75

                    R_ft_t = (mathutils.Matrix.Rotation(math.radians(-d_ft_pit), 3, "X") @ R_ft_2).normalized()
                    R_ft_delta = (R_ft_t @ R_ft_o.transposed()).normalized()
                    R_tb_t = (R_ft_delta @ R_tb_o).normalized()

                    q_ft = set_pose_bone_world_rot(arm, pb_ft, R_ft_t)
                    bpy.context.view_layer.update()
                    q_tb = set_pose_bone_world_rot(arm, pb_tb, R_tb_t)
                    bpy.context.view_layer.update()

                    new_walk_qs[bn_th].append(q_th)
                    new_walk_qs[bn_sh].append(q_sh)
                    new_walk_qs[bn_ft].append(q_ft)
                    new_walk_qs[bn_tb].append(q_tb)
                else:
                    # Other walk variants (walkinj, walkstlh, walk_backward): preserve style, gently tame duck-foot splay!
                    ft_yaw = _singularity_free_yaw_deg(R_ft_o, bind_axes[bn_ft][0])
                    max_out = 9.0 if clip_name == "walkstlh" else 6.0
                    tgt_yaw = max(-max_out, min(max_out, ft_yaw * 0.45))
                    d_ft_yaw = tgt_yaw - ft_yaw
                    R_ft_t = (mathutils.Matrix.Rotation(math.radians(d_ft_yaw), 3, "Z") @ R_ft_o).normalized()
                    R_tb_t = (mathutils.Matrix.Rotation(math.radians(d_ft_yaw), 3, "Z") @ R_tb_o).normalized()
                    q_ft = set_pose_bone_world_rot(arm, pb_ft, R_ft_t)
                    bpy.context.view_layer.update()
                    q_tb = set_pose_bone_world_rot(arm, pb_tb, R_tb_t)
                    bpy.context.view_layer.update()
                    new_walk_qs[bn_th].append(bone_quats[bn_th][k])
                    new_walk_qs[bn_sh].append(bone_quats[bn_sh][k])
                    new_walk_qs[bn_ft].append(q_ft)
                    new_walk_qs[bn_tb].append(q_tb)

        for bn, qs_w in new_walk_qs.items():
            bone_quats[bn] = ensure_continuity(qs_w)

        # Smooth cyclic per-frame grounding of Hips.z on main walk so stance soles stay flush at Z = +0.002 m!
        if is_main_walk:
            bake_keyframes(arm, bone_quats, hips_locs, n_raw, "_tmp_walk_v8_z")
            deps_w = bpy.context.evaluated_depsgraph_get()
            raw_z_errs = []
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                raw_z_errs.append(measure_mesh_min_z(mesh_objs, deps_w) - 0.002)
            # Cyclic Gaussian smoothing (sigma=1.5) preserves smooth natural vertical gait bob while preventing floor dip!
            rad_z = 4
            w_z = [math.exp(-0.5 * (d / 1.5) ** 2) for d in range(-rad_z, rad_z + 1)]
            w_z_sum = sum(w_z)
            sm_z_errs = []
            for k in range(n_raw):
                acc = 0.0
                for idx_d, d in enumerate(range(-rad_z, rad_z + 1)):
                    j = (k + d) % n_cyc if is_loop else max(0, min(n_raw - 1, k + d))
                    acc += w_z[idx_d] * raw_z_errs[j]
                sm_z_errs.append(acc / w_z_sum)
            # Enforce exact floor non-penetration while keeping smooth ceiling
            final_z_shifts = [min(raw_z_errs[k], sm_z_errs[k]) for k in range(n_raw)]
            hips_locs = [
                hips_rest_inv @ (arm_mw_inv @ (arm_mw @ (hips_rest_mat @ hips_locs[k]) - mathutils.Vector((0.0, 0.0, final_z_shifts[k]))))
                for k in range(n_raw)
            ]

    # v10 Pass 1D: Upper-body coronal leveling, walk shoulder yaw balance, proud shoulder retraction & arm hang
    # Placed immediately before gaze calibration so the gaze pass automatically levels chin/head pitch afterward!
    if clip_name in POSTURE_V10:
        n_cyc_u = max(1, n_raw - 1) if is_loop else n_raw
        mw_u = arm.matrix_world

        # 1D.1: Spine coronal shoulder-leveling, walk shoulder yaw bias removal, and mild proud thoracic extension
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_v10_upper_{clip_name}")
        sh_rolls, sh_yaws = [], []
        for k in range(n_cyc_u):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            p_la = mw_u @ arm.pose.bones["mixamorig:LeftArm"].head
            p_ra = mw_u @ arm.pose.bones["mixamorig:RightArm"].head
            d_sh = p_la - p_ra
            sh_rolls.append(math.degrees(math.atan2(d_sh.z, math.hypot(d_sh.x, d_sh.y))))
            sh_yaws.append(math.degrees(math.atan2(-d_sh.y, d_sh.x)))

        if clip_name == "walk":
            roll_fix = max(-2.0, min(2.0, 0.80 * (sum(sh_rolls) / len(sh_rolls))))
            yaw_fix = max(-5.5, min(5.5, 1.20 * (sum(sh_yaws) / len(sh_yaws))))
        else:
            s_rolls = sorted(sh_rolls)
            roll_fix = max(-3.5, min(3.5, 0.90 * s_rolls[len(s_rolls) // 2]))
            yaw_fix = 0.0

        ext_total_map = {
            "pause1": -1.5, "pause2": -1.5,
            "walk": -1.1,
            "pausebrd": -0.5,
            "standstill": -0.4, "listen": -0.4,
        }
        ext_total = ext_total_map.get(clip_name, 0.0)

        if abs(roll_fix) > 0.08 or abs(yaw_fix) > 0.08 or abs(ext_total) > 0.05:
            sp_chain = [
                ("mixamorig:Spine",  0.40, 0.00),
                ("mixamorig:Spine1", 0.35, 0.35),
                ("mixamorig:Spine2", 0.25, 0.65),
            ]
            upd_sp = {bn: [] for bn, _, _ in sp_chain}
            upd_sp["mixamorig:Neck"] = []
            upd_sp["mixamorig:Head"] = []
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                orig_rw = {
                    bn: (arm.matrix_world @ arm.pose.bones[bn].matrix).to_3x3().normalized()
                    for bn in ("mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head")
                }
                c_roll, c_yaw, c_ext = 0.0, 0.0, 0.0
                for bn, w_ry, w_ex in sp_chain:
                    c_roll += roll_fix * w_ry
                    c_yaw += yaw_fix * w_ry
                    c_ext += ext_total * w_ex
                    R_d = (
                        mathutils.Matrix.Rotation(math.radians(c_yaw), 3, "Z")
                        @ mathutils.Matrix.Rotation(math.radians(c_roll), 3, "Y")
                        @ mathutils.Matrix.Rotation(math.radians(c_ext), 3, "X")
                    )
                    q_n = set_pose_bone_world_rot(arm, arm.pose.bones[bn], (R_d @ orig_rw[bn]).normalized())
                    bpy.context.view_layer.update()
                    upd_sp[bn].append(q_n)
                # Preserve original head heading & level head roll smoothly across Neck -> Head
                R_neck_d = (
                    mathutils.Matrix.Rotation(math.radians(0.5 * yaw_fix), 3, "Z")
                    @ mathutils.Matrix.Rotation(math.radians(0.5 * roll_fix), 3, "Y")
                    @ mathutils.Matrix.Rotation(math.radians(ext_total), 3, "X")
                )
                q_nk = set_pose_bone_world_rot(arm, arm.pose.bones["mixamorig:Neck"], (R_neck_d @ orig_rw["mixamorig:Neck"]).normalized())
                bpy.context.view_layer.update()
                upd_sp["mixamorig:Neck"].append(q_nk)
                R_head_d = mathutils.Matrix.Rotation(math.radians(ext_total), 3, "X")
                q_hd = set_pose_bone_world_rot(arm, arm.pose.bones["mixamorig:Head"], (R_head_d @ orig_rw["mixamorig:Head"]).normalized())
                bpy.context.view_layer.update()
                upd_sp["mixamorig:Head"].append(q_hd)
            for bn, qs_u in upd_sp.items():
                bone_quats[bn] = ensure_continuity(qs_u)

        # 1D.2: Bilateral clavicle retraction (pulls shoulder sockets gently back; restores upper-arm world orientation!)
        retract_map = {
            "pause1": 3.5, "pause2": 3.5, "walk": 3.5,
            "standstill": 2.5, "listen": 2.5, "pausebrd": 2.0,
        }
        retract_deg = retract_map.get(clip_name, 0.0)
        if retract_deg > 0.05:
            bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_v10_collar_{clip_name}")
            upd_col = {
                f"mixamorig:{side}{part}": []
                for side in SIDES
                for part in ("Shoulder", "Arm")
            }
            for k in range(n_raw):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                for side in SIDES:
                    s_sign = 1.0 if side == "Left" else -1.0
                    pb_col = arm.pose.bones[f"mixamorig:{side}Shoulder"]
                    pb_arm = arm.pose.bones[f"mixamorig:{side}Arm"]
                    R_col_o = (arm.matrix_world @ pb_col.matrix).to_3x3().normalized()
                    R_arm_o = (arm.matrix_world @ pb_arm.matrix).to_3x3().normalized()
                    # Mixamo +Y is backward: +Z rotates Left (+X) back, -Z rotates Right (-X) back
                    R_col_t = (mathutils.Matrix.Rotation(math.radians(s_sign * retract_deg), 3, "Z") @ R_col_o).normalized()
                    q_col = set_pose_bone_world_rot(arm, pb_col, R_col_t)
                    bpy.context.view_layer.update()
                    q_arm = set_pose_bone_world_rot(arm, pb_arm, R_arm_o)
                    bpy.context.view_layer.update()
                    upd_col[f"mixamorig:{side}Shoulder"].append(q_col)
                    upd_col[f"mixamorig:{side}Arm"].append(q_arm)
            for bn, qs_col in upd_col.items():
                bone_quats[bn] = ensure_continuity(qs_col)

        # 1D.3: Relaxed hanging-arm coronal symmetry & jacket clearance (plus subtle walk upper-arm bias cleanup)
        if clip_name in ARM_HANG_V10:
            bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_v10_arms_{clip_name}")
            arm_gain = 0.50 if clip_name == "pausebrd" else 1.0
            arm_cor_deltas = {}
            for side in SIDES:
                s_sign = 1.0 if side == "Left" else -1.0
                ups, lows = [], []
                for k in range(n_cyc_u):
                    bpy.context.scene.frame_set(k + 1)
                    bpy.context.view_layer.update()
                    p_sh = mw_u @ arm.pose.bones[f"mixamorig:{side}Arm"].head
                    p_el = mw_u @ arm.pose.bones[f"mixamorig:{side}ForeArm"].head
                    p_wr = mw_u @ arm.pose.bones[f"mixamorig:{side}Hand"].head
                    ups.append(math.degrees(math.atan2(p_el.x - p_sh.x, -(p_el.z - p_sh.z))))
                    lows.append(math.degrees(math.atan2(p_wr.x - p_el.x, -(p_wr.z - p_el.z))))
                ups.sort()
                lows.sort()
                d_up = max(-7.0, min(7.0, arm_gain * (ups[len(ups) // 2] - s_sign * 14.0)))
                d_lo = max(-11.0, min(11.0, arm_gain * (lows[len(lows) // 2] - s_sign * 9.0)))
                arm_cor_deltas[side] = (d_up, d_lo)

            if any(abs(du) > 0.15 or abs(dl) > 0.15 for du, dl in arm_cor_deltas.values()):
                upd_arms = {
                    f"mixamorig:{side}{part}": []
                    for side in SIDES
                    for part in ("Arm", "ForeArm")
                }
                for k in range(n_raw):
                    bpy.context.scene.frame_set(k + 1)
                    bpy.context.view_layer.update()
                    for side in SIDES:
                        d_up, d_lo = arm_cor_deltas[side]
                        pb_arm = arm.pose.bones[f"mixamorig:{side}Arm"]
                        pb_fa = arm.pose.bones[f"mixamorig:{side}ForeArm"]
                        R_arm_o = (arm.matrix_world @ pb_arm.matrix).to_3x3().normalized()
                        R_fa_o = (arm.matrix_world @ pb_fa.matrix).to_3x3().normalized()
                        q_arm = set_pose_bone_world_rot(arm, pb_arm, (mathutils.Matrix.Rotation(math.radians(d_up), 3, "Y") @ R_arm_o).normalized())
                        bpy.context.view_layer.update()
                        q_fa = set_pose_bone_world_rot(arm, pb_fa, (mathutils.Matrix.Rotation(math.radians(d_lo), 3, "Y") @ R_fa_o).normalized())
                        bpy.context.view_layer.update()
                        upd_arms[f"mixamorig:{side}Arm"].append(q_arm)
                        upd_arms[f"mixamorig:{side}ForeArm"].append(q_fa)
                for bn, qs_a in upd_arms.items():
                    bone_quats[bn] = ensure_continuity(qs_a)

            # Fine relaxed wrist-height check: if mean L-R wrist height diff still > 1 cm, nudge mean elbow flexion <= 2 deg/side
            bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_v10_wrz_{clip_name}")
            wr_dzs = []
            for k in range(n_cyc_u):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                p_lw = mw_u @ arm.pose.bones["mixamorig:LeftHand"].head
                p_rw = mw_u @ arm.pose.bones["mixamorig:RightHand"].head
                wr_dzs.append(p_lw.z - p_rw.z)
            wr_dzs.sort()
            med_wr_dz = wr_dzs[len(wr_dzs) // 2]
            if abs(med_wr_dz) > 0.010:
                # Forward-flexed forearm (~25cm): +X world rot lowers forearm slightly, -X raises forearm slightly
                d_el_deg = max(-2.0, min(2.0, (med_wr_dz / 0.25) * 45.0 * 0.5))
                upd_el = {"mixamorig:LeftForeArm": [], "mixamorig:RightForeArm": []}
                for k in range(n_raw):
                    bpy.context.scene.frame_set(k + 1)
                    bpy.context.view_layer.update()
                    for side, sg in (("Left", +1.0), ("Right", -1.0)):
                        pb_fa = arm.pose.bones[f"mixamorig:{side}ForeArm"]
                        R_fa_o = (arm.matrix_world @ pb_fa.matrix).to_3x3().normalized()
                        q_fa = set_pose_bone_world_rot(arm, pb_fa, (mathutils.Matrix.Rotation(math.radians(sg * d_el_deg), 3, "X") @ R_fa_o).normalized())
                        bpy.context.view_layer.update()
                        upd_el[f"mixamorig:{side}ForeArm"].append(q_fa)
                for bn, qs_e in upd_el.items():
                    bone_quats[bn] = ensure_continuity(qs_e)

        elif clip_name == "walk":
            # Retain captured walk forearm swing; only remove residual constant L/R upper-arm abduction bias if > 1 deg
            bake_keyframes(arm, bone_quats, hips_locs, n_raw, "_tmp_v10_walk_arms")
            up_l, up_r = [], []
            for k in range(n_cyc_u):
                bpy.context.scene.frame_set(k + 1)
                bpy.context.view_layer.update()
                p_ls = mw_u @ arm.pose.bones["mixamorig:LeftArm"].head
                p_le = mw_u @ arm.pose.bones["mixamorig:LeftForeArm"].head
                p_rs = mw_u @ arm.pose.bones["mixamorig:RightArm"].head
                p_re = mw_u @ arm.pose.bones["mixamorig:RightForeArm"].head
                up_l.append(math.degrees(math.atan2(p_le.x - p_ls.x, -(p_le.z - p_ls.z))))
                up_r.append(math.degrees(math.atan2(p_re.x - p_rs.x, -(p_re.z - p_rs.z))))
            asym = (sum(up_l) / len(up_l)) + (sum(up_r) / len(up_r))
            if abs(asym) > 1.0:
                d_u = max(-2.5, min(2.5, 0.5 * asym))
                R_wa = mathutils.Matrix.Rotation(math.radians(d_u), 3, "Y")
                upd_wa = {"mixamorig:LeftArm": [], "mixamorig:RightArm": []}
                for k in range(n_raw):
                    bpy.context.scene.frame_set(k + 1)
                    bpy.context.view_layer.update()
                    for side in SIDES:
                        pb_arm = arm.pose.bones[f"mixamorig:{side}Arm"]
                        R_arm_o = (arm.matrix_world @ pb_arm.matrix).to_3x3().normalized()
                        q_arm = set_pose_bone_world_rot(arm, pb_arm, (R_wa @ R_arm_o).normalized())
                        bpy.context.view_layer.update()
                        upd_wa[f"mixamorig:{side}Arm"].append(q_arm)
                for bn, qs_wa in upd_wa.items():
                    bone_quats[bn] = ensure_continuity(qs_wa)

    # Per-class head-relative gaze calibration (50% Neck + exact Head solve, re-measured after upright posture pass!)
    gaze_mode = prof.get("gaze_mode", "neutral")
    gaze_target = prof.get("gaze_target_deg", 5.0)
    delta_c_deg = 0.0

    # Re-measure head pitches AFTER v7 upright thoracic/cervical pass so gaze pass levels cleanly (up OR down!)
    bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_gaze_{clip_name}")
    cur_pitches = []
    for k in range(n_raw):
        bpy.context.scene.frame_set(k + 1)
        bpy.context.view_layer.update()
        cur_pitches.append(get_head_downward_pitch_deg(arm, bind_head_mat3))

    if gaze_mode in ("neutral", "walk", "attenuated", "gesture_head", "victory_level") and gaze_target is not None:
        if gaze_mode == "attenuated":
            upright = [p for p in cur_pitches if p < 32.0]
            ref_pitch = sorted(upright)[len(upright) // 2] if upright else sorted(cur_pitches)[0]
        elif gaze_mode in ("gesture_head", "victory_level"):
            edge_n = max(4, n_raw // 5)
            edge_samples = cur_pitches[:edge_n] + cur_pitches[-edge_n:]
            ref_pitch = sorted(edge_samples)[len(edge_samples) // 2]
        else:
            ref_pitch = sorted(cur_pitches)[len(cur_pitches) // 2]
        # Allow gentle negative correction too so upright spine/neck extension never tips gaze above horizon!
        delta_c_deg = max(-14.0, min(34.0, ref_pitch - gaze_target))

    need_gaze_pass = (
        abs(delta_c_deg) > 0.25
        or gaze_mode in ("lock_forward", "victory_level", "look_at_rhand")
    )
    if need_gaze_pass:
        neck_pb = arm.pose.bones["mixamorig:Neck"]
        head_pb = arm.pose.bones["mixamorig:Head"]
        R_rest_rel_head = (neck_pb.bone.matrix_local.inverted() @ head_pb.bone.matrix_local).to_3x3().normalized()

        new_neck_quats = []
        new_head_quats = []
        applied_deltas = []
        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()

            p_cur = cur_pitches[k]
            if gaze_mode == "lock_forward":
                alpha_deg = max(-14.0, min(34.0, 0.88 * (p_cur - gaze_target)))
            elif gaze_mode == "look_at_rhand":
                # Look directly at RightHand welding point instead of floor below!
                p_hd = arm.matrix_world @ head_pb.head
                p_rh = arm.matrix_world @ arm.pose.bones["mixamorig:RightHand"].head
                v_hr = p_rh - p_hd
                horiz_d = max(0.08, math.hypot(v_hr.x, v_hr.y))
                desired_p = max(24.0, min(40.0, math.degrees(math.atan2(-v_hr.z, horiz_d)) - 4.0))
                alpha_deg = max(-10.0, min(32.0, p_cur - desired_p))
            elif gaze_mode == "victory_level":
                f_prog = k / max(1.0, float(n_raw - 1))
                base_a = delta_c_deg
                if f_prog > 0.55:
                    w_end = iks.cos_step((f_prog - 0.55) / 0.28)
                    extra = max(-10.0, (p_cur - base_a) - gaze_target)
                    alpha_deg = base_a + w_end * 0.92 * extra
                else:
                    alpha_deg = base_a
            elif gaze_mode == "attenuated":
                w = max(0.0, min(1.0, (52.0 - p_cur) / 24.0))
                alpha_deg = w * delta_c_deg
            else:
                alpha_deg = delta_c_deg

            applied_deltas.append(alpha_deg)
            alpha_rad = math.radians(alpha_deg)
            R_world_head_orig = (arm.matrix_world @ head_pb.matrix).to_3x3().normalized()
            R_world_head_target = (R_world_head_orig @ mathutils.Matrix.Rotation(-alpha_rad, 3, "X")).normalized()

            # On blaster aim clips, also center head yaw smoothly toward straight forward (-Y)
            if clip_name in ("g5r1", "g5w1", "g5w1_cross", "g6r1", "g6w1"):
                D_h = R_world_head_target @ bind_head_mat3.transposed()
                # Bind head forward is -Y; D_h @ (0,-1,0) = (-D[0][1], -D[1][1], -D[2][1])
                hf = mathutils.Vector((-D_h[0][1], -D_h[1][1], 0.0))
                if hf.length > 1e-4:
                    hf.normalize()
                    h_yaw = math.atan2(hf.x, -hf.y)  # + = looking left (+X)
                    # Gently align head yaw straight forward (75% correction)
                    R_world_head_target = (mathutils.Matrix.Rotation(-0.75 * h_yaw, 3, "Z") @ R_world_head_target).normalized()

            # Only share upward lifts (alpha > 0) into Neck (45%); downward re-leveling stays purely in Head so Neck stays upright!
            neck_share = 0.45 if alpha_rad > 0.0 else 0.0
            q_neck_orig = bone_quats["mixamorig:Neck"][k]
            q_neck_new = (q_neck_orig.to_matrix() @ mathutils.Matrix.Rotation(-neck_share * alpha_rad, 3, "X")).to_quaternion().normalized()
            neck_pb.rotation_quaternion = q_neck_new
            bpy.context.view_layer.update()

            R_world_neck_new = (arm.matrix_world @ neck_pb.matrix).to_3x3().normalized()
            R_head_basis = (R_world_neck_new @ R_rest_rel_head).transposed() @ R_world_head_target
            q_head_new = R_head_basis.to_quaternion().normalized()

            new_neck_quats.append(q_neck_new)
            new_head_quats.append(q_head_new)

        bone_quats["mixamorig:Neck"] = ensure_continuity(new_neck_quats)
        bone_quats["mixamorig:Head"] = ensure_continuity(new_head_quats)
        delta_c_deg = sum(applied_deltas) / max(1, len(applied_deltas))

    # Finger & Thumb Reconstruction (unified 13-preset system from arm_ik_solver.py)
    f_sigma = float(prof.get("finger_sigma", 1.6))
    relaxed_blend = float(prof.get("relaxed_hand_blend", 0.0))
    total_spikes = 0
    total_boundaries = 0

    for side in SIDES:
        for fname in ORDINARY_FINGERS:
            bnames = [f"mixamorig:{side}Hand{fname}{p}" for p in (1, 2, 3)]
            repaired = []
            for bn in bnames:
                q_rep, ns, nb = repair_finger_discontinuities(bone_quats[bn])
                total_spikes += ns
                total_boundaries += nb
                repaired.append(gaussian_smooth_quats(q_rep, sigma=f_sigma, cyclic=is_loop))

            out_ph = [[], [], []]
            for k in range(n_raw):
                f1, s1, t1 = decompose_ordinary_finger(repaired[0][k])
                f2, s2, t2 = decompose_ordinary_finger(repaired[1][k])
                f3, s3, t3 = decompose_ordinary_finger(repaired[2][k])

                f1 = soft_clamp(f1, math.radians(-12.0), math.radians(92.0))
                curl_fac = max(0.0, min(1.0, f1 / math.radians(90.0)))
                s1_lim = math.radians(18.0) * (1.0 - 0.55 * curl_fac)
                s1 = soft_clamp(s1, -s1_lim, s1_lim)
                t1 = soft_clamp(t1, math.radians(-10.0), math.radians(10.0))

                f2 = soft_clamp(f2, math.radians(0.0), math.radians(108.0))
                s2 = soft_clamp(s2, math.radians(-4.0), math.radians(4.0))
                t2 = soft_clamp(t2, math.radians(-5.0), math.radians(5.0))

                f3 = soft_clamp(f3, math.radians(-4.0), math.radians(80.0))
                s3 = soft_clamp(s3, math.radians(-3.0), math.radians(3.0))
                t3 = soft_clamp(t3, math.radians(-4.0), math.radians(4.0))

                f3 = 0.85 * f3 + 0.15 * max(0.0, min(math.radians(75.0), 0.65 * f2))

                if relaxed_blend > 0.0:
                    rf1, rf2, rf3 = [math.radians(x) for x in iks.HAND_PRESETS_DEG["relaxed"][fname]]
                    f1 = (1.0 - relaxed_blend) * f1 + relaxed_blend * rf1
                    f2 = (1.0 - relaxed_blend) * f2 + relaxed_blend * rf2
                    f3 = (1.0 - relaxed_blend) * f3 + relaxed_blend * rf3
                    s1 *= (1.0 - 0.6 * relaxed_blend)
                    t1 *= (1.0 - 0.6 * relaxed_blend)

                preset_name, gw = iks.get_hand_preset_weight(clip_name, side, k, n_raw)
                if preset_name is not None and gw > 1e-4:
                    ptbl = iks.HAND_PRESETS_DEG[preset_name]
                    gf1, gf2, gf3 = [math.radians(x) for x in ptbl[fname]]
                    f1 = (1.0 - gw) * f1 + gw * gf1
                    f2 = (1.0 - gw) * f2 + gw * gf2
                    f3 = (1.0 - gw) * f3 + gw * gf3
                    s1 *= (1.0 - gw); s2 *= (1.0 - gw); s3 *= (1.0 - gw)
                    t1 *= (1.0 - gw); t2 *= (1.0 - gw); t3 *= (1.0 - gw)

                out_ph[0].append(compose_ordinary_finger(f1, s1, t1))
                out_ph[1].append(compose_ordinary_finger(f2, s2, t2))
                out_ph[2].append(compose_ordinary_finger(f3, s3, t3))

            for p_idx, bn in enumerate(bnames):
                bone_quats[bn] = ensure_continuity(out_ph[p_idx])

        # Thumb: oblique-axis repair + calibrated Mixamo preset blending
        for p in (1, 2, 3):
            bn = f"mixamorig:{side}HandThumb{p}"
            q_rep, ns, nb = repair_finger_discontinuities(bone_quats[bn])
            total_spikes += ns
            total_boundaries += nb
            q_sm = gaussian_smooth_quats(q_rep, sigma=max(1.8, f_sigma), cyclic=is_loop)
            if p >= 2:
                clamped = []
                for q in q_sm:
                    q_tw = mathutils.Quaternion((q.w, 0.0, q.y, 0.0))
                    if q_tw.magnitude > 1e-6:
                        q_tw.normalize()
                        q_sw = (q @ q_tw.conjugated()).normalized()
                        ang = 2.0 * math.atan2(q_tw.y, q_tw.w)
                        ang = soft_clamp(ang, math.radians(-16.0), math.radians(16.0))
                        q_tw_c = mathutils.Quaternion((math.cos(0.5 * ang), 0.0, math.sin(0.5 * ang), 0.0))
                        q = (q_sw @ q_tw_c).normalized()
                    clamped.append(q)
                q_sm = ensure_continuity(clamped)

            out_th = []
            for k in range(n_raw):
                q_cur = q_sm[k]
                preset_name, gw = iks.get_hand_preset_weight(clip_name, side, k, n_raw)
                if preset_name in MIXAMO_THUMB_PRESETS_DEG and gw > 1e-4:
                    xd, zd = MIXAMO_THUMB_PRESETS_DEG[preset_name][p - 1]
                    q_tgt = compose_mixamo_thumb_preset(side, xd, zd)
                    q_cur = slerp_safe(q_cur, q_tgt, min(0.90, gw))
                out_th.append(q_cur)
            bone_quats[bn] = ensure_continuity(out_th)

    # -----------------------------------------------------------------------
    # Phase B: Shared Target-Space 2-Bone Arm IK Contact & Aim Pass (Mixamo)
    # Runs BEFORE loop closure so cyclic clips stay 100% loop-seamless!
    # -----------------------------------------------------------------------
    arm_ik_applied = False
    if clip_name in ARM_IK_CLIPS:
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_ik_{clip_name}")
        arm_bones_out = {
            "Left":  ("mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand"),
            "Right": ("mixamorig:RightArm", "mixamorig:RightForeArm", "mixamorig:RightHand"),
        }
        updated_arm_qs = {bn: [] for trio in arm_bones_out.values() for bn in trio}

        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()
            mw = arm.matrix_world

            def bpos(nm):
                return mw @ arm.pose.bones[nm].head

            def brot(nm):
                return (mw @ arm.pose.bones[nm].matrix).to_3x3().normalized()

            pts = {
                "hips":     bpos("mixamorig:Hips"),
                "spine":    bpos("mixamorig:Spine1"),
                "chest":    bpos("mixamorig:Spine2"),
                "neck":     bpos("mixamorig:Neck"),
                "head":     bpos("mixamorig:Head"),
                "head_top": mw @ arm.pose.bones["mixamorig:Head"].tail,
                "l_sh":     bpos("mixamorig:LeftArm"),
                "l_el":     bpos("mixamorig:LeftForeArm"),
                "l_wr":     bpos("mixamorig:LeftHand"),
                "r_sh":     bpos("mixamorig:RightArm"),
                "r_el":     bpos("mixamorig:RightForeArm"),
                "r_wr":     bpos("mixamorig:RightHand"),
                "l_thigh":  bpos("mixamorig:LeftUpLeg"),
                "l_knee":   bpos("mixamorig:LeftLeg"),
                "r_thigh":  bpos("mixamorig:RightUpLeg"),
                "r_knee":   bpos("mixamorig:RightLeg"),
                "l_foot":   bpos("mixamorig:LeftFoot"),
                "r_foot":   bpos("mixamorig:RightFoot"),
            }

            body_up = mathutils.Vector((0.0, 0.0, 1.0))
            if clip_name in CANONICAL_FWD_AIM_CLIPS:
                body_fwd = mathutils.Vector((0.0, -1.0, 0.0))
                body_right = mathutils.Vector((-1.0, 0.0, 0.0))
            else:
                # Live horizontal body orientation (Mixamo: Right is -X, Left is +X, Fwd is -Y)
                lr_h = pts["r_thigh"] - pts["l_thigh"]; lr_h.z = 0.0
                lr_s = pts["r_sh"] - pts["l_sh"]; lr_s.z = 0.0
                lr = (lr_h.normalized() * 0.60 + lr_s.normalized() * 0.40)
                lr.z = 0.0
                body_right = lr.normalized() if lr.length > 1e-4 else mathutils.Vector((-1.0, 0.0, 0.0))
                body_fwd = body_up.cross(body_right).normalized()

            # Compute Mixamo hand/weapon direction vectors in world space
            r_idx = bpos("mixamorig:RightHandIndex1")
            r_mid = bpos("mixamorig:RightHandMiddle1")
            r_pnk = bpos("mixamorig:RightHandPinky1")
            l_idx = bpos("mixamorig:LeftHandIndex1")
            l_mid = bpos("mixamorig:LeftHandMiddle1")
            l_pnk = bpos("mixamorig:LeftHandPinky1")

            r_hand_dir = (r_mid - pts["r_wr"]).normalized()
            l_hand_dir = (l_mid - pts["l_wr"]).normalized()
            r_weapon_fwd = (r_idx - pts["r_wr"]).normalized()
            l_weapon_fwd = (l_idx - pts["l_wr"]).normalized()
            r_hand_up = (r_idx - r_pnk).normalized()
            l_hand_up = (l_idx - l_pnk).normalized()
            r_hilt_down = (r_pnk - r_idx).normalized()
            r_fa_ax = (pts["r_wr"] - pts["r_el"]).normalized()
            l_fa_ax = (pts["l_wr"] - pts["l_el"]).normalized()
            R_r_wr_cur = brot("mixamorig:RightHand")
            R_l_wr_cur = brot("mixamorig:LeftHand")
            r_palm_vec = r_hand_dir * iks.MIXAMO_RIG_PROFILE["palm_len"]
            l_palm_vec = l_hand_dir * iks.MIXAMO_RIG_PROFILE["palm_len"]

            cons = iks.compute_clip_arm_constraints(
                clip_name, k, n_raw, pts, body_fwd, body_right, body_up,
                iks.MIXAMO_RIG_PROFILE,
                R_r_wr_w=R_r_wr_cur,
                R_l_wr_w=R_l_wr_cur,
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
                apply_additive_twirl=True,
            )

            solved_el = {"Right": pts["r_el"].copy(), "Left": pts["l_el"].copy()}
            solved_wr = {"Right": pts["r_wr"].copy(), "Left": pts["l_wr"].copy()}
            solved_r_palm = pts["r_wr"] + r_palm_vec
            solved_r_hilt_down = r_hilt_down.copy()

            # Process order=0 (primary) then order=1 (secondary dependent)
            for order_pass in (0, 1):
                for side in ("Right", "Left"):
                    c = cons.get(side)
                    if not c or c.get("order", 0) != order_pass:
                        continue
                    sh_n, el_n, wr_n = arm_bones_out[side]
                    p_sh = pts["r_sh" if side == "Right" else "l_sh"]
                    p_el = pts["r_el" if side == "Right" else "l_el"]
                    p_wr = pts["r_wr" if side == "Right" else "l_wr"]
                    R_sh = brot(sh_n)
                    R_el = brot(el_n)
                    R_wr = brot(wr_n)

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
                                solved_r_hilt_down, iks.MIXAMO_RIG_PROFILE,
                            )
                            tap_pt = solved_el["Left"].lerp(solved_wr["Left"], 0.56) + body_up * (iks.MIXAMO_RIG_PROFILE["forearm_r"] + 0.015)
                            w_align_from = r_hand_dir
                            w_align_to = (tap_pt - tgt_wr).normalized()
                            w_align_w = 0.85 * c.get("weight", 1.0)
                        elif dyn == "r_saber_lower_hilt":
                            # Align Left hand orientation strictly to Right hand's solved hilt axis so BOTH hands grip the EXACT same cylinder!
                            hilt_up = (-solved_r_hilt_down).normalized()
                            l_fing_raw = body_fwd * 0.72 + body_right * 0.68
                            l_fing_tgt = l_fing_raw - hilt_up * l_fing_raw.dot(hilt_up)
                            l_fing_tgt = l_fing_tgt.normalized() if l_fing_tgt.length > 1e-4 else body_fwd.copy()
                            R_l_grip = iks.build_wrist_rot_for_socket(R_wr, l_hand_dir, l_hand_up, l_fing_tgt, hilt_up)
                            l_palm_rot = (R_l_grip @ R_wr.transposed()) @ l_palm_vec
                            tgt_wr = iks.resolve_dynamic_target(
                                dyn, solved_el["Right"], solved_wr["Right"], body_up, body_right,
                                solved_r_hilt_down, iks.MIXAMO_RIG_PROFILE,
                                p_prim_palm=solved_r_palm, sec_palm_vec=l_palm_rot,
                            )
                            t_wr_rot = R_l_grip
                            t_wr_rot_w = 0.94 * c.get("weight", 1.0)
                        else:
                            tgt_wr = iks.resolve_dynamic_target(
                                dyn, solved_el["Right"], solved_wr["Right"], body_up, body_right,
                                solved_r_hilt_down, iks.MIXAMO_RIG_PROFILE,
                                p_prim_palm=solved_r_palm, sec_palm_vec=l_palm_vec,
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
                    set_pose_bone_world_rot(arm, arm.pose.bones[sh_n], R_sh_o)
                    bpy.context.view_layer.update()
                    set_pose_bone_world_rot(arm, arm.pose.bones[el_n], R_el_o)
                    bpy.context.view_layer.update()
                    set_pose_bone_world_rot(arm, arm.pose.bones[wr_n], R_wr_o)
                    bpy.context.view_layer.update()

                    solved_el[side] = p_el_o
                    solved_wr[side] = p_wr_o
                    if side == "Right":
                        Q_wr_delta = R_wr_o @ R_wr.transposed()
                        solved_r_hilt_down = (Q_wr_delta @ r_hilt_down).normalized()
                        solved_r_palm = p_wr_o + (Q_wr_delta @ r_palm_vec)
                    arm_ik_applied = True

            for trio in arm_bones_out.values():
                for bn in trio:
                    updated_arm_qs[bn].append(arm.pose.bones[bn].rotation_quaternion.normalized())

        for bn, qs in updated_arm_qs.items():
            bone_quats[bn] = ensure_continuity(qs)

    # Symmetric Cyclic Loop Fitting (half-open cycle N = n_raw - 1)
    n_out = n_raw
    if is_loop and n_raw >= 12:
        N = n_raw - 1
        half_w = min(8, max(3, N // 5))
        for bn in all_bones:
            qs = bone_quats[bn]
            q_start = qs[0]
            q_end = qs[N]
            if q_end.dot(q_start) < 0.0:
                q_end = -q_end
            q_mid = q_start.slerp(q_end, 0.5).normalized()
            delta_start = q_mid @ q_start.conjugated()
            delta_end = q_mid @ q_end.conjugated()
            ident = mathutils.Quaternion((1.0, 0.0, 0.0, 0.0))

            new_qs = list(qs[:N])
            for k in range(half_w):
                w = 0.5 * (1.0 + math.cos(math.pi * k / half_w))
                ds = slerp_safe(ident, delta_start, w)
                new_qs[k] = (ds @ new_qs[k]).normalized()
                if k >= 1:
                    de = slerp_safe(ident, delta_end, w)
                    new_qs[N - k] = (de @ new_qs[N - k]).normalized()
            bone_quats[bn] = ensure_continuity(new_qs)

        pw_start = arm_mw @ (hips_rest_mat @ hips_locs[0])
        pw_end = arm_mw @ (hips_rest_mat @ hips_locs[N])
        cycle_travel_w = pw_end - pw_start
        planar_travel_w = mathutils.Vector((cycle_travel_w.x, cycle_travel_w.y, 0.0))
        z_err_w = cycle_travel_w.z

        rm_hips_locs = []
        ip_hips_locs = []
        for k in range(N):
            frac = k / N
            pw = arm_mw @ (hips_rest_mat @ hips_locs[k])
            pw_rm = mathutils.Vector((pw.x, pw.y, pw.z - frac * z_err_w))
            pw_ip = mathutils.Vector((pw.x - frac * planar_travel_w.x, pw.y - frac * planar_travel_w.y, pw.z - frac * z_err_w))
            rm_hips_locs.append(hips_rest_inv @ (arm_mw_inv @ pw_rm))
            ip_hips_locs.append(hips_rest_inv @ (arm_mw_inv @ pw_ip))

        n_out = N
        hips_locs_rm = rm_hips_locs
        hips_locs_ip = ip_hips_locs
    else:
        hips_locs_rm = hips_locs
        hips_locs_ip = None

    # Export Root-Motion FBX (and In-Place FBX for loops)
    out_rm = OUT_ROOT / "root_motion" / f"{clip_name}.fbx"
    bake_keyframes(arm, bone_quats, hips_locs_rm, n_out, f"{clip_name}_polished_rm")
    export_fbx(out_rm)

    out_ip = None
    if is_loop and hips_locs_ip is not None:
        out_ip = OUT_ROOT / "in_place" / f"{clip_name}.fbx"
        bake_keyframes(arm, bone_quats, hips_locs_ip, n_out, f"{clip_name}_polished_ip")
        export_fbx(out_ip)

    after_qa = validate_reimport(out_rm, bind_head_mat3, is_loop, orig_bone_lengths)
    after_ip_qa = validate_reimport(out_ip, bind_head_mat3, is_loop, orig_bone_lengths) if out_ip else None

    bp_sorted = sorted(before_pitches)
    report = {
        "clip": clip_name,
        "src_group": src_group,
        "is_loop": is_loop,
        "raw_range": [f_min, f_max],
        "selected_window": [raw_frames[0], raw_frames[-1]],
        "exported_frames": n_out,
        "gaze_mode": gaze_mode,
        "head_delta_applied_deg": round(delta_c_deg, 2),
        "strafe_yaw_deg": strafe_delta_deg,
        "arm_ik_applied": arm_ik_applied,
        "hand_preset": [sp["preset"] for sp in iks.CLIP_HAND_PRESETS.get(clip_name, [])],
        "arm_relax_applied": bool(prof.get("relax_arms_from_apose")),
        "finger_spikes_fixed": total_spikes,
        "finger_boundaries_fixed": total_boundaries,
        "before": {
            "head_pitch_median_deg": round(bp_sorted[len(bp_sorted) // 2], 2),
            "head_pitch_min_deg": round(min(before_pitches), 2),
            "head_pitch_max_deg": round(max(before_pitches), 2),
            "max_finger_step_deg": round(before_max_f_step, 2),
            "mesh_min_z_min_mm": round(min(before_min_zs) * 1000.0, 2),
            "mesh_min_z_max_mm": round(max(before_min_zs) * 1000.0, 2),
            "loop_seam_body_deg": round(before_seam_body, 2),
            "loop_seam_finger_deg": round(before_seam_finger, 2),
        },
        "after_rm": after_qa,
        "after_ip": after_ip_qa,
        "out_rm": str(out_rm),
        "out_ip": str(out_ip) if out_ip else None,
    }
    print(
        f"POLISHED_V2 {clip_name:16s} | win={raw_frames[0]:3d}-{raw_frames[-1]:3d} ({n_out:3d}f) "
        f"| head {report['before']['head_pitch_median_deg']:5.1f}->{after_qa['head_pitch_median_deg']:5.1f} deg "
        f"| fstep {report['before']['max_finger_step_deg']:5.1f}->{after_qa['max_finger_step_deg']:4.1f} deg "
        f"| IK={str(arm_ik_applied)[0]} | lenErr {after_qa['max_bone_len_err_mm']:.2f}mm",
        flush=True,
    )
    return report


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--pilot", action="store_true")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--clips", nargs="*")
    args = ap.parse_args(argv)

    loco_qa = {r["clip"]: r for r in json.loads((LIB_MALE / "locomotion" / "qa_report.json").read_text(encoding="utf-8"))}
    port_qa = {r["clip"]: r for r in json.loads((LIB_MALE / "portrait" / "qa_report.json").read_text(encoding="utf-8"))}
    analysis_map = {r["clip"]: r for r in json.loads(ANALYSIS_PATH.read_text(encoding="utf-8"))} if ANALYSIS_PATH.exists() else {}

    # Load reference bind pose & relaxed pause1 arms ONCE
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=r"C:\RGBMoCap\characters\passive_marker_man.fbx")
    ref_arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.view_layer.update()
    bind_head_mat3 = (ref_arm.matrix_world @ ref_arm.pose.bones["mixamorig:Head"].matrix).to_3x3().normalized()
    orig_bone_lengths = {
        pb.name: ((ref_arm.matrix_world @ pb.tail) - (ref_arm.matrix_world @ pb.head)).length
        for pb in ref_arm.pose.bones
    }

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(LIB_MALE / "locomotion" / "passive_marker_man" / "pause1.fbx"))
    p_arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.scene.frame_set(120)
    bpy.context.view_layer.update()
    relaxed_arm_quats = {
        bn: p_arm.pose.bones[bn].rotation_quaternion.normalized()
        for bn in (
            "mixamorig:LeftShoulder", "mixamorig:LeftArm", "mixamorig:LeftForeArm",
            "mixamorig:RightShoulder", "mixamorig:RightArm", "mixamorig:RightForeArm",
        )
    }

    if args.clips:
        clips = args.clips
    elif args.all:
        clips = sorted(loco_qa.keys()) + sorted(port_qa.keys())
    else:
        clips = PILOT_CLIPS

    OUT_ROOT.mkdir(parents=True, exist_ok=True)
    reports = []
    for c in clips:
        reports.append(polish_clip(c, loco_qa, port_qa, analysis_map, bind_head_mat3, orig_bone_lengths, relaxed_arm_quats))

    out_qa = OUT_ROOT / ("qa_report_87.json" if args.all else "pilot_qa_report.json")
    out_qa.write_text(json.dumps(reports, indent=2), encoding="utf-8")
    n_ip = sum(1 for r in reports if r["out_ip"])
    print(f"DONE_V2: {len(reports)} clips polished ({len(reports)} root_motion + {n_ip} in_place) & round-trip validated -> {out_qa}", flush=True)


if __name__ == "__main__":
    main()
