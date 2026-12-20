"""
verify_v3_all_fixes.py — Renders 16 side-by-side (Mocap v3 vs Carth v3) close-up
verification pairs covering EVERY single fix from the user's review, plus prints
numerical checks for meditate buttocks grounding and zero-teleport holster gaps.
"""
import math, subprocess, sys
from pathlib import Path
import bpy, mathutils

sys.path.insert(0, r"C:\RGBMoCap\tools_custom")
import render_mocap_vs_carth_87_reel as rmc

V3 = Path(r"C:\RGBMoCap\library\male\pmm_polished_v3")
OUT = Path(r"C:\RGBMoCap\kotor_carth_test\v3_verify")
OUT.mkdir(parents=True, exist_ok=True)

# (clip, frac, z_tgt, dist, cam_x, label)
SHOTS = [
    # Sheet 0: Ribs, Salute, Point, Pointdown
    ("walkinj",       0.50, 1.05, 2.05,  0.65, "walkinj"),
    ("salute",        0.50, 1.42, 1.45,  0.55, "salute"),
    ("point",         0.68, 1.25, 1.85,  0.70, "point"),
    ("pointdown",     0.50, 1.20, 1.65,  0.65, "pointdown"),
    # Sheet 1: Uppoint, Kdtlksad, Horror, Choke
    ("uppoint",       0.50, 1.45, 1.65,  0.65, "uppoint"),
    ("kdtlksad",      0.50, 0.58, 1.80,  0.65, "kdtlksad"),
    ("horror",        0.50, 1.38, 1.60,  0.70, "horror"),
    ("choke",         0.50, 1.40, 1.65,  0.65, "choke"),
    # Sheet 2: Lhandchop, Meditatestand, Meditate, Animloop02
    ("lhandchop",     0.30, 1.05, 1.75,  0.70, "lhandchop"),
    ("meditatestand", 0.50, 1.02, 1.75,  0.55, "meditatestand"),
    ("meditate",      0.50, 0.42, 2.05,  0.70, "meditate"),
    ("animloop02",    0.64, 1.08, 1.65,  0.55, "animloop02"),
    # Sheet 3: Animloop03, b11a3 tap, g5w1 grab, g6w1 grab + mid-draw
    ("animloop03",    0.73, 0.85, 1.75,  0.60, "animloop03"),
    ("b11a3",         0.77, 1.32, 1.85, -0.65, "b11a3_tap"),
    ("g5w1",          0.21, 0.96, 1.65,  0.75, "g5w1_grab"),
    ("g6w1",          0.05, 0.96, 1.70,  0.30, "g6w1_grab"),
    # Sheet 4: Draw transitions (g6w1 mid, g5w1_cross pull, g2w1 grab, g2w1 flip)
    ("g6w1",          0.17, 1.22, 1.95,  0.65, "g6w1_mid"),
    ("g5w1_cross",    0.60, 1.05, 1.85, -0.75, "g5w1_cross_pull"),
    ("g2w1",          0.20, 1.02, 1.80, -0.70, "g2w1_grab"),
    ("g2w1",          0.30, 1.18, 2.00,  0.65, "g2w1_flip"),
]


def main():
    s_rest_pos, kotor_anims = rmc.load_glb_animations(rmc.SMOCAP_GLB)
    body_nodes, body_rest_rot, body_vis, body_scale = rmc.load_kotor_node_rest(rmc.CARTH_KIT / "p_carthbb.kjkmdl.toml")
    head_nodes, head_rest_rot, head_vis, head_scale = rmc.load_kotor_node_rest(rmc.CARTH_KIT / "p_carthh.kjkmdl.toml")
    s_root_rest = s_rest_pos.get("rootdummy", mathutils.Vector((0, 0, 1.063)))
    carth_off = mathutils.Vector((rmc.CARTH_OFFSET_X, 0.0, 0.0))

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    rmc.setup_workbench(scene)
    scene.render.resolution_x = 540
    scene.render.resolution_y = 540
    scene.render.image_settings.file_format = "PNG"
    rmc.build_studio_floor(scene, 0.0, 0.0, "MFloor")
    rmc.build_studio_floor(scene, rmc.CARTH_OFFSET_X, 0.0, "CFloor")
    body_arm, head_arm, weapons = rmc.build_carth_stage(scene, body_nodes, head_nodes, body_vis, head_vis)

    mocap_root = bpy.data.objects.new("MocapRotRoot", None)
    mocap_root.rotation_euler = (0.0, 0.0, math.pi)
    scene.collection.objects.link(mocap_root)
    cam_m = rmc.make_camera("CamM", (0.6, 1.8, 1.2), (0, 0, 1.0), lens=42.0)
    cam_c = rmc.make_camera("CamC", (rmc.CARTH_OFFSET_X + 0.6, 1.8, 1.2), (rmc.CARTH_OFFSET_X, 0, 1.0), lens=42.0)

    rendered = []
    for idx, (clip, frac, zt, dist, sx, tag) in enumerate(SHOTS):
        fbx = V3 / "in_place" / f"{clip}.fbx"
        if not fbx.exists():
            fbx = V3 / "root_motion" / f"{clip}.fbx"
        bef = set(bpy.data.objects)
        bpy.ops.import_scene.fbx(filepath=str(fbx))
        mobjs = list(set(bpy.data.objects) - bef)
        marm = [o for o in mobjs if o.type == "ARMATURE"][0]
        marm.hide_viewport = True; marm.hide_render = True
        for o in mobjs:
            if o.parent is None:
                o.parent = mocap_root
        f0, f1 = int(round(marm.animation_data.action.frame_range[0])), int(round(marm.animation_data.action.frame_range[1]))
        fr = f0 + int(round((f1 - f0) * frac))
        scene.frame_set(fr)

        ka = kotor_anims[clip]; kn = len(ka["times"]); kfi = min(kn - 1, int(round((kn - 1) * frac)))
        bwp, bwr = rmc.pose_kotor_armature(body_arm, body_nodes, body_rest_rot, ka["tracks"], kfi, s_root_rest, body_scale, carth_off)
        Mhh = bwr["headhook"].to_4x4(); Mhh.translation = bwp["headhook"]
        head_arm.matrix_world = Mhh
        rmc.pose_kotor_armature(head_arm, head_nodes, head_rest_rot, ka["tracks"], kfi, s_root_rest, head_scale, mathutils.Vector((0, 0, 0)), only_bones={"head_g", "neck_g"})

        # Exact weapon mount (holster vs hand!) matching render_mocap_vs_carth_87_reel.py
        w_r, w_l = rmc.WEAPON_LOADOUT.get(clip, (None, None))
        for (_, _), (_, wobjs) in weapons.items():
            rmc.set_objs_visible(wobjs, False)
        draw_spec = rmc.DRAW_HOLSTER_SPEC.get(clip, {})
        for w_side, w_kind, sock_name in (("R", w_r, "rhand"), ("L", w_l, "lhand")):
            if not w_kind or (w_side, w_kind) not in weapons:
                continue
            w_root, w_objs = weapons[(w_side, w_kind)]
            if w_side in draw_spec:
                h_side, cross_fwd, grab_f, ign_f = draw_spec[w_side]
                in_hand = frac >= grab_f
                blade_on = True if ign_f is None else (frac >= ign_f)
                rmc.set_objs_visible(w_objs, True, blade_visible=blade_on)
                M_hol = rmc.compute_holster_matrix(bwp, bwr, h_side, w_kind, cross_fwd)
                M_sock = bwr[sock_name].to_4x4(); M_sock.translation = bwp[sock_name]
                if abs(frac - grab_f) < 0.03:
                    pos_err = (M_sock.translation - M_hol.translation).length * 100
                    ang_err = math.degrees(M_sock.to_quaternion().rotation_difference(M_hol.to_quaternion()).angle)
                    print(f"HOLSTER CHECK {tag:16s} ({w_side}): hand-to-holster pos_err={pos_err:4.1f}cm rot_err={ang_err:5.1f}deg", flush=True)
                w_root.matrix_world = M_sock if in_hand else M_hol
            else:
                rmc.set_objs_visible(w_objs, True, blade_visible=True)
                M_sock = bwr[sock_name].to_4x4(); M_sock.translation = bwp[sock_name]
                w_root.matrix_world = M_sock

        bpy.context.view_layer.update()

        if tag == "meditate":
            deps = bpy.context.evaluated_depsgraph_get()
            m_minz = 999.0; m_b = []
            hp = marm.matrix_world @ marm.pose.bones["mixamorig:Hips"].head
            for o in mobjs:
                if o.type == "MESH":
                    ev = o.evaluated_get(deps); me = ev.to_mesh(); omw = ev.matrix_world
                    for v in me.vertices:
                        w = omw @ v.co
                        if w.z < m_minz: m_minz = w.z
                        if math.hypot(w.x - hp.x, w.y - hp.y) < 0.16 and w.z < hp.z: m_b.append(w.z)
                    ev.to_mesh_clear()
            c_minz = 999.0; c_b = []
            hpc = bwp["pelvis_g"]
            for o in bpy.data.objects:
                if o.type == "MESH" and o.name.split(".")[0] in body_vis and o not in mobjs:
                    ev = o.evaluated_get(deps); me = ev.to_mesh(); omw = ev.matrix_world
                    for v in me.vertices:
                        w = omw @ v.co
                        if w.z < c_minz: c_minz = w.z
                        if math.hypot(w.x - hpc.x, w.y - hpc.y) < 0.18 and w.z < hpc.z: c_b.append(w.z)
                    ev.to_mesh_clear()
            print(f"MEDITATE V3 CHECK: Mocap minZ={m_minz*100:+.1f}cm buttZ={min(m_b)*100:+.1f}cm | Carth minZ={c_minz*100:+.1f}cm buttZ={min(c_b)*100:+.1f}cm", flush=True)

        cam_m.location = (sx, dist, zt + 0.15)
        cam_m.rotation_euler = (mathutils.Vector((0, 0, zt)) - cam_m.location).to_track_quat("-Z", "Y").to_euler()
        cam_c.location = (rmc.CARTH_OFFSET_X + sx, dist, zt + 0.15)
        cam_c.rotation_euler = (mathutils.Vector((rmc.CARTH_OFFSET_X, 0, zt)) - cam_c.location).to_track_quat("-Z", "Y").to_euler()
        pm = OUT / f"{idx:02d}_{tag}_m.png"
        pc = OUT / f"{idx:02d}_{tag}_c.png"
        scene.camera = cam_m; scene.render.filepath = str(pm); bpy.ops.render.render(write_still=True)
        scene.camera = cam_c; scene.render.filepath = str(pc); bpy.ops.render.render(write_still=True)
        rendered.append((pm, pc))

        for o in mobjs: bpy.data.objects.remove(o, do_unlink=True)
        for a in list(bpy.data.actions): bpy.data.actions.remove(a)

    # Stitch 5 sheets of 4 pairs each (20 pairs total!)
    for s_idx in range(5):
        sl = rendered[s_idx * 4:(s_idx + 1) * 4]
        cmd = ["ffmpeg", "-y", "-loglevel", "error"]
        for pm, pc in sl:
            cmd.extend(["-i", str(pm), "-i", str(pc)])
        out_p = OUT / f"v3_sheet_{s_idx}.png"
        cmd.extend([
            "-filter_complex",
            "[0:v][1:v]hstack[p0];[2:v][3:v]hstack[p1];[4:v][5:v]hstack[p2];[6:v][7:v]hstack[p3];"
            "[p0][p1]hstack[r0];[p2][p3]hstack[r1];[r0][r1]vstack,scale=1600:-1",
            str(out_p),
        ])
        subprocess.run(cmd, check=True)
        print("SAVED", out_p, flush=True)


if __name__ == "__main__":
    main()
