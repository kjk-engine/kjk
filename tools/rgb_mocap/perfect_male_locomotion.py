"""
Batch post-processor for RGB MoCap SMPL-H FBX animations in Blender 4.5.

Transforms raw FlowHMR camera-space FBX exports into clean, game-ready animations:
  1. Classifies each clip (idle loop, locomotion loop, turn one-shot, jump one-shot)
  2. Trims neutral A-pose lead-ins & dead tails automatically
  3. Detects optimal full-stride cycle (phase + velocity matched) for loops
  4. Aligns facing yaw to canonical Blender -Y (+Z in FBX Y-up, matching Mixamo)
     and centers root XY at world (0, 0)
  5. Preserves grounded feet (Z ~ 0) with zero bone scaling/stretching
  6. Applies smooth cosine-eased quaternion cyclic wrap for seamless loops
  7. Exports:
       - clean/in_place/<name>.fbx     (for loops & idles: zero net XY travel, natural bob/sway kept)
       - clean/root_motion/<name>.fbx  (all clips: canonical axis travel preserved)
  8. Prints & saves a JSON QA metrics report (frames, duration, seam deg/mm, foot floor Z, travel, yaw delta)
"""

import json
import math
import os
import sys
from pathlib import Path

import bpy
import mathutils

FPS = 30

IDLE_CLIPS = {
    "pause1", "pause2", "pause3", "pausebrd", "pauseinj",
    "pausepsn", "pausestlh", "standstill",
}

LOCO_CLIPS = {
    "walk":             ("fwd",   22, 46),
    "run":              ("fwd",   14, 32),
    "walkinj":          ("fwd",   24, 52),
    "runinj":           ("fwd",   15, 36),
    "walkstlh":         ("fwd",   24, 54),
    "walk_backward":    ("back",  22, 46),
    "run_backward":     ("back",  14, 34),
    "strafe_left":      ("left",  20, 46),
    "strafe_left_run":  ("left",  14, 34),
    "strafe_right":     ("right", 20, 46),
    "strafe_right_run": ("right", 14, 34),
}

TURN_CLIPS = {
    "hturnl_90":   +90.0,
    "hturnl_180": +180.0,
    "hturnr_90":   -90.0,
    "hturnr_180": -180.0,
}

JUMP_CLIPS = {"vertical_jump", "forward_jump"}

# Weighted bones for stride-phase matching (heaviest on legs/pelvis/arms so we never match half-cycles)
PHASE_WEIGHTS = {
    "LeftUpLeg": 4.0, "RightUpLeg": 4.0,
    "LeftLeg": 3.5,   "RightLeg": 3.5,
    "LeftFoot": 2.0,  "RightFoot": 2.0,
    "LeftArm": 1.5,   "RightArm": 1.5,
    "LeftForeArm": 1.0, "RightForeArm": 1.0,
    "Spine": 1.5,     "Spine1": 1.2, "Spine2": 1.0,
}


def get_channelbag(arm):
    act = arm.animation_data.action
    if hasattr(act, "layers") and len(act.layers) > 0:
        slot = arm.animation_data.action_slot
        return act.layers[0].strips[0].channelbag(slot)
    return act


def sample_all_frames(arm, f_start, f_end):
    """Sample pose basis (loc, quat, scale) for all bones and world diagnostics."""
    bone_names = [b.name for b in arm.data.bones]
    n = f_end - f_start + 1
    locs = {bn: [] for bn in bone_names}
    quats = {bn: [] for bn in bone_names}
    scales = {bn: [] for bn in bone_names}
    world_hips = []
    world_yaw = []
    foot_z = []  # (ltoe_z, rtoe_z)
    lfoot_w = []
    rfoot_w = []

    for f in range(f_start, f_end + 1):
        bpy.context.scene.frame_set(f)
        bpy.context.view_layer.update()
        for bn in bone_names:
            pb = arm.pose.bones[bn]
            locs[bn].append(pb.location.copy())
            q = pb.rotation_quaternion.copy().normalized()
            if quats[bn] and q.dot(quats[bn][-1]) < 0.0:
                q = -q
            quats[bn].append(q)
            scales[bn].append(pb.scale.copy())

        pw = arm.matrix_world @ arm.pose.bones["Hips"].head
        world_hips.append(pw.copy())

        lh = arm.matrix_world @ arm.pose.bones["LeftUpLeg"].head
        rh = arm.matrix_world @ arm.pose.bones["RightUpLeg"].head
        ls = arm.matrix_world @ arm.pose.bones["LeftArm"].head
        rs = arm.matrix_world @ arm.pose.bones["RightArm"].head
        lr_hip = rh - lh
        lr_sh = rs - ls
        lr_hip.z = 0.0
        lr_sh.z = 0.0
        lr = lr_hip.normalized() * 0.65 + lr_sh.normalized() * 0.35
        lr.z = 0.0
        if lr.length > 1e-5:
            lr.normalize()
        fwd = mathutils.Vector((0.0, 0.0, 1.0)).cross(lr)
        if fwd.length > 1e-5:
            fwd.normalize()
        # yaw == 0 when fwd == (0, -1, 0); positive yaw = CCW around +Z (turning left)
        yaw = math.atan2(fwd.x, -fwd.y)
        world_yaw.append(yaw)

        lt = arm.matrix_world @ arm.pose.bones["LeftToeBase"].head
        rt = arm.matrix_world @ arm.pose.bones["RightToeBase"].head
        foot_z.append((lt.z, rt.z))
        lfoot_w.append(lt.copy())
        rfoot_w.append(rt.copy())

    # Unwrap yaw continuously
    unwrapped_yaw = [world_yaw[0]]
    for y in world_yaw[1:]:
        dy = y - unwrapped_yaw[-1]
        while dy > math.pi:
            dy -= 2.0 * math.pi
        while dy < -math.pi:
            dy += 2.0 * math.pi
        unwrapped_yaw.append(unwrapped_yaw[-1] + dy)

    return {
        "bones": bone_names,
        "n": n,
        "locs": locs,
        "quats": quats,
        "scales": scales,
        "world_hips": world_hips,
        "yaw": unwrapped_yaw,
        "foot_z": foot_z,
        "lfoot_w": lfoot_w,
        "rfoot_w": rfoot_w,
    }


def quat_angle(q1, q2):
    d = min(1.0, abs(q1.dot(q2)))
    return 2.0 * math.acos(d)


def frame_pose_distance(data, i, j):
    """Weighted pose + velocity mismatch between frame indices i and j."""
    n = data["n"]
    score = 0.0
    total_w = 0.0
    for bn, w in PHASE_WEIGHTS.items():
        if bn not in data["quats"]:
            continue
        qs = data["quats"][bn]
        d_pos = quat_angle(qs[i], qs[j])
        # Velocity match via finite difference
        i0, i1 = max(0, i - 1), min(n - 1, i + 1)
        j0, j1 = max(0, j - 1), min(n - 1, j + 1)
        dq_i = qs[i1] @ qs[i0].inverted()
        dq_j = qs[j1] @ qs[j0].inverted()
        d_vel = quat_angle(dq_i, dq_j)
        score += w * (d_pos + 1.5 * d_vel)
        total_w += w

    # Also match pelvis height & relative foot positions (in local facing frame)
    dz = abs(data["world_hips"][i].z - data["world_hips"][j].z)
    fl_i = data["lfoot_w"][i] - data["world_hips"][i]
    fl_j = data["lfoot_w"][j] - data["world_hips"][j]
    fr_i = data["rfoot_w"][i] - data["world_hips"][i]
    fr_j = data["rfoot_w"][j] - data["world_hips"][j]
    # Rotate foot offsets into heading-invariant local frame
    rz_i = mathutils.Matrix.Rotation(-data["yaw"][i], 3, "Z")
    rz_j = mathutils.Matrix.Rotation(-data["yaw"][j], 3, "Z")
    foot_err = ((rz_i @ fl_i) - (rz_j @ fl_j)).length + ((rz_i @ fr_i) - (rz_j @ fr_j)).length
    return (score / max(total_w, 1e-6)) + 2.5 * dz + 1.8 * foot_err


def find_locomotion_window(data, min_len, max_len):
    """Find active moving frames (skip A-pose lead-in & stop tail), then best full stride loop."""
    n = data["n"]
    hips = data["world_hips"]
    # Horizontal speed per frame (m/s)
    speeds = []
    for i in range(n):
        i0 = max(0, i - 2)
        i1 = min(n - 1, i + 2)
        dt = max(1, i1 - i0) / FPS
        v = (hips[i1] - hips[i0])
        v.z = 0.0
        speeds.append(v.length / dt)

    peak_speed = max(speeds) if speeds else 0.0
    thresh = max(0.20, peak_speed * 0.35)
    active = [i for i, s in enumerate(speeds) if s >= thresh]
    if len(active) < min_len + 2:
        a0, a1 = 0, n - 1
    else:
        a0, a1 = active[0], active[-1]
        # Avoid the very first 2 acceleration frames and last 2 braking frames if room permits
        if a1 - a0 > min_len + 8:
            a0 += 3
            a1 -= 3

    best = None
    eff_min = min(min_len, max(12, (a1 - a0) // 2))
    eff_max = min(max_len, a1 - a0)
    if eff_max < eff_min:
        return a0, a1, 0.0

    for i in range(a0, a1 - eff_min + 1):
        for j in range(i + eff_min, min(a1, i + eff_max) + 1):
            cost = frame_pose_distance(data, i, j)
            # Small bonus for slightly cleaner centered window
            if best is None or cost < best[0]:
                best = (cost, i, j)

    if best is None:
        return a0, a1, 0.0
    return best[1], best[2], best[0]


def find_idle_window(data, clip_name):
    """Trim entry transition (e.g. crouching into pausestlh) and pick best seamless idle loop."""
    n = data["n"]
    # Skip initial transition on pausestlh (crouches down from A-pose) and general first 0.6s settle
    skip_head = int(1.6 * FPS) if clip_name == "pausestlh" else int(0.5 * FPS)
    skip_tail = int(0.3 * FPS)
    a0 = min(skip_head, max(0, n // 4))
    a1 = max(a0 + 30, n - 1 - skip_tail)
    a1 = min(a1, n - 1)

    # Target loop duration: 3.0s to 6.5s (90 to 195 frames) where possible
    span = a1 - a0
    if span < 35:
        return a0, a1, frame_pose_distance(data, a0, a1)
    min_len = min(int(3.0 * FPS), int(span * 0.65))
    max_len = min(int(6.5 * FPS), span)

    best = None
    step = 2 if span > 120 else 1
    for i in range(a0, a1 - min_len + 1, step):
        for j in range(i + min_len, min(a1, i + max_len) + 1, step):
            cost = frame_pose_distance(data, i, j)
            if best is None or cost < best[0]:
                best = (cost, i, j)
    if best is None:
        return a0, a1, 0.0
    return best[1], best[2], best[0]


def find_turn_window(data):
    """Trim idle lead-in/tail around a turn-in-place, leaving 3 settle frames each side."""
    n = data["n"]
    yaws = data["yaw"]
    y0, y1 = yaws[0], yaws[-1]
    total = abs(y1 - y0)
    if total < math.radians(15):
        return 0, n - 1
    # Find where yaw crosses 3% and 97% of total turn
    start = 0
    for i in range(n):
        if abs(yaws[i] - y0) >= total * 0.03:
            start = max(0, i - 4)
            break
    end = n - 1
    for i in range(n - 1, -1, -1):
        if abs(yaws[i] - y1) >= total * 0.03:
            end = min(n - 1, i + 5)
            break
    return start, max(start + 10, end)


def find_jump_window(data):
    """Trim A-pose lead-in before crouch/takeoff and dead tail after landing settle."""
    n = data["n"]
    hips = data["world_hips"]
    # Motion energy = pelvis speed + foot lift
    energy = []
    for i in range(n):
        i0, i1 = max(0, i - 1), min(n - 1, i + 1)
        dt = max(1, i1 - i0) / FPS
        v = (hips[i1] - hips[i0]).length / dt
        lift = max(0.0, min(data["foot_z"][i]) - 0.04) * 5.0
        energy.append(v + lift)

    thresh = 0.22
    active = [i for i, e in enumerate(energy) if e >= thresh]
    if not active:
        return 0, n - 1
    start = max(0, active[0] - 4)
    end = min(n - 1, active[-1] + 5)
    return start, max(start + 12, end)


def slice_data(data, i0, i1):
    out = {
        "bones": data["bones"],
        "n": i1 - i0 + 1,
        "locs": {bn: [v.copy() for v in data["locs"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "quats": {bn: [q.copy() for q in data["quats"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "scales": {bn: [s.copy() for s in data["scales"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "world_hips": [v.copy() for v in data["world_hips"][i0:i1 + 1]],
        "yaw": list(data["yaw"][i0:i1 + 1]),
        "foot_z": list(data["foot_z"][i0:i1 + 1]),
    }
    return out


def align_and_ground(arm, sdata, clip_name, mode, in_place=False):
    """
    Transform Hips in world space:
      - Rotate around world +Z so canonical facing is -Y (Mixamo / FBX +Z)
      - Translate XY so start is (0, 0)
      - Optionally remove linear horizontal travel (in_place=True) while keeping natural sway/bob
      - Ground lowest planted toe Z cleanly to 0.015 m (Mixamo floor contact height)
    """
    n = sdata["n"]
    hips_b = arm.data.bones["Hips"]
    m_arm = arm.matrix_world.copy()
    m_arm_inv = m_arm.inverted()
    m_rest = hips_b.matrix_local.copy()
    m_rest_inv = m_rest.inverted()

    # Determine reference yaw to align to 0 (facing -Y)
    if mode == "turn":
        ref_yaw = sum(sdata["yaw"][:min(5, n)]) / min(5, n)
    elif mode == "loco":
        # For strafes and crouched stealth walk, the actor's chest/hips orientation is the true forward
        # reference (in-room diagonal path isn't strictly 90 deg to chest). Aligning body yaw -> 0 deg
        # keeps seamless blendspace compatibility with pause1/walk/run.
        if clip_name.startswith("strafe_") or clip_name == "walkstlh":
            ref_yaw = sum(sdata["yaw"]) / n
        else:
            # Align travel vector directly to the clip's cardinal movement axis so root motion runs dead-straight
            # (-Y fwd, +Y back)
            dx = sdata["world_hips"][-1].x - sdata["world_hips"][0].x
            dy = sdata["world_hips"][-1].y - sdata["world_hips"][0].y
            if math.hypot(dx, dy) > 0.25:
                travel_yaw = math.atan2(dx, -dy)  # 0 when moving along (0, -1)
                axis_kind = LOCO_CLIPS[clip_name][0]
                axis_offset = {"fwd": 0.0, "back": math.pi, "left": math.pi * 0.5, "right": -math.pi * 0.5}[axis_kind]
                ref_yaw = travel_yaw - axis_offset
            else:
                ref_yaw = sum(sdata["yaw"]) / n
    elif mode == "jump":
        # For forward_jump, align to travel direction so jump goes dead-straight along -Y
        dx = sdata["world_hips"][-1].x - sdata["world_hips"][0].x
        dy = sdata["world_hips"][-1].y - sdata["world_hips"][0].y
        if clip_name == "forward_jump" and math.hypot(dx, dy) > 0.35:
            ref_yaw = math.atan2(dx, -dy)
        else:
            ref_yaw = sum(sdata["yaw"][:min(6, n)]) / min(6, n)
    else:  # idle
        ref_yaw = sum(sdata["yaw"]) / n

    rz = mathutils.Matrix.Rotation(-ref_yaw, 4, "Z")

    # Compute rotated world hips positions first
    rot_hips = []
    m_worlds = []
    for k in range(n):
        mb = mathutils.Matrix.LocRotScale(
            sdata["locs"]["Hips"][k], sdata["quats"]["Hips"][k], sdata["scales"]["Hips"][k]
        )
        mw = m_arm @ (m_rest @ mb)
        mw_rot = rz @ mw
        m_worlds.append(mw_rot)
        rot_hips.append(mw_rot.translation.copy())

    # For turn-in-place clips, smoothly normalize total yaw rotation to exact target (+-90 or +-180 deg)
    # around the starting pivot so game controllers don't overshoot/undershoot the turn.
    if mode == "turn" and clip_name in TURN_CLIPS:
        target_rad = math.radians(TURN_CLIPS[clip_name])
        y_start = sum(sdata["yaw"][:min(4, n)]) / min(4, n)
        y_end = sum(sdata["yaw"][max(0, n - 4):]) / min(4, n)
        actual_rad = y_end - y_start
        if abs(actual_rad) > math.radians(25.0):
            # Delta correction scaled smoothly by progress along the turn
            extra_total = target_rad - actual_rad
            # Keep clamp sensible (+-35 deg max correction)
            extra_total = max(math.radians(-35.0), min(math.radians(35.0), extra_total))
            pivot = rot_hips[0].copy()
            for k in range(n):
                prog = (sdata["yaw"][k] - y_start) / actual_rad
                prog = max(0.0, min(1.0, prog))
                d_ang = extra_total * prog
                p_to = mathutils.Matrix.Translation((pivot.x, pivot.y, 0.0))
                p_from = mathutils.Matrix.Translation((-pivot.x, -pivot.y, 0.0))
                m_worlds[k] = p_to @ mathutils.Matrix.Rotation(d_ang, 4, "Z") @ p_from @ m_worlds[k]
                rot_hips[k] = m_worlds[k].translation.copy()

    # Grounding offset: use 10th-percentile minimum toe Z across clip -> align to 0.015 m
    min_toes = sorted(min(fz[0], fz[1]) for fz in sdata["foot_z"])
    p10 = min_toes[max(0, int(len(min_toes) * 0.10))]
    z_shift = 0.015 - p10
    # Clamp sanity shift to +-10cm (RGB MoCap Auto-Floor is already very close to 0.018m)
    z_shift = max(-0.10, min(0.10, z_shift))

    # Origin XY reference
    if mode == "idle":
        # Center around mean XY so idle sits squarely on (0, 0)
        x0 = sum(p.x for p in rot_hips) / n
        y0 = sum(p.y for p in rot_hips) / n
    else:
        x0 = rot_hips[0].x
        y0 = rot_hips[0].y

    # Linear travel delta for in-place detrending
    dx_total = rot_hips[-1].x - rot_hips[0].x
    dy_total = rot_hips[-1].y - rot_hips[0].y

    new_locs = []
    new_quats = []
    new_world_hips = []

    for k in range(n):
        t = k / max(1, n - 1)
        tx = -x0
        ty = -y0
        if in_place:
            if mode == "idle":
                # Smoothly remove slow idle wander (keep micro-sway <= ~2cm, zero endpoint drift)
                tx -= (rot_hips[k].x - x0) * 0.55 + dx_total * (t - 0.5) * 0.45
                ty -= (rot_hips[k].y - y0) * 0.55 + dy_total * (t - 0.5) * 0.45
            else:
                # Detrend exact constant-velocity locomotion displacement so gait sway stays intact
                tx -= dx_total * t
                ty -= dy_total * t

        t_mat = mathutils.Matrix.Translation((tx, ty, z_shift))
        mw_final = t_mat @ m_worlds[k]
        mb_final = m_rest_inv @ (m_arm_inv @ mw_final)
        loc, q, _ = mb_final.decompose()
        q.normalize()
        if new_quats and q.dot(new_quats[-1]) < 0.0:
            q = -q
        new_locs.append(loc)
        new_quats.append(q)
        new_world_hips.append(mw_final.translation.copy())

    out = {
        "bones": sdata["bones"],
        "n": n,
        "locs": {bn: ([v.copy() for v in new_locs] if bn == "Hips" else [v.copy() for v in sdata["locs"][bn]]) for bn in sdata["bones"]},
        "quats": {bn: ([q.copy() for q in new_quats] if bn == "Hips" else [q.copy() for q in sdata["quats"][bn]]) for bn in sdata["bones"]},
        "scales": {bn: [s.copy() for s in sdata["scales"][bn]] for bn in sdata["bones"]},
        "world_hips": new_world_hips,
        "z_shift": z_shift,
        "ref_yaw_deg": math.degrees(ref_yaw),
        "travel_xy": (dx_total, dy_total),
    }
    return out


def make_seamless_loop(cdata, is_in_place=True):
    """Apply smooth cosine-eased cyclic wrap across the tail so frame N-1 == frame 0 cleanly."""
    n = cdata["n"]
    blend_len = max(6, min(14, n // 4))
    start_blend = n - blend_len

    # Measure raw seam error BEFORE wrap (for honest QA reporting)
    raw_max_deg = 0.0
    for bn in cdata["bones"]:
        ang = math.degrees(quat_angle(cdata["quats"][bn][0], cdata["quats"][bn][-1]))
        if ang > raw_max_deg:
            raw_max_deg = ang

    # Quaternion wrap on EVERY bone
    id_q = mathutils.Quaternion((1.0, 0.0, 0.0, 0.0))
    for bn in cdata["bones"]:
        qs = cdata["quats"][bn]
        q_start = qs[0]
        q_end = qs[-1]
        if q_start.dot(q_end) < 0.0:
            q_end = -q_end
        q_err = q_start @ q_end.inverted()
        if q_err.w < 0.0:
            q_err = -q_err
        for k in range(start_blend, n):
            u = (k - start_blend) / max(1, blend_len - 1)
            w = 0.5 * (1.0 - math.cos(math.pi * u))
            corr = id_q.slerp(q_err, w)
            q_new = (corr @ qs[k]).normalized()
            if k > 0 and q_new.dot(qs[k - 1]) < 0.0:
                q_new = -q_new
            qs[k] = q_new

    # Root Hips location wrap (all 3 axes for in_place; vertical Y-in-local only for root_motion)
    hl = cdata["locs"]["Hips"]
    dloc = hl[0] - hl[-1]
    if is_in_place:
        for k in range(start_blend, n):
            u = (k - start_blend) / max(1, blend_len - 1)
            w = 0.5 * (1.0 - math.cos(math.pi * u))
            hl[k] = hl[k] + dloc * w
    else:
        # Root motion: only close vertical height mismatch (armature-local Y is world Z!)
        # Wait: Hips.location is in Hips rest-bone space; keep root_motion endpoint exact on world Z
        # by leaving horizontal travel untouched (seamless stride already matched).
        pass

    final_max_deg = max(
        math.degrees(quat_angle(cdata["quats"][bn][0], cdata["quats"][bn][-1]))
        for bn in cdata["bones"]
    )
    return raw_max_deg, final_max_deg


def write_action_and_export(arm, cdata, out_path, action_name):
    """Replace action keyframes cleanly (Blender 4.5 slotted actions) and export FBX."""
    n = cdata["n"]
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.frame_start = 1
    scene.frame_end = n

    act = arm.animation_data.action
    act.name = action_name
    cb = get_channelbag(arm)
    # Remove all existing fcurves cleanly
    while len(cb.fcurves) > 0:
        cb.fcurves.remove(cb.fcurves[0])

    frames = list(range(1, n + 1))

    # Create fresh fcurves for Hips location + all bone quaternions (rotation-only on non-root bones!)
    for bn in cdata["bones"]:
        if bn == "Hips":
            dp_loc = f'pose.bones["{bn}"].location'
            for ax in range(3):
                fc = cb.fcurves.new(data_path=dp_loc, index=ax)
                fc.keyframe_points.add(n)
                vals = []
                for k, fr in enumerate(frames):
                    vals.extend((fr, cdata["locs"][bn][k][ax]))
                fc.keyframe_points.foreach_set("co", vals)
                fc.update()

        dp_rot = f'pose.bones["{bn}"].rotation_quaternion'
        for ax in range(4):
            fc = cb.fcurves.new(data_path=dp_rot, index=ax)
            fc.keyframe_points.add(n)
            vals = []
            for k, fr in enumerate(frames):
                vals.extend((fr, cdata["quats"][bn][k][ax]))
            fc.keyframe_points.foreach_set("co", vals)
            fc.update()

    # Reset object-level pose scale to 1 and ensure pose mode isn't dirty
    for pb in arm.pose.bones:
        pb.scale = (1.0, 1.0, 1.0)
        if pb.name != "Hips":
            pb.location = (0.0, 0.0, 0.0)

    scene.frame_set(1)
    bpy.context.view_layer.update()

    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    bpy.ops.object.select_all(action="DESELECT")
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm

    bpy.ops.export_scene.fbx(
        filepath=out_path,
        use_selection=True,
        object_types={"ARMATURE"},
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


def process_one(fbx_path: Path, out_root: Path):
    name = fbx_path.stem
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(fbx_path))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    act = arm.animation_data.action
    f0, f1 = int(act.frame_range[0]), int(act.frame_range[1])

    data = sample_all_frames(arm, f0, f1)

    if name in IDLE_CLIPS:
        mode = "idle"
        i0, i1, match_cost = find_idle_window(data, name)
        is_loop = True
    elif name in LOCO_CLIPS:
        mode = "loco"
        _, mn, mx = LOCO_CLIPS[name]
        i0, i1, match_cost = find_locomotion_window(data, mn, mx)
        is_loop = True
    elif name in TURN_CLIPS:
        mode = "turn"
        i0, i1 = find_turn_window(data)
        match_cost = 0.0
        is_loop = False
    elif name in JUMP_CLIPS:
        mode = "jump"
        i0, i1 = find_jump_window(data)
        match_cost = 0.0
        is_loop = False
    else:
        mode = "oneshot"
        i0, i1, match_cost = 0, data["n"] - 1, 0.0
        is_loop = False

    sdata = slice_data(data, i0, i1)
    yaw_delta_deg = math.degrees(sdata["yaw"][-1] - sdata["yaw"][0])

    outputs = {}
    raw_seam_deg = 0.0
    final_seam_deg = 0.0

    # 1. Root-motion export (all clips)
    rm = align_and_ground(arm, sdata, name, mode, in_place=False)
    if is_loop:
        raw_seam_deg, final_seam_deg = make_seamless_loop(rm, is_in_place=False)
    rm_path = str(out_root / "root_motion" / f"{name}.fbx")
    write_action_and_export(arm, rm, rm_path, f"{name}_root_motion")
    outputs["root_motion"] = rm_path

    # 2. In-place export (idles + locomotion loops)
    if is_loop:
        # Reload fresh armature so fcurve rewrite starts clean
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        arm2 = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        ip = align_and_ground(arm2, sdata, name, mode, in_place=True)
        raw_seam_deg, final_seam_deg = make_seamless_loop(ip, is_in_place=True)
        ip_path = str(out_root / "in_place" / f"{name}.fbx")
        write_action_and_export(arm2, ip, ip_path, f"{name}_in_place")
        outputs["in_place"] = ip_path

    # Measure grounded foot Z after export transform
    min_toe_z = min(min(fz[0], fz[1]) for fz in sdata["foot_z"]) + rm["z_shift"]
    dist = math.hypot(rm["travel_xy"][0], rm["travel_xy"][1])

    rec = {
        "clip": name,
        "mode": mode,
        "raw_frames": data["n"],
        "trimmed_range": [f0 + i0, f0 + i1],
        "out_frames": sdata["n"],
        "duration_s": round(sdata["n"] / FPS, 2),
        "loop": is_loop,
        "match_cost": round(match_cost, 3),
        "raw_seam_max_deg": round(raw_seam_deg, 2),
        "final_seam_max_deg": round(final_seam_deg, 3),
        "travel_m": round(dist, 3),
        "travel_xy_m": [round(rm["travel_xy"][0], 3), round(rm["travel_xy"][1], 3)],
        "yaw_delta_deg": round(yaw_delta_deg, 1),
        "min_toe_z_m": round(min_toe_z, 3),
        "outputs": outputs,
    }
    print(
        f"OK {name:18s} [{mode:4s}] raw={data['n']:3d}f -> [{f0+i0:3d}..{f0+i1:3d}] ({sdata['n']:3d}f, {rec['duration_s']:.2f}s) "
        f"travel=({rm['travel_xy'][0]:+.2f},{rm['travel_xy'][1]:+.2f})m yaw_d={yaw_delta_deg:+6.1f}deg "
        f"seam={raw_seam_deg:.1f}->{final_seam_deg:.3f}deg toe_z={min_toe_z:.3f}m"
    )
    return rec


def main():
    argv = sys.argv
    args = argv[argv.index("--") + 1:] if "--" in argv else []
    raw_dir = Path(args[0]) if len(args) > 0 else Path(r"C:\RGBMoCap\exports\male_locomotion\raw")
    out_root = Path(args[1]) if len(args) > 1 else Path(r"C:\RGBMoCap\exports\male_locomotion\clean")
    only = set(args[2:]) if len(args) > 2 else None

    files = sorted(raw_dir.glob("*.fbx"))
    if only:
        files = [f for f in files if f.stem in only]

    report = []
    for f in files:
        try:
            report.append(process_one(f, out_root))
        except Exception as e:
            print(f"FAIL {f.stem}: {e}")
            import traceback
            traceback.print_exc()

    rep_path = out_root / "qa_report.json"
    os.makedirs(out_root, exist_ok=True)
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\nWrote QA report ({len(report)} clips) -> {rep_path}")


if __name__ == "__main__":
    main()
