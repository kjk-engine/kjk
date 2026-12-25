"""Makes a plain figure on the bones of Unreal's mannequin, as a `.glb`, to
look at the clips on the newer kind of skeleton:

    blender -b --factory-startup -P figure.py -- --bones SKELETON-KJK-UE.md --out figure.glb

The places of the joints come from the bone table of that document. The shape
is our own: round bodies about the bones, melted together."""

import argparse
import math
import re
import sys

import bpy
from mathutils import Vector

ROW = re.compile(r"^\| \d+ \| `(\w+)` \| (?:`(\w+)`|\(none\)) \| ([\w ]+) \|.*\((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\) \|$")
SKIN, SUIT, BOOTS, DARK = (0.62, 0.45, 0.35, 1), (0.23, 0.27, 0.33, 1), (0.08, 0.07, 0.07, 1), (0.02, 0.02, 0.025, 1)
FINGERS = ("thumb", "index", "middle", "ring", "pinky")

# From joint to joint: how thick the figure is at both ends (m).
LIMBS = [
    ("thigh_{}", "calf_{}", 0.082, 0.056), ("calf_{}", "foot_{}", 0.057, 0.04),
    ("clavicle_{}", "upperarm_{}", 0.055, 0.056), ("upperarm_{}", "lowerarm_{}", 0.05, 0.04),
    ("lowerarm_{}", "hand_{}", 0.041, 0.027),
]
MIDDLE = [("pelvis", "spine_02", 0.115, 0.108), ("spine_02", "spine_04", 0.105, 0.112),
          ("spine_04", "spine_05", 0.118, 0.12), ("spine_05", "neck_01", 0.1, 0.055), ("neck_01", "head", 0.052, 0.05)]


def bones(path):
    """The table's joints by name: the one above and the place, turned to
    look along Blender's -Y."""
    out = {}
    for line in open(path, encoding="utf-8"):
        row = ROW.match(line.strip())
        if row and not row[3].startswith(("IK", "other")):
            x, y, z = (float(row[i]) for i in (4, 5, 6))
            out[row[1]] = (row[2], Vector((-x, -y, z)))
    return out


def armature(joints):
    data = bpy.data.armatures.new("figure")
    rig = bpy.data.objects.new("figure", data)
    bpy.context.scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    below = {}
    for name, (above, _) in joints.items():
        below.setdefault(above, []).append(name)
    straight = {"pelvis": "spine_01", "hand_l": "middle_metacarpal_l", "hand_r": "middle_metacarpal_r"}
    for name, (above, at) in joints.items():
        bone = data.edit_bones.new(name)
        bone.head = at
        child = straight.get(name) or next((c for c in below.get(name, ()) if "twist" not in c), None)
        way = joints[child][1] - at if child else (at - joints[above][1] if above else Vector((0, 0, 0.1)))
        bone.tail = at + (way if way.length > 0.004 else Vector((0, 0, 0.02)))
        if above:
            bone.parent = data.edit_bones[above]
    bpy.ops.object.mode_set(mode="OBJECT")
    return rig


def round_body(a, b, ra, rb, flat=1.0, rings=10, around=20):
    """A tapered round body from `a` to `b`, `flat` times as thick ahead."""
    way = b - a
    side = way.cross(Vector((0, 1, 0)))
    side = (side if side.length > 1e-5 else Vector((1, 0, 0))).normalized()
    ahead = side.cross(way).normalized()
    along = way.normalized()
    points, faces = [], []
    stations = [(-ra * math.cos(t), ra * math.sin(t), 0) for t in (0.02, 0.4, 0.8, 1.2)]
    stations += [(way.length * i / rings, ra + (rb - ra) * i / rings, 1) for i in range(rings + 1)]
    stations += [(way.length + rb * math.cos(t), rb * math.sin(t), 2) for t in (1.2, 0.8, 0.4, 0.02)]
    for far, thick, _ in stations:
        for k in range(around):
            t = 2 * math.pi * k / around
            points.append(a + along * far + side * thick * math.cos(t) + ahead * thick * flat * math.sin(t))
    for i in range(len(stations) - 1):
        for k in range(around):
            m = (k + 1) % around
            faces.append((i * around + k, i * around + m, (i + 1) * around + m, (i + 1) * around + k))
    faces += [tuple(range(around))[::-1], tuple(range(len(points) - around, len(points)))]
    return points, faces


def ball(at, size):
    points, faces = round_body(Vector((0, 0, -0.01)), Vector((0, 0, 0.01)), 0.99, 0.99, rings=1, around=28)
    return [at + Vector((p.x * size[0], p.y * size[1], p.z * size[2])) for p in points], faces


def solid(name, parts, voxel=None):
    """One object of `parts`, melted together where `voxel` is given."""
    points, faces = [], []
    for p, f in parts:
        faces += [tuple(i + len(points) for i in face) for face in f]
        points += p
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points, [], faces)
    o = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.objects.active = o
    o.select_set(True)
    if voxel:
        for kind, key, value in (("REMESH", "voxel_size", voxel), ("SMOOTH", "iterations", 8)):
            step = o.modifiers.new(kind, kind)
            setattr(step, key, value)
            bpy.ops.object.modifier_apply(modifier=kind)
    for face in mesh.polygons:
        face.use_smooth = True
    o.select_set(False)
    return o


def paint(o, color):
    """`color` is one colour or, for each point, a function's."""
    names = {}
    for face in o.data.polygons:
        of = color(face.center) if callable(color) else color
        if of not in names:
            names[of] = len(o.data.materials)
            material = bpy.data.materials.new(f"m{len(bpy.data.materials)}")
            material.diffuse_color = of
            material.use_nodes = True
            material.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = of
            o.data.materials.append(material)
        face.material_index = names[of]


def weigh(o, rig, joints, only, smooth=3):
    """Each point follows the bones nearest to it: the nearest one, the one
    above it and those below."""
    chain = {n: joints[n][0] for n in only}
    ends = {n: (rig.data.bones[n].head_local, rig.data.bones[n].tail_local) for n in only}

    def far(point, name):
        a, b = ends[name]
        way = b - a
        t = max(0.0, min(1.0, (point - a).dot(way) / max(way.length_squared, 1e-9)))
        return (point - (a + way * t)).length

    groups = {n: o.vertex_groups.new(name=n) for n in only}
    for v in o.data.vertices:
        near = {n: far(v.co, n) for n in only}
        first = min(near, key=near.get)
        kin = {first, chain[first]} | {n for n in only if chain[n] == first}
        parts = sorted(((1 / (near[n] + 0.012) ** 5, n) for n in kin if n in near), reverse=True)[:4]
        whole = sum(p for p, _ in parts)
        for part, name in parts:
            if part / whole > 0.01:
                groups[name].add([v.index], part / whole, "REPLACE")
    bpy.context.view_layer.objects.active = o
    o.select_set(True)
    if len(only) > 1:
        bpy.ops.object.mode_set(mode="WEIGHT_PAINT")
        bpy.ops.object.vertex_group_smooth(group_select_mode="ALL", factor=0.5, repeat=smooth)
        bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
        bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)
        bpy.ops.object.mode_set(mode="OBJECT")
    o.select_set(False)
    o.modifiers.new("rig", "ARMATURE").object = rig
    o.parent = rig


def main(argv):
    ask = argparse.ArgumentParser()
    ask.add_argument("--bones", required=True)
    ask.add_argument("--out", required=True)
    args = ask.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    joints = {n: v for n, v in bones(args.bones).items() if not n.startswith(("f_", "eye", "kjk", "talk", "goggle", "look"))}
    at = {n: place for n, (_, place) in joints.items()}
    rig = armature(joints)
    main_bones = [n for n in joints if n != "root" and "twist" not in n and not n.startswith(FINGERS)]

    parts = [round_body(at[a], at[b], ra, rb, 0.8 if "spine" in a or a == "pelvis" else 1) for a, b, ra, rb in MIDDLE]
    parts += [ball(at["pelvis"] + Vector((0, 0.012, 0)), (0.158, 0.118, 0.105)),
              ball(at["spine_05"] + Vector((0, -0.012, -0.05)), (0.158, 0.112, 0.13))]
    for side in "lr":
        parts += [round_body(at[a.format(side)], at[b.format(side)], ra, rb) for a, b, ra, rb in LIMBS]
        foot, toe = at[f"foot_{side}"], at[f"ball_{side}"]
        heel = Vector((foot.x, foot.y + 0.035, 0.042))
        parts += [round_body(heel, Vector((toe.x, toe.y - 0.02, 0.036)), 0.042, 0.036, 1.0),
                  round_body(foot, Vector((toe.x, toe.y, 0.035)), 0.04, 0.034)]
    body = solid("body", parts, 0.009)
    paint(body, lambda p: BOOTS if p.z < 0.2 else (SKIN if p.z > at["neck_01"].z + 0.01 else SUIT))
    weigh(body, rig, joints, main_bones, 14)

    top = at["head"]
    skull = solid("head", [ball(top + Vector((0, -0.012, 0.078)), (0.078, 0.098, 0.107)),
                           ball(top + Vector((0, -0.045, 0.0)), (0.056, 0.058, 0.062)),
                           round_body(top + Vector((0, -0.1, 0.05)), top + Vector((0, -0.108, 0.03)), 0.008, 0.012)], 0.007)
    paint(skull, lambda p: DARK if 0.062 < p.z - top.z < 0.085 and p.y < top.y - 0.05 else SKIN)
    weigh(skull, rig, joints, ["head"])

    for side in "lr":
        hand = at[f"hand_{side}"]
        knuckles = [at[f"{f}_01_{side}"] for f in FINGERS[1:]]
        palm = [round_body(hand, k, 0.022, 0.0135) for k in knuckles]
        fingers = []
        for finger in FINGERS:
            chain = [at[f"{finger}_0{i}_{side}"] for i in (1, 2, 3)]
            chain.append(chain[2] + (chain[2] - chain[1]) * 0.9)
            thick = 0.0115 if finger == "thumb" else 0.0092
            fingers += [round_body(a, b, thick, thick * 0.93, around=12, rings=4) for a, b in zip(chain, chain[1:])]
        palm.append(round_body(hand, at[f"thumb_02_{side}"], 0.018, 0.013))
        hand_mesh = solid(f"hand_{side}", palm + fingers, 0.0036)
        paint(hand_mesh, SKIN)
        weigh(hand_mesh, rig, joints, [f"lowerarm_{side}", f"hand_{side}"] +
              [n for n in joints if n.startswith(FINGERS) and n.endswith("_" + side)])
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(filepath=args.out, export_format="GLB", export_animations=False)


main(sys.argv[sys.argv.index("--") + 1:])
