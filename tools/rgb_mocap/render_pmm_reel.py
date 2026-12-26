"""
Renders a high-fidelity 1280x540 30fps split-screen studio showcase reel on passive_marker_man.fbx:
  - Left  (640x540): Full-body 3/4 studio view (checkerboard floor + ground shadows)
  - Right (640x540): Zoomed Head & Hands close-up (clearly shows head orientation, hat brim, eyes, & all 10 fingers!)

Uses Blender 4.5 Workbench Textured + Studio lighting + Cavity + Shadows (blazing fast on GPU, shows actual
mocap suit + reflective markers + face/eyes/hat textures cleanly!).
"""

import json
import math
import shutil
import subprocess
import sys
from pathlib import Path

import bpy
import mathutils

FFMPEG = r"C:\RGBMoCap\runtime_character\ffmpeg.exe"
if not Path(FFMPEG).exists():
    FFMPEG = "ffmpeg"


def get_facing_and_center(arm, f_ref):
    """Compute world-space actor center (pelvis XY, head Z) and facing vector from Hip+Shoulder L->R."""
    bpy.context.scene.frame_set(f_ref)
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
    # Lowest foot/toe Z
    lt = mw @ arm.pose.bones["mixamorig:LeftToeBase"].head
    rt = mw @ arm.pose.bones["mixamorig:RightToeBase"].head
    floor_z = min(lt.z, rt.z) - 0.018
    return hips, head, fwd, lr, floor_z


def build_studio_floor(scene, cx, cy, fz):
    tile_size = 0.5
    half = 7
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
        # Give simple Principled BSDF material so Workbench TEXTURE/MATERIAL mode shades floor cleanly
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
    scene.render.image_settings.quality = 90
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


def render_clips(clips, out_mp4: Path, work_dir: Path, qa_map: dict):
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True, exist_ok=True)

    segments = []
    total = len(clips)

    for idx, (name, fbx_path, grp, max_frames) in enumerate(clips, 1):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        scene = bpy.context.scene
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        arm.hide_viewport = True
        arm.hide_render = True
        act = arm.animation_data.action
        f0, f1 = int(act.frame_range[0]), int(act.frame_range[1])

        # Use our verified trimmed window from qa_report.json when available!
        qa = qa_map.get(name)
        if qa and "trimmed_range" in qa:
            t0, t1 = qa["trimmed_range"]
            t0 = max(f0, min(f1, t0))
            t1 = max(t0, min(f1, t1))
        else:
            t0, t1 = f0, f1

        full_len = t1 - t0 + 1
        n_show = min(full_len, max_frames)
        f_mid = t0 + n_show // 2

        hips, head, fwd, lr, fz = get_facing_and_center(arm, f_mid)
        build_studio_floor(scene, hips.x, hips.y, fz)
        setup_workbench(scene)

        # Right vector = actor's left-to-right (lr); put Full-Body cam at 26 deg 3/4 front-left
        ang_full = math.radians(26.0)
        dir_full = (fwd * math.cos(ang_full) - lr * math.sin(ang_full)).normalized()
        body_mid_z = fz + (head.z - fz) * 0.58
        cam_full_loc = mathutils.Vector((hips.x, hips.y, body_mid_z + 0.25)) + dir_full * 3.35
        cam_full_tgt = mathutils.Vector((hips.x, hips.y, body_mid_z + 0.06))
        cam_full = make_camera("CamFull", cam_full_loc, cam_full_tgt, lens=38.0)

        # Close-Up cam: slight 18 deg angle framing full head + eyes + shoulders + both hands cleanly below HUD
        ang_cu = math.radians(-18.0)
        dir_cu = (fwd * math.cos(ang_cu) - lr * math.sin(ang_cu)).normalized()
        cu_center_z = head.z - 0.12
        cam_cu_loc = mathutils.Vector((hips.x, hips.y, cu_center_z + 0.10)) + dir_cu * 1.92
        cam_cu_tgt = mathutils.Vector((hips.x, hips.y, cu_center_z + 0.02))
        cam_cu = make_camera("CamCloseUp", cam_cu_loc, cam_cu_tgt, lens=42.0)

        d_full = work_dir / f"{idx:02d}_{name}_full"
        d_cu   = work_dir / f"{idx:02d}_{name}_cu"
        d_full.mkdir(parents=True, exist_ok=True)
        d_cu.mkdir(parents=True, exist_ok=True)

        for k, fr in enumerate(range(t0, t0 + n_show)):
            scene.frame_set(fr)
            bpy.context.view_layer.update()
            scene.camera = cam_full
            scene.render.filepath = str(d_full / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

            scene.camera = cam_cu
            scene.render.filepath = str(d_cu / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

        seg_mp4 = work_dir / f"seg_{idx:02d}_{name}.mp4"
        is_loop = bool(qa and qa.get("loop"))
        kind = "Loop" if is_loop else "One-Shot"
        t_esc = f"[{idx:02d}/{total}]  {name}".replace(":", "\\:")
        s_esc = f"{grp}  |  {kind}  |  {full_len}f ({full_len/30:.2f}s)  |  passive_marker_man".replace(":", "\\:")
        font_b = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_r = "C\\:/Windows/Fonts/segoeui.ttf"

        fc = (
            f"[0:v][1:v]hstack=inputs=2,"
            f"drawbox=x=639:y=56:w=2:h=484:color=white@0.22:t=fill,"
            f"drawbox=x=0:y=0:w=1280:h=56:color=black@0.68:t=fill,"
            f"drawtext=fontfile='{font_b}':text='{t_esc}':x=18:y=9:fontsize=22:fontcolor=white,"
            f"drawtext=fontfile='{font_r}':text='{s_esc}':x=18:y=35:fontsize=13:fontcolor=0x94a3b8,"
            f"drawtext=fontfile='{font_r}':text='FULL BODY (3/4)':x=510:y=514:fontsize=12:fontcolor=0xcbd5e1@0.85,"
            f"drawtext=fontfile='{font_r}':text='HEAD & HANDS CLOSE-UP':x=1100:y=514:fontsize=12:fontcolor=0xcbd5e1@0.85"
        )
        subprocess.run([
            FFMPEG, "-y", "-loglevel", "error",
            "-framerate", "30", "-i", str(d_full / "f_%04d.jpg"),
            "-framerate", "30", "-i", str(d_cu / "f_%04d.jpg"),
            "-filter_complex", fc,
            "-c:v", "libx264", "-preset", "fast", "-crf", "19", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ], check=True)
        segments.append(seg_mp4)
        print(f"RENDERED [{idx:02d}/{total}] {name} ({n_show}/{full_len}f)")

    concat_txt = work_dir / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        FFMPEG, "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(out_mp4),
    ], check=True)
    shutil.rmtree(work_dir, ignore_errors=True)
    print(f"DONE PMM REEL: {out_mp4} ({out_mp4.stat().st_size/(1024*1024):.2f} MB, {len(segments)} clips)")


def main():
    argv = sys.argv
    args = argv[argv.index("--") + 1:] if "--" in argv else []
    mode = args[0] if args else "sample"

    qa_path = Path(r"C:\RGBMoCap\library\male\portrait\qa_report.json")
    qa_list = json.loads(qa_path.read_text(encoding="utf-8")) if qa_path.exists() else []
    qa_map = {r["clip"]: r for r in qa_list}

    if mode == "sample":
        base = Path(r"C:\RGBMoCap\exports\male_portrait\pmm_sample")
        clips = [
            ("tlknorm", base / "tlknorm.fbx", "Dialogue Loop", 105),
            ("nodyes",  base / "nodyes.fbx",  "Head Gesture",   60),
            ("g2w1",    base / "g2w1.fbx",    "Single Saber Draw", 100),
        ]
        render_clips(clips, base / "pmm_sample_reel.mp4", base / "_work", qa_map)


if __name__ == "__main__":
    main()
