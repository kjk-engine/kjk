"""
Renders a crisp, studio-lit 960x540 30fps MP4 showcase reel of all 62 cleaned male portrait
animations using Blender 4.5 Workbench (GPU) + ffmpeg H.264 with burned-in titles.
"""

import json
import math
import shutil
import subprocess
from pathlib import Path

import bpy
import mathutils

CLEAN_ROOT = Path(r"C:\RGBMoCap\exports\male_portrait\clean")
IN_PLACE_DIR = CLEAN_ROOT / "in_place"
ROOT_MOTION_DIR = CLEAN_ROOT / "root_motion"
FRAMES_DIR = CLEAN_ROOT / "_reel_frames"
OUT_MP4 = CLEAN_ROOT / "male_portrait_reel.mp4"
FFMPEG = r"C:\RGBMoCap\runtime_character\ffmpeg.exe"
if not Path(FFMPEG).exists():
    FFMPEG = "ffmpeg"

GROUPS = [
    ("Dialogue Loops", [
        "tlknorm", "listen", "tlkplead", "tlkforce", "tlksad",
        "talkinj", "listeninj", "pointloop", "kdtlkangry", "kdtlksad",
    ]),
    ("Gestures & Emotes", [
        "persuade", "nodyes", "nodno", "shrug", "rolleyes", "touchheart",
        "point", "pointdown", "uppoint", "scanning", "offhood", "onhood",
        "greeting", "bow", "salute", "taunt", "victory", "flirt",
        "horror", "choke", "paralyzed", "spasm", "cuthand", "lhandchop",
    ]),
    ("Interactions, Meditation & Seated", [
        "usecomp", "usecomplp", "unlockdr", "open", "getfromtbl", "inject",
        "weld", "meditatestand", "meditate",
        "animloop01", "animloop01_front", "animloop02", "animloop03",
    ]),
    ("Force & Launcher", [
        "forcecrush", "forcerage", "b11a3",
    ]),
    ("Weapon Ready Stances & Draws", [
        "g1r1", "g1w1", "g2r1", "g2w1", "g4r1", "g4w1",
        "g5r1", "g5w1", "g5w1_cross", "g6r1", "g6w1", "g8r1",
    ]),
]

LOW_CAM = {"kdtlkangry", "kdtlksad", "meditate", "animloop01", "animloop01_front", "animloop02", "animloop03"}

COL_TORSO = (0.84, 0.86, 0.90, 1.0)
COL_HEAD  = (0.94, 0.95, 0.97, 1.0)
COL_LEFT  = (0.30, 0.66, 0.96, 1.0)
COL_RIGHT = (0.95, 0.48, 0.34, 1.0)
COL_JOINT = (0.22, 0.24, 0.28, 1.0)


def shade_smooth(obj):
    for p in obj.data.polygons:
        p.use_smooth = True


def build_mannequin(arm):
    arm.hide_viewport = True
    arm.hide_render = True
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
        ("LeftHand",    0.038, COL_LEFT),  ("RightHand",   0.038, COL_RIGHT),
    ]
    for bname, rad, color in limbs:
        b = arm.data.bones.get(bname)
        if not b or b.length < 1e-4:
            continue
        if bname == "Head":
            bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=10, radius=rad, location=(0, 0, 0))
            obj = bpy.context.active_object
            for v in obj.data.vertices:
                v.co.y += b.length * 0.45
        else:
            bpy.ops.mesh.primitive_cylinder_add(vertices=14, radius=rad, depth=max(b.length * 0.94, 0.035), location=(0, 0, 0))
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

    for bname in ("LeftArm", "RightArm", "LeftForeArm", "RightForeArm", "LeftLeg", "RightLeg", "LeftFoot", "RightFoot"):
        b = arm.data.bones.get(bname)
        if not b:
            continue
        r = 0.048 if "Leg" in bname else 0.042
        bpy.ops.mesh.primitive_uv_sphere_add(segments=10, ring_count=8, radius=r, location=(0, 0, 0))
        j = bpy.context.active_object
        shade_smooth(j)
        j.color = COL_JOINT
        j.parent = arm
        j.parent_type = "BONE"
        j.parent_bone = bname
        j.matrix_parent_inverse = mathutils.Matrix.Translation((0.0, -b.length, 0.0))


def build_studio_floor(scene):
    tile_size = 0.5
    half = 6
    for is_light, col_rgba, name in ((False, (0.16, 0.17, 0.20, 1.0), "FloorDark"), (True, (0.21, 0.23, 0.27, 1.0), "FloorLight")):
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


def setup_workbench(scene, cam_loc, cam_target):
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.render.resolution_x = 960
    scene.render.resolution_y = 540
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "JPEG"
    scene.render.image_settings.quality = 86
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
    cam.data.lens = 36.0
    direction = mathutils.Vector(cam_target) - mathutils.Vector(cam_loc)
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam


def main():
    if FRAMES_DIR.exists():
        shutil.rmtree(FRAMES_DIR)
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)

    # Flatten ordered clip list + catch any unexpected extra clips
    ordered = []
    seen = set()
    for grp, names in GROUPS:
        for n in names:
            if (ROOT_MOTION_DIR / f"{n}.fbx").exists():
                ordered.append((n, grp))
                seen.add(n)
    for p in sorted(ROOT_MOTION_DIR.glob("*.fbx")):
        if p.stem not in seen:
            ordered.append((p.stem, "Other"))

    total = len(ordered)
    segments = []

    for idx, (name, grp) in enumerate(ordered, 1):
        ip_p = IN_PLACE_DIR / f"{name}.fbx"
        rm_p = ROOT_MOTION_DIR / f"{name}.fbx"
        is_loop = ip_p.exists()
        src = ip_p if is_loop else rm_p

        bpy.ops.wm.read_factory_settings(use_empty=True)
        scene = bpy.context.scene
        bpy.ops.import_scene.fbx(filepath=str(src))
        arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
        act = arm.animation_data.action
        f0, f1 = int(act.frame_range[0]), int(act.frame_range[1])
        clip_frames = f1 - f0 + 1

        build_mannequin(arm)
        build_studio_floor(scene)

        if name in LOW_CAM:
            setup_workbench(scene, (1.65, -3.10, 1.15), (0.0, 0.0, 0.65))
        else:
            setup_workbench(scene, (1.70, -3.65, 1.48), (0.0, 0.0, 0.96))

        clip_dir = FRAMES_DIR / f"{idx:02d}_{name}"
        clip_dir.mkdir(parents=True, exist_ok=True)

        # Cap long loops at 75 frames (2.5s) and long one-shots at 120 frames (4.0s) so 62-clip reel stays ~2.3 min
        cap = 75 if is_loop else 120
        n_show = min(clip_frames, cap)
        for k, fr in enumerate(range(f0, f0 + n_show)):
            scene.frame_set(fr)
            bpy.context.view_layer.update()
            scene.render.filepath = str(clip_dir / f"f_{k:04d}.jpg")
            bpy.ops.render.render(write_still=True)

        seg_mp4 = FRAMES_DIR / f"seg_{idx:02d}_{name}.mp4"
        kind = "Loop (In-Place)" if is_loop else "One-Shot"
        t_esc = f"[{idx:02d}/{total}]  {name}".replace(":", "\\:")
        s_esc = f"{grp}  |  {kind}  |  {clip_frames}f ({clip_frames/30:.2f}s)".replace(":", "\\:")
        font_b = "C\\:/Windows/Fonts/segoeuib.ttf"
        font_r = "C\\:/Windows/Fonts/segoeui.ttf"
        vf = (
            f"drawbox=x=0:y=0:w=iw:h=58:color=black@0.62:t=fill,"
            f"drawtext=fontfile='{font_b}':text='{t_esc}':x=18:y=10:fontsize=22:fontcolor=white,"
            f"drawtext=fontfile='{font_r}':text='{s_esc}':x=18:y=36:fontsize=14:fontcolor=0x94a3b8,"
            f"drawtext=fontfile='{font_r}':text='L=Blue  R=Coral':x=w-135:y=20:fontsize=14:fontcolor=0xcbd5e1"
        )
        subprocess.run([
            FFMPEG, "-y", "-loglevel", "error",
            "-framerate", "30", "-i", str(clip_dir / "f_%04d.jpg"),
            "-vf", vf,
            "-c:v", "libx264", "-preset", "fast", "-crf", "21", "-pix_fmt", "yuv420p",
            str(seg_mp4),
        ], check=True)
        segments.append(seg_mp4)
        print(f"RENDERED [{idx:02d}/{total}] {name} ({n_show}/{clip_frames}f)")

    concat_txt = FRAMES_DIR / "concat.txt"
    concat_txt.write_text("\n".join(f"file '{p.as_posix()}'" for p in segments), encoding="utf-8")
    subprocess.run([
        FFMPEG, "-y", "-loglevel", "error",
        "-f", "concat", "-safe", "0", "-i", str(concat_txt),
        "-c", "copy", "-movflags", "+faststart",
        str(OUT_MP4),
    ], check=True)
    shutil.rmtree(FRAMES_DIR, ignore_errors=True)
    print(f"DONE PORTRAIT REEL: {OUT_MP4} ({OUT_MP4.stat().st_size/(1024*1024):.2f} MB, {len(segments)} clips)")


if __name__ == "__main__":
    main()
