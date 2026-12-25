"""The Blender scene the clips are made in: the CC0 mannequin, the things a
clip touches, a camera, and the pictures of a sheet. Runs in Blender only."""
import math
import os

import bpy
import numpy as np
from mathutils import Matrix, Quaternion, Vector

import rig
from rig import SIDES, about, mul, sign

HALF = np.array([0.0, 0.0, 1.0, 0.0])
BONES = {"DEF-hips": "hips", "DEF-spine.001": "spine1", "DEF-spine.002": "spine2",
         "DEF-spine.003": "chest", "DEF-neck": "neck", "DEF-head": "head"}
for _s in SIDES:
    BONES.update({f"DEF-shoulder.{_s}": "clav" + _s, f"DEF-upper_arm.{_s}": "arm" + _s,
                  f"DEF-forearm.{_s}": "elbow" + _s, f"DEF-hand.{_s}": "hand" + _s,
                  f"DEF-thigh.{_s}": "thigh" + _s, f"DEF-shin.{_s}": "knee" + _s,
                  f"DEF-foot.{_s}": "foot" + _s})
FINGERS = {"f_index": 1.0, "f_middle": 1.05, "f_ring": 1.1, "f_pinky": 1.15}


def turned(place):
    """From the character's axes to Blender's, where it faces -y."""
    return Vector((-place[0], -place[1], place[2]))


def quaternion(turn):
    x, y, z, w = mul(mul(HALF, turn), HALF * [-1, -1, -1, 1])
    return Quaternion((w, x, y, z))


# The things a hand holds: the middle of each (along the fingers, out of the
# palm, toward the thumb) and its size along the same three, in metres.
HELD = {
    "wrench": ((0.075, 0.035, 0.06), (0.03, 0.015, 0.24), (0.55, 0.57, 0.6, 1)),
    "cup": ((0.08, 0.05, 0.025), (0.079, 0.079, 0.15), (0.8, 0.76, 0.6, 1)),
    "bowl": ((0.107, 0.099, -0.0145), (0.15, 0.15, 0.075), (0.7, 0.35, 0.25, 1)),
    "cards": ((0.1, 0.045, 0.05), (0.07, 0.01, 0.1), (0.85, 0.8, 0.6, 1)),
    "broom": ((0.075, 0.035, -0.1), (0.03, 0.03, 1.5), (0.5, 0.36, 0.2, 1)),
    "crate": ((0.03, 0.22, 0.0), (0.36, 0.42, 0.32), (0.45, 0.32, 0.2, 1)),
    "datapad": ((0.09, 0.03, 0.03), (0.12, 0.015, 0.17), (0.3, 0.34, 0.4, 1)),
    "credits": ((0.1, 0.03, 0.03), (0.05, 0.01, 0.03), (0.9, 0.75, 0.3, 1)),
    "spoon": ((0.075, 0.035, -0.11), (0.025, 0.014, 0.3), (0.62, 0.6, 0.55, 1)),
    "part": ((0.09, 0.045, 0.0), (0.08, 0.08, 0.08), (0.75, 0.55, 0.25, 1)),
    "rag": ((0.1, 0.035, 0.0), (0.12, 0.02, 0.12), (0.7, 0.3, 0.2, 1)),
}


class Stage:
    def __init__(self, gltf, size=(300, 400)):
        bpy.ops.wm.read_factory_settings(use_empty=True)
        bpy.ops.import_scene.gltf(filepath=gltf)
        self.rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
        for o in list(bpy.data.objects):
            if o.type == "MESH" and o.parent is None:
                bpy.data.objects.remove(o)
        for action in list(bpy.data.actions):
            bpy.data.actions.remove(action)
        self.rig.animation_data_clear()
        self.rest = {b.name: b.matrix_local.copy() for b in self.rig.data.bones}
        self.order = [b.name for b in self.rig.data.bones]
        self.parent = {b.name: b.parent.name if b.parent else None for b in self.rig.data.bones}
        self.props, self.held = [], []
        scene = bpy.context.scene
        scene.render.engine = "BLENDER_WORKBENCH"
        shade = scene.display.shading
        shade.light, shade.color_type = "STUDIO", "OBJECT"
        shade.show_shadows, shade.show_cavity = True, True
        scene.display.shadow_focus = 0.6
        scene.render.resolution_x, scene.render.resolution_y = size
        scene.render.image_settings.file_format = "PNG"
        scene.view_settings.view_transform = "Standard"
        scene.world = bpy.data.worlds.new("w")
        self.camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
        self.camera.data.lens = 60
        scene.collection.objects.link(self.camera)
        scene.camera = self.camera
        for o in bpy.data.objects:
            if o.type == "MESH":
                o.color = (0.72, 0.66, 0.58, 1)
        self.box((0, 0, -0.01), (6, 6, 0.02), (0.33, 0.35, 0.4, 1), keep=True)
        for k in range(-6, 7):
            self.box((k * 0.25, 0, 0.0005), (0.006, 3, 0.001), (0.22, 0.23, 0.27, 1), keep=True)
            self.box((0, k * 0.25, 0.0005), (3, 0.006, 0.001), (0.22, 0.23, 0.27, 1), keep=True)

    def box(self, middle, size, color=(0.45, 0.32, 0.2, 1), keep=False, turn=None):
        """A box in the character's axes."""
        mesh = bpy.data.meshes.new("box")
        x, y, z = (s / 2 for s in size)
        corners = [(a * x, b * y, c * z) for a in (-1, 1) for b in (-1, 1) for c in (-1, 1)]
        mesh.from_pydata(corners, [], [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)])
        o = bpy.data.objects.new("box", mesh)
        o.color = color
        o.location = turned(middle)
        if turn is not None:
            o.rotation_mode = "QUATERNION"
            o.rotation_quaternion = quaternion(turn)
        bpy.context.scene.collection.objects.link(o)
        if not keep:
            self.props.append(o)
        return o

    def clear(self):
        for o in self.props:
            bpy.data.objects.remove(o)
        self.props, self.held = [], []

    def carry(self, holds):
        """Puts the things a clip holds on the stage."""
        self.held = [(h["side"], HELD[h["thing"]][0], self.box((0, 0, 0), *HELD[h["thing"]][1:], turn=np.array([0, 0, 0, 1.0])))
                     for h in holds]

    def place_held(self, hand):
        """Moves them to where `hand(side)` says each hand is and how it is
        turned (`rig.hand_axes`)."""
        for side, middle, o in self.held:
            place, turn = hand(side)
            along = np.array(middle) * [1, 1, sign(side)]
            o.location = turned(np.asarray(place) + rig.rot(turn, along))
            o.rotation_quaternion = quaternion(turn)

    def matrices(self, body, clip, frame):
        """Every bone's matrix in the armature at `frame`."""
        curls = {s: float(clip.curls[s][frame]) for s in SIDES}
        pose = {}
        for name in self.order:
            rest, parent = self.rest[name], self.parent[name]
            joint = BONES.get(name)
            if joint:
                turn = quaternion(body.turn[joint][frame])
                m = (turn.to_matrix() @ rest.to_3x3()).to_4x4()
                m.translation = turned(body.at[joint][frame]) + (
                    turn @ (rest.translation - turned(rig.J[joint])))
            elif parent is None:
                m = rest.copy()
            else:
                m = pose[parent] @ self.rest[parent].inverted() @ rest
                side = name[-1]
                kind = name[4:].split(".")[0]
                if kind in FINGERS or kind == "thumb":
                    share = {"1": 65, "2": 85, "3": 55}[name.split(".")[1][-1]]
                    bend = curls[side] * (1 - clip.indexes[side][frame] if kind == "f_index" else 1)
                    angle = share * bend * FINGERS.get(kind, 0.45) * sign(side)
                    hand = quaternion(body.turn["hand" + side][frame])
                    axis = hand @ Vector((0, -1, 0))
                    turn = Matrix.Rotation(math.radians(angle), 4, axis)
                    base = pose[parent] @ self.rest[parent].inverted()
                    lead = pose.get(("curl", parent), Matrix.Identity(4))
                    if kind == "thumb":
                        lead = Matrix.Identity(4)
                    at = (base @ rest).translation
                    m = Matrix.Translation(at) @ turn @ Matrix.Translation(-at) @ base @ rest
                elif kind == "toe":
                    lift = float(clip.heels[side][frame])
                    if lift > 0:
                        across = quaternion(body.turn["foot" + side][frame]) @ Vector((1, 0, 0))
                        at = m.translation.copy()
                        turn = Matrix.Rotation(math.radians(-min(lift, 60)), 4, across)
                        m = Matrix.Translation(at) @ turn @ Matrix.Translation(-at) @ m
            pose[name] = m
        return pose

    def show(self, body, clip, frame):
        pose = self.matrices(body, clip, frame)
        for name in self.order:
            parent = self.parent[name]
            local = self.rest[name] if parent is None else self.rest[parent].inverted() @ self.rest[name]
            above = Matrix.Identity(4) if parent is None else pose[parent]
            self.rig.pose.bones[name].matrix_basis = local.inverted() @ above.inverted() @ pose[name]
        self.place_held(lambda s: (body.at["hand" + s][frame],
                                   mul(body.turn["hand" + s][frame], rig.rest_hand(s)[0])))

    def look(self, angle, target=(0, 0, 0.85), far=4.6, height=1.35):
        """The camera `angle` degrees around from the character's front, to
        its right."""
        a = math.radians(angle)
        at = np.array([target[0] + far * math.sin(a), target[1] + far * math.cos(a), height])
        self.camera.location = turned(at)
        way = turned(target) - self.camera.location
        self.camera.rotation_euler = way.to_track_quat("-Z", "Y").to_euler()

    def shoot(self, path):
        bpy.context.scene.render.filepath = path
        bpy.ops.render.render(write_still=True)


def sheet(stage, clip, folder, times, views, target=(0, 0, 0.85), far=4.6):
    """The pictures of `clip` at `times` from each of `views`."""
    os.makedirs(folder, exist_ok=True)
    for old in os.listdir(folder):
        os.remove(os.path.join(folder, old))
    for v, view in enumerate(views):
        stage.look(view, target, far)
        for n, t in enumerate(times):
            stage.show(clip.body, clip, min(int(round(t * 30)), clip.frames - 1))
            stage.shoot(os.path.join(folder, f"{v}_{n:03d}_{t:06.2f}.png"))
