"""Pose the head as kjk does, for the checks of step H3.

A clip turns a node to the clip's orientation and moves it from its rest
place by the clip's offset. The head mesh is a skin: each vertex follows its
bones by its weights (linear blend skinning). The rigid meshes, such as the
eyelids and the teeth, follow their nodes in Blender directly.
"""

from __future__ import annotations

import json
from pathlib import Path

import bpy
import numpy as np
from mathutils import Quaternion, Vector


class Poser:
    def __init__(self, head: bpy.types.Object, poses: Path | None = None, only: set[str] | None = None):
        """`only` names the nodes that a pose may move, such as the face's nodes under `head_g`."""
        self.head = head
        self.only = only
        self.groups = [g.name for g in head.vertex_groups]
        count = len(head.data.vertices)
        self.weights = np.zeros((count, len(self.groups)))
        for v in head.data.vertices:
            for g in v.groups:
                self.weights[v.index, g.group] = g.weight
        sums = self.weights.sum(1, keepdims=True)
        self.weights = np.where(sums > 0, self.weights / np.maximum(sums, 1e-12), 0.0)
        self.clips = json.loads(Path(poses).read_text())["clips"] if poses else {}
        self.rest = {}
        for obj in bpy.data.objects:
            self.rest[obj.name] = (obj.location.copy(), obj.rotation_mode, obj.rotation_quaternion.copy(),
                                   obj.rotation_euler.copy())

    def rest_points(self) -> np.ndarray:
        world = np.array(self.head.matrix_world)
        co = np.empty(len(self.head.data.vertices) * 3)
        self.head.data.vertices.foreach_get("co", co)
        return co.reshape(-1, 3) @ world[:3, :3].T + world[:3, 3]

    def frame(self, clip: str, index: int) -> dict:
        """The pose of one frame of a clip, by node."""
        nodes = self.clips[clip]["nodes"]
        return {name: (frames[index]["rotation"], frames[index]["offset"]) for name, frames in nodes.items()}

    def apply(self, pose: dict) -> None:
        for name, (rotation, offset) in pose.items():
            obj = bpy.data.objects.get(name)
            if obj is None or name not in self.rest or (self.only is not None and name not in self.only):
                continue
            location = self.rest[name][0]
            obj.rotation_mode = "QUATERNION"
            obj.rotation_quaternion = Quaternion(rotation)
            obj.location = location + Vector(offset)
        bpy.context.view_layer.update()

    def reset(self) -> None:
        for name, (location, mode, quat, euler) in self.rest.items():
            obj = bpy.data.objects.get(name)
            if obj is None:
                continue
            obj.location = location
            obj.rotation_mode = mode
            obj.rotation_quaternion = quat
            obj.rotation_euler = euler
        bpy.context.view_layer.update()

    def skinned(self, pose: dict, points: np.ndarray | None = None) -> np.ndarray:
        """The head's vertices in world space under `pose`."""
        if points is None:
            points = self.rest_points()
        self.reset()
        rest = {name: np.array(bpy.data.objects[name].matrix_world) for name in self.groups if name in bpy.data.objects}
        self.apply(pose)
        out = np.zeros_like(points)
        homogeneous = np.c_[points, np.ones(len(points))]
        for k, name in enumerate(self.groups):
            w = self.weights[:, k]
            if name not in rest or not np.any(w > 0):
                continue
            move = np.array(bpy.data.objects[name].matrix_world) @ np.linalg.inv(rest[name])
            out += w[:, None] * (homogeneous @ move.T)[:, :3]
        unweighted = self.weights.sum(1) == 0
        out[unweighted] = points[unweighted]
        return out
