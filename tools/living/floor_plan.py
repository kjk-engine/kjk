"""Draws an area seen from above and measures the places for its people.

    kjk export-room MODULE --out ROOMS
    kjk modules tsl MODULE > MODULE.txt
    floor_plan.py ROOMS MODULE.txt FLOOR --draw plan.png [--part X0 Y0 X1 Y1]
    floor_plan.py ROOMS MODULE.txt FLOOR --hints HINTS.json
    floor_plan.py ROOMS MODULE.txt FLOOR --rooms [--part X0 Y0 X1 Y1]
    floor_plan.py ROOMS MODULE.txt FLOOR --roofs MOD

FLOOR is the height of the ground (m). The plan shows the ground that people
can walk on, what stands on it (cut 1 m over the ground in black, 0.4 m over
it in brown) and the area's own characters, doors and objects.

`--rooms` prints the rooms as an area's file names them.

HINTS.json is a list of `{"id", "kind", "at": [x, y], "to": degrees}`. For
each, a place's `at` and `yaw` are printed as they go into an area's file:

- `back`: against the wall that lies toward `to`, the back to it.
- `side`: the same with the wall at the right.
- `front`: 0.5 m (`gap`) before the wall that lies toward `to`, facing it.
- `rail`: before the rail that lies toward `to`, facing it.

`--roofs` prints every place in the mod folder MOD that has no roof, of the
rooms or of what the mod puts there: where it rains, nobody stays for long.
"""
import argparse
import json
import math
import os
import re
import struct
import tomllib

import numpy as np
from PIL import Image, ImageDraw

GAP = {"back": 0.42, "side": 0.42, "front": 0.5, "rail": 0.45}
# The way somebody faces from the way the wall lies.
FACES = {"back": 180, "side": 90, "front": 0, "rail": 0}
# How far over the ground a wall or a rail is looked for.
HEIGHTS = {"rail": [0.95, 1.0, 1.05], None: [0.5, 1.0, 1.3]}
DOT = 40
# What is higher over the ground than this (metres) is over everybody's head.
HEAD = 2.1
# And from here on it is the sky.
SKY = 40.0


def triangles(path):
    """The drawn and the walked triangles of an exported room."""
    data = open(path, "rb").read()
    long = struct.unpack("<I", data[12:16])[0]
    doc, start = json.loads(data[20:20 + long]), 28 + long

    def numbers(accessor, kind, width):
        of = doc["accessors"][accessor]
        view = doc["bufferViews"][of["bufferView"]]
        at = start + view.get("byteOffset", 0) + of.get("byteOffset", 0)
        return np.frombuffer(data, kind, of["count"] * width, at).reshape(-1, width)

    drawn, walked = [], []
    for mesh in doc["meshes"]:
        for part in mesh["primitives"]:
            points = numbers(part["attributes"]["POSITION"], "<f4", 3)
            corners = points[numbers(part["indices"], "<u4", 1).reshape(-1, 3)]
            (walked if mesh.get("extras", {}).get("kjk_walkmesh") else drawn).append(corners)
    whole = lambda parts: np.concatenate(parts) if parts else np.zeros((0, 3, 3))
    return whole(drawn), whole(walked)


def ends(faces):
    """The corners of the ground that `faces` cover."""
    points = faces.reshape(-1, 3)[:, :2]
    return [[round(float(v), 2) for v in at] for at in (points.min(0), points.max(0))]


def cut(faces, height):
    """Where the triangles cross `height`: pairs of ground places."""
    over = faces[:, :, 2] > height
    crossed = faces[over.any(1) & ~over.all(1)]
    lines = []
    for face in crossed:
        ends = []
        for a, b in ((0, 1), (1, 2), (2, 0)):
            (_, _, low), (_, _, high) = face[a], face[b]
            if (low > height) != (high > height):
                ends.append(face[a, :2] + (face[b, :2] - face[a, :2]) * (height - low) / (high - low))
        lines.append(ends[:2])
    return np.array(lines).reshape(-1, 2, 2)


def nearest(lines, at, way):
    """How far the first of `lines` is from `at` along `way`."""
    a, along = lines[:, 0] - at, lines[:, 1] - lines[:, 0]
    across = way[0] * along[:, 1] - way[1] * along[:, 0]
    with np.errstate(divide="ignore", invalid="ignore"):
        far = (a[:, 0] * along[:, 1] - a[:, 1] * along[:, 0]) / across
        part = (a[:, 0] * way[1] - a[:, 1] * way[0]) / across
    hit = far[(part >= -1e-3) & (part <= 1.001) & (far > 0.02)]
    return hit.min() if len(hit) else None


def roof(faces, floor, at):
    """How high over the ground the roof over a place is, or `None`."""
    a, b, c = faces[:, 0], faces[:, 1], faces[:, 2]
    area = (b[:, 1] - c[:, 1]) * (a[:, 0] - c[:, 0]) + (c[:, 0] - b[:, 0]) * (a[:, 1] - c[:, 1])
    with np.errstate(all="ignore"):
        u = ((b[:, 1] - c[:, 1]) * (at[0] - c[:, 0]) + (c[:, 0] - b[:, 0]) * (at[1] - c[:, 1])) / area
        v = ((c[:, 1] - a[:, 1]) * (at[0] - c[:, 0]) + (a[:, 0] - c[:, 0]) * (at[1] - c[:, 1])) / area
        height = u * a[:, 2] + v * b[:, 2] + (1 - u - v) * c[:, 2] - floor
        over = height[(u >= 0) & (v >= 0) & (u + v <= 1) & (height > HEAD) & (height < SKY)]
    return over.min() if len(over) else None


def cloth(boxes, floor, at):
    """Whether one of the mod's `boxes` is a roof over a place."""
    for box in boxes:
        turn, (x, y) = math.radians(-box["yaw"]), (at[0] - box["centre"][0], at[1] - box["centre"][1])
        along, across = x * math.cos(turn) - y * math.sin(turn), x * math.sin(turn) + y * math.cos(turn)
        high = box["centre"][2] - box["size"][2] / 2 - floor
        if high > HEAD and abs(along) < box["size"][0] / 2 and abs(across) < box["size"][1] / 2:
            return True
    return False


def open_places(faces, floor, mod, module):
    """The places of a mod's area that have no roof."""
    read = lambda kind: tomllib.load(open(os.path.join(mod, kind, f"{module}.toml"), "rb"))
    faces, boxes = faces[faces[:, :, 2].max(1) > floor + HEAD], read("areas").get("box", [])
    return [place for place in read("living")["place"]
            if roof(faces, floor, place["at"]) is None and not cloth(boxes, floor, place["at"])]


def measured(faces, floor, hint):
    turn = math.radians(hint["to"])
    way = np.array([math.cos(turn), math.sin(turn)])
    heights = HEIGHTS.get(hint["kind"], HEIGHTS[None])
    fars = [nearest(cut(faces, floor + height), np.array(hint["at"], float), way) for height in heights]
    found = [height for height, far in zip(heights, fars) if far is not None and far < 6]
    if not found:
        return f"{hint['id']}: nothing that way"
    fars = [far for far in fars if far is not None and far < 6]
    note = "" if len(found) == len(heights) else f"  # nothing there at {sorted(set(heights) - set(found))} m"
    at = np.array(hint["at"]) + way * (min(fars) - hint.get("gap", GAP[hint["kind"]]))
    return f"{hint['id']}: at = [{at[0]:.2f}, {at[1]:.2f}], yaw = {(hint['to'] + FACES[hint['kind']]) % 360}{note}"


def things(dump, floor):
    """The characters, doors and objects on this ground."""
    kind = ""
    for line in open(dump, encoding="utf-8"):
        if head := re.match(r"    (\w+): \d+", line):
            kind = head[1]
        elif of := re.match(r'      (\S+) tag "([^"]*)" at \[([-\d.]+), ([-\d.]+), ([-\d.]+)\]', line):
            if abs(float(of[5]) - floor) < 1.2:
                yield kind, of[2] or of[1], float(of[3]), float(of[4])


def draw(path, part, faces, ground, dump, floor):
    (x0, y0, x1, y1) = part
    size = (round((x1 - x0) * DOT), round((y1 - y0) * DOT))
    picture = Image.new("RGB", size, (70, 72, 78))
    pen = ImageDraw.Draw(picture)
    on = lambda p: ((p[0] - x0) * DOT, (y1 - p[1]) * DOT)
    for face in ground:
        pen.polygon([on(p) for p in face], fill=(214, 216, 210))
    for x in range(math.ceil(x0), math.floor(x1) + 1):
        pen.line([on((x, y0)), on((x, y1))], fill=(150, 170, 200) if x % 5 == 0 else (196, 200, 204))
    for y in range(math.ceil(y0), math.floor(y1) + 1):
        pen.line([on((x0, y)), on((x1, y))], fill=(150, 170, 200) if y % 5 == 0 else (196, 200, 204))
    for height, color, thick in ((0.4, (170, 110, 50), 2), (1.0, (0, 0, 0), 3)):
        for a, b in cut(faces, floor + height):
            pen.line([on(a), on(b)], fill=color, width=thick)
    colors = {"Creature": (190, 30, 30), "Door": (20, 110, 40), "Placeable": (40, 60, 190), "Waypoint": (150, 60, 170), "Trigger": (120, 120, 0)}
    for kind, name, x, y in things(dump, floor):
        if x0 <= x <= x1 and y0 <= y <= y1:
            (u, v), color = on((x, y)), colors.get(kind, (90, 90, 90))
            pen.ellipse([u - 6, v - 6, u + 6, v + 6], fill=color)
            pen.text((u + 8, v - 6), name[:18], fill=color)
    for x in range(math.ceil(x0 / 5) * 5, math.floor(x1) + 1, 5):
        pen.text((on((x, 0))[0] + 3, 3), str(x), fill=(255, 255, 0))
    for y in range(math.ceil(y0 / 5) * 5, math.floor(y1) + 1, 5):
        pen.text((3, on((0, y))[1] + 3), str(y), fill=(255, 255, 0))
    picture.save(path)


def area(rooms, dump, floor):
    """What is drawn and what is walked in every exported room of an area:
    its name, where it is, and its triangles in the area."""
    places = re.findall(r"^      (\S+) at (\[[^\]]+\]), sees", open(dump, encoding="utf-8").read(), re.M)
    for name, at in places:
        path = os.path.join(rooms, f"{name}.glb")
        if os.path.exists(path):
            at = json.loads(at)
            faces, ground = (of + at for of in triangles(path))
            yield name, at, faces, ground[abs(ground[:, :, 2].mean(1) - floor) < 0.6]


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("rooms")
    ask.add_argument("dump")
    ask.add_argument("floor", type=float)
    ask.add_argument("--draw")
    ask.add_argument("--part", type=float, nargs=4)
    ask.add_argument("--hints")
    ask.add_argument("--rooms", dest="tables", action="store_true")
    ask.add_argument("--roofs")
    args = ask.parse_args()
    drawn, walked = [], []
    for name, at, faces, ground in area(args.rooms, args.dump, args.floor):
        drawn.append(faces)
        walked.append(ground)
        if args.tables and len(ground):
            low, high = ends(ground)
            x0, y0, x1, y1 = args.part or (*low, *high)
            if low[0] <= x1 and high[0] >= x0 and low[1] <= y1 and high[1] >= y0:
                print(f"[room.{name}]\nat = {at}\nlow = {low}\nhigh = {high}")
    faces, ground = np.concatenate(drawn), np.concatenate(walked)
    if args.draw:
        low, high = ends(ground)
        whole = (low[0] - 1, low[1] - 1, high[0] + 1, high[1] + 1)
        draw(args.draw, args.part or whole, faces, ground, args.dump, args.floor)
    if args.hints:
        for hint in json.load(open(args.hints)):
            print(measured(faces, args.floor, hint))
    if args.roofs:
        module = os.path.splitext(os.path.basename(args.dump))[0]
        for place in open_places(faces, args.floor, args.roofs, module):
            print(f"{place['id']}: no roof over {place['at'][:2]}, {', '.join(place['does'])}")


if __name__ == "__main__":
    main()
