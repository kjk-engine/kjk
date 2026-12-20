"""
render_pilot_compare.py — Renders a 100% frame-synchronized 2x2 BEFORE vs AFTER
comparison reel for the 8-clip PMM polish pilot with a FIXED stationary Z=0.0 studio floor
and identical camera framing on BEFORE (raw PMM) and AFTER (polished v1).

Layout (1280x720, 30 fps):
  Top bar (56 px): Clip name, description, and measured Before -> After metrics
  Top row (332 px):    [BEFORE: Full Body 3/4]  |  [BEFORE: Head & Hands Close-Up]
  Bottom row (332 px): [AFTER:  Full Body 3/4]  |  [AFTER:  Head & Hands Close-Up]

During cropped opening A-pose frames (1 .. t0-1), BEFORE plays the raw A-pose while
AFTER holds its crisp frame-1 start pose with a clear "A-POSE CROPPED" indicator;
at frame t0, BOTH rows run in exact 1:1 frame lockstep!
"""

import json
import math
import shutil
import subprocess
from pathlib import Path

import bpy
import mathutils

LIB_MALE = Path(r"C:\RGBMoCap\library\male")
POLISHED_ROOT = LIB_MALE / "pmm_polished_v1"
WORK_DIR = POLISHED_ROOT / "_compare_work"
OUT_MP4 = POLISHED_ROOT / "pmm_pilot_v1_before_after.mp4"

DESCRIPTIONS = {
    "pause1":        ("Neutral Standing Idle",          2),
    "walk":          ("Forward Walk Cycle",             2),
    "nodyes":        ("Head Nod Yes",                   1),
    "bow":           ("Respectful Jedi Bow",            1),
    "g2w1":          ("Single Lightsaber Draw & Ignite",1),
    "forcerage":     ("Force Rage / Scream Power-Up",   1),
    "meditate":      ("Cross-Legged Floor Meditation",  2),
    "vertical_jump": ("Vertical Jump & Land",           1),
}

LOW_CLIPS = {"meditate"}
FOLLOW_CLIPS = {"walk"}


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
    return hips, head, fwd, lr


def build_studio_floor(scene, cx, cy, fz=0.0):
    """Stationary world Z=0.0 studio floor (fixes the toe-estimate renderer bug!)."""
    tile_size = 0.5
    half = 10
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
    scene.render.resolution_y = 332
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


def render_fbx_sequence(fbx_path: Path, frame_list: list, clip_name: str, out_full: Path, out_cu: Path):
    if out_full.exists():
        shutil.rmtree(out_full)
    if out_cu.exists():
        shutil.rmtree(out_cu)
    out_full.mkdir(parents=True, exist_ok=True)
    out_cu.mkdir(parents=True, exist_ok=True)

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    bpy.ops.import_scene.fbx(filepath=str(fbx_path))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    arm.hide_viewport = True
    arm.hide_render = True

    # Use standing start frame for bow & vertical_jump so deep bow / airborne peak doesn't skew camera height
    f_ref = frame_list[0] if clip_name in ("bow", "vertical_jump") else frame_list[len(frame_list) // 2]
    hips0, head0, fwd0, lr0 = get_pose_basis(arm, f_ref)
    build_studio_floor(scene, hips0.x, hips0.y, fz=0.0)
    setup_workbench(scene)

    ang_full = math.radians(26.0)
    dir_full = (fwd0 * math.cos(ang_full) - lr0 * math.sin(ang_full)).normalized()
    ang_cu = math.radians(-20.0)
    dir_cu = (fwd0 * math.cos(ang_cu) - lr0 * math.sin(ang_cu)).normalized()

    if clip_name in LOW_CLIPS:
        h_span = max(0.75, head0.z)
        full_z_tgt = h_span * 0.54
        full_z_cam = full_z_tgt + 0.24
        full_dist = 3.15
        cu_z_tgt = head0.z - 0.14
        cu_z_cam = head0.z - 0.04
        cu_dist = 2.05
    elif clip_name == "vertical_jump":
        full_z_tgt = 1.05
        full_z_cam = 1.25
        full_dist = 4.65
        cu_z_tgt = 1.48
        cu_z_cam = 1.54
        cu_dist = 2.55
    else:
        full_z_tgt = head0.z * 0.56
        full_z_cam = full_z_tgt + 0.20
        full_dist = 4.35
        cu_z_tgt = head0.z - 0.12
        cu_z_cam = head0.z - 0.04
        cu_dist = 2.25

    cam_full = make_camera(
        "CamFull",
        mathutils.Vector((hips0.x, hips0.y, full_z_cam)) + dir_full * full_dist,
        mathutils.Vector((hips0.x, hips0.y, full_z_tgt)),
        lens=36.0,
    )
    cam_cu = make_camera(
        "CamCU",
        mathutils.Vector((hips0.x, hips0.y, cu_z_cam)) + dir_cu * cu_dist,
        mathutils.Vector((hips0.x, hips0.y, cu_z_tgt)),
        lens=40.0,
    )

    follow = clip_name in FOLLOW_CLIPS
    # For follow clips, smooth horizontal camera target slightly so background doesn't jitter (Astra rec!)
    if follow:
        raw_hp = []
        for fr in frame_list:
            scene.frame_set(fr)
            bpy.context.view_layer.update()
            raw_hp.append((arm.matrix_world @ arm.pose.bones["mixamorig:Hips"].head).copy())
        # Linear trend of planar hips X,Y = perfectly smooth dolly camera!
        p_start, p_end = raw_hp[0], raw_hp[-1]
        n_f = max(1, len(frame_list) - 1)
        smooth_hp = [p_start.lerp(p_end, k / n_f) for k in range(len(frame_list))]
    else:
        smooth_hp = None

    for k, fr in enumerate(frame_list):
        scene.frame_set(fr)
        bpy.context.view_layer.update()
        if follow and smooth_hp is not None:
            hp = smooth_hp[k]
            cam_full.location = mathutils.Vector((hp.x, hp.y, full_z_cam)) + dir_full * full_dist
            cam_cu.location = mathutils.Vector((hp.x, hp.y, cu_z_cam)) + dir_cu * cu_dist
            cam_full.rotation_euler = (mathutils.Vector((hp.x, hp.y, full_z_tgt)) - cam_full.location).to_track_quat("-Z", "Y").to_euler()
            cam_cu.rotation_euler = (mathutils.Vector((hp.x, hp.y, cu_z_tgt)) - cam_cu.location).to_track_quat("-Z", "Y").to_euler()

        scene.camera = cam_full
        scene.render.filepath = str(out_full / f"f_{k:04d}.jpg")
        bpy.ops.render.render(write_still=True)

        scene.camera = cam_cu
        scene.render.filepath = str(out_cu / f"f_{k:04d}.jpg")
        bpy.ops.render.render(write_still=True)


def esc_dt(s: str) -> str:
    return s.replace("\\", "\\\\").replace(":", "\\:").replace("'", "\\'")


def main():
    qa_list = json.loads((POLISHED_ROOT / "pilot_qa_report.json").read_text(encoding="utf-8"))
    WORK_DIR.mkdir(parents=True, exist_ok=True)
    seg_dir = WORK_DIR / "segs"
    seg_dir.mkdir(parents=True, exist_ok=True)

    segments = []
    total = len(qa_list)

    for idx, rec in enumerate(qa_list, 1):
        name = rec["clip"]
        desc, loops = DESCRIPTIONS[name]
        is_loop = rec["is_loop"]
        src_group = rec["src_group"]
        raw_fbx = LIB_MALE / ("locomotion" if src_group == "loco" else "portrait") / "passive_marker_man" / f"{name}.fbx"
        # For loops, showcase in_place on walk? No, root_motion with smooth dolly shows real ground travel & contact!
        pol_fbx = Path(rec["out_rm"])

        t0, t1 = rec["selected_window"]
        af0, af1 = rec["after_rm"]["reimport_frames"]
        n_pol = af1 - af0 + 1

        # Build exact 1:1 synchronized frame lists
        if is_loop:
            # Repeat 2x so the loop seam is clearly visible on BOTH Before (raw pop) and After (seamless)!
            # Raw plays [t0 .. t1-1] repeated (same half-open length N = t1 - t0)
            raw_cycle = list(range(t0, t0 + n_pol))
            pol_cycle = list(range(af0, af1 + 1))
            raw_frames = raw_cycle * loops
            pol_frames = pol_cycle * loops
            cropped_lead = 0
        else:
            # One-shots: if opening A-pose was cropped (t0 > 1), include raw frames 1..t0-1
            # on BEFORE while AFTER holds its clean start frame af0 with an "A-POSE CROPPED" badge,
            # then BOTH run in 1:1 lockstep from t0..t1!
            cropped_lead = max(0, t0 - 1) if name in ("bow", "nodyes", "forcerage", "g2w1") else 0
            raw_frames = list(range(1 if cropped_lead > 0 else t0, t1 + 1))
            pol_frames = [af0] * cropped_lead + list(range(af0, af1 + 1))
            # Ensure equal length
            m = min(len(raw_frames), len(pol_frames))
            raw_frames = raw_frames[:m]
            pol_frames = pol_frames[:m]

        d_bf = WORK_DIR / "b_full"
        d_bc = WORK_DIR / "b_cu"
        d_af = WORK_DIR / "a_full"
        d_ac = WORK_DIR / "a_cu"

        render_fbx_sequence(raw_fbx, raw_frames, name, d_bf, d_bc)
        render_fbx_sequence(pol_fbx, pol_frames, name, d_af, d_ac)

        b_qa = rec["before"]
        a_qa = rec["after_rm"]
        title_txt = esc_dt(f"[{idx}/{total}]  {name}  -  {desc}")
        if is_loop:
            sub_txt = esc_dt(
                f"Head {b_qa['head_pitch_median_deg']:.1f}->{a_qa['head_pitch_median_deg']:.1f} deg  |  "
                f"Finger Step {b_qa['max_finger_step_deg']:.1f}->{a_qa['max_finger_step_deg']:.1f} deg  |  "
                f"Loop Seam {b_qa['loop_seam_finger_deg']:.1f}->{a_qa['loop_wrap_step_finger_deg']:.1f} deg  |  Fixed Z=0 Floor"
            )
        else:
            trim_str = f"A-Pose Cropped f1-{t0-1}  |  " if cropped_lead > 0 else ""
            sub_txt = esc_dt(
                f"{trim_str}Head {b_qa['head_pitch_median_deg']:.1f}->{a_qa['head_pitch_median_deg']:.1f} deg  |  "
                f"Finger Step {b_qa['max_finger_step_deg']:.1f}->{a_qa['max_finger_step_deg']:.1f} deg  |  Fixed Z=0 Floor"
            )

        font_b = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_r = "C\\:/Windows/Fonts/segoeui.ttf"

        apose_filter = ""
        if cropped_lead > 0:
            t_end_s = cropped_lead / 30.0
            apose_filter = (
                f",drawbox=x=18:y=430:w=330:h=34:color=0x0f172a@0.88:t=fill:enable='lt(t,{t_end_s:.3f})'"
                f",drawtext=fontfile='{font_b}':text='A-POSE CROPPED (f1..f{t0-1} removed)':x=28:y=440:fontsize=15:fontcolor=0x38bdf8:enable='lt(t,{t_end_s:.3f})'"
            )

        fc = (
            f"[0:v][1:v]hstack=inputs=2[top];"
            f"[2:v][3:v]hstack=inputs=2[bot];"
            f"[top][bot]vstack=inputs=2,pad=1280:720:0:56:color=0x0f172a,"
            f"drawbox=x=0:y=0:w=1280:h=56:color=0x0f172a:t=fill,"
            f"drawbox=x=639:y=56:w=2:h=664:color=white@0.25:t=fill,"
            f"drawbox=x=0:y=387:w=1280:h=2:color=white@0.45:t=fill,"
            f"drawtext=fontfile='{font_b}':text='{title_txt}':x=18:y=8:fontsize=21:fontcolor=white,"
            f"drawtext=fontfile='{font_r}':text='{sub_txt}':x=18:y=34:fontsize=13:fontcolor=0x94a3b8,"
            f"drawbox=x=14:y=66:w=185:h=26:color=0x7f1d1d@0.88:t=fill,"
            f"drawtext=fontfile='{font_b}':text='BEFORE  (RAW PMM)':x=24:y=72:fontsize=14:fontcolor=0xfecaca,"
            f"drawbox=x=14:y=398:w=215:h=26:color=0x14532d@0.88:t=fill,"
            f"drawtext=fontfile='{font_b}':text='AFTER  (POLISHED v1)':x=24:y=404:fontsize=14:fontcolor=0xbbf7d0,"
            f"drawtext=fontfile='{font_r}':text='FULL BODY (3/4)':x=520:y=366:fontsize=11:fontcolor=0xcbd5e1@0.8,"
            f"drawtext=fontfile='{font_r}':text='HEAD & HANDS':x=1175:y=366:fontsize=11:fontcolor=0xcbd5e1@0.8,"
            f"drawtext=fontfile='{font_r}':text='FULL BODY (3/4)':x=520:y=698:fontsize=11:fontcolor=0xcbd5e1@0.8,"
            f"drawtext=fontfile='{font_r}':text='HEAD & HANDS':x=1175:y=698:fontsize=11:fontcolor=0xcbd5e1@0.8"
            f"{apose_filter}"
        )

        seg_mp4 = seg_dir / f"cmp_{idx:02d}_{name}.mp4"
        subprocess.run([
            "ffmpeg", "-y", "-loglevel", "error",
            "-framerate", "30", "-i", str(d_bf / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_bc / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_af / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_ac / "f_%04d.jpg"),
            "-filter_complex", fc,
            "-c:v", "libx264", "-preset", "fast", "-crf", "20", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ], check=True)
        segments.append(seg_mp4)
        print(f"RENDERED COMPARE [{idx}/{total}] {name} ({len(raw_frames)}f) -> {seg_mp4.name}", flush=True)

    concat_txt = WORK_DIR / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        "ffmpeg", "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(OUT_MP4),
    ], check=True)
    mb = OUT_MP4.stat().st_size / (1024 * 1024)
    print(f"COMPARE REEL READY: {OUT_MP4} ({mb:.2f} MB)", flush=True)
    shutil.rmtree(WORK_DIR, ignore_errors=True)


if __name__ == "__main__":
    main()
