"""Crates, tables, shelves and other things to sit at and to put things on."""
import math

import numpy as np

from goods import *
from kit import *


@shared
def steel_crate(x, y, z, tint, mark, other):
    """The cargo crate: a painted body with sunken walls between steel corners,
    on two skids, under a lid."""
    out = Thing()
    body = box(x - 0.035, y - 0.035, z - 0.10, 0.006, inset=("xy", 0.045, 0.012)).at(z=0.045 + (z - 0.10) / 2)
    body.picture(f"mark{mark}", box=(-x * 0.36, z * 0.5 - x * 0.18, x * 0.36, z * 0.5 + x * 0.18))
    body.picture(f"mark{other}", (0, 1, 0), box=(-x * 0.3, z * 0.5 - x * 0.15, x * 0.3, z * 0.5 + x * 0.15))
    out.add("paint", body, tint=tint, wear=0.62, dirt=0.75)
    out.add("paint", box(x, y, 0.052, 0.008, 2, inset=("t", 0.05, 0.003)).at(z=z - 0.026), tint=tint, wear=0.8, dirt=0.7)
    skid = box(x - 0.16, 0.09, 0.05, 0.006)
    out.add("steel", *[skid.at(0, s * (y / 2 - 0.12), 0.025) for s in (-1, 1)], key="skid", tint=DARK, wear=0.8)
    out.put(corner_caps(x - 0.008, y - 0.008, z - 0.052, heights=(0.075,)), corner_caps(x - 0.008, y - 0.008, z - 0.052, 0.06))
    for side, turn in ((-1, 0), (1, 180)):
        out.put(*[clasp().rot(z=turn).at(px, side * (y / 2 - 0.0175), z - 0.10) for px in (-x * 0.27, x * 0.27)])
        out.put(grip().rot(z=90 * side).at(side * (x / 2 - 0.0295), 0, z * 0.60))
        ribs = box(0.035, 0.016, z - 0.13, 0.004)
        out.add("paint", *[ribs.at(px, side * (y / 2 - 0.018), z * 0.5 - 0.005) for px in ((-x * 0.40, x * 0.40) if x < 1 else (-x * 0.4, 0, x * 0.4))], key="rib", tint=tint, wear=0.75)
    for px in np.linspace(-x / 2 + 0.05, x / 2 - 0.05, 6):
        out.put(*[bolt(0.008, 0.005).rot(x=90 * -s).at(px, s * y / 2, z - 0.026) for s in (-1, 1)])
    return out


def life_crate():
    return steel_crate(0.90, 0.70, 0.48, OLIVE, 0, 2)


def life_crate_b():
    """A taller moulded crate with ribbed walls and two straps."""
    x, y, z, tint = 0.80, 0.60, 0.75, OCHRE
    out = Thing().add("paint", box(x - 0.06, y - 0.06, z - 0.12, 0.012, 2).at(z=z / 2), tint=tint, wear=0.55)
    band = box(x, y, 0.075, 0.012, 2)
    out.add("paint", band.at(z=z - 0.0375), band.at(z=0.07), tint=tint, wear=0.72)
    out.add("paint", box(x * 0.4, y - 0.04, 0.34, 0.008).picture("mark1", box=(-0.15, -0.075, 0.15, 0.075)).at(z=0.40), tint=CREAM, wear=0.7)
    rib = box(0.03, 0.03, z - 0.16, 0.007)
    for side in (-1, 1):
        out.add("paint", *[rib.at(px, side * (y / 2 - 0.018), z / 2) for px in (-0.355, -0.285, -0.215, 0.215, 0.285, 0.355)], key="wide rib", tint=tint, wear=0.62)
        out.add("paint", *[rib.at(side * (x / 2 - 0.018), py, z / 2) for py in (-0.22, -0.13, 0.13, 0.22)], key="wide rib", tint=tint, wear=0.62)
        out.put(grip(0.13).rot(z=90 * side).at(side * (x / 2 - 0.03), 0, 0.47), clasp().rot(z=0 if side < 0 else 180).at(0.0, side * (y / 2 - 0.006), z - 0.07))
        strap = [box(0.045, 0.006, z - 0.04, 0.001).at(side * 0.25, s * (y / 2 + 0.001), z / 2 + 0.003) for s in (-1, 1)]
        out.add("rubber", *strap, key="strap", tint=(0.32, 0.12, 0.08), rough=0.8)
        out.add("rubber", box(0.045, y + 0.008, 0.004, 0.001).at(side * 0.25, 0, z - 0.0005), tint=(0.32, 0.12, 0.08), rough=0.8)
        out.add("rubber", *[box(0.14, 0.14, 0.035, 0.008).at(side * 0.31, s * 0.21, 0.0175) for s in (-1, 1)], key="foot", tint=BLACK)
    return out


def life_barrel():
    """An old drum with holes cut in its side. Coal glows in it, under a
    grate."""
    r, sides = 0.262, 36
    rows = [0.0, 0.012, 0.10, 0.17, 0.245, 0.265, 0.283, 0.30, 0.318, 0.40, 0.52, 0.545, 0.563, 0.58, 0.60, 0.72, 0.825, 0.842]
    bulge = {0.265: 0.006, 0.283: 0.014, 0.30: 0.006, 0.545: 0.006, 0.563: 0.014, 0.58: 0.006, 0.012: 0.012, 0.0: 0.010, 0.825: 0.012, 0.842: 0.013}
    wall = lathe([(r + bulge.get(z, 0.0), z) for z in rows], sides)
    inner = lathe([(r - 0.006, z) for z in rows[::-1]], sides)

    def holed(shape):
        """Cuts a ring of holes low in the wall."""
        def gone(face):
            middle = shape.points[list(face)].mean(0)
            slot = int((math.atan2(middle[1], middle[0]) / (2 * math.pi) + 1) * sides) % 6
            return 0.10 < middle[2] < 0.17 and slot in (1, 2, 3)
        keep = [n for n, face in enumerate(shape.faces) if not gone(face)]
        other = shape.like(shape.points)
        other.faces, other.uv = [shape.faces[n] for n in keep], [shape.uv[n] for n in keep]
        return other

    def battered(shape):
        return shape.dented(0.018, 0.24, 4, lambda p: np.clip((p[:, 2] - 0.02) / 0.1, 0, 1) * np.clip((0.88 - p[:, 2]) / 0.1, 0.25, 1))

    out = Thing().add("rust", battered(holed(wall)), tint=TEAL, wear=0.72, dirt=0.8, fine=1.2)
    out.add("rust", battered(holed(inner)), tint=BLACK, wear=1.0, dirt=1.0, fine=0.6)
    # The lips of the holes, bent outward by the torch that cut them.
    for k in range(6):
        middle = math.radians(k * 60 + 25)
        edge = [((r + 0.004) * math.cos(middle + a), (r + 0.004) * math.sin(middle + a), 0.135 + t) for a, t in ((-0.27, -0.036), (0.27, -0.036), (0.27, 0.036), (-0.27, 0.036), (-0.27, -0.036))]
        out.add("steel", battered(tube(edge, 0.006, 5, ends=False)), key="lip", tint=DARK, wear=1.0)
    out.add("rust", lathe([(0, 0.03), (r - 0.01, 0.03)][::-1], 18), tint=BLACK, wear=1.0)
    heap = lathe([(r - 0.01, 0.55), (0.23, 0.60), (0.16, 0.645), (0.08, 0.665), (0, 0.67)], 24)
    low_heap = lathe([(r - 0.012, 0.09), (0.21, 0.13), (0.1, 0.16), (0, 0.165)], 24)
    out.add("embers", heap.dented(0.05, 0.075, 2, lambda p: np.clip((0.26 - np.hypot(p[:, 0], p[:, 1])) / 0.05, 0, 1)), glow=1.0, fine=1.4)
    out.add("embers", low_heap.dented(0.04, 0.07, 5, lambda p: np.clip((0.25 - np.hypot(p[:, 0], p[:, 1])) / 0.05, 0, 1)), glow=1.0, fine=0.8)
    pick = dice(3)
    for _ in range(9):
        a, d = pick.uniform(0, 6.28), pick.uniform(0.02, 0.18)
        lump = box(0.075, 0.06, 0.05, 0.012).dented(0.03, 0.05, pick.random()).rot(pick.uniform(0, 90), pick.uniform(0, 90), pick.uniform(0, 90))
        out.add("embers", lump.at(d * math.cos(a), d * math.sin(a), 0.665 - d * 0.35), glow=1.0)
    # The grate: a bent ring on three hooks, and bars.
    grate = Thing().add("steel", ring(0.20, 0.007, 28, 6), tint=DARK, wear=0.9)
    for k in range(-3, 4):
        half = math.sqrt(0.20 ** 2 - (k * 0.055) ** 2)
        grate.add("steel", tube([(k * 0.055, -half, 0), (k * 0.055 + 0.004, 0, -0.004 * abs(k)), (k * 0.055, half, 0)], 0.0055, 6), tint=DARK, wear=0.9)
    grate.add("steel", tube([(-0.20, 0, 0.009), (0.20, 0, 0.009)], 0.0055, 6), tint=DARK, wear=0.9)
    out.put(grate.rot(x=2.5, y=-2).at(z=0.828))
    for a in (0.4, 2.5, 4.6):
        c, s = math.cos(a), math.sin(a)
        out.add("steel", tube([(0.19 * c, 0.19 * s, 0.825), (0.245 * c, 0.245 * s, 0.838), (0.275 * c, 0.275 * s, 0.846), (0.281 * c, 0.281 * s, 0.81)], 0.005, 5), tint=DARK, wear=0.9)
    return out


@shared
def tread(wide, deep, step=0.075):
    """The raised lozenges of a deck plate. They stand on the ground plane."""
    lump = lathe([(0.024, 0), (0.014, 0.0028), (0, 0.0028)], 4).size(1, 0.36, 1)
    out, columns, rows = Thing(), int(wide / step), int(deep / step)
    for i in range(columns):
        for j in range(rows):
            place = ((i + 0.5) * wide / columns - wide / 2, (j + 0.5) * deep / rows - deep / 2, 0)
            out.add("steel", lump.rot(z=45 if (i + j) % 2 else -45).at(*place), key="lump", tint=(0.42, 0.41, 0.39), wear=0.9)
    return out


def life_bench():
    """Two old deck plates on two cut beams."""
    y, z = 0.45, 0.48
    out = Thing()
    front = box(1.80, 0.225, 0.034, 0.006, cuts=0.3).dented(0.006, 0.3, 2, lambda p: (p[:, 2] < 0) * 1.0)
    out.add("paint", front.at(0, -y / 2 + 0.1125, z - 0.020), tint=OCHRE, wear=0.95, dirt=0.8)
    out.add("rust", box(1.16, 0.205, 0.034, 0.006).at(-0.32, y / 2 - 0.1025, z - 0.020), tint=SLATE, wear=0.7, dirt=0.8)
    out.add("steel", box(0.615, 0.205, 0.030, 0.006).at(0.5925, y / 2 - 0.1025, z - 0.018), tint=(0.42, 0.41, 0.39), wear=0.7, dirt=0.85)
    out.put(tread(0.56, 0.17).at(0.5925, y / 2 - 0.1025, z - 0.003), tread(1.74, 0.18).at(0, -y / 2 + 0.1125, z - 0.003))
    side = [(-0.19, 0), (0.19, 0), (0.19, 0.035), (0.13, 0.07), (0.10, 0.36), (0.20, 0.405), (0.20, 0.442), (-0.20, 0.442), (-0.20, 0.405), (-0.10, 0.36), (-0.13, 0.07), (-0.19, 0.035)]
    hole = [(0.045 * math.cos(a), 0.215 + 0.09 * math.sin(a)) for a in np.linspace(0, 2 * math.pi, 12, endpoint=False)]
    for px in (-0.66, 0.66):
        out.add("paint", prism(side, 0.05, 0.004, holes=[hole]).rot(z=90).at(px), key="leg", tint=OXIDE, wear=0.75, dirt=0.9)
        out.add("steel", *[box(0.11, 0.36, 0.008, 0.002).at(px, 0, z_) for z_ in (0.004, 0.440)], key="flange", tint=DARK, wear=0.8)
        out.put(*[bolt(0.010, 0.007).at(px + sx * 0.035, sy * 0.13, z - 0.003) for sx in (-1, 1) for sy in (-1, 1)])
    out.add("steel", tube([(-0.66, 0, 0.20), (0.66, 0, 0.20)], 0.021, 10), tint=BARE, wear=0.6)
    return out.add("rubber", box(0.10, 0.232, 0.003, 0.001).at(-0.62, -y / 2 + 0.1125, z - 0.0015), tint=(0.20, 0.20, 0.19), rough=0.8)


def life_stool():
    """A machine's old seat on a pipe with four feet."""
    top = 0.48
    seat = lathe([(0, top - 0.075), (0.16, top - 0.075), (0.192, top - 0.062), (0.200, top - 0.035), (0.192, top - 0.010), (0.165, top), (0.06, top - 0.004), (0, top - 0.004)], 28)
    out = Thing().add("rubber", seat.dented(0.006, 0.09, 3), tint=(0.27, 0.13, 0.09), rough=0.55, wear=0.75, dirt=0.75, fine=1.2)
    out.add("steel", lathe([(0, top - 0.092), (0.15, top - 0.092), (0.168, top - 0.075), (0, top - 0.075)], 24), tint=DARK)
    out.add("rubber", box(0.05, 0.30, 0.003, 0.001).rot(z=28).at(0.03, 0.0, top + 0.0005), box(0.045, 0.20, 0.003, 0.001).rot(z=-50).at(0.05, 0.02, top + 0.002), tint=(0.42, 0.42, 0.41), rough=0.5)
    out.add("steel", lathe([(0.030, 0.10), (0.030, 0.24), (0.024, 0.245), (0.024, top - 0.09)], 14), tint=BARE, rough=0.3)
    out.add("paint", lathe([(0.0, 0.09), (0.045, 0.09), (0.045, 0.16), (0.034, 0.17), (0.030, 0.17)], 14), tint=OLIVE, wear=0.8)
    out.put(hand_wheel(0.030).rot(x=90).at(0.0, -0.046, 0.215))
    for a in range(4):
        out.add("paint", tube(smooth_path([(0.03, 0, 0.13), (0.09, 0, 0.125), (0.15, 0, 0.075), (0.178, 0, 0.022)], 3), 0.014, 8).rot(z=45 + 90 * a), key="foot", tint=OLIVE, wear=0.8, dirt=0.9)
        out.add("rubber", cylinder(0.021, 0.022, 10, 0.004).rot(z=45 + 90 * a).at(0.178 * math.cos((45 + 90 * a) * TURN), 0.178 * math.sin((45 + 90 * a) * TURN), 0.011), key="pad", tint=BLACK)
    return out.add("steel", ring(0.115, 0.007, 20, 6).at(z=0.105), tint=BARE)


@shared
def playing_card(kind=0, up=True):
    """A card that lies on the ground plane."""
    card = box(0.068, 0.104, 0.0016, 0).at(z=0.0008)
    return Thing().add("plastic", card.picture(f"card{kind % 4}" if up else "cardback", (0, 0, 1), (0, 1, 0)), tint=PAPER, rough=0.4, wear=0.1, dirt=0.1, fine=2.0)


@shared
def chip(kind=0):
    """A credit chip: a small metal bar with a notch and a coloured stripe."""
    tint = [(0.62, 0.52, 0.30), (0.55, 0.56, 0.57), (0.50, 0.32, 0.20)][kind % 3]
    body = prism([(-0.024, -0.011), (0.017, -0.011), (0.024, -0.004), (0.024, 0.011), (-0.024, 0.011)], 0.0045, 0.0008).rot(x=-90).at(z=0.00225)
    out = Thing().add("steel", body, tint=tint, rough=0.25, wear=0.3, fine=2.5)
    return out.add("paint", box(0.007, 0.0225, 0.0052, 0).at(-0.012, 0, 0.0026), tint=[OXIDE, TEAL, CREAM][kind % 3], fine=2.5)


def life_bucket():
    """A cleaner's bucket on four wheels, wide enough for the head of a broom
    along X, with dirty water and a wringer at one end."""
    x, y, z, foot = 0.44, 0.17, 0.21, 0.035
    out = Thing()
    outer = [(-x / 2 + 0.03, -y / 2), (x / 2 - 0.03, -y / 2), (x / 2, -y / 2 + 0.03), (x / 2, y / 2 - 0.03), (x / 2 - 0.03, y / 2), (-x / 2 + 0.03, y / 2), (-x / 2, y / 2 - 0.03), (-x / 2, -y / 2 + 0.03)]
    corners = outer + outer[:1]
    walls = [bar((*a, foot + z / 2), (*b, foot + z / 2), 0.008, z) for a, b in zip(corners, corners[1:])]
    out.add("plastic", *walls, tint=OCHRE, rough=0.55, wear=0.6, dirt=0.75)
    out.add("plastic", box(x - 0.02, y - 0.01, 0.012, 0).at(z=foot + 0.006), key="floor", tint=OCHRE, dirt=1.0)
    out.add("plastic", *[bar((*a, foot + z), (*b, foot + z), 0.018, 0.012) for a, b in zip(corners, corners[1:])], key="rim", tint=OCHRE, wear=0.8, dirt=0.6)
    out.add("plastic", box(x - 0.03, y - 0.02, 0.003, 0).at(z=foot + 0.085), key="water", tint=(0.10, 0.09, 0.07), rough=0.06, wear=0.0, dirt=0.3)
    for sx in (-1, 1):
        for sy in (-1, 1):
            out.add("rubber", cylinder(0.022, 0.016, 12).rot(x=90).at(sx * (x / 2 - 0.05), sy * (y / 2 - 0.012), 0.022), key="wheel", tint=(0.09, 0.09, 0.09))
    # The bail lies on the rim.
    out.add("steel", tube([(-x / 2 + 0.06, -y / 2 - 0.008, foot + z - 0.02), (-x / 2 + 0.1, -y / 2 - 0.03, foot + z + 0.012), (x / 2 - 0.1, -y / 2 - 0.03, foot + z + 0.012), (x / 2 - 0.06, -y / 2 - 0.008, foot + z - 0.02)], 0.004, 8), key="bail", tint=BARE, wear=0.5)
    return out


def life_cardtable():
    """The cover of a big machine on one foot, with a game on it."""
    top, half, cut = 0.74, 0.55, 0.17
    out = Thing()
    outline = [(half, -half + cut), (half, half - cut), (half - cut, half), (-half + cut, half), (-half, half - cut), (-half, -half + cut), (-half + cut, -half), (half - cut, -half)]
    slab = prism(outline, 0.042, 0.008, 2).rot(x=-90).at(z=top - 0.021)
    slab.picture("mark2", (0, 0, 1), (0, 1, 0), box=(-0.44, -0.40, 0.02, -0.17), near=0.99)
    out.add("paint", slab, tint=TEAL, wear=0.72, dirt=0.75, fine=1.2)
    rim = [(half - 0.03, -half + cut + 0.012), (half - 0.03, half - cut - 0.012), (half - cut - 0.012, half - 0.03), (-half + cut + 0.012, half - 0.03), (-half + 0.03, half - cut - 0.012), (-half + 0.03, -half + cut + 0.012), (-half + cut + 0.012, -half + 0.03), (half - cut - 0.012, -half + 0.03)]
    out.add("steel", *[bar((*a, top - 0.062), (*b, top - 0.062), 0.012, 0.045) for a, b in zip(rim, rim[1:] + rim[:1])], tint=DARK, wear=0.8)
    # The cover's old openings, closed with plates.
    out.add("steel", cylinder(0.105, 0.004, 24, 0.0012).at(0.31, 0.27, top + 0.0005), tint=(0.40, 0.39, 0.37), dirt=0.85)
    out.put(*[bolt(0.007, 0.0035).at(0.31 + 0.088 * math.cos(a), 0.27 + 0.088 * math.sin(a), top + 0.002) for a in np.linspace(0.3, 6.58, 6, endpoint=False)])
    out.put(*[bolt(0.008, 0.004).at(px * (half - 0.05), py * (half - 0.05), top) for px, py in ((1, -0.55), (1, 0.55), (-1, -0.55), (-1, 0.55), (0.55, 1), (-0.55, 1), (0.55, -1), (-0.55, -1))])
    # The foot is a pipe that is bolted to the ground.
    out.add("steel", *[bar((0, 0, 0.665), (sx * 0.44, sy * 0.44, 0.69), 0.03, 0.045) for sx in (-1, 1) for sy in (-1, 1)], key="arm", tint=DARK)
    out.add("paint", lathe([(0.10, 0.0), (0.10, 0.012), (0.082, 0.016), (0.070, 0.045), (0.062, 0.05), (0.062, 0.36), (0.070, 0.365), (0.070, 0.40), (0.062, 0.405), (0.062, 0.60), (0.085, 0.62), (0.16, 0.655), (0.16, 0.70)], 22).wrapped("hazard", 0.42, 0.52, 2), tint=SLATE, wear=0.75, dirt=0.9)
    out.put(*[bolt(0.008, 0.008).at(0.09 * math.cos(a), 0.09 * math.sin(a), 0.013) for a in (0.4, 1.97, 3.54, 5.11)])
    # The game: two rows of open cards, the pile, and each player's chips.
    pick = dice(8)
    for n, (px, py) in enumerate([(-0.115, 0.05), (-0.04, 0.052), (0.036, 0.048), (0.112, 0.053), (-0.075, -0.055), (0.0, -0.058)]):
        out.put(playing_card(n).rot(z=pick.uniform(-9, 9)).at(px, py, top + 0.0003))
    for n in range(5):
        out.put(playing_card(0, False).rot(z=12 + pick.uniform(-5, 5)).at(0.13, -0.075, top + 0.0003 + 0.0016 * n))
    for px, py, count in ((-0.02, -0.21, 5), (0.24, 0.02, 4), (0.02, 0.21, 3), (-0.26, 0.03, 6)):
        for n in range(count):
            away = 0.0 if n < 3 else 0.045
            out.put(chip(n + count).rot(z=pick.uniform(0, 180)).at(px + away * pick.uniform(-1, 1), py + away * pick.uniform(-1, 1), top + (0.0046 * n if n < 3 else 0.0002)))
    out.put(mug().at(-0.37, 0.27, top), mug((0.40, 0.36, 0.30)).rot(z=60).at(0.40, -0.20, top), bottle(1).at(-0.30, -0.34, top))
    return out


@shared
def slotted_post(high):
    """An angle of steel with a row of slots, along Z, its corner at the
    origin and its two flanges toward +X and +Y."""
    slots = [[(0.014, z), (0.024, z), (0.024, z + 0.03), (0.014, z + 0.03)] for z in np.arange(0.06, high - 0.06, 0.115)]
    flange = prism([(0, 0), (0.036, 0), (0.036, high), (0, high)], 0.003, 0.0, holes=slots)
    return Thing().add("paint", flange.at(y=0.0015), flange.rot(z=90).at(x=0.0015), key="flange", tint=SLATE, wear=0.75, dirt=0.7)


def life_shelf():
    """A goods shelf of slotted steel, full of small things."""
    wide, deep, high = 1.20, 0.36, 1.98
    out = Thing()
    for px, py, turn in ((-1, 0, 0), (1, 0, 90), (1, 1, 180), (-1, 1, 270)):
        out.put(slotted_post(high).rot(z=turn).at(px * wide / 2, py * deep, 0))
        out.add("rubber", box(0.05, 0.05, 0.02, 0.004).at(px * (wide / 2 - 0.02), 0.02 + py * (deep - 0.04), 0.010), key="foot", tint=BLACK)
    boards = (0.35, 1.00, 1.35, 1.70)
    for n, z in enumerate(boards):
        board = box(wide - 0.010, deep - 0.010, 0.028, 0.004, cuts=0.3).dented(0.010, 0.35, n, lambda p: (p[:, 2] < 0) * 1.0)
        out.add("rust" if n == 1 else "paint", board.at(0, deep / 2, z - 0.014), tint=(OLIVE, CREAM, OLIVE, SLATE)[n], wear=0.7, dirt=0.8)
        out.put(*[bolt(0.007, 0.005).rot(x=90).at(s * (wide / 2 - 0.019), 0.0, z - 0.014) for s in (-1, 1)])
    out.add("steel", bar((-0.57, deep - 0.004, 0.36), (0.57, deep - 0.004, 1.66), 0.022, 0.003, up=(0, 1, 0)), bar((0.57, deep - 0.007, 0.36), (-0.57, deep - 0.007, 1.66), 0.022, 0.003, up=(0, 1, 0)), key="stay", tint=DARK)
    pick = dice(21)
    small = (lambda k: (tin(k), 0.084, 0.084), lambda k: (tin(k, 0.050, 0.075), 0.10, 0.10), lambda k: (bottle(k), 0.068, 0.068), lambda k: (bottle(k, 0.030, 0.20), 0.06, 0.06),
             lambda k: (carton(0.16, 0.12, 0.10, k), 0.16, 0.12), lambda k: (carton(0.11, 0.09, 0.15, k), 0.11, 0.09), lambda k: (case(0.24, 0.16, 0.14, (OLIVE, TEAL, OXIDE)[k % 3], k % 4), 0.25, 0.18))
    for n, z in enumerate(boards):
        for behind in (0, 1):
            x = -wide / 2 + 0.05
            while x < wide / 2 - 0.10:
                goods_, across, thick = small[pick.randrange(len(small) if n else 5)](pick.randrange(6))
                if x + across > wide / 2 - 0.045:
                    break
                away = pick.uniform(0.012, 0.030) + thick / 2 if not behind else deep - 0.03 - thick / 2
                if not behind or pick.random() < 0.6:
                    out.put(goods_.rot(z=pick.uniform(-4, 4) if across > 0.1 else pick.uniform(0, 360)).at(x + across / 2, away, z))
                x += across + pick.uniform(0.012, 0.045)
    # The lowest board stands high enough for bigger things under it.
    out.put(case(0.44, 0.30, 0.26, OXIDE, 3).at(-0.31, deep / 2, 0), case(0.36, 0.28, 0.20, OLIVE, 1).rot(z=3).at(0.18, deep / 2, 0), gas_bottle(0.07, 0.25, OCHRE).at(0.46, deep / 2, 0))
    return out
