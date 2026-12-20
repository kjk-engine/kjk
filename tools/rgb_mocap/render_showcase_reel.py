"""
Renders a crisp, studio-lit 960x540 30fps MP4 showcase reel of all 25 cleaned male locomotion
animations using Blender 4.5 Workbench (GPU) + ffmpeg H.264 with burned-in clip titles & progress.

  - Color-coded mannequin: Left limbs = Sky Blue, Right limbs = Warm Coral, Torso/Head = Clean Ivory
  - Checkerboard studio floor with real-time Workbench ground shadows so foot plants are crystal clear
  - Locomotion loops play 2x back-to-back so you can immediately verify seamless looping
  - Idles play up to 3.0s (90 frames); turns & jumps play full root motion cleanly
"""

import json
import math
import os
import subprocess
from pathlib import Path

import bpy
import mathutils

CLEAN_ROOT = Path(r"C:\RGBMoCap\exports\male_locomotion\clean")
IN_PLACE_DIR = CLEAN_ROOT / "in_place"
ROOT_MOTION_DIR = CLEAN_ROOT / "root_motion"
FRAMES_DIR = CLEAN_ROOT / "_reel_frames"
OUT_MP4 = CLEAN_ROOT / "male_locomotion_reel.mp4"
FFMPEG = r"C:\RGBMoCap\runtime_character\ffmpeg.exe"
if not Path(FFMPEG).exists():
    FFMPEG = "ffmpeg"

ORDER = [
    # Core locomotion first (most exciting to check!)
    ("walk",             "in_place",    2, "Locomotion Loop · In-Place"),
    ("run",              "in_place",    2, "Locomotion Loop · In-Place"),
    ("walk_backward",    "in_place",    2, "Locomotion Loop · In-Place"),
    ("run_backward",     "in_place",    2, "Locomotion Loop · In-Place"),
    ("strafe_left",      "in_place",    2, "Locomotion Loop · In-Place"),
    ("strafe_left_run",  "in_place",    2, "Locomotion Loop · In-Place"),
    ("strafe_right",     "in_place",    2, "Locomotion Loop · In-Place"),
    ("strafe_right_run", "in_place",    2, "Locomotion Loop · In-Place"),
    ("walkinj",          "in_place",    2, "Injured Walk Loop · In-Place"),
    ("runinj",           "in_place",    2, "Injured Run Loop · In-Place"),
    ("walkstlh",         "in_place",    2, "Stealth Walk Loop · In-Place"),
    # Turns & Jumps (root motion!)
    ("hturnl_90",        "root_motion", 1, "Turn Left 90° · Root Motion"),
    ("hturnl_180",       "root_motion", 1, "Turn Left 180° · Root Motion"),
    ("hturnr_90",        "root_motion", 1, "Turn Right 90° · Root Motion"),
    ("hturnr_180",       "root_motion", 1, "Turn Right 180° · Root Motion"),
    ("vertical_jump",    "root_motion", 1, "Vertical Jump · Root Motion"),
    ("forward_jump",     "root_motion", 1, "Forward Jump · Root Motion"),
    # Idles (play 1 loop, capped at 90 frames = 3s so reel stays crisp)
    ("pause1",           "in_place",    1, "Idle Loop · In-Place"),
    ("pause2",           "in_place",    1, "Idle Loop · In-Place"),
    ("pause3",           "in_place",    1, "Idle Loop · In-Place"),
    ("pausebrd",         "in_place",    1, "Bored Idle Loop · In-Place"),
    ("pauseinj",         "in_place",    1, "Injured Idle Loop · In-Place"),
    ("pausepsn",         "in_place",    1, "Dazed/Poisoned Idle · In-Place"),
    ("pausestlh",        "in_place",    1, "Stealth Idle Loop · In-Place"),
    ("standstill",       "in_place",    1, "Stand Attention Loop · In-Place"),
]

COL_TORSO = (0.84, 0.86, 0.90, 1.0)
COL_HEAD  = (0.94, 0.95, 0.97, 1.0)
COL_LEFT  = (0.30, 0.66, 0.96, 1.0)
COL_RIGHT = (0.95, 0.48, 0.34, 1.0)
COL_JOINT = (0.22, 0.24, 0.28, 1.0)


def shade_smooth(obj):
    for p in obj.data.polygons:
        p.use_smooth = True


def build_mannequin(arm):
    """Attach smooth, color-coded limb capsules + joint spheres to armature bones."""
    arm.hide_viewport = True
    arm.hide_render = True
    col = bpy.context.scene.collection

    limbs = [
        ("Hips",        0.095, COL_TORSO),
        ("Spine",       0.088, COL_TORSO),
        ("Spine1",      0.098, COL_TORSO),
        ("Spine2",      0.110, COL_TORSO),
        ("Neck",        0.044, COL_TORSO),
        ("Head",        0.095, COL_HEAD),
        ("LeftUpLeg",   0.062, COL_LEFT),  ("RightUpLeg",  0.062, COL_RIGHT),
        ("LeftLeg",     0.047, COL_LEFT),  ("RightLeg",    0.047, COL_RIGHT),
        ("LeftFoot",    0.042, COL_LEFT),  ("RightFoot",   0.042, COL_RIGHT),
        ("LeftToeBase", 0.032, COL_LEFT),  ("RightToeBase",0.032, COL_RIGHT),
        ("LeftArm",     0.044, COL_LEFT),  ("RightArm",    0.044, COL_RIGHT),
        ("LeftForeArm", 0.035, COL_LEFT),  ("RightForeArm",0.035, COL_RIGHT),
        ("LeftHand",    0.036, COL_LEFT),  ("RightHand",   0.036, COL_RIGHT),
    ]
    for bname, rad, color in limbs:
        b = arm.data.bones.get(bname)
        if not b or b.length < 1e-4:
            continue
        if bname == "Head":
            bpy.ops.mesh.primitive_uv_sphere_add(segments=18, ring_count=12, radius=rad, location=(0, 0, 0))
            obj = bpy.context.active_object
            for v in obj.data.vertices:
                v.co.y += b.length * 0.45
            # Tiny nose indicator pointing forward (-Z in bone/world? Actually check local -Z/forward)
        else:
            bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=rad, depth=max(b.length * 0.94, 0.035), location=(0, 0, 0))
            obj = bpy.context.active_object
            rot = mathutils.Matrix.Rotation(math.pi / 2.0, 4, "X")
            for v in obj.data.vertices:
                v.co = rot @ v.co
                v.co.y += b.length * 0.5
        shade_smooth(obj)
        obj.color = color
        obj.parent = arm
        obj.parent_type = "BONE"
        obj.parent_bone = bname
        obj.matrix_parent_inverse = mathutils.Matrix.Translation((0.0, -b.length, 0.0))

    # Add joint spheres at shoulders, elbows, knees, ankles
    joints = ["LeftArm", "RightArm", "LeftForeArm", "RightForeArm", "LeftLeg", "RightLeg", "LeftFoot", "RightFoot"]
    for bname in joints:
        b = arm.data.bones.get(bname)
        if not b:
            continue
        r = 0.048 if "Leg" in bname else 0.042
        bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=r, location=(0, 0, 0))
        j = bpy.context.active_object
        shade_smooth(j)
        j.color = COL_JOINT
        j.parent = arm
        j.parent_type = "BONE"
        j.parent_bone = bname
        j.matrix_parent_inverse = mathutils.Matrix.Translation((0.0, -b.length, 0.0))


def build_studio_floor(scene):
    """Crisp checkerboard grid tiles on Z=0 so foot plants and travel distance pop immediately."""
    tile_size = 0.5
    half = 7  # 7m x 7m floor
    dark = (0.16, 0.17, 0.20, 1.0)
    light = (0.21, 0.23, 0.27, 1.0)
    # Build two merged mesh objects (dark tiles & light tiles) for fast rendering
    for is_light, col_rgba, name in ((False, dark, "FloorDark"), (True, light, "FloorLight")):
        mesh = bpy.data.meshes.new(name)
        verts, faces = [], []
        idx = 0
        for ix in range(-half, half):
            for iy in range(-half, half):
                if ((ix + iy) % 2 == 0) != is_light:
                    continue
                x0, x1 = ix * tile_size, (ix + 1) * tile_size
                y0, y1 = iy * tile_size, (iy + 1) * tile_size
                verts.extend([(x0, y0, 0.0), (x1, y0, 0.0), (x1, y1, 0.0), (x0, y1, 0.0)])
                faces.append((idx, idx + 1, idx + 2, idx + 3))
                idx += 4
        mesh.from_pydata(verts, [], faces)
        obj = bpy.data.objects.new(name, mesh)
        obj.color = col_rgba
        scene.collection.objects.link(obj)

    # Subtle forward arrow bar along -Y on the floor (shows canonical forward!)
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, -1.1, 0.002))
    bar = bpy.context.active_object
    bar.scale = (0.04, 1.2, 0.002)
    bar.color = (0.30, 0.78, 0.52, 1.0)


def setup_workbench(scene, cam_loc, cam_target):
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = 960
    scene.render.resolution_y = 540
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = 88
    scene.render.fps = 30

    if not scene.world:
        scene.world = bpy.data.worlds.new("StudioWorld")
    scene.world.use_nodes = False
    scene.world.color = (0.08, 0.09, 0.11)

    sh = scene.display.shading
    sh.light = "STUDIO"
    sh.color_type = "OBJECT"
    sh.show_shadows = True
    sh.shadow_intensity = 0.55
    sh.show_cavity = True
    sh.cavity_type = "SCREEN"

    bpy.ops.object.camera_add(location=cam_loc)
    cam = bpy.context.active_object
    cam.data.lens = 42.0
    direction = mathutils.Vector(cam_target) - mathutils.Vector(cam_loc)
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam
    return cam


def main():
    if FRAMES_DIR.exists():
        import shutil
        shutil.rmtree(FRAMES_DIR)
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)

    segments = []
    total_clips = len(ORDER)

    for idx, (name, folder, loops, subtitle) in enumerate(ORDER, 1):
        fbx_path = (IN_PLACE_DIR if folder == "in_place" else ROOT_MOTION_DIR) / f"{name}.fbx"
        if not fbx_path.exists():
            print(f"SKIP missing {fbx_path}")
            continue

        bpy.ops.wm.read_factory_settings(use_empty=True)
        scene = bpy.context.scene
        bpy.ops.import_scene.fbx(filepath=str(fbx_path))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        act = arm.animation_data.action
        f0, f1 = int(act.frame_range[0]), int(act.frame_range[1])
        clip_frames = f1 - f0 + 1

        build_mannequin(arm)
        build_studio_floor(scene)

        # Camera framing: crisp 3/4 view (wider for forward_jump so entire 2.4m leap stays inside)
        if name == "forward_jump":
            setup_workbench(scene, (3.2, -3.6, 1.75), (0.0, -1.1, 0.95))
        elif name == "vertical_jump":
            setup_workbench(scene, (2.4, -3.5, 1.65), (0.0, 0.0, 1.15))
        else:
            setup_workbench(scene, (2.15, -3.15, 1.50), (0.0, 0.0, 0.92))

        clip_dir = FRAMES_DIR / f"{idx:02d}_{name}"
        clip_dir.mkdir(parents=True, exist_ok=True)

        # For long idles (> 90f), show first 90f (3.0s) so the whole 25-clip reel stays ~55s
        max_show = 90 if name.startswith(("pause", "standstill")) else clip_frames
        render_frames = list(range(f0, f0 + min(clip_frames, max_show)))

        out_idx = 0
        # Render 1 pass of unique frames; duplicate via ffmpeg loop if loops == 2 (2x faster!)
        for fr in render_frames:
            scene.frame_set(fr)
            bpy.context.view_layer.update()
            scene.render.filepath = str(clip_dir / f"f_{out_idx:04d}.jpg")
            bpy.ops.render.render(write_still=True)
            out_idx += 1

        # Encode segment with clean HUD banner burned in via ffmpeg drawtext
        seg_mp4 = FRAMES_DIR / f"seg_{idx:02d}_{name}.mp4"
        safe_title = f"[{idx:02d}/{total_clips}]  {name}"
        safe_sub = f"{subtitle}  |  {clip_frames}f ({clip_frames/30:.2f}s)"
        # Escape colons for ffmpeg drawtext
        safe_title_esc = safe_title.replace(":", "\\:")
        safe_sub_esc = safe_sub.replace(":", "\\:")
        font_bold = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_reg  = "C\\:/Windows/Fonts/segoeui.ttf"
        vf = (
            f"drawbox=x=0:y=0:w=iw:h=58:color=black@0.62:t=fill,"
            f"drawtext=fontfile='{font_bold}':text='{safe_title_esc}':x=18:y=10:fontsize=22:fontcolor=white,"
            f"drawtext=fontfile='{font_reg}':text='{safe_sub_esc}':x=18:y=36:fontsize=14:fontcolor=0x94a3b8,"
            f"drawtext=fontfile='{font_reg}':text='L=Blue  R=Coral':x=w-135:y=20:fontsize=14:fontcolor=0xcbd5e1"
        )
        cmd = [FFMPEG, "-y", "-loglevel", "error"]
        if loops > 1:
            cmd += ["-stream_loop", str(loops - 1)]
        cmd += [
            "-framerate", "30",
            "-i", str(clip_dir / "f_%04d.jpg"),
            "-vf", vf,
            "-c:v", "libx264", "-preset", "fast", "-crf", "20", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ]
        subprocess.run(cmd, check=True)
        segments.append(seg_mp4)
        print(f"RENDERED [{idx:02d}/{total_clips}] {name} ({out_idx} unique frames x{loops}) -> {seg_mp4.name}")

    # Concatenate all 25 segments into one MP4 reel
    concat_txt = FRAMES_DIR / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        FFMPEG, "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(OUT_MP4),
    ], check=True)

    # Clean up temp frames
    import shutil
    shutil.rmtree(FRAMES_DIR, ignore_errors=True)
    size_mb = OUT_MP4.stat().st_size / (1024 * 1024)
    print(f"DONE REEL: {OUT_MP4} ({size_mb:.2f} MB, {len(segments)} clips)")


if __name__ == "__main__":
    main()
