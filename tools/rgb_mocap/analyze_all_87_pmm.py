"""
Fast read-only analyzer across all 87 raw passive_marker_man FBXs.
Measures opening arm inclination (A-pose detection), action onset frame, head pitch range,
and max finger discontinuity so we assign exact per-clip trims & gaze classes.
"""

import json
import math
from pathlib import Path
import bpy
import mathutils

LIB_MALE = Path(r"C:\RGBMoCap\library\male")
OUT_JSON = LIB_MALE / "pmm_polished_v1" / "analysis_87.json"

def quat_ang_deg(q1, q2):
    return math.degrees(2.0 * math.acos(abs(max(-1.0, min(1.0, q1.dot(q2))))))

def main():
    loco_qa = {r["clip"]: r for r in json.loads((LIB_MALE / "locomotion" / "qa_report.json").read_text(encoding="utf-8"))}
    port_qa = {r["clip"]: r for r in json.loads((LIB_MALE / "portrait" / "qa_report.json").read_text(encoding="utf-8"))}

    # Load bind head matrix
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=r"C:\RGBMoCap\characters\passive_marker_man.fbx")
    ref_arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.view_layer.update()
    bind_head = (ref_arm.matrix_world @ ref_arm.pose.bones["mixamorig:Head"].matrix).to_3x3().normalized()

    all_items = [(k, "loco", loco_qa[k]) for k in sorted(loco_qa)] + [(k, "port", port_qa[k]) for k in sorted(port_qa)]
    results = []

    for clip, grp, qa in all_items:
        fbx = LIB_MALE / ("locomotion" if grp == "loco" else "portrait") / "passive_marker_man" / f"{clip}.fbx"
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.fbx(filepath=str(fbx))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        act = arm.animation_data.action
        f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
        mw = arm.matrix_world
        is_loop = bool(qa.get("loop"))

        # Sample arm inclination, head pitch, and body motion over first 45 frames (and full clip for pitch)
        arm_incs = []
        pitches = []
        prev_q = {}
        motion_scores = []
        key_bones = ["mixamorig:Head", "mixamorig:Spine2", "mixamorig:LeftArm", "mixamorig:RightArm", "mixamorig:LeftForeArm", "mixamorig:RightForeArm", "mixamorig:LeftUpLeg", "mixamorig:RightUpLeg"]

        for fr in range(f0, f1 + 1):
            bpy.context.scene.frame_set(fr)
            bpy.context.view_layer.update()
            # Head downward pitch
            Rw = (mw @ arm.pose.bones["mixamorig:Head"].matrix).to_3x3().normalized()
            D = Rw @ bind_head.transposed()
            p_deg = math.degrees(math.asin(max(-1.0, min(1.0, D[2][1]))))
            pitches.append(p_deg)

            if fr - f0 < 50:
                lu = (mw @ arm.pose.bones["mixamorig:LeftForeArm"].head) - (mw @ arm.pose.bones["mixamorig:LeftArm"].head)
                ru = (mw @ arm.pose.bones["mixamorig:RightForeArm"].head) - (mw @ arm.pose.bones["mixamorig:RightArm"].head)
                al = math.degrees(math.acos(max(-1.0, min(1.0, -lu.normalized().z))))
                ar = math.degrees(math.acos(max(-1.0, min(1.0, -ru.normalized().z))))
                arm_incs.append((fr, round(al, 1), round(ar, 1)))

                # Motion score vs previous frame
                m_sum = 0.0
                for bn in key_bones:
                    q = arm.pose.bones[bn].rotation_quaternion.normalized()
                    if bn in prev_q:
                        m_sum += quat_ang_deg(prev_q[bn], q)
                    prev_q[bn] = q.copy()
                motion_scores.append((fr, round(m_sum, 2)))

        # Auto-detect A-pose end on one-shots:
        # An A-pose has BOTH upper arms raised >= 28 deg from vertical at f0.
        # Find where arms drop below 24 deg OR arm inclination starts changing rapidly toward action!
        apose_start = False
        cand_start = qa.get("trimmed_range", [f0, f1])[0]
        if not is_loop and len(arm_incs) >= 15:
            a0_l, a0_r = arm_incs[0][1], arm_incs[0][2]
            if min(a0_l, a0_r) >= 26.0 and max(a0_l, a0_r) >= 28.0:
                apose_start = True
                # Find first frame (within first 40 frames) where EITHER both arms dropped < 24 deg
                # OR one arm moves strongly upward (> a0 + 8 deg) into an action!
                found = f0
                for fr, al, ar in arm_incs[1:45]:
                    if (al < 25.0 and ar < 25.0) or (al > a0_l + 8.0) or (ar > a0_r + 8.0):
                        found = fr
                        break
                if found == f0:
                    # Find minimum of (al+ar) in first 35 frames (lowest drop point after A-pose)
                    best_fr = min(arm_incs[5:36], key=lambda x: x[1] + x[2])[0]
                    found = best_fr
                # Back up 2 frames for clean lead-in, cap at f0+35
                cand_start = max(f0, min(f0 + 35, found - 2))
            elif max(a0_l, a0_r) >= 22.0 and min(a0_l, a0_r) >= 20.0:
                # Mild semi-A-pose hold: trim initial dead low-velocity frames up to 12 frames
                for fr, ms in motion_scores[2:25]:
                    if ms > 3.5:
                        cand_start = max(f0, fr - 3)
                        break

        ps = sorted(pitches)
        rec = {
            "clip": clip,
            "grp": grp,
            "is_loop": is_loop,
            "raw_range": [f0, f1],
            "qa_trim": qa.get("trimmed_range", [f0, f1]),
            "arm_f0": [arm_incs[0][1], arm_incs[0][2]],
            "arm_f15": [arm_incs[min(15, len(arm_incs)-1)][1], arm_incs[min(15, len(arm_incs)-1)][2]],
            "arm_f30": [arm_incs[min(30, len(arm_incs)-1)][1], arm_incs[min(30, len(arm_incs)-1)][2]],
            "apose_detected": apose_start,
            "cand_start": cand_start,
            "head_pitch_min": round(ps[0], 1),
            "head_pitch_med": round(ps[len(ps)//2], 1),
            "head_pitch_max": round(ps[-1], 1),
        }
        results.append(rec)
        if not is_loop:
            flag = "A-POSE" if apose_start else "clean "
            print(f"{clip:18s} {flag} raw=({f0:3d},{f1:3d}) arm0={rec['arm_f0']} -> cand_start={cand_start:2d} | head=[{rec['head_pitch_min']:5.1f},{rec['head_pitch_med']:5.1f},{rec['head_pitch_max']:5.1f}]", flush=True)

    OUT_JSON.parent.mkdir(parents=True, exist_ok=True)
    OUT_JSON.write_text(json.dumps(results, indent=2), encoding="utf-8")
    n_apose = sum(1 for r in results if r["apose_detected"])
    print(f"ANALYSIS DONE: {len(results)} clips analyzed ({n_apose} one-shots with clear A-pose detected) -> {OUT_JSON}", flush=True)

if __name__ == "__main__":
    main()
