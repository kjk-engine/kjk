"""Draws one person or two on the games' own bodies, the second one where the
game puts them, so that one can see whether their hands meet. Runs in Blender.

    blender -b -P pairs.py -- --rig mannequin.gltf --out DIR
        --skin a.json [--holds R:credits:0-1.15] [--props a_props.json]
        [--with b.json] [--at 0,0.95,180] [--late 0.42] [--with-holds R:credits:1.15-9]
        [--views 90] [--span 0,2.4] [--frames 12] [--middle 0,0.4,1] [--far 4]

`--at` is where the second person stands, in the first one's axes: x, y and
how many degrees they are turned to the left. `--late` is how many seconds
after the first clip theirs begins. A thing in a hand may have the times
between which it is there. `clips_trades.THINGS` are known here too.
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy
import numpy as np

import rig
import stage as stages
from clips_trades import THINGS
from onbody import Bodies

stages.HELD.update(THINGS)


class Person:
    """A skinned clip at a place, begun at the time `late`."""

    def __init__(self, stage, path, place=(0, 0, 0), late=0.0, holds="", color=(0.72, 0.62, 0.5, 1)):
        with open(path) as f:
            self.skin = json.load(f)
        self.at, self.turn = np.array([place[0], place[1], 0.0]), rig.about((0, 0, 1), place[2])
        self.late, self.things = late, []
        faces = self.skin["faces"]
        self.mesh = bpy.data.meshes.new("person")
        self.mesh.from_pydata(self.points(0), [], [faces[k:k + 3] for k in range(0, len(faces), 3)])
        body = bpy.data.objects.new("person", self.mesh)
        body.color = color
        bpy.context.scene.collection.objects.link(body)
        for face in self.mesh.polygons:
            face.use_smooth = True
        for word in filter(None, holds.split(",")):
            side, thing, *span = word.split(":")
            start, stop = map(float, span[0].split("-")) if span else (-1e9, 1e9)
            stage.carry([{"side": side, "thing": thing}])
            self.things.append((stage.held, start, stop))

    def points(self, k):
        flat = np.array(self.skin["frames"][k], float).reshape(-1, 3)
        return (self.at + rig.rot(self.turn, flat)) * [-1, -1, 1]

    def show(self, stage, t):
        own = t - self.late
        k = int(np.argmin(np.abs(np.array(self.skin["times"]) - own)))
        self.mesh.vertices.foreach_set("co", self.points(k).reshape(-1))
        self.mesh.update()

        def hand(side):
            place, turn = np.split(np.array(self.skin["hands"][side][k], float), [3])
            return self.at + rig.rot(self.turn, place), rig.mul(self.turn, turn)

        for held, start, stop in self.things:
            stage.held = held
            stage.place_held(hand)
            for _, _, box in held:
                box.hide_render = not start <= own <= stop


def numbers(text):
    return [float(v) for v in text.split(",")]


def main(argv):
    args = argparse.ArgumentParser()
    for name in ("--rig", "--skin", "--with", "--props", "--out", "--span"):
        args.add_argument(name)
    for name, usual in (("--holds", ""), ("--with-holds", ""), ("--at", "0,0.95,180"), ("--views", "90"), ("--middle", "0,0.45,1.0")):
        args.add_argument(name, default=usual)
    args.add_argument("--late", type=float, default=0.0)
    args.add_argument("--far", type=float, default=4.0)
    args.add_argument("--frames", type=int, default=12)
    args = args.parse_args(argv)
    with open(args.skin) as f:
        first = json.load(f)
    stage = Bodies(args.rig, first)
    for o in [o for o in bpy.data.objects if o.name == "body"]:
        bpy.data.objects.remove(o)
    if args.props:
        with open(args.props) as f:
            for prop in json.load(f)["props"]:
                stage.box(*prop)
    people = [Person(stage, args.skin, holds=args.holds)]
    other = getattr(args, "with")
    if other:
        people.append(Person(stage, other, numbers(args.at), args.late, args.with_holds, (0.45, 0.55, 0.68, 1)))
    start, stop = numbers(args.span) if args.span else (0.0, first["length"])
    os.makedirs(args.out, exist_ok=True)
    for old in os.listdir(args.out):
        os.remove(os.path.join(args.out, old))
    for v, view in enumerate(numbers(args.views)):
        stage.look(view, numbers(args.middle), args.far, height=numbers(args.middle)[2] + 0.35)
        for n, t in enumerate(np.linspace(start, stop, args.frames)):
            for person in people:
                person.show(stage, t)
            stage.shoot(os.path.join(args.out, f"{v}_{n:03d}_{t:06.2f}.png"))


if __name__ == "__main__":
    main(sys.argv[sys.argv.index("--") + 1:])
