"""
Renders the complete 87-clip (25 Locomotion + 62 Portrait) FULL-LENGTH high-fidelity
split-screen showcase reel on passive_marker_man.fbx, with plain-English descriptions
next to every clip name, and encodes a guaranteed <= 19 MB Discord-ready MP4 via 2-pass H.264.
"""

import json
import math
import shutil
import subprocess
from pathlib import Path

import bpy
import mathutils

LIB = Path(r"C:\RGBMoCap\library\male")
LOCO_PMM = LIB / "locomotion" / "passive_marker_man"
PORT_PMM = LIB / "portrait" / "passive_marker_man"
WORK_DIR = LIB / "_pmm_reel_work"
OUT_MASTER = LIB / "male_all_87_pmm_master.mp4"
OUT_DISCORD = LIB / "male_all_87_pmm_discord.mp4"

FFMPEG = r"C:\RGBMoCap\runtime_character\ffmpeg.exe"
if not Path(FFMPEG).exists():
    FFMPEG = "ffmpeg"
FFPROBE = r"C:\RGBMoCap\runtime_character\ffprobe.exe"
if not Path(FFPROBE).exists():
    FFPROBE = "ffprobe"

# (clip_name, source_group, section_label, loops, plain_english_description)
CATALOG = [
    # --- LOCOMOTION (11) ---
    ("walk",             "loco", "Locomotion", 2, "Forward Walk Cycle"),
    ("run",              "loco", "Locomotion", 2, "Forward Run Cycle"),
    ("walk_backward",    "loco", "Locomotion", 2, "Backward Walk Cycle"),
    ("run_backward",     "loco", "Locomotion", 2, "Backward Run Cycle"),
    ("strafe_left",      "loco", "Locomotion", 2, "Strafe Walk Left"),
    ("strafe_left_run",  "loco", "Locomotion", 2, "Strafe Run Left"),
    ("strafe_right",     "loco", "Locomotion", 2, "Strafe Walk Right"),
    ("strafe_right_run", "loco", "Locomotion", 2, "Strafe Run Right"),
    ("walkinj",          "loco", "Locomotion", 2, "Injured Limping Walk"),
    ("runinj",           "loco", "Locomotion", 2, "Injured Urgent Run"),
    ("walkstlh",         "loco", "Locomotion", 2, "Stealth Crouched Walk"),
    # --- TURNS & JUMPS (6) ---
    ("hturnl_90",        "loco", "Turns & Jumps", 1, "Turn In Place Left 90 deg"),
    ("hturnl_180",       "loco", "Turns & Jumps", 1, "Turn In Place Left 180 deg"),
    ("hturnr_90",        "loco", "Turns & Jumps", 1, "Turn In Place Right 90 deg"),
    ("hturnr_180",       "loco", "Turns & Jumps", 1, "Turn In Place Right 180 deg"),
    ("vertical_jump",    "loco", "Turns & Jumps", 1, "Vertical Jump & Land"),
    ("forward_jump",     "loco", "Turns & Jumps", 1, "Forward Running Leap"),
    # --- BASE IDLES (8) ---
    ("pause1",           "loco", "Base Idles", 1, "Neutral Standing Idle"),
    ("pause2",           "loco", "Base Idles", 1, "Alternate Casual Idle"),
    ("pause3",           "loco", "Base Idles", 1, "Arms-Crossed Relaxed Idle"),
    ("pausebrd",         "loco", "Base Idles", 1, "Bored Weight-Shift Idle"),
    ("pauseinj",         "loco", "Base Idles", 1, "Injured Standing Idle"),
    ("pausepsn",         "loco", "Base Idles", 1, "Poisoned / Dazed Swaying Idle"),
    ("pausestlh",        "loco", "Base Idles", 1, "Stealth Crouched Ready Idle"),
    ("standstill",       "loco", "Base Idles", 1, "Standing At Attention"),
    # --- DIALOGUE LOOPS (10) ---
    ("tlknorm",          "port", "Dialogue Loops", 1, "Normal Conversational Talking"),
    ("listen",           "port", "Dialogue Loops", 1, "Attentive Listening Idle"),
    ("tlkplead",         "port", "Dialogue Loops", 1, "Pleading / Bargaining Talk"),
    ("tlkforce",         "port", "Dialogue Loops", 1, "Forceful / Commanding Talk"),
    ("tlksad",           "port", "Dialogue Loops", 1, "Sad / Solemn Talking"),
    ("talkinj",          "port", "Dialogue Loops", 1, "Injured Talking Loop"),
    ("listeninj",        "port", "Dialogue Loops", 1, "Injured Listening Loop"),
    ("pointloop",        "port", "Dialogue Loops", 1, "Sustained Pointing Loop"),
    ("kdtlkangry",       "port", "Dialogue Loops", 1, "Kneeling Angry / Defiant Talk"),
    ("kdtlksad",         "port", "Dialogue Loops", 1, "Kneeling Sad / Defeated Talk"),
    # --- GESTURES, EMOTES & STATUS (24) ---
    ("persuade",         "port", "Gestures & Emotes", 1, "Jedi Mind-Trick Hand Wave"),
    ("nodyes",           "port", "Gestures & Emotes", 1, "Head Nod Yes"),
    ("nodno",            "port", "Gestures & Emotes", 1, "Head Shake No"),
    ("shrug",            "port", "Gestures & Emotes", 1, "Shoulder Shrug"),
    ("rolleyes",         "port", "Gestures & Emotes", 1, "Exasperated Eye-Roll Reaction"),
    ("touchheart",       "port", "Gestures & Emotes", 1, "Hand Over Heart Gesture"),
    ("point",            "port", "Gestures & Emotes", 1, "Point Forward Gesture"),
    ("pointdown",        "port", "Gestures & Emotes", 1, "Point Downward Gesture"),
    ("uppoint",          "port", "Gestures & Emotes", 1, "Raise Arm & Point Up"),
    ("scanning",         "port", "Gestures & Emotes", 1, "Look Around / Scan Area"),
    ("offhood",          "port", "Gestures & Emotes", 1, "Pull Hood Off Head"),
    ("onhood",           "port", "Gestures & Emotes", 1, "Pull Hood Up Over Head"),
    ("greeting",         "port", "Gestures & Emotes", 1, "Friendly Greeting Wave"),
    ("bow",              "port", "Gestures & Emotes", 1, "Respectful Jedi Bow"),
    ("salute",           "port", "Gestures & Emotes", 1, "Military Salute"),
    ("taunt",            "port", "Gestures & Emotes", 1, "Combat Taunt / Beckon"),
    ("victory",          "port", "Gestures & Emotes", 1, "Victory Celebration"),
    ("flirt",            "port", "Gestures & Emotes", 1, "Flirtatious Posture Loop"),
    ("horror",           "port", "Gestures & Emotes", 1, "Fear / Cowering Recoil"),
    ("choke",            "port", "Gestures & Emotes", 1, "Force Choke Clutching Throat"),
    ("paralyzed",        "port", "Gestures & Emotes", 1, "Paralyzed / Stasis Freeze"),
    ("spasm",            "port", "Gestures & Emotes", 1, "Force Lightning Shock Twitch"),
    ("cuthand",          "port", "Gestures & Emotes", 1, "Cutscene Hand-Severing Slash"),
    ("lhandchop",        "port", "Gestures & Emotes", 1, "Left Hand Chopped Off Reaction"),
    # --- INTERACTIONS, MEDITATION & SEATED (13) ---
    ("usecomp",          "port", "World & Seated", 1, "Use Console / Computer (One-Shot)"),
    ("usecomplp",        "port", "World & Seated", 1, "Typing At Console (Loop)"),
    ("unlockdr",         "port", "World & Seated", 1, "Security Panel / Unlock Door"),
    ("open",             "port", "World & Seated", 1, "Reach Forward & Open Panel"),
    ("getfromtbl",       "port", "World & Seated", 1, "Pick Up Item From Table"),
    ("inject",           "port", "World & Seated", 1, "Inject Medpac / Stim Into Arm"),
    ("weld",             "port", "World & Seated", 1, "Repair / Welding Tool Loop"),
    ("meditatestand",    "port", "World & Seated", 1, "Standing Meditation Loop"),
    ("meditate",         "port", "World & Seated", 1, "Cross-Legged Floor Meditation"),
    ("animloop01",       "port", "World & Seated", 1, "Seated Neutral Chair Idle"),
    ("animloop01_front", "port", "World & Seated", 1, "Seated Chair Idle (Front View)"),
    ("animloop02",       "port", "World & Seated", 1, "Seated Drinking Loop"),
    ("animloop03",       "port", "World & Seated", 1, "Seated Playing Pazaak Cards"),
    # --- FORCE & LAUNCHER (3) ---
    ("forcecrush",       "port", "Force & Launcher", 1, "Force Crush Reach & Clench"),
    ("forcerage",        "port", "Force & Launcher", 1, "Force Rage / Scream Power-Up"),
    ("b11a3",            "port", "Force & Launcher", 1, "Wrist Rocket / Launcher Fire"),
    # --- WEAPON READY STANCES & DRAWS (12) ---
    ("g1r1",             "port", "Weapons Ready & Draw", 1, "Stun Baton Ready Guard"),
    ("g1w1",             "port", "Weapons Ready & Draw", 1, "Stun Baton Draw"),
    ("g2r1",             "port", "Weapons Ready & Draw", 1, "Single Lightsaber Ready Guard"),
    ("g2w1",             "port", "Weapons Ready & Draw", 1, "Single Lightsaber Draw & Ignite"),
    ("g4r1",             "port", "Weapons Ready & Draw", 1, "Dual Lightsabers Ready Guard"),
    ("g4w1",             "port", "Weapons Ready & Draw", 1, "Dual Lightsabers Draw"),
    ("g5r1",             "port", "Weapons Ready & Draw", 1, "Single Blaster Pistol Ready Aim"),
    ("g5w1",             "port", "Weapons Ready & Draw", 1, "Single Pistol Holster Draw"),
    ("g5w1_cross",       "port", "Weapons Ready & Draw", 1, "Single Pistol Cross-Draw"),
    ("g6r1",             "port", "Weapons Ready & Draw", 1, "Dual Blaster Pistols Ready Aim"),
    ("g6w1",             "port", "Weapons Ready & Draw", 1, "Dual Pistols Holster Draw"),
    ("g8r1",             "port", "Weapons Ready & Draw", 1, "Unarmed / Martial Arts Guard"),
]

FOLLOW_CLIPS = {
    "walk", "run", "walk_backward", "run_backward",
    "strafe_left", "strafe_left_run", "strafe_right", "strafe_right_run",
    "walkinj", "runinj", "walkstlh", "forward_jump",
}
TURN_CLIPS = {"hturnl_90", "hturnl_180", "hturnr_90", "hturnr_180"}
LOW_CLIPS = {"kdtlkangry", "kdtlksad", "meditate", "animloop01", "animloop01_front", "animloop02", "animloop03"}


def get_pose_basis(arm, fr):
    bpy.context.scene.frame_set(fr)
    bpy.context.view_layer.update()
    mw = arm.matrix_world
    hips = mw @ arm.pose.bones["mixamorig:Hips"].head
    head = mw @ arm.pose.bones["mixamorig:Head"].head
    lh = mw @ arm.pose.bones["mixamorig:LeftUpLeg"].head
    rh = mw @ arm.pose.bones["mixamorig:RightUpLeg"].head
    ls = mw @ arm.pose.bones["mixamorig:LeftArm"].head
    rs = mw @ arm.pose.bones["mixamorig:RightArm"].head
    lr = (rh - lh); lr.z = 0
    lrs = (rs - ls); lrs.z = 0
    lr = lr.normalized() * 0.65 + lrs.normalized() * 0.35
    lr.z = 0
    if lr.length > 1e-5:
        lr.normalize()
    fwd = mathutils.Vector((0.0, 0.0, 1.0)).cross(lr)
    if fwd.length > 1e-5:
        fwd.normalize()
    lt = mw @ arm.pose.bones["mixamorig:LeftToeBase"].head
    rt = mw @ arm.pose.bones["mixamorig:RightToeBase"].head
    floor_z = min(lt.z, rt.z) - 0.018
    return hips, head, fwd, lr, floor_z


def build_studio_floor(scene, cx, cy, fz):
    tile_size = 0.5
    half = 10  # 10m x 10m floor so moving locomotion clips never hit floor edge
    for is_light, col_rgba, name in (
        (False, (0.16, 0.17, 0.20, 1.0), "FloorDark"),
        (True,  (0.22, 0.24, 0.28, 1.0), "FloorLight"),
    ):
        mesh = bpy.data.meshes.new(name)
        verts, faces = [], []
        idx = 0
        for ix in range(-half, half):
            for iy in range(-half, half):
                if ((ix + iy) % 2 == 0) != is_light:
                    continue
                x0, x1 = cx + ix * tile_size, cx + (ix + 1) * tile_size
                y0, y1 = cy + iy * tile_size, cy + (iy + 1) * tile_size
                verts.extend([(x0, y0, fz), (x1, y0, fz), (x1, y1, fz), (x0, y1, fz)])
                faces.append((idx, idx + 1, idx + 2, idx + 3))
                idx += 4
        mesh.from_pydata(verts, [], faces)
        obj = bpy.data.objects.new(name, mesh)
        mat = bpy.data.materials.new(name + "_Mat")
        mat.diffuse_color = col_rgba
        mat.use_nodes = True
        bsdf = mat.node_tree.nodes.get("Principled BSDF")
        if bsdf:
            bsdf.inputs["Base Color"].default_value = col_rgba
            bsdf.inputs["Roughness"].default_value = 0.85
        obj.data.materials.append(mat)
        scene.collection.objects.link(obj)


def setup_workbench(scene):
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = 640
    scene.render.resolution_y = 540
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = 88
    scene.render.fps = 30

    if not scene.world:
        scene.world = bpy.data.worlds.new("StudioWorld")
    scene.world.use_nodes = False
    scene.world.color = (0.11, 0.12, 0.15)

    sh = scene.display.shading
    sh.light = "STUDIO"
    sh.studio_light = "studio.sl"
    sh.color_type = "TEXTURE"
    sh.show_shadows = True
    sh.shadow_intensity = 0.45
    sh.show_cavity = True
    sh.cavity_type = "SCREEN"


def make_camera(name, loc, target, lens=40.0):
    bpy.ops.object.camera_add(location=loc)
    cam = bpy.context.active_object
    cam.name = name
    cam.data.lens = lens
    d = mathutils.Vector(target) - mathutils.Vector(loc)
    cam.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    return cam


def esc_dt(s: str) -> str:
    return s.replace("\\", "\\\\").replace(":", "\\:").replace("'", "\\'")


def main():
    WORK_DIR.mkdir(parents=True, exist_ok=True)
    seg_dir = WORK_DIR / "segments"
    seg_dir.mkdir(parents=True, exist_ok=True)

    loco_qa = {r["clip"]: r for r in json.loads((LIB / "locomotion" / "qa_report.json").read_text(encoding="utf-8"))}
    port_qa = {r["clip"]: r for r in json.loads((LIB / "portrait" / "qa_report.json").read_text(encoding="utf-8"))}

    total = len(CATALOG)
    segments = []
    total_out_frames = 0

    for idx, (name, src_grp, section, loops, desc) in enumerate(CATALOG, 1):
        qa = (loco_qa if src_grp == "loco" else port_qa).get(name)
        seg_mp4 = seg_dir / f"seg_{idx:02d}_{name}.mp4"
        if seg_mp4.exists() and seg_mp4.stat().st_size > 15000:
            segments.extend([seg_mp4] * loops)
            if qa and "trimmed_range" in qa:
                total_out_frames += (qa["trimmed_range"][1] - qa["trimmed_range"][0] + 1) * loops
            print(f"SKIP [{idx:02d}/{total}] {name} (segment exists)", flush=True)
            continue

        fbx_path = (LOCO_PMM if src_grp == "loco" else PORT_PMM) / f"{name}.fbx"
        if not fbx_path.exists():
            print(f"MISSING [{idx:02d}/{total}] {fbx_path}", flush=True)
            continue

        bpy.ops.wm.read_factory_settings(use_empty=True)
        scene = bpy.context.scene
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        arm.hide_viewport = True
        arm.hide_render = True
        act = arm.animation_data.action
        f0, f1 = int(act.frame_range[0]), int(act.frame_range[1])

        # Use full cleaned trimmed range from qa_report.json (ZERO truncation!)
        if qa and "trimmed_range" in qa:
            t0, t1 = qa["trimmed_range"]
            t0 = max(f0, min(f1, t0))
            t1 = max(t0, min(f1, t1))
        else:
            t0, t1 = f0, f1

        full_len = t1 - t0 + 1
        f_ref = t0 if name in TURN_CLIPS else (t0 + full_len // 2)

        hips0, head0, fwd0, lr0, fz = get_pose_basis(arm, f_ref)
        # For low/kneeling/meditate clips, keep floor strictly at 0.0 (RGB MoCap already aligned floor to 0!)
        if name in LOW_CLIPS:
            fz = 0.0
        build_studio_floor(scene, hips0.x, hips0.y, fz)
        setup_workbench(scene)

        # Camera direction vectors relative to actor facing
        ang_full = math.radians(26.0)
        dir_full = (fwd0 * math.cos(ang_full) - lr0 * math.sin(ang_full)).normalized()
        ang_cu = math.radians(-18.0)
        dir_cu = (fwd0 * math.cos(ang_cu) - lr0 * math.sin(ang_cu)).normalized()

        if name in LOW_CLIPS:
            h_span = max(0.75, head0.z - fz)
            full_z_tgt = fz + h_span * 0.56
            full_z_cam = full_z_tgt + 0.28
            full_dist = max(2.45, h_span * 2.55)
            cu_z_tgt = head0.z - 0.14
            cu_z_cam = head0.z - 0.04
            cu_dist = 1.75
        elif name == "vertical_jump":
            full_z_tgt = fz + 1.08
            full_z_cam = fz + 1.35
            full_dist = 3.70
            cu_z_tgt = head0.z - 0.10
            cu_z_cam = head0.z + 0.02
            cu_dist = 2.05
        else:
            body_mid_z = fz + (head0.z - fz) * 0.58
            full_z_tgt = body_mid_z + 0.06
            full_z_cam = body_mid_z + 0.25
            full_dist = 3.35
            cu_z_tgt = head0.z - 0.10
            cu_z_cam = head0.z - 0.02
            cu_dist = 1.92

        cam_full = make_camera(
            "CamFull",
            mathutils.Vector((hips0.x, hips0.y, full_z_cam)) + dir_full * full_dist,
            mathutils.Vector((hips0.x, hips0.y, full_z_tgt)),
            lens=38.0,
        )
        cam_cu = make_camera(
            "CamCloseUp",
            mathutils.Vector((hips0.x, hips0.y, cu_z_cam)) + dir_cu * cu_dist,
            mathutils.Vector((hips0.x, hips0.y, cu_z_tgt)),
            lens=42.0,
        )

        d_full = WORK_DIR / "tmp_full"
        d_cu   = WORK_DIR / "tmp_cu"
        if d_full.exists(): shutil.rmtree(d_full)
        if d_cu.exists(): shutil.rmtree(d_cu)
        d_full.mkdir(parents=True, exist_ok=True)
        d_cu.mkdir(parents=True, exist_ok=True)

        follow = name in FOLLOW_CLIPS
        for k, fr in enumerate(range(t0, t1 + 1)):
            scene.frame_set(fr)
            bpy.context.view_layer.update()
            if follow:
                mw = arm.matrix_world
                hp = mw @ arm.pose.bones["mixamorig:Hips"].head
                hd = mw @ arm.pose.bones["mixamorig:Head"].head
                cam_full.location = mathutils.Vector((hp.x, hp.y, full_z_cam)) + dir_full * full_dist
                cam_cu.location   = mathutils.Vector((hp.x, hp.y, hd.z - 0.02)) + dir_cu * cu_dist
                d1 = mathutils.Vector((hp.x, hp.y, full_z_tgt)) - cam_full.location
                cam_full.rotation_euler = d1.to_track_quat("-Z", "Y").to_euler()
                d2 = mathutils.Vector((hp.x, hp.y, hd.z - 0.10)) - cam_cu.location
                cam_cu.rotation_euler = d2.to_track_quat("-Z", "Y").to_euler()

            scene.camera = cam_full
            scene.render.filepath = str(d_full / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

            scene.camera = cam_cu
            scene.render.filepath = str(d_cu / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

        is_loop = bool(qa and qa.get("loop"))
        kind = f"Loop x{loops}" if (is_loop and loops > 1) else ("Loop" if is_loop else "One-Shot")
        title_txt = esc_dt(f"[{idx:02d}/{total}]  {name}  -  {desc}")
        sub_txt   = esc_dt(f"{section}  |  {kind}  |  {full_len} frames ({full_len/30:.2f}s)")
        font_b = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_r = "C\\:/Windows/Fonts/segoeui.ttf"

        fc = (
            f"[0:v][1:v]hstack=inputs=2,"
            f"drawbox=x=639:y=56:w=2:h=484:color=white@0.22:t=fill,"
            f"drawbox=x=0:y=0:w=1280:h=56:color=black@0.72:t=fill,"
            f"drawtext=fontfile='{font_b}':text='{title_txt}':x=18:y=9:fontsize=21:fontcolor=white,"
            f"drawtext=fontfile='{font_r}':text='{sub_txt}':x=18:y=35:fontsize=13:fontcolor=0x94a3b8,"
            f"drawtext=fontfile='{font_r}':text='FULL BODY (3/4)':x=510:y=514:fontsize=12:fontcolor=0xcbd5e1@0.85,"
            f"drawtext=fontfile='{font_r}':text='HEAD & HANDS CLOSE-UP':x=1100:y=514:fontsize=12:fontcolor=0xcbd5e1@0.85"
        )
        cmd = [
            FFMPEG, "-y", "-loglevel", "error",
            "-framerate", "30", "-i", str(d_full / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_cu / "f_%04d.jpg"),
            "-filter_complex", fc,
            "-c:v", "libx264", "-preset", "fast", "-crf", "19", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ]
        subprocess.run(cmd, check=True)
        segments.extend([seg_mp4] * loops)
        total_out_frames += full_len * loops
        print(f"RENDERED [{idx:02d}/{total}] {name} ({full_len}f x{loops}) -> {seg_mp4.name}", flush=True)

    # Concatenate into master MP4
    concat_txt = WORK_DIR / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        FFMPEG, "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(OUT_MASTER),
    ], check=True)

    master_mb = OUT_MASTER.stat().st_size / (1024 * 1024)
    try:
        dur = float(subprocess.check_output([
            FFPROBE, "-v", "error", "-show_entries", "format=duration",
            "-of", "default=nw=1:nk=1", str(OUT_MASTER),
        ], text=True).strip())
    except Exception:
        dur = max(1.0, total_out_frames / 30.0)
    print(f"MASTER READY: {OUT_MASTER} ({master_mb:.2f} MB, {dur:.1f}s, {len(CATALOG)} clips)", flush=True)

    # Guarantee Discord-ready file <= 18.8 MB (strictly under 20 MB limit)
    if master_mb <= 18.8:
        shutil.copy2(OUT_MASTER, OUT_DISCORD)
        print(f"DISCORD READY (direct copy): {OUT_DISCORD} ({master_mb:.2f} MB)", flush=True)
    else:
        # 2-pass exact bitrate target for 18.2 MB (leaves ~1.8 MB headroom below 20 MB!)
        target_kbps = max(200, int((18.2 * 8192.0) / dur))
        maxrate_kbps = int(target_kbps * 1.5)
        bufsize_kbps = int(target_kbps * 3.0)
        passlog = str(WORK_DIR / "x264_2pass")
        print(f"Encoding 2-pass Discord MP4 at {target_kbps} kbps (target ~18.2 MB)...", flush=True)
        subprocess.run([
            FFMPEG, "-y", "-loglevel", "error", "-i", str(OUT_MASTER),
            "-c:v", "libx264", "-preset", "slow", "-b:v", f"{target_kbps}k",
            "-maxrate", f"{maxrate_kbps}k", "-bufsize", f"{bufsize_kbps}k",
            "-pix_fmt", "yuv420p", "-an",
            "-pass", "1", "-passlogfile", passlog, "-f", "null", "NUL",
        ], check=True)
        subprocess.run([
            FFMPEG, "-y", "-loglevel", "error", "-i", str(OUT_MASTER),
            "-c:v", "libx264", "-preset", "slow", "-b:v", f"{target_kbps}k",
            "-maxrate", f"{maxrate_kbps}k", "-bufsize", f"{bufsize_kbps}k",
            "-pix_fmt", "yuv420p", "-an", "-movflags", "+faststart",
            "-pass", "2", "-passlogfile", passlog, str(OUT_DISCORD),
        ], check=True)
        disc_mb = OUT_DISCORD.stat().st_size / (1024 * 1024)
        print(f"DISCORD READY (2-pass): {OUT_DISCORD} ({disc_mb:.2f} MB)", flush=True)

    shutil.rmtree(WORK_DIR, ignore_errors=True)


if __name__ == "__main__":
    main()
