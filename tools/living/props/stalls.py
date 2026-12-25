"""The food stand and the trader's stand."""
import math

import numpy as np

from cloths import flutter
from goods import *
from kit import *

POST = 0.045
# How far from the middle of the food stand its posts are. A guest leans on
# the counter with the elbows out on each side of the one in the middle.
SIDE = 1.5


@shared
def corrugated(wide, high, tint=SLATE, wave=0.09, deep=0.011, surface="paint", wear=0.7):
    """A sheet of corrugated metal in the plane y 0, its lower left corner at
    the origin."""
    steps = int(wide / wave) * 4
    front = grid(2, steps + 1, lambda u, v: (u * wide, deep * [0, 1, 1, 0][int(round(u * steps)) % 4], v * high))
    points = front.reshape(-1, 3)
    c = steps + 1
    faces = [(i, i + 1, c + i + 1, c + i) for i in range(steps)]
    shape = Shape(points, faces, [[(points[k][0], points[k][2]) for k in f] for f in faces])
    behind = shape.at(y=0.002).back()
    return Thing().add(surface, shape, behind, key="wave", tint=tint, wear=wear, dirt=0.85)


@shared
def hotplate():
    """A griddle on a box with two knobs. Its wires glow under the plate."""
    out = Thing().add("paint", box(0.56, 0.34, 0.075, 0.008, inset=("f", 0.015, 0.004)).at(z=0.0475), tint=CREAM, wear=0.75, dirt=0.95)
    out.add("steel", box(0.60, 0.37, 0.014, 0.004).at(z=0.118), tint=(0.20, 0.19, 0.185), rough=0.35, wear=0.6, dirt=0.7)
    out.add("steel", box(0.60, 0.010, 0.045, 0.003).at(0, 0.185, 0.14), *[box(0.010, 0.30, 0.03, 0.003).at(s * 0.30, 0.035, 0.133) for s in (-1, 1)], tint=(0.3, 0.29, 0.28), rough=0.4)
    out.add("glow", *[tube([(-0.25, y, 0.098), (0.25, y, 0.098)], 0.007, 6) for y in (-0.14, -0.09, 0.09, 0.14)], key="wire", tint=HOT, glow=0.75)
    for px in (-0.18, 0.18):
        out.add("rubber", cylinder(0.022, 0.024, 12).rot(x=90).at(px, -0.182, 0.045), key="knob", tint=BLACK)
        out.add("steel", box(0.004, 0.003, 0.016, 0).at(px, -0.1955, 0.052), key="pointer", tint=CREAM)
    out.add("glow", cylinder(0.006, 0.006, 8, 0.001).rot(x=90).at(0, -0.171, 0.045), tint=HOT, glow=0.6)
    return out.add("rubber", *[cylinder(0.018, 0.012, 8).at(sx * 0.24, sy * 0.13, 0.006) for sx in (-1, 1) for sy in (-1, 1)], key="foot", tint=BLACK)


@shared
def skewer(kind=0):
    """Food on a stick, along X."""
    pick = dice(kind)
    out = Thing().add("board", tube([(-0.13, 0, 0), (0.13, 0, 0)], 0.0022, 3), tint=(0.5, 0.4, 0.24))
    for k in range(5):
        lump = lathe([(0, -0.015), (0.015, -0.007), (0.015, 0.007), (0, 0.015)], 6).dented(0.010, 0.02, k + kind * 9)
        out.add("plastic", lump.rot(y=90).at(-0.075 + k * 0.032, 0, 0.002), tint=[(0.42, 0.20, 0.09), (0.50, 0.30, 0.10), (0.30, 0.13, 0.07)][pick.randrange(3)], rough=0.38, wear=0.1, dirt=0.5)
    return out


@shared
def dumpling(kind=0):
    folds = lathe([(0.026, 0), (0.033, 0.012), (0.027, 0.026), (0.011, 0.036), (0, 0.043)], 7).dented(0.007, 0.02, kind)
    return Thing().add("plastic", folds, tint=(0.70, 0.62, 0.45), rough=0.45, wear=0.1, dirt=0.35)


@shared
def tray(wide=0.36, deep=0.24):
    return Thing().add("steel", lathe([(0, 0), (0.62, 0), (0.70, 0.022), (0.715, 0.022), (0.715, 0.026), (0.695, 0.026), (0.615, 0.004), (0, 0.004)], 4, 0.5).size(wide * 0.99, deep * 0.99, 1), tint=(0.46, 0.45, 0.43), rough=0.32, dirt=0.6)


@shared
def tool(kind=0):
    """A cook's tool that hangs from its ring at the origin."""
    out = Thing().add("steel", tube([(0, 0, 0), (0, 0, -0.2)], 0.0045, 5), ring(0.011, 0.0025, 8, 4).rot(x=90).at(z=0.011), tint=BARE, rough=0.35)
    head = [lambda: lathe([(0, -0.035), (0.02, -0.03), (0.036, -0.012), (0.04, 0.004), (0.037, 0.004), (0.018, -0.024), (0, -0.029)], 9).rot(x=70).at(0, -0.022, -0.22), lambda: box(0.075, 0.0025, 0.10, 0.001).at(z=-0.245), lambda: prism([(-0.028, 0), (0.028, 0), (0.03, -0.09), (0.018, -0.09), (0.016, -0.03), (0.006, -0.03), (0.006, -0.09), (-0.006, -0.09), (-0.006, -0.03), (-0.016, -0.03), (-0.018, -0.09), (-0.03, -0.09)], 0.003, 0).at(z=-0.19)][kind % 3]()
    return out.add("steel", head, tint=BARE, rough=0.35).add("rubber", box(0.016, 0.012, 0.09, 0.004).at(z=-0.055), tint=OXIDE, rough=0.6)


def stall_frame():
    """Four posts, the rails between them and a sloping roof."""
    out = Thing()
    for sx in (-1, 1):
        for sy, top in ((-1, 2.485), (1, 2.365)):
            out.add("paint", box(POST, POST, top, 0.006).at(sx * SIDE, sy * 0.66, top / 2), key=f"post{sy}", tint=SLATE, wear=0.72, dirt=0.8)
            out.add("steel", box(0.12, 0.12, 0.008, 0.002).at(sx * SIDE, sy * 0.66, 0.004), key="shoe", tint=DARK)
            out.put(*[bolt(0.008, 0.007).at(sx * SIDE + ax * 0.044, sy * 0.66 + ay * 0.044, 0.008) for ax, ay in ((-1, -1), (1, 1))])
        out.add("steel", bar((sx * SIDE, -0.66, 2.46), (sx * SIDE, 0.66, 2.34), 0.035, 0.035), key="side rail", tint=DARK)
        out.add("steel", bar((sx * SIDE, -0.60, 1.9), (sx * SIDE, -0.25, 2.40), 0.022, 0.006), key="brace", tint=DARK)
    out.add("steel", bar((-SIDE, -0.66, 2.49), (SIDE, -0.66, 2.49), 0.04), bar((-SIDE, 0.66, 2.36), (SIDE, 0.66, 2.36), 0.04), key="long rail", tint=DARK)
    # The roof is three sheets that lie over each other.
    slope = math.degrees(math.atan2(0.12, 1.32))
    for n, (x, wide, tint) in enumerate(((-1.62, 1.14, SLATE), (-0.55, 1.1, OXIDE), (0.46, 1.16, SLATE))):
        sheet_ = corrugated(wide, 1.55, tint, surface="rust" if n == 1 else "paint", wear=0.45 if n == 1 else 0.75)
        out.put(sheet_.rot(x=-90).rot(x=-slope).rot(z=0).at(x, -0.78, 2.535 + 0.006 * (n % 2)))
    return out


def stall_front():
    """The counter: its frame, its worn front and its top."""
    out = Thing()
    top = box(2 * SIDE + 0.06, 0.44, 0.045, 0.008, 2, cuts=0.33)
    out.add("steel", top.at(0, -0.48, 1.02 - 0.0225), tint=(0.52, 0.51, 0.49), rough=0.36, wear=0.05, dirt=0.6, fine=1.3)
    out.add("steel", box(2 * SIDE + 0.02, 0.012, 0.07, 0.003).at(0, -0.692, 0.945), tint=DARK, wear=0.7)
    # Three plates that never belonged together.
    out.put(corrugated(1.21, 0.90, TEAL).at(-1.475, -0.652, 0.03))
    plate = box(0.72, 0.014, 0.88, 0.004, inset=("f", 0.035, 0.004))
    plate.picture("mark3", box=(-0.29, -0.1, 0.29, 0.19))
    out.add("paint", plate.at(0.10, -0.655, 0.475), tint=OCHRE, wear=0.8, dirt=0.9, fine=1.2)
    out.add("rust", box(0.98, 0.010, 0.86, 0.003).at(0.97, -0.652, 0.47), tint=CREAM, wear=0.55, dirt=0.9, fine=1.2)
    out.add("rust", box(0.36, 0.008, 0.30, 0.003).rot(y=4).at(0.72, -0.662, 0.27), tint=TEAL, wear=0.3)
    for x in (-0.255, 0.465, 1.465, -1.465):
        out.add("steel", box(0.04, 0.03, 0.93, 0.004).at(x, -0.64, 0.475), key="stud", tint=DARK, wear=0.8)
    for x0, x1, zs, y in ((-0.22, 0.42, (0.075, 0.875), -0.662), (0.51, 1.43, (0.075, 0.86), -0.657), (0.57, 0.87, (0.14, 0.40), -0.666)):
        for z in zs:
            out.put(row(bolt(0.009, 0.005).rot(x=90), (x0, y, z), (x1, y, z), 4 if x1 - x0 > 0.4 else 2))
    # A foot rail for the customers.
    out.add("steel", tube([(-1.47, -0.76, 0.17), (1.47, -0.76, 0.17)], 0.018, 10), tint=BARE, rough=0.4)
    out.add("steel", *[bar((x, -0.76, 0.17), (x, -0.65, 0.19), 0.03, 0.006) for x in (-1.3, 0.05, 1.3)], key="hook", tint=DARK)
    return out


def stall_inside():
    """The low back wall with its shelves, a side wall, and the machines under
    the counter."""
    out = Thing()
    out.put(corrugated(2.94, 1.02, SLATE).rot(z=180).at(1.47, 0.672, 0.03))
    out.add("steel", box(2.94, 0.03, 0.04, 0.004).at(0, 0.655, 1.065), tint=DARK)
    for z in (1.22, 1.62):
        out.add("steel", box(2.9, 0.17, 0.014, 0.003).at(0, 0.60, z), key="board", tint=(0.42, 0.41, 0.40), dirt=0.8)
        out.add("steel", *[bar((x, 0.66, z - 0.12), (x, 0.53, z - 0.007), 0.02, 0.005) for x in (-1.3, 0, 1.3)], key="bracket", tint=DARK)
    pick = dice(11)
    for z, count in ((1.227, 18), (1.627, 16)):
        x = -1.38
        for _ in range(count):
            kind = pick.randrange(6)
            goods_ = pick.choice((lambda: tin(kind), lambda: tin(kind, 0.052, 0.075), lambda: bottle(kind), lambda: bottle(kind, 0.028, 0.19), lambda: carton(0.13, 0.11, 0.10, kind)))()
            out.put(goods_.rot(z=pick.uniform(-25, 25)).at(x + 0.05, 0.595 + pick.uniform(-0.02, 0.02), z))
            x += pick.uniform(0.115, 0.20)
    # One side is closed with a worn plate. The cook goes in at the other.
    out.add("paint", box(0.010, 1.24, 0.94, 0.003, inset=("lr", 0.05, 0.003)).at(-SIDE - 0.005, 0, 0.52), tint=OXIDE, wear=0.8, dirt=0.9)
    out.put(gas_bottle().at(-1.25, 0.45, 0), gas_bottle(0.09, 0.42, OCHRE).at(-1.02, 0.50, 0))
    out.put(wires([[(-1.25, 0.40, 0.6), (-1.32, 0.20, 0.75), (-1.3, -0.1, 0.55), (-1.0, -0.33, 0.9), (-0.85, -0.36, 1.07)]], 0.008, ((0.45, 0.13, 0.07),), 5, 3))
    out.put(case(0.44, 0.30, 0.34, TEAL, 2).at(0.95, 0.44, 0), case(0.34, 0.24, 0.22, OLIVE).rot(z=8).at(0.93, 0.45, 0.36))
    return out


def stall_goods():
    """What stands on the counter and hangs over it. The open pot, the tray
    and the free spot for a guest's bowl beside them (0.05, -0.5) are where
    the cook's hands go in `counter_work` and `counter_serve`."""
    out = Thing()
    z = 1.02
    out.put(hotplate().at(-0.76, -0.47, z), pot(0.15, 0.17, True).at(-0.93, -0.45, z + 0.125))
    out.put(skewer(0).rot(z=82).at(-0.66, -0.47, z + 0.14), skewer(1).rot(z=88).at(-0.60, -0.47, z + 0.14), skewer(2).rot(z=95).at(-0.54, -0.48, z + 0.14))
    out.put(pot(0.155, 0.18, False).at(-0.25, -0.45, z))
    for n in range(6):
        out.put(bowl(0).rot(z=n * 40, x=1.5 * (n % 2)).at(0.60 + 0.003 * (n % 3), -0.40, z + 0.017 * n))
    for n in range(4):
        out.put(bowl(1, 0.062, 0.05).rot(z=n * 55).at(0.76, -0.38, z + 0.016 * n))
    out.put(tray().at(0.30, -0.40, z))
    for n, (x, y, up) in enumerate([(-0.10, -0.06, 0), (-0.03, -0.06, 0), (0.04, -0.06, 0), (0.11, -0.055, 0), (-0.09, 0.02, 0), (-0.02, 0.02, 0), (0.05, 0.02, 0), (0.12, 0.03, 0), (-0.05, -0.02, 0.03), (0.03, -0.02, 0.03), (0.09, -0.01, 0.03)]):
        out.put(dumpling(n % 3).rot(z=n * 50).at(0.30 + x, -0.40 + y, z + 0.005 + up))
    for n, (x, y, kind) in enumerate([(0.93, -0.36, 0), (1.01, -0.37, 1), (1.09, -0.35, 2), (0.97, -0.46, 4), (1.16, -0.42, 3)]):
        out.put(bottle(kind, *((0.034, 0.24) if n % 2 else (0.030, 0.20))).rot(z=n * 70).at(x, y, z))
    for n, (x, y) in enumerate([(1.36, -0.36), (1.44, -0.37), (1.40, -0.31)]):
        out.put(mug().rot(z=n * 40).at(x, y, z))
    out.put(tin(3, 0.05, 0.13).at(-1.40, -0.34, z), tin(1).at(-1.29, -0.32, z))
    # Sticks in a tin.
    pick = dice(5)
    for _ in range(9):
        out.add("board", tube([(-1.40, -0.34, z + 0.05), (-1.40 + pick.uniform(-0.05, 0.05), -0.34 + pick.uniform(-0.05, 0.05), z + 0.25)], 0.0025, 4), key="stick", tint=(0.5, 0.4, 0.24))
    # A bar of tools behind the counter's roof edge.
    out.add("steel", tube([(-0.75, -0.30, 2.02), (0.05, -0.30, 2.02)], 0.006, 6), tint=DARK)
    out.add("steel", *[tube([(x, -0.30, 2.02), (x, -0.32, 2.44)], 0.003, 4) for x in (-0.74, 0.04)], key="wire up", tint=DARK)
    out.put(*[tool(n).at(x, -0.30, 2.0) for n, x in enumerate((-0.62, -0.48, -0.36, -0.22, -0.09))])
    # Dried roots on a string.
    for n in range(7):
        root = lathe([(0, -0.045), (0.012, -0.03), (0.020, 0.0), (0.012, 0.022), (0, 0.03)], 8).dented(0.012, 0.03, n)
        out.add("board", root.rot(x=(-1) ** n * 25, z=n * 50).at(1.05 + 0.012 * (-1) ** n, -0.42, 2.05 + n * 0.045), tint=(0.46, 0.26, 0.12) if n % 3 else (0.42, 0.14, 0.09), fine=1.3)
    out.add("board", tube([(1.05, -0.42, 2.0), (1.05, -0.42, 2.45)], 0.003, 4), tint=(0.42, 0.37, 0.27))
    return out


def stall_sign():
    """The lit sign on the roof edge, on two legs and with its own cable."""
    out = Thing()
    body = box(1.62, 0.09, 0.38, 0.010, 2, inset=("f", 0.018, 0.010))
    out.add("paint", body, tint=SLATE, wear=0.6)
    front = Shape([(-0.785, -0.0355, -0.165), (0.785, -0.0355, -0.165), (0.785, -0.0355, 0.165), (-0.785, -0.0355, 0.165)], [(0, 1, 2, 3)])
    out.add("screen", front.picture("sign"), glow=0.85, fine=1.6)
    sign = out.rot(x=-5).at(0.10, -0.74, 2.79)
    more = Thing()
    for x in (-0.55, 0.75):
        more.add("steel", bar((x, -0.70, 2.50), (x, -0.70, 2.64), 0.03), key="leg", tint=DARK)
        more.add("steel", bar((x, -0.69, 2.80), (x, -0.25, 2.55), 0.02, 0.006), key="stay", tint=DARK)
    return sign.put(more, wires([[(0.7, -0.69, 2.76), (0.86, -0.60, 2.62), (1.05, -0.62, 2.57), (1.47, -0.62, 2.50), (1.475, -0.625, 2.2), (1.475, -0.63, 1.6), (1.475, -0.62, 1.06)], [(-0.60, -0.62, 2.44), (0.0, -0.61, 2.42), (0.6, -0.62, 2.44), (1.47, -0.62, 2.43)]], 0.008, (BLACK, (0.35, 0.33, 0.28)), 5, 3))


def stall_awning():
    """The cloth over the customers, on two bent arms. Its edge hangs free."""
    rows, columns, wide = 9, 43, 3.12
    back, front, bar_at = (-0.70, 2.485), (-1.30, 2.35), 5

    def flat(u, v):
        n = v * (rows - 1)
        x = (u - 0.5) * wide
        if n <= bar_at:
            t = n / bar_at
            return x, back[0] + (front[0] - back[0]) * t, back[1] + (front[1] - back[1]) * t
        scallop = 0.75 + 0.25 * abs(math.sin(u * math.pi * 9))
        return x, front[0] - 0.004, front[1] - (n - bar_at) / (rows - 1 - bar_at) * 0.17 * scallop

    fallen = draped(grid(rows, columns, flat), lambda j, i: j == 0 or (j == bar_at and i % 4 == 0), frames=30, stiff=12, shrink=-0.015)
    free = lambda p: 0.10 * np.clip((front[1] - p[:, 2]) / 0.16, 0, 1) ** 1.5  # noqa: E731
    out = Thing().cloth(fallen, 0.005, tint=(0.4, 0.1, 0.05), picture=("awning",), dirt=0.6, rough=0.85, wind=flutter(free, (0.1, -1, 0.25), 1))
    out.add("steel", tube([(-1.56, -1.292, 2.326), (1.56, -1.292, 2.326)], 0.011, 7), tint=BARE)
    for x in (-SIDE, 0.0, SIDE):
        out.add("steel", tube(smooth_path([(x, -0.69, 2.08), (x, -0.95, 2.13), (x, -1.22, 2.25), (x, -1.29, 2.32)], 2), 0.010, 6), key="arm", tint=BARE)
    return out


def life_stall():
    lamps = [hanging_lamp(0.40, 0.13, tint).at(x, -0.55, 2.47) for x, tint in ((-0.85, OLIVE), (0.0, OXIDE), (0.85, OLIVE))]
    return Thing().put(stall_frame(), stall_front(), stall_inside(), stall_goods(), stall_sign(), stall_awning(), *lamps)


@shared
def sensor_head():
    """The head of some old machine: a drum with three eyes."""
    out = Thing().add("paint", lathe([(0, 0), (0.075, 0), (0.092, 0.012), (0.095, 0.07), (0.088, 0.115), (0.060, 0.145), (0.022, 0.155), (0, 0.155)], 18), tint=CREAM, wear=0.8, dirt=0.8, fine=1.4)
    for a, z, r in ((-90, 0.065, 0.024), (-48, 0.075, 0.015), (-128, 0.05, 0.012)):
        eye = lathe([(r, 0), (r * 1.05, 0.014), (r * 0.85, 0.018), (r * 0.7, 0.010), (0, 0.013)], 12).rot(x=90).rot(z=a + 90).at(0.090 * math.cos(a * TURN), 0.090 * math.sin(a * TURN), z)
        out.add("plastic", eye, key=f"eye{r}", tint=(0.06, 0.06, 0.07), rough=0.12, wear=0.3)
    out.add("steel", tube([(0.03, 0.02, 0.14), (0.035, 0.03, 0.23)], 0.004, 6), cylinder(0.008, 0.016, 8).at(0.035, 0.03, 0.235), tint=DARK)
    return out.put(wires([[(0.02, 0.06, 0.02), (0.05, 0.13, 0.01), (0.13, 0.15, 0.007), (0.18, 0.10, 0.006)], [(-0.02, 0.06, 0.02), (-0.03, 0.14, 0.008), (0.03, 0.19, 0.006)]], 0.0045, (OXIDE, BLACK), 5, 3))


@shared
def power_cell(tint=TEAL):
    out = Thing().add("paint", lathe([(0, 0), (0.032, 0), (0.034, 0.004), (0.034, 0.03), (0.030, 0.034), (0.030, 0.115), (0.034, 0.119), (0.034, 0.145), (0.028, 0.150), (0, 0.150)], 14).wrapped("hazard", 0.045, 0.075, 1), tint=tint, wear=0.6, fine=1.5)
    return out.add("steel", cylinder(0.010, 0.018, 8).at(z=0.158), tint=BARE)


@shared
def bin_of_bolts(seed=0, tint=OXIDE):
    """An open metal tray with nuts and bolts in it."""
    x, y, z = 0.22, 0.16, 0.055
    out = Thing().add("paint", *[box(x, 0.005, z, 0.001).at(0, s * (y / 2 - 0.0025), z / 2) for s in (-1, 1)], *[box(0.005, y - 0.01, z, 0.001).at(s * (x / 2 - 0.0025), 0, z / 2) for s in (-1, 1)], tint=tint, wear=0.75)
    out.add("steel", box(x - 0.01, y - 0.01, 0.010, 0.0, cuts=0.04).dented(0.012, 0.03, seed).at(z=0.018), tint=(0.22, 0.21, 0.20), dirt=0.9)
    pick = dice(seed)
    for _ in range(20):
        screw = bolt(0.0105, 0.010) if pick.random() < 0.6 else screw_()
        out.put(screw.rot(pick.uniform(-60, 60), pick.uniform(-60, 60), pick.uniform(0, 360)).at(pick.uniform(-0.09, 0.09), pick.uniform(-0.06, 0.06), pick.uniform(0.024, 0.036)))
    return out


@shared
def screw_():
    return Thing().add("steel", cylinder(0.0045, 0.045, 5, 0.001).rot(x=90), lathe([(0.009, 0), (0.009, 0.007), (0, 0.007)], 6).rot(x=90).at(y=-0.022), tint=BARE)


def arm_lamp():
    """A lamp on an arm with a joint, clamped to the table's edge. Its light
    stands under the shade."""
    out = Thing().add("steel", box(0.05, 0.05, 0.07, 0.004).at(0, 0, -0.02), cylinder(0.016, 0.02, 10).at(z=0.024), tint=DARK)
    elbow, tip = (0.02, 0.10, 0.36), (-0.12, -0.14, 0.60)
    for off in (-0.009, 0.009):
        out.add("steel", tube([(off, 0, 0.03), (elbow[0] + off, elbow[1], elbow[2])], 0.0045, 6), tube([(elbow[0] + off, elbow[1], elbow[2]), (tip[0] + off, tip[1], tip[2])], 0.0045, 6), tint=BARE)
    out.add("steel", cylinder(0.017, 0.030, 12).rot(y=90).at(*elbow), tint=DARK)
    shade = lathe([(0.0, 0.050), (0.022, 0.048), (0.030, 0.030), (0.036, 0.0), (0.078, -0.060), (0.080, -0.066), (0.074, -0.064), (0.030, -0.004), (0, -0.002)][::-1], 16)
    head = Thing().add("paint", shade, tint=OXIDE, wear=0.65).add("glow", lathe([(0, -0.062), (0.018, -0.056), (0.028, -0.038), (0.022, -0.016), (0.012, -0.003)], 10), tint=WARM, glow=0.9)
    out.put(head.rot(x=-10, y=14).at(tip[0], tip[1], tip[2] - 0.045))
    return out.put(wires([[(0.0, 0.02, 0.0), (0.03, 0.06, 0.18), (0.035, 0.11, 0.35), (-0.02, 0.02, 0.44), (-0.11, -0.12, 0.62)], [(0, 0.02, -0.02), (0.02, 0.05, -0.30), (0.03, 0.03, -0.70), (0.08, 0.10, -0.89)]], 0.004, (BLACK,), 5, 4))


def life_stand():
    """A trader's table with machine parts, tools and small boxes."""
    top = 0.90
    out = Thing()
    for y, x, w, tint in ((-0.175, 0, 1.80, (0.42, 0.33, 0.22)), (0.175, 0, 1.80, (0.36, 0.30, 0.22))):
        out.add("board", box(w, 0.345, 0.030, 0.004, cuts=0.3).at(x, y, top - 0.015), tint=tint, wear=0.7, dirt=0.8, fine=1.2)
    for s in (-1, 1):
        out.put(leg_channel(0.87, 0.05, 0.03, SLATE).rot(z=0).at(s * 0.84, -0.33, 0), leg_channel(0.87, 0.05, 0.03, SLATE).rot(z=180).at(s * 0.84, 0.33, 0))
        out.add("paint", bar((s * 0.84, -0.30, 0.20), (s * 0.84, 0.30, 0.20), 0.030), bar((s * 0.84, -0.32, 0.855), (s * 0.84, 0.32, 0.855), 0.030), key="cross", tint=SLATE, wear=0.7)
        out.put(*[bolt(0.008, 0.004).at(s * 0.84, y, top) for y in (-0.27, -0.07, 0.10, 0.28)])
    out.add("steel", bar((-0.84, 0.30, 0.22), (0.84, 0.30, 0.80), 0.022, 0.004, up=(0, 1, 0)), tint=DARK)
    out.add("rust", box(1.62, 0.56, 0.010, 0.002, cuts=0.3).dented(0.012, 0.3, 3).at(0, 0, 0.222), tint=SLATE, wear=0.6, dirt=1.0)
    # A cloth over the front edge, with the trader's own mark.
    points = grid(12, 21, lambda u, v: ((u - 0.5) * 1.16 + 0.12, -0.10 - 0.262 * min(v / 0.45, 1), top + 0.004) if v <= 0.45 else ((u - 0.5) * 1.16 + 0.12 + 0.01 * math.sin(u * 30) * v, -0.362 - 0.018 * (1 + math.sin(u * 23 + 1)) * (v - 0.45) / 0.55, top + 0.004 - (v - 0.45) / 0.55 * (0.36 + 0.02 * math.sin(u * 14))))
    points[:, :, 2] += np.where(points[:, :, 1] > -0.355, 0.002 * np.sin(points[:, :, 0] * 40) + 0.002, 0)
    free = lambda p: 0.05 * np.clip((0.86 - p[:, 2]) / 0.3, 0, 1)  # noqa: E731
    out.cloth(points, 0.004, tint=(0.24, 0.35, 0.35), dirt=0.8, rough=0.95, picture=("rug",), wind=flutter(free, (0.2, -1, 0.1), 9, 0.3))
    z = top
    out.put(sensor_head().rot(z=14).at(-0.62, -0.06, z), gear(0.10, 0.028, 16, 0.022).rot(x=90).at(-0.36, -0.16, z + 0.014), gear(0.055, 0.022, 11, 0.013, (0.46, 0.33, 0.18)).rot(x=90, y=9).at(-0.30, -0.13, z + 0.043))
    out.put(coil(0.045, 0.12, 7).rot(y=90, z=20).at(-0.40, 0.12, z + 0.052), coil(0.032, 0.09, 6).at(-0.24, 0.10, z + 0.050))
    out.put(*[power_cell(tint).rot(z=n * 80).at(-0.08 + n * 0.085, 0.03 + 0.02 * (n % 2), z + 0.006) for n, tint in enumerate((TEAL, OXIDE, TEAL))], power_cell(OCHRE).rot(x=90, z=35).at(0.10, -0.12, z + 0.040))
    out.put(bin_of_bolts(1).rot(z=4).at(0.34, -0.20, z + 0.003), bin_of_bolts(2, OLIVE).rot(z=-3).at(0.36, 0.0, z))
    for n, (x, y, turn) in enumerate(((0.56, -0.24, 78), (0.62, -0.22, 86), (0.68, -0.23, 95))):
        out.put(tool(n).rot(x=90).rot(z=turn - 90).at(x, y + 0.14, z + 0.008))
    out.put(case(0.26, 0.18, 0.15, OLIVE, 1).rot(z=-8).at(0.62, 0.19, z), carton(0.16, 0.12, 0.10, 0).rot(z=12).at(0.36, 0.20, z), carton(0.13, 0.10, 0.08, 2).rot(z=-16).at(0.35, 0.21, z + 0.101), carton(0.18, 0.13, 0.09, 1).rot(z=6).at(-0.64, 0.23, z))
    out.add("steel", pipe(0.028, 0.34, 0.004, 12).rot(y=90, z=8).at(-0.15, 0.25, z + 0.029), pipe(0.020, 0.40, 0.004, 10).rot(y=90, z=3).at(-0.17, 0.20, z + 0.021), tint=(0.44, 0.43, 0.41), wear=0.6, dirt=0.8)
    out.add("steel", lathe([(0.0, 0), (0.05, 0), (0.05, 0.03), (0.0, 0.03)], 16).picture("gauge", (0, 0, 1), (0, 1, 0)).rot(x=35).at(0.16, 0.20, z + 0.030), tint=BLACK, fine=1.6)
    out.put(arm_lamp().at(0.82, 0.31, z))
    # Under the table.
    out.put(case(0.44, 0.34, 0.30, OXIDE, 2).at(-0.52, 0.02, 0.23), case(0.40, 0.30, 0.24, TEAL, 0).rot(z=5).at(0.02, 0.05, 0.23), gear(0.15, 0.030, 18, 0.03, DARK).rot(x=-14).at(0.46, 0.10, 0.385), carton(0.30, 0.24, 0.20, 1).rot(z=-6).at(0.58, -0.10, 0.23))
    return out.put(crumpled(0.14, 2, (0.42, 0.40, 0.35)).at(0.30, -0.12, 0.27), gas_bottle(0.08, 0.36, OCHRE).at(-0.70, -0.14, 0.0))
