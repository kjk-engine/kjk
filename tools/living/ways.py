"""Checks that a living area leaves every way open.

    kjk export-room MODULE --out ROOMS
    kjk modules tsl MODULE > MODULE.txt
    ways.py ROOMS MODULE.txt FLOOR MOD [--draw ways.png]

FLOOR is the height of the ground (m), and MOD the folder of the mod. The
ground is walked by a body as wide as the game's, once as the area has it and
once with the mod's solid boxes. Printed is:

- the ground, and the doors, objects and characters, that nobody gets to any
  more (`cut off`, `farther`),
- the ways that the boxes made so narrow that people get stuck (`narrow`),
- the places where one person, or two together, shut a way (`shuts`).

It ends with an error when something is cut off. The picture shows the ground
as the area has it (dark), what a body still reaches (light), the boxes
(orange) and what is cut off (red).
"""
import argparse
import itertools
import math
import os
import re
import sys
import tomllib

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

from floor_plan import area, ends, things

CELL = 0.05
# Half as wide (metres) as a body that walks.
HALF = 0.381
# How far (metres, along the axes) from somebody who stands others pass.
PASSES = 0.85
# A way with less room than this (metres) for the middle of a body is narrow.
NARROW = 0.45
# Smaller ground (square metres) than this does not matter: cut off for good,
# and shut only while somebody stands there.
CRUMB = 0.02
CORNER = 0.8


class Ground:
    """A grid over the ground of an area."""

    def __init__(self, faces, floor):
        low, high = ends(faces)
        self.low = [side - 1 for side in low]
        self.size = [round((b + 1 - a) / CELL) for a, b in zip(self.low, high)]
        self.floor = floor
        self.walked = ndimage.binary_closing(self.filled(faces[:, :, :2]))

    def cell(self, at):
        return tuple((side - low) / CELL for side, low in zip(at, self.low))

    def place(self, row, column):
        return tuple(round(low + of * CELL, 2) for low, of in zip(self.low, (column, row)))

    def filled(self, shapes):
        grid = Image.new("1", self.size)
        pen = ImageDraw.Draw(grid)
        for shape in shapes:
            pen.polygon([self.cell(at) for at in shape], fill=1, outline=1)
        return np.array(grid)

    def boxes(self, boxes):
        """The ground under the solid ones of a mod's boxes."""
        shapes = []
        for box in boxes:
            (x, y, z), (wide, deep, high) = box["centre"], box["size"]
            if box["role"] != "solid" or not self.floor + 0.05 < z + high / 2 or z - high / 2 > self.floor + 1.9:
                continue
            sin, cos = math.sin(math.radians(box["yaw"])), math.cos(math.radians(box["yaw"]))
            corners = [(a * wide / 2, b * deep / 2) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
            shapes.append([(x + a * cos - b * sin, y + a * sin + b * cos) for a, b in corners])
        return self.filled(shapes)

    def without(self, free, people):
        """`free` with somebody at each of `people`, whom nobody walks through."""
        free = free.copy()
        room = PASSES / CELL
        for at in people:
            column, row = self.cell(at)
            free[max(0, round(row - room)):round(row + room), max(0, round(column - room)):round(column + room)] = False
        return free


def pieces(where, least):
    """The pieces of `where` that are at least `least` square metres: how much
    ground, and the middle."""
    marks, _ = ndimage.label(where)
    for number, part in enumerate(ndimage.find_objects(marks), 1):
        ground = (marks[part] == number).sum() * CELL**2
        if ground >= least:
            yield ground, [(side.start + side.stop) / 2 for side in part]


def largest(where):
    marks, _ = ndimage.label(where)
    sizes = np.bincount(marks.ravel())
    sizes[0] = 0
    return marks == sizes.argmax()


def shut(ground, free, places):
    """The places where one, or two near each other, shut a way."""
    alone = set()
    near = lambda a, b: 0.5 < max(abs(a["at"][0] - b["at"][0]), abs(a["at"][1] - b["at"][1])) < 2.4
    pairs = (pair for pair in itertools.combinations(places, 2) if near(*pair))
    for people in itertools.chain(((place,) for place in places), pairs):
        names = [place["id"] for place in people]
        if alone & set(names):
            continue
        left = ground.without(free, [place["at"] for place in people])
        # Only what is round them can be cut off by them.
        lost = left & ~largest(left)
        for much, middle in pieces(lost, CORNER):
            yield names, much, ground.place(*middle)
            if len(names) == 1:
                alone.add(names[0])


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("rooms")
    ask.add_argument("dump")
    ask.add_argument("floor", type=float)
    ask.add_argument("mod")
    ask.add_argument("--draw")
    args = ask.parse_args()
    module = os.path.splitext(os.path.basename(args.dump))[0]
    read = lambda kind: tomllib.load(open(os.path.join(args.mod, kind, f"{module}.toml"), "rb"))

    faces = np.concatenate([walked for *_, walked in area(args.rooms, args.dump, args.floor)])
    ground = Ground(faces, args.floor)
    body = np.ones((2 * round(HALF / CELL) + 1,) * 2, bool)
    boxes = ground.boxes(read("areas").get("box", []))
    under = ndimage.binary_dilation(boxes, body)
    before = largest(ndimage.binary_erosion(ground.walked, body))
    after = largest(before & ~under)
    metres = lambda where: round(where.sum() * CELL**2)
    print(f"{metres(before)} m2 of ground, {metres(after)} m2 with the mod, {metres(before & under)} m2 of it under things")

    faults = 0
    lost = before & ~after & ~under
    for much, middle in pieces(lost, CRUMB):
        faults += 1
        print(f"cut off: {much:.2f} m2 at {ground.place(*middle)}")
    wide = np.ones((round(NARROW / CELL),) * 2, bool)
    narrow = lambda where: where & ~ndimage.binary_opening(where, wide)
    for much, middle in pieces(narrow(after) & ~ndimage.binary_dilation(narrow(before), iterations=3), 0.1):
        print(f"narrow: {much:.2f} m2 at {ground.place(*middle)}")
    far = [ndimage.distance_transform_edt(~where) * CELL for where in (before, after)]
    people = []
    for kind, name, x, y in things(args.dump, args.floor):
        column, row = map(int, ground.cell((x, y)))
        if not (0 <= column < ground.size[0] and 0 <= row < ground.size[1]):
            continue
        if kind == "Creature":
            people.append((x, y))
        was, now = (of[row, column] for of in far)
        if now > was + 0.01:
            print(f"farther: {kind} {name} at ({x}, {y}), {was:.2f} m from where one gets, now {now:.2f} m")
    for names, much, where in shut(ground, largest(ground.without(after, people)), read("living")["place"]):
        print(f"shuts: {' and '.join(names)}, {much:.1f} m2 at {where}")
    if args.draw:
        page = np.zeros((*boxes.shape, 3), np.uint8)
        for where, color in ((ground.walked, (60, 60, 60)), (before, (110, 110, 110)), (after, (190, 200, 190)), (boxes, (200, 120, 40)), (lost, (255, 0, 0))):
            page[where] = color
        Image.fromarray(page[::-1]).save(args.draw)
    sys.exit(faults > 0)


if __name__ == "__main__":
    main()
