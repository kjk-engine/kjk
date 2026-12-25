"""Draws a clip on one of the games' own bodies, as `life-clips skin` writes
it, with the clip's props. Runs in Blender.

    blender -b -P onbody.py -- --skin body.json --props props.json --out DIR
        [--views 0,90] [--frames 12]
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy
import numpy as np

import stage as stages


class Bodies(stages.Stage):
    """The stage with a body of vertices in the mannequin's place."""

    def __init__(self, gltf, skin):
        super().__init__(gltf)
        for o in list(bpy.data.objects):
            if o.type == "MESH" and o.parent is not None:
                bpy.data.objects.remove(o)
        self.skin = skin
        faces = skin["faces"]
        self.mesh = bpy.data.meshes.new("body")
        points = self.points(0)
        self.mesh.from_pydata(points, [], [faces[k:k + 3] for k in range(0, len(faces), 3)])
        o = bpy.data.objects.new("body", self.mesh)
        o.color = (0.72, 0.62, 0.5, 1)
        bpy.context.scene.collection.objects.link(o)
        for face in self.mesh.polygons:
            face.use_smooth = True

    def points(self, k):
        flat = self.skin["frames"][k]
        return [(-flat[n], -flat[n + 1], flat[n + 2]) for n in range(0, len(flat), 3)]

    def show(self, _body, _clip, frame):
        times = self.skin["times"]
        k = min(range(len(times)), key=lambda n: abs(times[n] - frame / 30))
        self.mesh.vertices.foreach_set("co", [v for p in self.points(k) for v in p])
        self.mesh.update()
        self.place_held(lambda s: (np.array(self.skin["hands"][s][k][:3]), np.array(self.skin["hands"][s][k][3:])))


class Held:
    """What `stages.sheet` asks of a clip."""

    def __init__(self, skin):
        self.body, self.frames = None, int(round(skin["length"] * 30)) + 1


def main(argv):
    args = argparse.ArgumentParser()
    for name in ("--rig", "--skin", "--props", "--out"):
        args.add_argument(name)
    args.add_argument("--views", default="20,90")
    args.add_argument("--frames", type=int, default=12)
    args = args.parse_args(argv)
    with open(args.skin) as f:
        skin = json.load(f)
    stage = Bodies(args.rig, skin)
    about = json.load(open(args.props)) if args.props else {"props": [], "holds": [], "middle": (0, -0.15, 0.85), "far": 4.6}
    for prop in about["props"]:
        stage.box(*prop)
    stage.carry(about.get("holds", []))
    n, length = args.frames, skin["length"]
    times = [length * k / (n if skin["loops"] else n - 1) for k in range(n)]
    stages.sheet(stage, Held(skin), args.out, times, [float(v) for v in args.views.split(",")],
                 about["middle"], about["far"])


if __name__ == "__main__":
    main(sys.argv[sys.argv.index("--") + 1:])
