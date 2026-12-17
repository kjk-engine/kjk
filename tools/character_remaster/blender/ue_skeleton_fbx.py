"""Builds the test FBX for the Unreal check of the kjk-UE skeleton (step B1).

The file holds the kjk-UE skeleton on the reference body, a stick figure
skinned to it, and a probe animation. The bones, positions and rest frames
come from the JSON that `ue_reference_body.py --json` writes, so the file
follows the bone sheet docs/SKELETON-KJK-UE.md exactly.

Spaces. The JSON gives positions and frames in Unreal space. Unreal imports
an FBX file whose axis system is Blender's own (Z up, right-handed) without
turning it, and then negates Y to reach its left-handed space. So a point p
in Unreal space is written as M p, where M = diag(1, -1, 1), and a frame F
is written as M F M. The scene's unit is the centimetre, so the file's
numbers are Unreal's numbers.

Bones. Blender's bones always run along their own Y axis. The exporter's
option primary_bone_axis='X' turns each bone by a fixed correction C, so the
file's bone frame is B C, where B is the Blender bone's frame. Each Blender
bone is therefore built as B = (M F M) C^-1.

The probe animation turns groups of bones by 30 degrees about their local X,
Y and Z axes in Unreal space, one axis at a time. Played on the mannequin and
on the test skeleton side by side, a bone whose axes differ moves
differently.

Usage (through run_blender.py):
    python run_blender.py blender/ue_skeleton_fbx.py --log build.log -- \
        --json ue_ref.json --out kjk-ue-test.fbx [--check]
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import bpy
from bpy_extras.io_utils import axis_conversion
from mathutils import Matrix, Quaternion, Vector

MIRROR = Matrix(((1, 0, 0), (0, -1, 0), (0, 0, 1)))
PRIMARY, SECONDARY = "X", "Y"
CORRECTION = axis_conversion(from_forward=SECONDARY, from_up=PRIMARY, to_forward="X", to_up="Y")
PROBE_DEGREES = 30.0
SEGMENT_FRAMES = 30
MANNEQUIN_KINDS = ("spine and head", "arm", "finger", "leg", "twist")


def turn_degrees(a: Quaternion, b: Quaternion) -> float:
    """The angle between two rotations, whichever sign their quaternions have."""
    angle = math.degrees(a.rotation_difference(b).angle)
    return min(angle, 360.0 - angle)


def frame_matrix(axes) -> Matrix:
    """A 3x3 matrix whose columns are the given X, Y and Z axes."""
    x, y, z = (Vector(a) for a in axes)
    return Matrix((x, y, z)).transposed()


def to_file_space(position, axes):
    """A position and a frame from Unreal space to the file's space."""
    return MIRROR @ Vector(position), MIRROR @ frame_matrix(axes) @ MIRROR


def blender_bone_matrix(position, axes) -> Matrix:
    point, frame = to_file_space(position, axes)
    matrix = (frame @ CORRECTION.inverted()).to_4x4()
    matrix.translation = point
    return matrix


def load(path: str) -> list[dict]:
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    bones = data["bones"]
    by_name = {b["name"]: b for b in bones}
    # kjk's own bones have no position on the reference body. In the test
    # file they sit at their parent's joint.
    for bone in bones:
        if bone["unreal_cm"] is None:
            parent = by_name[bone["parent"]]
            while parent["unreal_cm"] is None:
                parent = by_name[parent["parent"]]
            bone["unreal_cm"] = parent["unreal_cm"]
    return bones


def segment_length(bone: dict, by_name: dict) -> float:
    if bone["name"] == "head":
        return 18.0
    child = bone["main_child"]
    if child:
        return (Vector(by_name[child]["unreal_cm"]) - Vector(bone["unreal_cm"])).length
    if bone["kind"] in MANNEQUIN_KINDS and bone["parent"] in by_name:
        return max(2.0, 0.6 * segment_length(by_name[bone["parent"]], by_name))
    return 4.0


def build_armature(bones: list[dict]):
    by_name = {b["name"]: b for b in bones}
    data = bpy.data.armatures.new("Armature")
    armature = bpy.data.objects.new("Armature", data)
    bpy.context.scene.collection.objects.link(armature)
    bpy.context.view_layer.objects.active = armature
    bpy.ops.object.mode_set(mode="EDIT")
    for bone in bones:
        edit = data.edit_bones.new(bone["name"])
        edit.head = (0, 0, 0)
        edit.tail = (0, max(1.0, min(segment_length(bone, by_name), 20.0)), 0)
        edit.matrix = blender_bone_matrix(bone["unreal_cm"], bone["frame_unreal"])
        if bone["parent"]:
            edit.parent = data.edit_bones[bone["parent"]]
        edit.use_connect = False
        edit.use_deform = bone["kind"] in MANNEQUIN_KINDS
    bpy.ops.object.mode_set(mode="OBJECT")
    worst = 0.0
    for bone in bones:
        wanted = blender_bone_matrix(bone["unreal_cm"], bone["frame_unreal"]).to_quaternion()
        made = data.bones[bone["name"]].matrix_local.to_quaternion()
        worst = max(worst, turn_degrees(wanted, made))
    return armature, worst


def add_box(verts, faces, groups, center, axes, size, group):
    """Adds a box with the given half sizes along the given axes."""
    start = len(verts)
    for sx in (-1, 1):
        for sy in (-1, 1):
            for sz in (-1, 1):
                verts.append(center + axes[0] * (sx * size[0]) + axes[1] * (sy * size[1]) + axes[2] * (sz * size[2]))
    quads = ((0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3))
    faces.extend(tuple(start + i for i in quad) for quad in quads)
    groups.extend([group] * 8)


def build_mesh(bones: list[dict], armature):
    """A stick figure. Each bone gets a stick toward its child and a small
    marker cube on the side of its local +Y axis, both skinned to the bone."""
    by_name = {b["name"]: b for b in bones}
    verts, faces, groups = [], [], []
    for bone in bones:
        if bone["kind"] not in MANNEQUIN_KINDS or bone["parent"] is None:
            continue
        point, frame = to_file_space(bone["unreal_cm"], bone["frame_unreal"])
        unreal_y = MIRROR @ Vector(bone["frame_unreal"][1])
        length = segment_length(bone, by_name)
        width = max(0.35, 0.08 * min(length, 30.0))
        if bone["kind"] != "twist":
            child = bone["main_child"]
            if child:
                along = (MIRROR @ Vector(by_name[child]["unreal_cm"])) - point
            else:
                parent = by_name[bone["parent"]]
                along = (point - (MIRROR @ Vector(parent["unreal_cm"]))).normalized() * length
            direction = along.normalized()
            side = unreal_y - direction * unreal_y.dot(direction)
            side = side.normalized() if side.length > 1e-6 else direction.orthogonal().normalized()
            third = direction.cross(side)
            add_box(verts, faces, groups, point + along * 0.5, (direction, side, third),
                    (along.length * 0.45, width, width), bone["name"])
            marker_at = point + along * 0.3 + side * (width * 2.5)
        else:
            parent = by_name[bone["parent"]]
            direction = (MIRROR @ Vector(by_name[parent["main_child"]]["unreal_cm"])
                         - MIRROR @ Vector(parent["unreal_cm"])).normalized()
            side = (unreal_y - direction * unreal_y.dot(direction)).normalized()
            third = direction.cross(side)
            width = max(0.35, 0.08 * min(segment_length(parent, by_name), 30.0))
            marker_at = point + side * (width * 3.5)
        add_box(verts, faces, groups, marker_at, (direction, side, direction.cross(side)),
                (width * 0.7, width * 0.7, width * 0.7), bone["name"])
    mesh = bpy.data.meshes.new("kjk_ue_test")
    mesh.from_pydata([tuple(v) for v in verts], [], faces)
    mesh.update()
    body = bpy.data.objects.new("kjk_ue_test", mesh)
    bpy.context.scene.collection.objects.link(body)
    for index, name in enumerate(groups):
        group = body.vertex_groups.get(name) or body.vertex_groups.new(name=name)
        group.add([index], 1.0, "REPLACE")
    body.parent = armature
    modifier = body.modifiers.new("Armature", "ARMATURE")
    modifier.object = armature
    return body


def probe_rotation(axis_index: int, degrees: float) -> Quaternion:
    """A turn about a local axis in Unreal space, as a Blender pose rotation.

    Unreal's local rotation R becomes M R M in the file, and the file's bone
    frame is B C, so the Blender pose rotation is C M R M C^-1.
    """
    axis = Vector((0, 0, 0))
    axis[axis_index] = 1.0
    unreal = Matrix.Rotation(math.radians(degrees), 3, axis)
    return (CORRECTION @ MIRROR @ unreal @ MIRROR @ CORRECTION.inverted()).to_quaternion()


def probe_groups(bones: list[dict]) -> list[tuple[str, list[str]]]:
    names = [b["name"] for b in bones if b["kind"] in MANNEQUIN_KINDS]

    def pick(test):
        return [n for n in names if test(n)]

    spine = pick(lambda n: n in ("pelvis", "head") or n.startswith(("spine_", "neck_")))
    arm = lambda s: pick(lambda n: n.endswith(f"_{s}") and n.startswith(("clavicle", "upperarm", "lowerarm")))
    hand = lambda s: pick(lambda n: n.endswith(f"_{s}") and n.startswith(("hand", "index", "middle", "ring", "pinky", "thumb")))
    leg = lambda s: pick(lambda n: n.endswith(f"_{s}") and n.startswith(("thigh", "calf", "foot", "ball")))
    return [
        ("every body bone", [n for n in names if n != "root"]),
        ("pelvis, spine, neck and head", spine),
        ("left arm", arm("l")),
        ("right arm", arm("r")),
        ("left hand", hand("l")),
        ("right hand", hand("r")),
        ("left leg", leg("l")),
        ("right leg", leg("r")),
    ]


def build_probe(bones: list[dict], armature) -> list[dict]:
    scene = bpy.context.scene
    scene.render.fps = 30
    armature.animation_data_create()
    action = bpy.data.actions.new("kjk_ue_probe")
    armature.animation_data.action = action
    for pose_bone in armature.pose.bones:
        pose_bone.rotation_mode = "QUATERNION"
    timeline = []
    frame = 1
    for label, names in probe_groups(bones):
        for axis_index, axis in enumerate("XYZ"):
            turn = probe_rotation(axis_index, PROBE_DEGREES)
            for name in names:
                pose_bone = armature.pose.bones[name]
                for at, rotation in ((frame, Quaternion()), (frame + 10, turn), (frame + 20, turn),
                                     (frame + SEGMENT_FRAMES, Quaternion())):
                    pose_bone.rotation_quaternion = rotation
                    pose_bone.keyframe_insert("rotation_quaternion", frame=at)
            seconds = (frame - 1) / scene.render.fps
            timeline.append({"from_frame": frame, "seconds": round(seconds, 1), "bones": label, "axis": axis})
            frame += SEGMENT_FRAMES
    scene.frame_start = 1
    scene.frame_end = frame
    for pose_bone in armature.pose.bones:
        pose_bone.rotation_quaternion = Quaternion()
    return timeline


def export(path: Path) -> None:
    bpy.ops.export_scene.fbx(
        filepath=str(path),
        use_selection=False,
        object_types={"ARMATURE", "MESH"},
        apply_unit_scale=True,
        apply_scale_options="FBX_SCALE_NONE",
        global_scale=1.0,
        axis_forward="Y",
        axis_up="Z",
        primary_bone_axis=PRIMARY,
        secondary_bone_axis=SECONDARY,
        add_leaf_bones=False,
        use_armature_deform_only=False,
        armature_nodetype="NULL",
        mesh_smooth_type="FACE",
        use_mesh_modifiers=False,
        bake_anim=True,
        bake_anim_use_all_bones=True,
        bake_anim_use_nla_strips=False,
        bake_anim_use_all_actions=False,
        bake_anim_force_startend_keying=True,
        bake_anim_step=1.0,
        bake_anim_simplify_factor=0.0,
    )


def check(path: Path, bones: list[dict], timeline: list[dict]) -> dict:
    """Imports the file into an empty scene with no bone correction, so the
    imported bones carry the file's own frames, and compares them with the
    sheet."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.unit_settings.scale_length = 0.01
    bpy.ops.import_scene.fbx(
        filepath=str(path),
        automatic_bone_orientation=False,
        primary_bone_axis="Y",
        secondary_bone_axis="X",
        use_manual_orientation=False,
        global_scale=1.0,
        ignore_leaf_bones=False,
        use_anim=True,
    )
    armature = next(o for o in bpy.data.objects if o.type == "ARMATURE")
    to_world = armature.matrix_world
    worst_angle, worst_offset, wrong_parents, missing = 0.0, 0.0, [], []
    for bone in bones:
        found = armature.data.bones.get(bone["name"])
        if found is None:
            missing.append(bone["name"])
            continue
        if (found.parent.name if found.parent else None) != bone["parent"]:
            wrong_parents.append(bone["name"])
        world = to_world @ found.matrix_local
        point, frame = to_file_space(bone["unreal_cm"], bone["frame_unreal"])
        worst_angle = max(worst_angle, turn_degrees(frame.to_quaternion(), world.to_quaternion()))
        worst_offset = max(worst_offset, (world.translation - point).length)
    # One probe key: the left upper arm in the middle of its full turn about
    # its local X. The middle of the hold is safe from the importer's frame
    # offset.
    sample = next(t for t in timeline if t["bones"] == "left arm" and t["axis"] == "X")
    bpy.context.scene.frame_set(sample["from_frame"] + 15)
    turned = armature.pose.bones["upperarm_l"].matrix_basis.to_quaternion()
    wanted = (MIRROR @ Matrix.Rotation(math.radians(PROBE_DEGREES), 3, "X") @ MIRROR).to_quaternion()
    probe_error = turn_degrees(wanted, turned)
    return {
        "bones_in_file": len(armature.data.bones),
        "missing": missing,
        "wrong_parents": wrong_parents,
        "worst_frame_error_degrees": round(worst_angle, 4),
        "worst_position_error_cm": round(worst_offset, 4),
        "probe_sample_error_degrees": round(probe_error, 4),
        "armature_object_matrix_is_identity": all(
            abs(to_world[r][c] - (1.0 if r == c else 0.0)) < 1e-5 for r in range(4) for c in range(4)
        ),
    }


def main() -> int:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    parser = argparse.ArgumentParser()
    parser.add_argument("--json", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args(argv)
    out = Path(args.out).resolve()
    out.parent.mkdir(parents=True, exist_ok=True)
    bones = load(str(Path(args.json).resolve()))

    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    # The exporter names the file's animation after the scene.
    scene.name = "kjk_ue_probe"
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 0.01
    armature, build_error = build_armature(bones)
    build_mesh(bones, armature)
    timeline = build_probe(bones, armature)
    export(out)
    report = {
        "file": str(out),
        "bones": len(bones),
        "worst_bone_build_error_degrees": round(build_error, 4),
        "probe_seconds": round((scene.frame_end - 1) / scene.render.fps, 1),
        "probe_timeline": timeline,
    }
    if args.check:
        report["check"] = check(out, bones, timeline)
    with open(out.with_suffix(".json"), "w", encoding="utf-8") as handle:
        json.dump(report, handle, indent=2)
    print(json.dumps({k: v for k, v in report.items() if k != "probe_timeline"}, indent=2))
    return 0


if __name__ == "__main__":
    main()
