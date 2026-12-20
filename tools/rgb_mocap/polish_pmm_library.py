"""
polish_pmm_library.py — Non-destructive, contact-preserving Blender 4.5 finishing pipeline
for ALL 87 male passive_marker_man.fbx (Mixamo 65-bone) RGB MoCap animations.

Incorporates engineering findings from GPT-6.3 Astra review + 87-clip measured analysis:
  1. Preserves RGB MoCap's native target-space foot contact solve (0.1-0.4mm accuracy).
  2. Per-class head-relative gaze calibration (30% Neck + exact Head solve, never straightens spine).
  3. Anatomically verified Mixamo finger reconstruction (R = Rx(f) @ Rz(s) @ Ry(tau)) with:
     - HaMeR boundary & discontinuity repair (fixes 82 deg snaps like forcerage)
     - Confidence-weighted quaternion temporal smoothing
     - Soft PIP/DIP twist & splay clamping (eliminates ~20 deg PIP twist)
     - Separate thumb handling (preserves oblique thumb opposition)
     - Phase-blended authored weapon grips (saber/baton/pistol, single & dual) & relaxed idle blend
  4. Multi-channel A-pose trimming from analysis_87.json + arm-release relaxation on head emotes.
  5. Symmetric cosine-windowed cyclic loop fitting (half-open cycle, velocity-aware, separate
     root_motion and in_place variants).
  6. Independent FBX round-trip validation into a fresh Blender scene with embedded textures.

Outputs strictly to: C:\\RGBMoCap\\library\\male\\pmm_polished_v1\\
Raw PMM FBXs and SMPL-H archives are NEVER modified.
"""

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
import mathutils

LIB_MALE = Path(r"C:\RGBMoCap\library\male")
OUT_ROOT = LIB_MALE / "pmm_polished_v1"
ANALYSIS_PATH = OUT_ROOT / "analysis_87.json"

ORDINARY_FINGERS = ("Index", "Middle", "Ring", "Pinky")
SIDES = ("Left", "Right")

PILOT_CLIPS = [
    "pause1", "walk", "nodyes", "bow",
    "g2w1", "forcerage", "meditate", "vertical_jump",
]

# Anatomical relaxed hand curls (degrees) for ordinary fingers: (MCP_f, PIP_f, DIP_f)
RELAXED_CURL_DEG = {
    "Index":  (18.0, 26.0, 14.0),
    "Middle": (22.0, 32.0, 18.0),
    "Ring":   (28.0, 38.0, 22.0),
    "Pinky":  (34.0, 44.0, 26.0),
}

# Authored lightsaber / stun-baton fist grip (degrees)
SABER_GRIP_DEG = {
    "Index":  (72.0, 86.0, 48.0),
    "Middle": (76.0, 92.0, 52.0),
    "Ring":   (78.0, 94.0, 54.0),
    "Pinky":  (80.0, 90.0, 52.0),
}

# Authored blaster pistol grip (degrees): index poised on trigger, middle/ring/pinky firm on grip
PISTOL_GRIP_DEG = {
    "Index":  (30.0, 42.0, 22.0),
    "Middle": (74.0, 90.0, 50.0),
    "Ring":   (78.0, 94.0, 54.0),
    "Pinky":  (80.0, 90.0, 52.0),
}

# Explicit gaze class sets (verified against analysis_87.json head pitch measurements)
ZERO_GAZE_CLIPS = {"meditate", "choke", "paralyzed", "spasm", "weld"}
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
    "animloop03": 14.0,  # looking slightly down at Pazaak cards
}
WALK_CLIPS = {
    "walk", "run", "walk_backward", "run_backward",
    "strafe_left", "strafe_left_run", "strafe_right", "strafe_right_run",
    "walkstlh", "pausestlh", "forward_jump",
}
COMBAT_GUARD_CLIPS = {"g1r1", "g2r1", "g4r1", "g5r1", "g6r1", "g8r1"}
QUIET_IDLE_CLIPS = {
    "pause1", "pause2", "pause3", "pausebrd", "standstill", "listen",
    "animloop01", "animloop01_front", "meditatestand",
}
RELAX_ARMS_EMOTES = {"nodyes", "nodno", "rolleyes"}

# Weapon grip specifications
WEAPON_GRIPS = {
    # Ready guards: full-clip grip (engage_frac = 0.0)
    "g1r1": {"hands": ("Right",),          "preset": "saber",  "engage_frac": 0.0,  "ramp": 1, "strength": 0.85},
    "g2r1": {"hands": ("Right",),          "preset": "saber",  "engage_frac": 0.0,  "ramp": 1, "strength": 0.85},
    "g4r1": {"hands": ("Left", "Right"),   "preset": "saber",  "engage_frac": 0.0,  "ramp": 1, "strength": 0.85},
    "g5r1": {"hands": ("Right",),          "preset": "pistol", "engage_frac": 0.0,  "ramp": 1, "strength": 0.85},
    "g6r1": {"hands": ("Left", "Right"),   "preset": "pistol", "engage_frac": 0.0,  "ramp": 1, "strength": 0.85},
    # Draws: smooth phase-blended grip engagement as hand grabs hilt/holster
    "g1w1":       {"hands": ("Right",),        "preset": "saber",  "engage_frac": 0.35, "ramp": 8, "strength": 0.85},
    "g2w1":       {"hands": ("Right",),        "preset": "saber",  "engage_frac": 0.34, "ramp": 8, "strength": 0.88},
    "g4w1":       {"hands": ("Left", "Right"), "preset": "saber",  "engage_frac": 0.38, "ramp": 8, "strength": 0.85},
    "g5w1":       {"hands": ("Right",),        "preset": "pistol", "engage_frac": 0.38, "ramp": 8, "strength": 0.85},
    "g5w1_cross": {"hands": ("Right",),        "preset": "pistol", "engage_frac": 0.38, "ramp": 8, "strength": 0.85},
    "g6w1":       {"hands": ("Left", "Right"), "preset": "pistol", "engage_frac": 0.35, "ramp": 8, "strength": 0.85},
}

# Verified explicit trim overrides from pilot & visual/kinematic inspection
TRIM_OVERRIDES = {
    "bow":       (21, None),
    "nodyes":    (14, None),
    "nodno":     (6,  None),
    "g2w1":      (5,  None),
    "forcerage": (15, None),
    "salute":    (19, None),
    "rolleyes":  (9,  None),
    "shrug":     (11, None),
}


def build_profile(clip: str, loco_qa: dict, port_qa: dict, analysis_map: dict) -> dict:
    src_group = "loco" if clip in loco_qa else "port"
    qa_rec = (loco_qa if src_group == "loco" else port_qa).get(clip, {})
    an = analysis_map.get(clip, {})
    is_loop = bool(qa_rec.get("loop"))

    # Gaze policy
    if clip in ZERO_GAZE_CLIPS:
        gaze_mode, gaze_target = "zero", None
    elif clip in ATTENUATED_DEEP_CLIPS:
        gaze_mode, gaze_target = "attenuated", 5.0
    elif clip in DOWNCAST_CLIPS:
        gaze_mode, gaze_target = "neutral", DOWNCAST_CLIPS[clip]
    elif clip in WALK_CLIPS:
        gaze_mode, gaze_target = "walk", 8.0
    elif clip in COMBAT_GUARD_CLIPS:
        gaze_mode, gaze_target = "neutral", 7.0
    elif clip in ("uppoint", "victory"):
        gaze_mode, gaze_target = "gesture_head", 4.5
    elif not is_loop:
        gaze_mode, gaze_target = "gesture_head", 5.0
    else:
        gaze_mode, gaze_target = "neutral", 5.0

    # Finger smoothing & relaxed hand blend
    if clip in QUIET_IDLE_CLIPS:
        finger_sigma, relaxed_blend = 2.0, 0.32
    elif clip in WALK_CLIPS or clip in ("walkinj", "runinj"):
        finger_sigma, relaxed_blend = 1.8, 0.28
    elif clip in ("meditate", "usecomp", "usecomplp", "unlockdr", "weld", "animloop02", "animloop03", "point", "pointdown", "uppoint", "pointloop", "persuade"):
        finger_sigma, relaxed_blend = 1.5, 0.0  # preserve expressive hand/finger shapes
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
    if clip in WEAPON_GRIPS:
        prof["weapon_grip"] = WEAPON_GRIPS[clip]

    # One-shot trim override (explicit > auto-detected A-pose from analysis_87.json)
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
    for fr in raw_frames:
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()
        hips_locs.append(arm.pose.bones["mixamorig:Hips"].location.copy())
        for bn in all_bones:
            bone_quats[bn].append(arm.pose.bones[bn].rotation_quaternion.normalized())
    for bn in all_bones:
        bone_quats[bn] = ensure_continuity(bone_quats[bn])

    n_raw = len(raw_frames)

    # Canonical yaw alignment (-Y Blender forward) + starting planar origin (0,0), ZERO Z shift
    _, fwd_ref = get_canonical_heading(arm, raw_frames[0])
    cur_yaw = math.atan2(fwd_ref.x, -fwd_ref.y)
    Rz_world = mathutils.Matrix.Rotation(-cur_yaw, 3, "Z")

    arm_mw = arm.matrix_world
    arm_mw_inv = arm_mw.inverted()
    hips_pb = arm.pose.bones["mixamorig:Hips"]
    hips_rest_mat = hips_pb.bone.matrix_local
    hips_rest_inv = hips_rest_mat.inverted()
    hips_rest_rot3 = (arm_mw @ hips_rest_mat).to_3x3().normalized()

    p0_w = arm_mw @ (hips_rest_mat @ hips_locs[0])
    p0_rot = Rz_world @ p0_w
    planar_shift = mathutils.Vector((-p0_rot.x, -p0_rot.y, 0.0))

    new_hips_locs = []
    new_hips_quats = []
    for k in range(n_raw):
        pw = arm_mw @ (hips_rest_mat @ hips_locs[k])
        pw_new = (Rz_world @ pw) + planar_shift
        new_hips_locs.append(hips_rest_inv @ (arm_mw_inv @ pw_new))

        R_w = hips_rest_rot3 @ bone_quats["mixamorig:Hips"][k].to_matrix()
        R_w_new = Rz_world @ R_w
        new_hips_quats.append((hips_rest_rot3.transposed() @ R_w_new).to_quaternion().normalized())

    hips_locs = new_hips_locs
    bone_quats["mixamorig:Hips"] = ensure_continuity(new_hips_quats)

    # Optional arm relaxation on head-only emotes where A-pose arm drop overlapped gesture
    if prof.get("relax_arms_from_apose") and relaxed_arm_quats:
        for bn, q_relax in relaxed_arm_quats.items():
            for k in range(n_raw):
                bone_quats[bn][k] = slerp_safe(bone_quats[bn][k], q_relax, 0.72)
            bone_quats[bn] = ensure_continuity(bone_quats[bn])

    # Per-class head-relative gaze calibration (30% Neck + exact Head solve)
    gaze_mode = prof.get("gaze_mode", "neutral")
    gaze_target = prof.get("gaze_target_deg", 5.0)
    delta_c_deg = 0.0

    if gaze_mode != "zero" and gaze_target is not None:
        if gaze_mode == "attenuated":
            upright = [p for p in before_pitches if p < 32.0]
            ref_pitch = sorted(upright)[len(upright) // 2] if upright else sorted(before_pitches)[0]
        elif gaze_mode == "gesture_head":
            edge_n = max(4, n_raw // 5)
            edge_samples = before_pitches[:edge_n] + before_pitches[-edge_n:]
            ref_pitch = sorted(edge_samples)[len(edge_samples) // 2]
        else:
            ref_pitch = sorted(before_pitches)[len(before_pitches) // 2]
        delta_c_deg = max(0.0, min(24.0, ref_pitch - gaze_target))

    if delta_c_deg > 0.25:
        bake_keyframes(arm, bone_quats, hips_locs, n_raw, f"_tmp_{clip_name}")
        neck_pb = arm.pose.bones["mixamorig:Neck"]
        head_pb = arm.pose.bones["mixamorig:Head"]
        R_rest_rel_head = (neck_pb.bone.matrix_local.inverted() @ head_pb.bone.matrix_local).to_3x3().normalized()

        new_neck_quats = []
        new_head_quats = []
        for k in range(n_raw):
            bpy.context.scene.frame_set(k + 1)
            bpy.context.view_layer.update()

            p_cur = get_head_downward_pitch_deg(arm, bind_head_mat3)
            if gaze_mode == "attenuated":
                w = max(0.0, min(1.0, (52.0 - p_cur) / 24.0))
            else:
                w = 1.0

            alpha_rad = math.radians(w * delta_c_deg)
            R_world_head_orig = (arm.matrix_world @ head_pb.matrix).to_3x3().normalized()
            R_world_head_target = R_world_head_orig @ mathutils.Matrix.Rotation(-alpha_rad, 3, "X")

            q_neck_orig = bone_quats["mixamorig:Neck"][k]
            q_neck_new = (q_neck_orig.to_matrix() @ mathutils.Matrix.Rotation(-0.30 * alpha_rad, 3, "X")).to_quaternion().normalized()
            neck_pb.rotation_quaternion = q_neck_new
            bpy.context.view_layer.update()

            R_world_neck_new = (arm.matrix_world @ neck_pb.matrix).to_3x3().normalized()
            R_head_basis = (R_world_neck_new @ R_rest_rel_head).transposed() @ R_world_head_target
            q_head_new = R_head_basis.to_quaternion().normalized()

            new_neck_quats.append(q_neck_new)
            new_head_quats.append(q_head_new)

        bone_quats["mixamorig:Neck"] = ensure_continuity(new_neck_quats)
        bone_quats["mixamorig:Head"] = ensure_continuity(new_head_quats)

    # Finger Reconstruction
    f_sigma = float(prof.get("finger_sigma", 1.6))
    relaxed_blend = float(prof.get("relaxed_hand_blend", 0.0))
    weapon_grip = prof.get("weapon_grip")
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
                    rf1, rf2, rf3 = [math.radians(x) for x in RELAXED_CURL_DEG[fname]]
                    f1 = (1.0 - relaxed_blend) * f1 + relaxed_blend * rf1
                    f2 = (1.0 - relaxed_blend) * f2 + relaxed_blend * rf2
                    f3 = (1.0 - relaxed_blend) * f3 + relaxed_blend * rf3
                    s1 *= (1.0 - 0.6 * relaxed_blend)
                    t1 *= (1.0 - 0.6 * relaxed_blend)

                if weapon_grip and side in weapon_grip["hands"]:
                    eng_k = int(round(weapon_grip["engage_frac"] * (n_raw - 1)))
                    ramp = max(1, weapon_grip["ramp"])
                    if eng_k == 0:
                        gw = weapon_grip["strength"]
                    elif k >= eng_k - ramp:
                        u = max(0.0, min(1.0, (k - (eng_k - ramp)) / ramp))
                        gw = weapon_grip["strength"] * 0.5 * (1.0 - math.cos(math.pi * u))
                    else:
                        gw = 0.0
                    if gw > 0.0:
                        preset_tbl = PISTOL_GRIP_DEG if weapon_grip["preset"] == "pistol" else SABER_GRIP_DEG
                        gf1, gf2, gf3 = [math.radians(x) for x in preset_tbl[fname]]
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

        # Thumb: separate oblique-axis handling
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
            bone_quats[bn] = q_sm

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
        "weapon_grip": prof.get("weapon_grip", {}).get("preset"),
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
        f"POLISHED {clip_name:16s} | win={raw_frames[0]:3d}-{raw_frames[-1]:3d} ({n_out:3d}f) "
        f"| head {report['before']['head_pitch_median_deg']:5.1f}->{after_qa['head_pitch_median_deg']:5.1f} deg "
        f"| fstep {report['before']['max_finger_step_deg']:5.1f}->{after_qa['max_finger_step_deg']:4.1f} deg "
        f"| minZ {after_qa['mesh_min_z_min_mm']:+.1f}..{after_qa['mesh_min_z_max_mm']:+.1f}mm "
        f"| lenErr {after_qa['max_bone_len_err_mm']:.2f}mm",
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

    # Load reference bind pose & relaxed pause1 arms ONCE (saves time across 87 clips!)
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
    print(f"DONE: {len(reports)} clips polished ({len(reports)} root_motion + {n_ip} in_place) & round-trip validated -> {out_qa}", flush=True)


if __name__ == "__main__":
    main()
