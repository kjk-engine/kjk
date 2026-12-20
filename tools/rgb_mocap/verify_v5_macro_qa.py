"""verify_v5_macro_qa.py — Brutally thorough macro hand/wrist/draw QA for the final 8 v5 clips."""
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

OUT_DIR = Path(r"C:\RGBMoCap\kotor_carth_test\v5_verify")
OUT_DIR.mkdir(parents=True, exist_ok=True)
POL_V5 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v5")

def check_g5cross_steps():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(POL_V5 / "root_motion" / "g5w1_cross.fbx"))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    act = arm.animation_data.action
    f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
    prev = None
    max_sh = max_el = max_wr = 0.0
    for f in range(f0, f1 + 1):
        bpy.context.scene.frame_set(f); bpy.context.view_layer.update()
        R_sh = (arm.matrix_world @ arm.pose.bones["mixamorig:RightArm"].matrix).to_3x3()
        R_el = (arm.matrix_world @ arm.pose.bones["mixamorig:RightForeArm"].matrix).to_3x3()
        R_wr = (arm.matrix_world @ arm.pose.bones["mixamorig:RightHand"].matrix).to_3x3()
        if prev is not None:
            def ad(A, B):
                q1, q2 = A.to_quaternion().normalized(), B.to_quaternion().normalized()
                if q1.dot(q2) < 0: q2 = -q2
                return math.degrees(q1.rotation_difference(q2).angle)
            max_sh = max(max_sh, ad(prev[0], R_sh))
            max_el = max(max_el, ad(prev[1], R_el))
            max_wr = max(max_wr, ad(prev[2], R_wr))
        prev = (R_sh, R_el, R_wr)
    print(f"V5 g5w1_cross NUMERIC CHECK: max_step sh={max_sh:.1f}deg el={max_el:.1f}deg wr={max_wr:.1f}deg")

def render_v5_sheets():
    qa_map = {r["clip"]: r for r in json.loads((POL_V5 / "qa_report_87.json").read_text(encoding="utf-8"))}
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

    SHEET_A = [
        ("walkinj_ribs",      "walkinj",       0.45, +28, +0.08, 1.55, "mixamorig:Spine1",    "torso_g",    45.0),
        ("pauseinj_ribs",     "pauseinj",      0.50, +28, +0.08, 1.55, "mixamorig:Spine1",    "torso_g",    45.0),
        ("pointdown_body",    "pointdown",     0.45, +32, +0.12, 2.35, "mixamorig:Spine1",    "torso_g",    40.0),
        ("pointdown_macro",   "pointdown",     0.45, +26, +0.06, 0.85, "mixamorig:RightHand", "rhand_g",    55.0),
        ("choke_macro",       "choke",         0.50, +24, +0.04, 0.98, "mixamorig:Head",      "head_g",     52.0),
        ("lhandchop_front",   "lhandchop",     0.45, +20, +0.06, 0.85, "mixamorig:LeftHand",  "lhand_g",    55.0),
        ("lhandchop_under",   "lhandchop",     0.45, +55, -0.25, 0.85, "mixamorig:LeftHand",  "lhand_g",    55.0),
        ("lhandchop_end_098", "lhandchop",     0.98, +22, +0.06, 1.45, "mixamorig:LeftHand",  "lhand_g",    45.0),
    ]
    SHEET_B = [
        ("medstand_full",     "meditatestand", 0.50, +24, +0.18, 2.75, "mixamorig:Hips",      "pelvis_g",   38.0),
        ("medstand_front_m",  "meditatestand", 0.50,  +8, +0.06, 0.82, "mixamorig:RightHand", "rhand_g",    55.0),
        ("medstand_top_m",    "meditatestand", 0.50, +18, +0.55, 0.78, "mixamorig:RightHand", "rhand_g",    55.0),
        ("g5cross_hol_050",   "g5w1_cross",    0.50, +24, +0.12, 2.05, "mixamorig:Hips",      "pelvis_g",   42.0),
        ("g5cross_clr_064",   "g5w1_cross",    0.64, +24, +0.12, 2.20, "mixamorig:Spine1",    "torso_g",    40.0),
        ("g5cross_mid_076",   "g5w1_cross",    0.76, +24, +0.12, 2.25, "mixamorig:Spine1",    "torso_g",    40.0),
        ("g5cross_aim_092",   "g5w1_cross",    0.92, +24, +0.12, 2.35, "mixamorig:Spine1",    "torso_g",    40.0),
        ("pointdown_side",    "pointdown",     0.55, -55, +0.04, 0.85, "mixamorig:RightHand", "rhand_g",    55.0),
    ]

    cache_m = None
    cur_clip = None
    mocap_objs = []

    def shoot(shots, out_png):
        nonlocal cache_m, cur_clip, mocap_objs
        pairs = []
        for tag, clip, frac, yaw_deg, dz, dist, bm, bc, lens in shots:
            if clip != cur_clip:
                for o in mocap_objs:
                    bpy.data.objects.remove(o, do_unlink=True)
                mocap_objs = []
                qa = qa_map[clip]
                sub = "in_place" if qa["is_loop"] else "root_motion"
                before = set(bpy.data.objects)
                bpy.ops.import_scene.fbx(filepath=str(POL_V5 / sub / f"{clip}.fbx"))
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
                    else:
                        w_root.matrix_world = reel.compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                    if tag == "g5cross_hol_050":
                        M_h = reel.compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)
                        pe = (M_hand.translation - M_h.translation).length * 100.0
                        q1 = M_hand.to_3x3().to_quaternion().normalized()
                        q2 = M_h.to_3x3().to_quaternion().normalized()
                        if q1.dot(q2) < 0: q2 = -q2
                        re_deg = math.degrees(q1.rotation_difference(q2).angle)
                        print(f"  HOLSTER CHECK g5w1_cross (f=0.50): pos_err={pe:.1f}cm rot_err={re_deg:.1f}deg")

            bpy.context.view_layer.update()
            ang = math.radians(yaw_deg)
            cdir = mathutils.Vector((math.sin(ang), math.cos(ang), 0.0)).normalized()
            tm = m_arm.matrix_world @ m_arm.pose.bones[bm].head
            tc = b_pos[bc]
            if tag.startswith("medstand_") and tag != "medstand_full":
                tm = 0.5 * (tm + (m_arm.matrix_world @ m_arm.pose.bones["mixamorig:LeftHand"].head)) - mathutils.Vector((0, 0, 0.06))
                tc = 0.5 * (tc + b_pos["lhand_g"]) - mathutils.Vector((0, 0, 0.06))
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

        spec = OUT_DIR / f"{out_png.stem}_spec.json"
        spec.write_text(json.dumps({"pairs": pairs, "out": str(out_png)}), encoding="utf-8")
        subprocess.run([
            "python", "-c",
            "import json; from PIL import Image, ImageDraw; "
            f"d=json.loads(open(r'{spec}').read()); pairs=d['pairs']; cw,ch=480,420; cols=2; rows=(len(pairs)+1)//2; "
            "grid=Image.new('RGB',(cols*cw*2+8,rows*ch),(15,18,24)); dr=ImageDraw.Draw(grid); "
            "[(grid.paste(Image.open(pm).convert('RGB'),( (i%2)*(cw*2+8), (i//2)*ch )), "
            "grid.paste(Image.open(pc).convert('RGB'),( (i%2)*(cw*2+8)+cw, (i//2)*ch )), "
            "dr.rectangle([(i%2)*(cw*2+8)+4,(i//2)*ch+4,(i%2)*(cw*2+8)+245,(i//2)*ch+24],fill=(10,12,18)), "
            "dr.text(((i%2)*(cw*2+8)+10,(i//2)*ch+8),f'{tag} (M | C)',fill=(255,255,255))) "
            "for i,(tag,pm,pc) in enumerate(pairs)]; grid.save(d['out']); print('SAVED',d['out'])"
        ], check=True)

    shoot(SHEET_A, OUT_DIR / "v5_sheet_A.png")
    shoot(SHEET_B, OUT_DIR / "v5_sheet_B.png")

check_g5cross_steps()
render_v5_sheets()
