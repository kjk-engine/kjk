"""
Batch post-processor for the 62 RGB MoCap Male Portrait SMPL-H FBX animations in Blender 4.5.

  - Classifies every clip as a seamless Loop (dialogue, ready stance, seated, kneeling, status)
    or One-Shot (weapon draw, gesture, emote, interaction, Force cast)
  - Aligns body facing yaw cleanly to canonical Blender -Y (+Z FBX, matching Mixamo)
  - Centers root XY at world (0, 0) and grounds floor contact cleanly at Z ~ 0.015m
  - Rotation-only on all 64 non-root bones (Hips location + all bone quaternions, scale = 1)
  - Smooth cosine-eased quaternion cyclic wrap on all loops (0.00 deg seam)
  - Exports:
      - clean/in_place/<name>.fbx     (all loops)
      - clean/root_motion/<name>.fbx  (all 62 clips)
      - clean/qa_report.json
"""

import json
import math
import os
import sys
from pathlib import Path

import bpy
import mathutils

FPS = 30

# Looping clips -> exported to BOTH in_place/ (seamless 0.00 deg loop) and root_motion/
LOOP_CLIPS = {
    # Dialogue loops (allow rich 4s..12s loop window)
    "tlknorm":          (4.0, 12.0),
    "listen":           (4.0, 10.0),
    "tlkplead":         (3.5,  8.5),
    "tlkforce":         (4.0, 10.0),
    "tlksad":           (4.0, 12.0),
    "talkinj":          (4.0, 12.0),
    "listeninj":        (4.0, 11.0),
    "pointloop":        (3.0,  6.5),
    # Kneeling dialogue loops
    "kdtlkangry":       (4.0, 10.0),
    "kdtlksad":         (4.0, 11.0),
    # Seated, meditation & sustained work loops
    "animloop01":       (4.0,  9.0),
    "animloop01_front": (4.0,  9.0),
    "animloop02":       (4.0,  9.0),
    "animloop03":       (4.0, 10.0),
    "meditate":         (4.0,  9.0),
    "meditatestand":    (4.0,  9.0),
    "usecomplp":        (3.5,  9.0),
    "weld":             (3.5,  9.0),
    # Status / emote loops
    "choke":            (3.0,  6.5),
    "paralyzed":        (2.0,  3.8),
    "spasm":            (2.0,  3.6),
    "horror":           (3.5,  9.0),
    "flirt":            (3.5,  8.5),
    # Weapon ready stances
    "g1r1":             (3.0,  6.0),
    "g2r1":             (3.5,  8.0),
    "g4r1":             (3.5,  7.0),
    "g5r1":             (3.5,  7.0),
    "g6r1":             (3.5,  7.5),
    "g8r1":             (3.5,  7.0),
}

FLOOR_KNEEL_OR_SIT = {"kdtlkangry", "kdtlksad", "meditate"}
SEATED_CHAIR = {"animloop01", "animloop01_front", "animloop02", "animloop03"}

PHASE_WEIGHTS = {
    "Hips": 2.0,
    "Spine": 2.0, "Spine1": 2.0, "Spine2": 2.0,
    "Neck": 1.5,  "Head": 2.5,
    "LeftArm": 3.0, "RightArm": 3.0,
    "LeftForeArm": 2.5, "RightForeArm": 2.5,
    "LeftHand": 1.5, "RightHand": 1.5,
    "LeftUpLeg": 2.5, "RightUpLeg": 2.5,
    "LeftLeg": 2.0, "RightLeg": 2.0,
}


def get_channelbag(arm):
    act = arm.animation_data.action
    if hasattr(act, "layers") and len(act.layers) > 0:
        slot = arm.animation_data.action_slot
        return act.layers[0].strips[0].channelbag(slot)
    return act


def quat_angle(q1, q2):
    return 2.0 * math.acos(min(1.0, abs(q1.dot(q2))))


def sample_all_frames(arm, f_start, f_end):
    bone_names = [b.name for b in arm.data.bones]
    n = f_end - f_start + 1
    locs = {bn: [] for bn in bone_names}
    quats = {bn: [] for bn in bone_names}
    scales = {bn: [] for bn in bone_names}
    world_hips = []
    world_yaw = []
    min_low_z = []

    low_bones = ("LeftToeBase", "RightToeBase", "LeftFoot", "RightFoot", "LeftLeg", "RightLeg")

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
        lr_hip = rh - lh; lr_hip.z = 0.0
        lr_sh = rs - ls;  lr_sh.z = 0.0
        lr = lr_hip.normalized() * 0.65 + lr_sh.normalized() * 0.35
        lr.z = 0.0
        if lr.length > 1e-5:
            lr.normalize()
        fwd = mathutils.Vector((0.0, 0.0, 1.0)).cross(lr)
        if fwd.length > 1e-5:
            fwd.normalize()
        world_yaw.append(math.atan2(fwd.x, -fwd.y))

        lt = arm.matrix_world @ arm.pose.bones["LeftToeBase"].head
        rt = arm.matrix_world @ arm.pose.bones["RightToeBase"].head
        lk = arm.matrix_world @ arm.pose.bones["LeftLeg"].head
        rk = arm.matrix_world @ arm.pose.bones["RightLeg"].head
        min_low_z.append((min(lt.z, rt.z), min(lt.z, rt.z, lk.z, rk.z)))

    uy = [world_yaw[0]]
    for y in world_yaw[1:]:
        d = y - uy[-1]
        while d > math.pi: d -= 2.0 * math.pi
        while d < -math.pi: d += 2.0 * math.pi
        uy.append(uy[-1] + d)

    return {
        "bones": bone_names,
        "n": n,
        "locs": locs,
        "quats": quats,
        "scales": scales,
        "world_hips": world_hips,
        "yaw": uy,
        "low_z": min_low_z,
    }


def frame_pose_distance(data, i, j):
    n = data["n"]
    score = 0.0
    tw = 0.0
    for bn, w in PHASE_WEIGHTS.items():
        if bn not in data["quats"]:
            continue
        qs = data["quats"][bn]
        d_pos = quat_angle(qs[i], qs[j])
        i0, i1 = max(0, i - 1), min(n - 1, i + 1)
        j0, j1 = max(0, j - 1), min(n - 1, j + 1)
        d_vel = quat_angle(qs[i1] @ qs[i0].inverted(), qs[j1] @ qs[j0].inverted())
        score += w * (d_pos + 1.2 * d_vel)
        tw += w
    dz = abs(data["world_hips"][i].z - data["world_hips"][j].z)
    return (score / max(tw, 1e-6)) + 2.0 * dz


def find_loop_window(data, min_s, max_s):
    n = data["n"]
    # Trim first ~0.35s & last ~0.25s settle if clip is long enough
    skip_head = int(0.35 * FPS) if n > 90 else int(0.15 * FPS)
    skip_tail = int(0.25 * FPS) if n > 90 else int(0.10 * FPS)
    a0 = min(skip_head, max(0, n // 6))
    a1 = max(a0 + 20, n - 1 - skip_tail)
    a1 = min(a1, n - 1)
    span = a1 - a0
    if span < 30:
        return a0, a1, frame_pose_distance(data, a0, a1)

    min_len = min(int(min_s * FPS), int(span * 0.65))
    max_len = min(int(max_s * FPS), span)
    min_len = max(20, min(min_len, max_len))

    step = 3 if span > 260 else (2 if span > 130 else 1)
    best = None
    for i in range(a0, a1 - min_len + 1, step):
        for j in range(i + min_len, min(a1, i + max_len) + 1, step):
            cost = frame_pose_distance(data, i, j)
            if best is None or cost < best[0]:
                best = (cost, i, j)
    if best is None:
        return a0, a1, 0.0
    return best[1], best[2], best[0]


def slice_data(data, i0, i1):
    return {
        "bones": data["bones"],
        "n": i1 - i0 + 1,
        "locs": {bn: [v.copy() for v in data["locs"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "quats": {bn: [q.copy() for q in data["quats"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "scales": {bn: [s.copy() for s in data["scales"][bn][i0:i1 + 1]] for bn in data["bones"]},
        "world_hips": [v.copy() for v in data["world_hips"][i0:i1 + 1]],
        "yaw": list(data["yaw"][i0:i1 + 1]),
        "low_z": list(data["low_z"][i0:i1 + 1]),
    }


def align_and_ground(arm, sdata, clip_name, is_loop, in_place):
    n = sdata["n"]
    hips_b = arm.data.bones["Hips"]
    m_arm = arm.matrix_world.copy()
    m_arm_inv = m_arm.inverted()
    m_rest = hips_b.matrix_local.copy()
    m_rest_inv = m_rest.inverted()

    # Align average body facing (or first 5 frames for one-shots like bow/cuthand/draws) to canonical -Y
    if is_loop:
        ref_yaw = sum(sdata["yaw"]) / n
    else:
        k_ref = min(6, n)
        ref_yaw = sum(sdata["yaw"][:k_ref]) / k_ref

    rz = mathutils.Matrix.Rotation(-ref_yaw, 4, "Z")

    rot_hips = []
    m_worlds = []
    for k in range(n):
        mb = mathutils.Matrix.LocRotScale(
            sdata["locs"]["Hips"][k], sdata["quats"]["Hips"][k], sdata["scales"]["Hips"][k]
        )
        mw_rot = rz @ (m_arm @ (m_rest @ mb))
        m_worlds.append(mw_rot)
        rot_hips.append(mw_rot.translation.copy())

    # Grounding: use toes for standing & chair sits; toes+knees for kneeling/meditate
    idx_z = 1 if clip_name in FLOOR_KNEEL_OR_SIT else 0
    lows = sorted(z[idx_z] for z in sdata["low_z"])
    p10 = lows[max(0, int(len(lows) * 0.10))]
    target_z = 0.035 if clip_name in FLOOR_KNEEL_OR_SIT else 0.015
    z_shift = max(-0.08, min(0.08, target_z - p10))

    if is_loop:
        x0 = sum(p.x for p in rot_hips) / n
        y0 = sum(p.y for p in rot_hips) / n
    else:
        x0 = rot_hips[0].x
        y0 = rot_hips[0].y

    dx_total = rot_hips[-1].x - rot_hips[0].x
    dy_total = rot_hips[-1].y - rot_hips[0].y

    new_locs = []
    new_quats = []
    for k in range(n):
        t = k / max(1, n - 1)
        tx = -x0
        ty = -y0
        if in_place:
            tx -= dx_total * (t - 0.5)
            ty -= dy_total * (t - 0.5)
        mw_final = mathutils.Matrix.Translation((tx, ty, z_shift)) @ m_worlds[k]
        mb_final = m_rest_inv @ (m_arm_inv @ mw_final)
        loc, q, _ = mb_final.decompose()
        q.normalize()
        if new_quats and q.dot(new_quats[-1]) < 0.0:
            q = -q
        new_locs.append(loc)
        new_quats.append(q)

    return {
        "bones": sdata["bones"],
        "n": n,
        "locs": {bn: ([v.copy() for v in new_locs] if bn == "Hips" else [v.copy() for v in sdata["locs"][bn]]) for bn in sdata["bones"]},
        "quats": {bn: ([q.copy() for q in new_quats] if bn == "Hips" else [q.copy() for q in sdata["quats"][bn]]) for bn in sdata["bones"]},
        "scales": {bn: [s.copy() for s in sdata["scales"][bn]] for bn in sdata["bones"]},
        "z_shift": z_shift,
        "travel_xy": (dx_total, dy_total),
    }


def make_seamless_loop(cdata, is_in_place=True):
    n = cdata["n"]
    blend_len = max(8, min(16, n // 4))
    start_blend = n - blend_len
    raw_max_deg = max(
        math.degrees(quat_angle(cdata["quats"][bn][0], cdata["quats"][bn][-1]))
        for bn in cdata["bones"]
    )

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
            q_new = (id_q.slerp(q_err, w) @ qs[k]).normalized()
            if k > 0 and q_new.dot(qs[k - 1]) < 0.0:
                q_new = -q_new
            qs[k] = q_new

    if is_in_place:
        hl = cdata["locs"]["Hips"]
        dloc = hl[0] - hl[-1]
        for k in range(start_blend, n):
            u = (k - start_blend) / max(1, blend_len - 1)
            w = 0.5 * (1.0 - math.cos(math.pi * u))
            hl[k] = hl[k] + dloc * w

    final_max_deg = max(
        math.degrees(quat_angle(cdata["quats"][bn][0], cdata["quats"][bn][-1]))
        for bn in cdata["bones"]
    )
    return raw_max_deg, final_max_deg


def write_action_and_export(arm, cdata, out_path, action_name):
    n = cdata["n"]
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.frame_start = 1
    scene.frame_end = n

    act = arm.animation_data.action
    act.name = action_name
    cb = get_channelbag(arm)
    while len(cb.fcurves) > 0:
        cb.fcurves.remove(cb.fcurves[0])

    frames = list(range(1, n + 1))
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
    is_loop = name in LOOP_CLIPS
    if is_loop:
        mn, mx = LOOP_CLIPS[name]
        i0, i1, match_cost = find_loop_window(data, mn, mx)
    else:
        i0, i1, match_cost = 0, data["n"] - 1, 0.0

    sdata = slice_data(data, i0, i1)
    outputs = {}
    raw_seam_deg = 0.0
    final_seam_deg = 0.0

    # 1. root_motion export (all 62 clips)
    rm = align_and_ground(arm, sdata, name, is_loop, in_place=False)
    if is_loop:
        raw_seam_deg, final_seam_deg = make_seamless_loop(rm, is_in_place=False)
    rm_path = str(out_root / "root_motion" / f"{name}.fbx")
    write_action_and_export(arm, rm, rm_path, f"{name}_root_motion")
    outputs["root_motion"] = rm_path

    # 2. in_place export (all 29 looping clips)
    if is_loop:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        arm2 = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        ip = align_and_ground(arm2, sdata, name, is_loop, in_place=True)
        raw_seam_deg, final_seam_deg = make_seamless_loop(ip, is_in_place=True)
        ip_path = str(out_root / "in_place" / f"{name}.fbx")
        write_action_and_export(arm2, ip, ip_path, f"{name}_in_place")
        outputs["in_place"] = ip_path

    idx_z = 1 if name in FLOOR_KNEEL_OR_SIT else 0
    min_low_z = min(z[idx_z] for z in sdata["low_z"]) + rm["z_shift"]

    rec = {
        "clip": name,
        "loop": is_loop,
        "raw_frames": data["n"],
        "trimmed_range": [f0 + i0, f0 + i1],
        "out_frames": sdata["n"],
        "duration_s": round(sdata["n"] / FPS, 2),
        "raw_seam_max_deg": round(raw_seam_deg, 2),
        "final_seam_max_deg": round(final_seam_deg, 3),
        "min_floor_z_m": round(min_low_z, 3),
        "outputs": outputs,
    }
    kind = "loop" if is_loop else "once"
    print(
        f"OK {name:18s} [{kind}] raw={data['n']:3d}f -> [{f0+i0:3d}..{f0+i1:3d}] "
        f"({sdata['n']:3d}f, {rec['duration_s']:4.2f}s) seam={raw_seam_deg:4.1f}->{final_seam_deg:.3f}deg z={min_low_z:.3f}m"
    )
    return rec


def main():
    argv = sys.argv
    args = argv[argv.index("--") + 1:] if "--" in argv else []
    raw_dir = Path(args[0]) if len(args) > 0 else Path(r"C:\RGBMoCap\exports\male_portrait\raw")
    out_root = Path(args[1]) if len(args) > 1 else Path(r"C:\RGBMoCap\exports\male_portrait\clean")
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

    os.makedirs(out_root, exist_ok=True)
    rep_path = out_root / "qa_report.json"
    rep_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"\nWrote portrait QA report ({len(report)} clips) -> {rep_path}")


if __name__ == "__main__":
    main()
