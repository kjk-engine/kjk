"""Films clips of an exported character (`life-clips export`), each on its own
figure with the seat or the wall it needs. Blender reads the file here as any
other program does:

    blender -b --factory-startup -P exported.py -- figure-with-clips.glb OUT CLIP,CLIP… --seconds 8"""

import argparse
import json
import math
import struct
import sys

import bpy
from mathutils import Matrix, Vector

FPS = 24
# How far behind the feet of a sitting figure the middle of its seat is (m).
SEAT_BACK = 0.6


def extras(path):
    """What the file says of each clip: its loop, its seat and its wall."""
    data = open(path, "rb").read()
    long = struct.unpack("<I", data[12:16])[0]
    return {a["name"]: a.get("extras", {}) for a in json.loads(data[20:20 + long])["animations"]}


def box(middle, size, color):
    bpy.ops.mesh.primitive_cube_add(size=1, location=middle)
    o = bpy.context.object
    o.scale = size
    material = bpy.data.materials.new("box")
    material.diffuse_color = (*color, 1)
    o.data.materials.append(material)


def figure(path, clip, place):
    """One figure that plays `clip` at `place`, and its action."""
    before = set(bpy.data.objects)
    actions = set(bpy.data.actions)
    bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.data.objects if o not in before]
    rig = next(o for o in new if o.type == "ARMATURE")
    added = [a for a in bpy.data.actions if a not in actions]
    own = next(a for a in added if a.name.split(".")[0] == clip)
    data = rig.animation_data
    for track in list(data.nla_tracks):
        data.nla_tracks.remove(track)
    data.action = None
    data.action = own
    if own.slots:
        data.action_slot = own.slots[0]
    for o in new:
        if o.type == "MESH" and o.parent is None or o.name.startswith("Icosphere"):
            bpy.data.objects.remove(o)
    rig.location = place
    return own


def main(argv):
    ask = argparse.ArgumentParser()
    ask.add_argument("file")
    ask.add_argument("out")
    ask.add_argument("clips")
    ask.add_argument("--seconds", type=float, default=8)
    ask.add_argument("--row", type=int, default=4)
    ask.add_argument("--size", default="1600x900")
    ask.add_argument("--from", dest="start", type=float, default=0)
    args = ask.parse_args(argv)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps = FPS
    facts = extras(args.file)
    names = args.clips.split(",")
    for i, name in enumerate(names):
        # The figures look along -Y here: left of them is +X.
        at = Vector(((i % args.row) * 1.7, (i // args.row) * 2.6, 0))
        own, of = figure(args.file, name, at), facts[name]
        if of["loops"]:
            for curve in (c for layer in own.layers for strip in layer.strips for bag in strip.channelbags for c in bag.fcurves):
                curve.modifiers.new("CYCLES")
        if of.get("seat"):
            box(at + Vector((0, SEAT_BACK, of["seat"] / 2)), (0.62, 0.46, of["seat"]), (0.4, 0.28, 0.16))
        if of.get("wall") is not None:
            top = of.get("top") or 2.2
            box(at + Vector((0, -of["wall"] + 0.06, top / 2)), (1.3, 0.12, top), (0.3, 0.32, 0.36))
        if of.get("side") is not None:
            box(at + Vector((-of["side"] - math.copysign(0.06, of["side"]), 0, 1.1)), (0.12, 1.0, 2.2), (0.3, 0.32, 0.36))
    wide = (min(len(names), args.row) - 1) * 1.7
    deep = ((len(names) - 1) // args.row) * 2.6
    box(Vector((wide / 2, deep / 2, -0.05)), (wide + 8, deep + 12, 0.1), (0.5, 0.52, 0.55))
    camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    scene.collection.objects.link(camera)
    scene.camera = camera
    camera.data.lens = 38
    look = Vector((wide / 2, deep / 2, 0.75))
    eye = look + Vector((wide * 0.12 + 0.6, -(wide * 0.95 + 3.4 + deep / 2), 1.0 + deep * 0.55))
    way = (eye - look).to_track_quat("Z", "Y")
    camera.matrix_world = Matrix.LocRotScale(eye, way, None)
    scene.render.engine = "BLENDER_WORKBENCH"
    shade = scene.display.shading
    shade.light, shade.color_type, shade.show_shadows, shade.show_cavity = "STUDIO", "MATERIAL", True, True
    scene.display.light_direction = (0.35, 0.45, 0.82)
    scene.render.resolution_x, scene.render.resolution_y = map(int, args.size.split("x"))
    scene.world = bpy.data.worlds.new("w")
    scene.frame_start = int(args.start * FPS)
    scene.frame_end = scene.frame_start + int(args.seconds * FPS) - 1
    scene.render.filepath = args.out + "/"
    scene.render.image_settings.file_format = "PNG"
    bpy.ops.render.render(animation=True)


main(sys.argv[sys.argv.index("--") + 1:])
