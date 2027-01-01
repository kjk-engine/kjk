"""verify_v4_macro_qa.py — Numerical kinematic checks + Macro zoomed-in hand/body/weapon contact sheets (Mocap v4 vs Carth v4)."""
import json
import math
import subprocess
import sys
from pathlib import Path

import bpy
import mathutils

sys.path.insert(0, r"C:\RGBMoCap\tools_custom")
import arm_ik_solver as iks
import render_mocap_vs_carth_87_reel as reel

OUT_DIR = Path(r"C:\RGBMoCap\kotor_carth_test\v4_verify")
OUT_DIR.mkdir(parents=True, exist_ok=True)
POL_V4 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v4")

def run_numeric_checks():
    print("\n================ V4 NUMERIC KINEMATIC CHECKS ================")
    for clip in ("g5w1_cross", "g6w1", "g2w1", "animloop02", "animloop03"):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.fbx(filepath=str(POL_V4 / "root_motion" / f"{clip}.fbx"))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        act = arm.animation_data.action
        f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
        n = f1 - f0 + 1
        max_dsh = max_del = max_dwr = 0.0
        max_el_u = -9.0
        prev = None
        reach_f_max = -9.0
        pazaak_pts = {}
        for f in range(f0, f1 + 1):
            bpy.context.scene.frame_set(f); bpy.context.view_layer.update()
            R_sh = (arm.matrix_world @ arm.pose.bones["mixamorig:RightArm"].matrix).to_3x3()
            R_el = (arm.matrix_world @ arm.pose.bones["mixamorig:RightForeArm"].matrix).to_3x3()
            R_wr = (arm.matrix_world @ arm.pose.bones["mixamorig:RightHand"].matrix).to_3x3()
            hips = arm.matrix_world @ arm.pose.bones["mixamorig:Hips"].head
            l_sh = arm.matrix_world @ arm.pose.bones["mixamorig:LeftArm"].head
            r_sh = arm.matrix_world @ arm.pose.bones["mixamorig:RightArm"].head
            lr = (r_sh - l_sh); lr.z = 0; right = lr.normalized()
            up = mathutils.Vector((0, 0, 1)); fwd = up.cross(right).normalized()
            el_p = arm.matrix_world @ arm.pose.bones["mixamorig:RightForeArm"].head
            if clip == "g6w1":
                max_el_u = max(max_el_u, (el_p - r_sh).dot(up))
            if clip == "animloop02":
                frac = (f - f0) / max(1, f1 - f0)
                if 0.12 <= frac <= 0.40:
                    lw = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHand"].head
                    reach_f_max = max(reach_f_max, (lw - hips).dot(fwd))
            if clip == "animloop03":
                frac = (f - f0) / max(1, f1 - f0)
                for tag, tf in [("draw_0.36", 0.36), ("place_0.64", 0.64), ("rest_0.90", 0.90)]:
                    if abs(frac - tf) < 0.015:
                        rw = arm.matrix_world @ arm.pose.bones["mixamorig:RightHand"].head
                        lw = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHand"].head
                        pazaak_pts[tag] = ((rw - hips).dot(right), (rw - hips).dot(fwd), (rw - lw).length)
            if prev is not None:
                def ang_deg(A, B):
                    q1, q2 = A.to_quaternion().normalized(), B.to_quaternion().normalized()
                    if q1.dot(q2) < 0.0: q2 = -q2
                    return math.degrees(q1.rotation_difference(q2).angle)
                max_dsh = max(max_dsh, ang_deg(prev[0], R_sh))
                max_del = max(max_del, ang_deg(prev[1], R_el))
                max_dwr = max(max_dwr, ang_deg(prev[2], R_wr))
            prev = (R_sh, R_el, R_wr)
        if clip in ("g5w1_cross", "g6w1"):
            extra = f" | max(el_Z - sh_Z)={max_el_u:+.3f}m" if clip == "g6w1" else ""
            print(f"  {clip:12s}: max_step sh={max_dsh:5.1f}deg el={max_del:5.1f}deg wr={max_dwr:5.1f}deg{extra}")
        elif clip == "g2w1":
            f_chk = f0 + int(round(0.65 * (f1 - f0)))
            bpy.context.scene.frame_set(f_chk); bpy.context.view_layer.update()
            ri = arm.matrix_world @ arm.pose.bones["mixamorig:RightHandIndex1"].head
            rp = arm.matrix_world @ arm.pose.bones["mixamorig:RightHandPinky1"].head
            li = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHandIndex1"].head
            lp = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHandPinky1"].head
            r_up = (ri - rp).normalized()
            l_up = (li - lp).normalized()
            rw = arm.matrix_world @ arm.pose.bones["mixamorig:RightHand"].head
            rm = arm.matrix_world @ arm.pose.bones["mixamorig:RightHandMiddle1"].head
            lw = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHand"].head
            lm = arm.matrix_world @ arm.pose.bones["mixamorig:LeftHandMiddle1"].head
            r_palm = rw + (rm - rw).normalized() * 0.072
            l_palm = lw + (lm - lw).normalized() * 0.072
            print(f"  g2w1        : max_step sh={max_dsh:5.1f} el={max_del:5.1f} wr={max_dwr:5.1f} | 2H axis dot={r_up.dot(l_up):+.3f} | palm_dist={(l_palm-r_palm).length:.3f}m")
        elif clip == "animloop02":
            print(f"  animloop02  : table_reach max F={reach_f_max:+.3f}m (raw ~+0.45m)")
        elif clip == "animloop03":
            print(f"  animloop03  : {pazaak_pts}")

def render_sheets():
    qa_map = {r["clip"]: r for r in json.loads((POL_V4 / "qa_report_87.json").read_text(encoding="utf-8"))}
    s_rest_pos, kotor_anims = reel.load_glb_animations(reel.SMOCAP_GLB)
    body_nodes, body_rest_rot, body_vis, body_scale = reel.load_kotor_node_rest(reel.CARTH_KIT / "p_carthbb.kjkmdl.toml")
    head_nodes, head_rest_rot, head_vis, head_scale = reel.load_kotor_node_rest(reel.CARTH_KIT / "p_carthh.kjkmdl.toml")

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    reel.setup_workbench(scene)
    scene.render.resolution_x = 480
    scene.render.resolution_y = 420
    scene.render.image_settings.file_format = "PNG"
    reel.build_studio_floor(scene, 0.0, 0.0, prefix="FloorMocap")
    reel.build_studio_floor(scene, reel.CARTH_OFFSET_X, 0.0, prefix="FloorCarth")
    body_arm, head_arm, weapons = reel.build_carth_stage(scene, body_nodes, head_nodes, body_vis, head_vis)
    cam_m = reel.make_camera("CamM", (0, 2, 1), (0, 0, 1), lens=50.0)
    cam_c = reel.make_camera("CamC", (reel.CARTH_OFFSET_X, 2, 1), (reel.CARTH_OFFSET_X, 0, 1), lens=50.0)

    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0, 0, 0))
    m_root = bpy.context.active_object
    m_root.rotation_euler = (0, 0, math.pi)
    carth_off = mathutils.Vector((reel.CARTH_OFFSET_X, 0, 0))

    # Each shot: (tag, clip, frac, cam_yaw_deg, cam_pitch_z, dist, focus_bone_m, focus_bone_c, lens)
    SHEET_MACRO = [
        ("lhandchop_front",   "lhandchop",     0.45, +22, +0.08, 0.88, "mixamorig:LeftHand",  "lhand_g",    55.0),
        ("lhandchop_side",    "lhandchop",     0.45, +75, +0.22, 0.85, "mixamorig:LeftHand",  "lhand_g",    55.0),
        ("medstand_full",     "meditatestand", 0.50, +24, +0.18, 2.75, "mixamorig:Hips",      "pelvis_g",   38.0),
        ("medstand_macro",    "meditatestand", 0.50, +18, +0.16, 0.85, "mixamorig:RightHand", "rhand_g",    55.0),
        ("choke_macro",       "choke",         0.50, +24, +0.06, 1.05, "mixamorig:Head",      "head_g",     52.0),
        ("drink_front",       "animloop02",    0.63, +22, +0.06, 1.05, "mixamorig:Head",      "head_g",     52.0),
        ("drink_profile",     "animloop02",    0.63, -72, +0.04, 1.05, "mixamorig:Head",      "head_g",     52.0),
        ("meditate_macro",    "meditate",      0.50, +22, +0.28, 1.35, "mixamorig:Hips",      "pelvis_g",   45.0),
    ]
    SHEET_BODY = [
        ("walkinj_ribs",      "walkinj",       0.45, +30, +0.10, 1.55, "mixamorig:Spine1",    "torso_g",    45.0),
        ("pauseinj_ribs",     "pauseinj",      0.50, +30, +0.10, 1.55, "mixamorig:Spine1",    "torso_g",    45.0),
        ("kdtlksad_hands",    "kdtlksad",      0.50, +24, +0.25, 2.10, "mixamorig:Hips",      "pelvis_g",   42.0),
        ("pointdown_down",    "pointdown",     0.45, +42, +0.15, 2.70, "mixamorig:Spine1",    "torso_g",    38.0),
        ("horror_head",       "horror",        0.50, -35, +0.25, 1.45, "mixamorig:Head",      "head_g",     48.0),
        ("horror_front",      "horror",        0.50, +25, +0.20, 1.65, "mixamorig:Head",      "head_g",     45.0),
        ("drink_table_0.28",  "animloop02",    0.28, +38, +0.20, 2.25, "mixamorig:Hips",      "pelvis_g",   40.0),
        ("pazaak_rest_0.90",  "animloop03",    0.90, +26, +0.22, 2.05, "mixamorig:Hips",      "pelvis_g",   42.0),
    ]
    SHEET_WEAPONS = [
        ("g2w1_belt_0.06",    "g2w1",          0.06, -32, +0.10, 2.25, "mixamorig:Hips",      "pelvis_g",   40.0),
        ("g2w1_fly_0.19",     "g2w1",          0.19, +24, +0.12, 2.45, "mixamorig:Hips",      "pelvis_g",   40.0),
        ("g2w1_guard_0.65",   "g2w1",          0.65, +24, +0.12, 2.15, "mixamorig:Spine1",    "torso_g",    42.0),
        ("g4w1_belt_0.05",    "g4w1",          0.05, +22, +0.10, 2.30, "mixamorig:Hips",      "pelvis_g",   40.0),
        ("g4w1_fly_0.17",     "g4w1",          0.17, +22, +0.12, 2.45, "mixamorig:Hips",      "pelvis_g",   40.0),
        ("g5cross_pull_0.64", "g5w1_cross",    0.64, +24, +0.15, 2.35, "mixamorig:Spine1",    "torso_g",    40.0),
        ("g6w1_lift_0.14",    "g6w1",          0.14, +22, +0.12, 2.45, "mixamorig:Spine1",    "torso_g",    40.0),
        ("g6w1_mid_0.22",     "g6w1",          0.22, +22, +0.12, 2.45, "mixamorig:Spine1",    "torso_g",    40.0),
    ]

    cache_m = None
    cur_clip = None
    mocap_objs = []

    def shoot_list(shots, out_png):
        nonlocal cur_clip, mocap_objs, cache_m
        pairs = []
        for tag, clip, frac, yaw_deg, dz, dist, bm, bc, lens in shots:
            if clip != cur_clip:
                for o in mocap_objs:
                    bpy.data.objects.remove(o, do_unlink=True)
                mocap_objs = []
                qa = qa_map[clip]
                sub = "in_place" if qa["is_loop"] else "root_motion"
                fbx = POL_V4 / sub / f"{clip}.fbx"
                before = set(bpy.data.objects)
                bpy.ops.import_scene.fbx(filepath=str(fbx))
                mocap_objs = list(set(bpy.data.objects) - before)
                m_arm = [o for o in mocap_objs if o.type == "ARMATURE"][0]
                for o in mocap_objs:
                    if o.parent is None:
                        o.parent = m_root
                cache_m = m_arm
                cur_clip = clip
            m_arm = cache_m
            act = m_arm.animation_data.action
            f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
            full_len = f1 - f0 + 1
            k = int(round(frac * (full_len - 1)))
            scene.frame_set(f0 + k)

            k_tracks = kotor_anims[clip]["tracks"]
            k_n = len(kotor_anims[clip]["times"])
            kf = min(k, k_n - 1)
            b_pos, b_rot = reel.pose_kotor_armature(
                body_arm, body_nodes, body_rest_rot, k_tracks, kf,
                s_rest_pos["rootdummy"], body_scale, carth_off,
            )
            reel.pose_kotor_armature(
                head_arm, head_nodes, head_rest_rot, k_tracks, kf,
                s_rest_pos["rootdummy"], head_scale, mathutils.Vector((0, 0, 0)),
                only_bones={"neck_g", "head_g"},
            )
            M_hh = b_rot["headhook"].to_4x4(); M_hh.translation = b_pos["headhook"]
            head_arm.matrix_world = M_hh

            w_r, w_l = reel.WEAPON_LOADOUT.get(clip, (None, None))
            for (side, kind), (_, w_objs) in weapons.items():
                want = (side == "R" and kind == w_r) or (side == "L" and kind == w_l)
                reel.set_objs_visible(w_objs, want)
            draw_spec = reel.DRAW_HOLSTER_SPEC.get(clip, {})
            for w_side, w_kind, sock_name in (("R", w_r, "rhand"), ("L", w_l, "lhand")):
                if not w_kind or (w_side, w_kind) not in weapons or sock_name not in b_pos:
                    continue
                w_root, w_objs = weapons[(w_side, w_kind)]
                if w_side in draw_spec:
                    h_side, cross_fwd, lift_f, grab_f, ign_f = draw_spec[w_side]
                    blade_on = True if ign_f is None else (frac >= ign_f)
                    reel.set_objs_visible(w_objs, True, blade_visible=blade_on)
                    M_hand = b_rot[sock_name].to_4x4(); M_hand.translation = b_pos[sock_name]
                    if frac >= grab_f:
                        w_root.matrix_world = M_hand
                    elif frac <= lift_f or grab_f <= lift_f:
                        w_root.matrix_world = reel.compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                    else:
                        M_hol = reel.compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                        u = iks.cos_step((frac - lift_f) / (grab_f - lift_f))
                        p0, p1 = M_hol.translation, M_hand.translation
                        lr_v = (b_pos["rthigh_g"] - b_pos["lthigh_g"]); lr_v.z = 0.0
                        r_v = lr_v.normalized() if lr_v.length > 1e-4 else mathutils.Vector((1, 0, 0))
                        u_v = mathutils.Vector((0, 0, 1)); f_v = u_v.cross(r_v).normalized()
                        s_out = +1.0 if h_side == "R" else -1.0
                        mid_p = p0.lerp(p1, 0.5) + f_v * 0.14 + r_v * (s_out * 0.07) + u_v * 0.06
                        p_fly = (1.0 - u) ** 2 * p0 + 2.0 * (1.0 - u) * u * mid_p + (u ** 2) * p1
                        R_fly = iks.slerp_mat3(M_hol.to_3x3(), M_hand.to_3x3(), u)
                        M_fly = R_fly.to_4x4(); M_fly.translation = p_fly
                        w_root.matrix_world = M_fly
                    if tag in ("g2w1_belt_0.06", "g4w1_belt_0.05") and w_side == "R":
                        bpy.context.view_layer.update()
                        h_obj = [o for o in w_objs if o.type == "MESH" and "handle" in o.name.lower()][0]
                        wzs = [(h_obj.matrix_world @ v.co).z for v in h_obj.data.vertices]
                        print(f"  SABER HANG CHECK {tag}: hilt Z=[{min(wzs):.3f}, {max(wzs):.3f}] vs pelvis_g={b_pos['pelvis_g'].z:.3f} rthigh_g={b_pos['rthigh_g'].z:.3f}")
                else:
                    reel.set_objs_visible(w_objs, True, blade_visible=True)
                    M_s = b_rot[sock_name].to_4x4(); M_s.translation = b_pos[sock_name]
                    w_root.matrix_world = M_s

            bpy.context.view_layer.update()
            ang = math.radians(yaw_deg)
            cdir = mathutils.Vector((math.sin(ang), math.cos(ang), 0.0)).normalized()
            tm = m_arm.matrix_world @ m_arm.pose.bones[bm].head
            tc = b_pos[bc]
            cam_m.data.lens = lens; cam_c.data.lens = lens
            cam_m.location = tm + cdir * dist + mathutils.Vector((0, 0, dz))
            cam_m.rotation_euler = (tm - cam_m.location).to_track_quat("-Z", "Y").to_euler()
            cam_c.location = tc + cdir * dist + mathutils.Vector((0, 0, dz))
            cam_c.rotation_euler = (tc - cam_c.location).to_track_quat("-Z", "Y").to_euler()

            pm = OUT_DIR / f"{tag}_m.png"
            pc = OUT_DIR / f"{tag}_c.png"
            scene.camera = cam_m; scene.render.filepath = str(pm); bpy.ops.render.render(write_still=True)
            scene.camera = cam_c; scene.render.filepath = str(pc); bpy.ops.render.render(write_still=True)
            pairs.append((tag, str(pm), str(pc)))

        # Stitch contact sheet via system python (has PIL)
        stitch_spec = OUT_DIR / f"{out_png.stem}_spec.json"
        stitch_spec.write_text(json.dumps({"pairs": pairs, "out": str(out_png)}), encoding="utf-8")
        subprocess.run([
            "python", "-c",
            "import json; from PIL import Image, ImageDraw; "
            f"d=json.loads(open(r'{stitch_spec}').read()); pairs=d['pairs']; cw,ch=480,420; cols=2; rows=(len(pairs)+1)//2; "
            "grid=Image.new('RGB',(cols*cw*2+8,rows*ch),(15,18,24)); dr=ImageDraw.Draw(grid); "
            "[(grid.paste(Image.open(pm).convert('RGB'),( (i%2)*(cw*2+8), (i//2)*ch )), "
            "grid.paste(Image.open(pc).convert('RGB'),( (i%2)*(cw*2+8)+cw, (i//2)*ch )), "
            "dr.rectangle([(i%2)*(cw*2+8)+4,(i//2)*ch+4,(i%2)*(cw*2+8)+245,(i//2)*ch+24],fill=(10,12,18)), "
            "dr.text(((i%2)*(cw*2+8)+10,(i//2)*ch+8),f'{tag} (M | C)',fill=(255,255,255))) "
            "for i,(tag,pm,pc) in enumerate(pairs)]; grid.save(d['out']); print('SAVED',d['out'])"
        ], check=True)

    shoot_list(SHEET_MACRO, OUT_DIR / "v4_sheet_macro_hands.png")
    shoot_list(SHEET_BODY, OUT_DIR / "v4_sheet_body_fixes.png")
    shoot_list(SHEET_WEAPONS, OUT_DIR / "v4_sheet_weapons_motion.png")

run_numeric_checks()
render_sheets()
