"""verify_v6_final_qa.py — 4-angle macro QA for Carth lhandchop + dense 6-frame sequence for g5w1_cross."""
import json
import math
import subprocess
import sys
from pathlib import Path

import bpy
import mathutils

sys.path.insert(0, r"C:\RGBMoCap\tools_custom")
import render_mocap_vs_carth_87_reel as reel

OUT_DIR = Path(r"C:\RGBMoCap\kotor_carth_test\v6_verify")
OUT_DIR.mkdir(parents=True, exist_ok=True)
POL_V6 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v6")

qa_map = {r["clip"]: r for r in json.loads((POL_V6 / "qa_report_87.json").read_text(encoding="utf-8"))}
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

SHOTS = [
    ("g5c_050_grab",      "g5w1_cross", 0.50,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_058_clear",     "g5w1_cross", 0.58,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_064_lift",      "g5w1_cross", 0.64,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_070_sweep",     "g5w1_cross", 0.70,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_076_midfold",   "g5w1_cross", 0.76,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_082_rise",      "g5w1_cross", 0.82,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_088_align",     "g5w1_cross", 0.88,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_094_aim",       "g5w1_cross", 0.94,  +24, +0.12, 2.05, "mixamorig:Spine1", "torso_g", 42.0),
    ("g5c_side_064",      "g5w1_cross", 0.64,  -45, +0.10, 1.85, "mixamorig:Spine1", "torso_g", 45.0),
    ("g5c_side_076",      "g5w1_cross", 0.76,  -45, +0.10, 1.85, "mixamorig:Spine1", "torso_g", 45.0),
]

cache_m = None
cur_clip = None
mocap_objs = []
pairs = []

for tag, clip, frac, yaw_deg, dz, dist, bm, bc, lens in SHOTS:
    if clip != cur_clip:
        for o in mocap_objs:
            bpy.data.objects.remove(o, do_unlink=True)
        mocap_objs = []
        before = set(bpy.data.objects)
        bpy.ops.import_scene.fbx(filepath=str(POL_V6 / "root_motion" / f"{clip}.fbx"))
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

    if tag == "g5c_050_grab":
        print("CARTH g5w1_cross PER-FRAME SYNCHRONIZATION (k=27..51):")
        prev_q = None
        prev_p = None
        for kk in range(27, min(52, k_n)):
            bp2, br2 = reel.pose_kotor_armature(
                body_arm, body_nodes, body_rest_rot, k_tracks, kk,
                s_rest_pos["rootdummy"], body_scale, carth_off,
            )
            sh = bp2["rbicep_g"]
            el = bp2["rforearm_g"]
            wr = bp2["rhand_g"]
            pel = bp2["pelvis_g"]
            q_wr = br2["rhand_g"].to_quaternion()
            d_ang = math.degrees(prev_q.rotation_difference(q_wr).angle) if prev_q is not None else 0.0
            d_pos = (wr - prev_p).length * 100.0 if prev_p is not None else 0.0
            reach = (wr - sh).length
            fa_elev = math.degrees(math.asin(max(-1.0, min(1.0, (wr - el).normalized().z))))
            print(f"  k={kk:2d} (f={kk/53.0:.2f}) | wr_rel_pel=({(wr.x-pel.x)*100:+5.1f}R,{(wr.y-pel.y)*100:+5.1f}F,{(wr.z-pel.z)*100:+5.1f}Z)cm | dPos={d_pos:4.1f}cm | faElev={fa_elev:+5.1f}deg | dWrRot={d_ang:4.1f}deg | reach={reach*100:4.1f}cm")
            prev_q = q_wr
            prev_p = wr.copy()
        # Restore active shot pose
        b_pos, b_rot = reel.pose_kotor_armature(
            body_arm, body_nodes, body_rest_rot, k_tracks, kf,
            s_rest_pos["rootdummy"], body_scale, carth_off,
        )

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
            reel.set_objs_visible(w_objs, True, blade_visible=True)
            M_hand = b_rot[sock_name].to_4x4(); M_hand.translation = b_pos[sock_name]
            w_root.matrix_world = M_hand if frac >= grab_f else reel.compute_holster_matrix(b_pos, b_rot, h_side, w_kind, cross_fwd)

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

spec = OUT_DIR / "v6_spec.json"
spec.write_text(json.dumps({"pairs": pairs, "out": str(OUT_DIR / "v6_sheet_final.png")}), encoding="utf-8")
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
