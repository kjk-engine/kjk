"""
Builds one all-in-one Blender 4.5 showcase file (male_locomotion_viewer.blend) with TWO scenes:
  1. Gallery_5x5     — All 25 clips playing simultaneously on a 5x5 studio floor grid
                       with 3D text labels above each character (orbit + Spacebar to review all 25 at once!).
  2. Single_Switcher — One character at origin with all 44 cleaned actions (IP_* and RM_*)
                       preloaded in the Action Editor dropdown for instant 1-click flipping.
"""

import math
from pathlib import Path
import bpy
import mathutils

CLEAN_ROOT = Path(r"C:\RGBMoCap\exports\male_locomotion\clean")
IN_PLACE_DIR = CLEAN_ROOT / "in_place"
ROOT_MOTION_DIR = CLEAN_ROOT / "root_motion"
OUT_BLEND = CLEAN_ROOT / "male_locomotion_viewer.blend"

SKIP_VIS = ("_end", "Thumb", "Index", "Middle", "Ring", "Pinky")


def make_mat(name, rgba, rough=0.55):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    if bsdf:
        bsdf.inputs["Base Color"].default_value = rgba
        bsdf.inputs["Roughness"].default_value = rough
    return mat


def attach_mannequin_bones(arm, col, mat_body, mat_accent):
    """Build lightweight bone-parented limb capsules + head sphere so silhouettes read cleanly at 60fps."""
    # Use Blender's fast OCTAHEDRAL/STICK bone display + simple parented primitives on major body bones
    arm.data.display_type = "BBONE"
    arm.show_in_front = False

    bpy.context.view_layer.update()
    major = [
        ("Hips", 0.095, mat_accent),
        ("Spine", 0.085, mat_body),
        ("Spine1", 0.095, mat_body),
        ("Spine2", 0.105, mat_body),
        ("Neck", 0.045, mat_body),
        ("Head", 0.095, mat_accent),
        ("LeftUpLeg", 0.062, mat_body), ("RightUpLeg", 0.062, mat_body),
        ("LeftLeg", 0.048, mat_body),   ("RightLeg", 0.048, mat_body),
        ("LeftFoot", 0.042, mat_accent),("RightFoot", 0.042, mat_accent),
        ("LeftArm", 0.044, mat_body),   ("RightArm", 0.044, mat_body),
        ("LeftForeArm", 0.036, mat_body),("RightForeArm", 0.036, mat_body),
        ("LeftHand", 0.038, mat_accent),("RightHand", 0.038, mat_accent),
    ]
    for bname, rad, mat in major:
        b = arm.data.bones.get(bname)
        if not b or b.length < 1e-4:
            continue
        if bname == "Head":
            bpy.ops.mesh.primitive_uv_sphere_add(segments=12, ring_count=8, radius=rad, location=(0, 0, 0))
            obj = bpy.context.active_object
            obj.name = f"{arm.name}_{bname}_vis"
            # Place slightly along bone
            for v in obj.data.vertices:
                v.co.y += b.length * 0.45
        else:
            bpy.ops.mesh.primitive_cylinder_add(vertices=10, radius=rad, depth=max(b.length * 0.92, 0.04), location=(0, 0, 0))
            obj = bpy.context.active_object
            obj.name = f"{arm.name}_{bname}_vis"
            # Rotate cylinder Z -> bone local +Y, centered along bone
            rot = mathutils.Matrix.Rotation(math.pi / 2.0, 4, "X")
            for v in obj.data.vertices:
                v.co = rot @ v.co
                v.co.y += b.length * 0.5
        obj.data.materials.append(mat)
        # Move to collection & bone-parent cleanly (zero inverse offset needed since mesh is in bone-local coords!)
        for c in list(obj.users_collection):
            c.objects.unlink(obj)
        col.objects.link(obj)
        obj.parent = arm
        obj.parent_type = "BONE"
        obj.parent_bone = bname
        # Blender BONE parenting puts child origin at bone TAIL unless matrix_parent_inverse translates back -length along Y
        obj.matrix_parent_inverse = mathutils.Matrix.Translation((0.0, -b.length, 0.0))


def make_label(text, loc, col, mat):
    bpy.ops.object.text_add(location=loc, rotation=(math.pi / 2.0, 0.0, 0.0))
    txt = bpy.context.active_object
    txt.data.body = text
    txt.data.size = 0.22
    txt.data.align_x = "CENTER"
    txt.data.materials.append(mat)
    for c in list(txt.users_collection):
        c.objects.unlink(txt)
    col.objects.link(txt)
    return txt


def add_floor(col, size, center=(0, 0, 0)):
    bpy.ops.mesh.primitive_plane_add(size=size, location=center)
    fl = bpy.context.active_object
    fl.name = "Floor"
    fl.data.materials.append(make_mat("FloorMat", (0.14, 0.15, 0.17, 1.0), 0.85))
    for c in list(fl.users_collection):
        c.objects.unlink(fl)
    col.objects.link(fl)


def add_camera_and_light(scene, cam_loc, cam_target):
    col = scene.collection
    bpy.ops.object.light_add(type="SUN", location=(5, -5, 10))
    sun = bpy.context.active_object
    sun.data.energy = 3.0
    sun.rotation_euler = (math.radians(45), math.radians(15), math.radians(30))

    bpy.ops.object.camera_add(location=cam_loc)
    cam = bpy.context.active_object
    direction = mathutils.Vector(cam_target) - mathutils.Vector(cam_loc)
    cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    scene.camera = cam


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)

    # ---------- SCENE 1: Gallery_5x5 ----------
    s_grid = bpy.context.scene
    s_grid.name = "Gallery_5x5"
    s_grid.render.fps = 30
    s_grid.frame_start = 1
    s_grid.frame_end = 150

    mat_idle = make_mat("IdleMat", (0.36, 0.62, 0.85, 1.0))
    mat_loco = make_mat("LocoMat", (0.32, 0.78, 0.56, 1.0))
    mat_act  = make_mat("ActMat",  (0.90, 0.58, 0.28, 1.0))
    mat_acc  = make_mat("AccMat",  (0.90, 0.92, 0.95, 1.0))
    mat_txt  = make_mat("TxtMat",  (0.96, 0.96, 0.98, 1.0))

    clips = sorted(p.stem for p in ROOT_MOTION_DIR.glob("*.fbx"))
    spacing_x = 2.4
    spacing_y = 2.8
    cols = 5

    add_floor(s_grid.collection, size=22.0, center=(0.0, 0.0, 0.0))

    for idx, name in enumerate(clips):
        r = idx // cols
        c = idx % cols
        gx = (c - 2.0) * spacing_x
        gy = (r - 2.0) * spacing_y

        ip_path = IN_PLACE_DIR / f"{name}.fbx"
        rm_path = ROOT_MOTION_DIR / f"{name}.fbx"
        src = ip_path if ip_path.exists() else rm_path
        is_idle = name.startswith(("pause", "standstill"))
        is_loco = ip_path.exists() and not is_idle

        bpy.ops.import_scene.fbx(filepath=str(src))
        arm = [o for o in bpy.context.selected_objects if o.type == "ARMATURE"][0]
        arm.name = f"Rig_{name}"
        arm.location = (gx, gy, 0.0)

        # Make loops repeat seamlessly in the 150-frame gallery timeline via NLA repeat!
        act = arm.animation_data.action
        act.name = f"GAL_{name}"
        f0, f1 = act.frame_range
        clip_len = max(1.0, f1 - f0)
        if ip_path.exists():
            track = arm.animation_data.nla_tracks.new()
            track.name = name
            strip = track.strips.new(name, int(1), act)
            strip.action_frame_start = f0
            strip.action_frame_end = f1
            strip.repeat = max(1.0, math.ceil(150.0 / clip_len))
            arm.animation_data.action = None

        mat = mat_idle if is_idle else (mat_loco if is_loco else mat_act)
        attach_mannequin_bones(arm, s_grid.collection, mat, mat_acc)
        tag = f"{name} (IP)" if ip_path.exists() else f"{name} (RM)"
        make_label(tag, (gx, gy, 2.08), s_grid.collection, mat_txt)

    add_camera_and_light(s_grid, (0.0, -13.5, 6.2), (0.0, 0.0, 0.9))

    # ---------- SCENE 2: Single_Switcher ----------
    s_one = bpy.data.scenes.new("Single_Switcher")
    bpy.context.window.scene = s_one
    s_one.render.fps = 30
    add_floor(s_one.collection, size=10.0, center=(0.0, 0.0, 0.0))

    # Import walk as the base switcher rig
    base_fbx = IN_PLACE_DIR / "walk.fbx"
    bpy.ops.import_scene.fbx(filepath=str(base_fbx))
    hero = [o for o in bpy.context.selected_objects if o.type == "ARMATURE"][0]
    hero.name = "Hero_Rig"
    hero_act = hero.animation_data.action
    hero_act.name = "IP_walk"
    hero_act.use_fake_user = True
    attach_mannequin_bones(hero, s_one.collection, mat_loco, mat_acc)

    # Load every other IP_* and RM_* action into this .blend with use_fake_user = True!
    loaded = 1
    for prefix, folder in (("IP", IN_PLACE_DIR), ("RM", ROOT_MOTION_DIR)):
        for fbx in sorted(folder.glob("*.fbx")):
            aname = f"{prefix}_{fbx.stem}"
            if aname == "IP_walk":
                continue
            bpy.ops.import_scene.fbx(filepath=str(fbx))
            tmp = [o for o in bpy.context.selected_objects if o.type == "ARMATURE"][0]
            if tmp.animation_data and tmp.animation_data.action:
                a = tmp.animation_data.action
                a.name = aname
                a.use_fake_user = True
                loaded += 1
            # Remove temporary armature object + data cleanly
            arm_data = tmp.data
            bpy.data.objects.remove(tmp, do_unlink=True)
            bpy.data.armatures.remove(arm_data)

    f0, f1 = hero_act.frame_range
    s_one.frame_start = int(f0)
    s_one.frame_end = int(f1)
    add_camera_and_light(s_one, (0.0, -4.2, 1.5), (0.0, 0.0, 0.95))

    # Start on Gallery_5x5 so opening the file immediately shows all 25 animations live!
    bpy.context.window.scene = s_grid
    bpy.ops.wm.save_as_mainfile(filepath=str(OUT_BLEND))
    print(f"SAVED {OUT_BLEND} | Gallery={len(clips)} rigs | Single_Switcher={loaded} actions")


if __name__ == "__main__":
    main()
