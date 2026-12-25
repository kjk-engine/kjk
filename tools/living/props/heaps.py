"""Heaps and piles: rubbish, loose cables and stacked cargo."""
import math

import numpy as np

from cloths import SMOKE
from furniture import steel_crate
from goods import *
from kit import *


@shared
def plain_crate(x, y, z, tint, mark=0):
    """A lighter relative of the cargo crate, for piles."""
    body = box(x - 0.02, y - 0.02, z - 0.07, 0.006, inset=("xy", 0.05, 0.010)).at(z=z / 2 + 0.005)
    body.picture(f"mark{mark}", box=(-x * 0.3, z * 0.5 - x * 0.15, x * 0.3, z * 0.5 + x * 0.15))
    body.picture(f"tag{mark % 3}", (-1, 0, 0), box=(-0.09, z * 0.5 - 0.08, 0.09, z * 0.5 + 0.06))
    out = Thing().add("paint", body, box(x, y, 0.045, 0.007, inset=("t", 0.05, 0.003)).at(z=z - 0.0225), tint=tint, wear=0.68, dirt=0.75)
    out.add("steel", *[box(x - 0.10, 0.07, 0.045, 0.005).at(0, s * (y / 2 - 0.09), 0.0225) for s in (-1, 1)], key="skid", tint=DARK, wear=0.8)
    for side, turn in ((-1, 0), (1, 180)):
        out.put(clasp().rot(z=turn).at(0, side * (y / 2 - 0.008), z - 0.085))
    return out


@shared
def drum(r=0.27, h=0.84, tint=OXIDE, mark=2):
    wall = lathe([(0, 0.012), (r - 0.012, 0.012), (r, 0.0), (r, 0.02), (r - 0.008, 0.03), (r - 0.008, h * 0.31), (r, h * 0.325), (r, h * 0.345), (r - 0.008, h * 0.36), (r - 0.008, h * 0.64), (r, h * 0.655), (r, h * 0.675), (r - 0.008, h * 0.69), (r - 0.008, h - 0.03), (r, h - 0.02), (r, h), (r - 0.012, h), (r - 0.014, h - 0.016), (0, h - 0.016)], 26)
    wall.wrapped(f"mark{mark}", h * 0.38, h * 0.62, 2)
    out = Thing().add("paint", wall.dented(0.010, 0.2, 3), tint=tint, wear=0.72, dirt=0.85)
    return out.add("steel", *[cylinder(rr, 0.016, 12, 0.003).at(px, py, h - 0.010) for rr, px, py in ((0.030, 0.14, 0.05), (0.018, -0.13, -0.09))], tint=DARK)


@shared
def torn_box(kind=0):
    """A board box with its flaps open, crushed at one side."""
    x, y, z = [(0.42, 0.34, 0.30), (0.34, 0.28, 0.36), (0.30, 0.30, 0.20)][kind % 3]
    pick, out, tint = dice(kind + 40), Thing(), [(0.46, 0.36, 0.24), (0.40, 0.33, 0.24), (0.50, 0.42, 0.29)][kind % 3]
    walls = box(x, y, z, 0.0, cuts=0.12).at(z=z / 2)
    keep = [n for n, normal in enumerate(walls.normals()) if normal[2] < 0.9]
    walls = Shape(walls.points, [walls.faces[n] for n in keep], [walls.uv[n] for n in keep])
    walls = walls.dented(0.055, 0.25, kind + 2, lambda p: np.clip(p[:, 2] / z, 0, 1))
    walls.picture(f"tag{kind % 3}", box=(-x * 0.3, z * 0.3, x * 0.2, z * 0.75), near=0.8)
    out.add("board", walls, walls.size(0.985).back(), key="wall", tint=tint, dirt=0.95)
    for a, wide, far in ((0, x, y), (180, x, y), (90, y, x), (270, y, x)):
        flap = box(wide * 0.96, far * 0.45, 0.005, 0, cuts=0.12).at(0, -far * 0.225, 0).dented(0.03, 0.2, a + kind)
        out.add("board", flap.rot(x=pick.uniform(-10, 60)).at(0, -far / 2, z - 0.012).rot(z=a), tint=tint, dirt=0.8)
    return out


def life_junk():
    """Rubbish against a wall at +Y: a mound of trodden dirt with boxes, pipes,
    a wheel and torn metal in it."""
    def mound(u, v):
        a, r = u * 2 * np.pi, v
        x, y = 0.70 * r * np.cos(a), -0.05 + 0.50 * r * np.sin(a)
        high = 0.24 * max(0.0, 1 - r) ** 0.75 * (1 + 0.5 * np.sin(a))
        return x, y, high
    rows, columns = 8, 25
    points = grid(rows, columns, mound).reshape(-1, 3)
    faces = [(j * columns + i, (j + 1) * columns + i, (j + 1) * columns + i + 1, j * columns + i + 1) for j in range(rows - 1) for i in range(columns - 1)]
    ground = Shape(points, faces, [[(points[k][0], points[k][1]) for k in f] for f in faces])
    if ground.normals()[len(faces) // 2][2] < 0:
        ground = Shape(points, [f[::-1] for f in faces], [c[::-1] for c in ground.uv])
    ground = ground.dented(0.05, 0.16, 7, lambda p: np.clip(p[:, 2] / 0.05, 0, 1))
    out = Thing().add("board", ground, tint=(0.17, 0.15, 0.13), dirt=1.0, rough=0.9)
    out.put(torn_box(0).rot(x=-12, z=18).at(-0.36, 0.14, 0.04), torn_box(1).rot(y=58, z=-20).at(0.40, 0.12, 0.17), torn_box(2).rot(x=24, y=-10, z=40).at(0.06, 0.22, 0.24))
    # Pipes and a beam that lean on the wall.
    out.add("rust", pipe(0.034, 0.98, 0.005, 12).rot(y=62, x=-14).at(-0.06, 0.02, 0.33), pipe(0.022, 0.80, 0.004, 10).rot(y=-54, x=-18).at(0.22, -0.02, 0.32), tint=(0.36, 0.33, 0.30), wear=0.6, dirt=0.9)
    out.put(leg_channel(0.66, 0.07, 0.04, OCHRE).rot(y=74, z=24).at(-0.46, -0.28, 0.10))
    # A worn wheel.
    wheel = lathe([(0.10, -0.045), (0.155, -0.055), (0.178, -0.035), (0.182, 0), (0.178, 0.035), (0.155, 0.055), (0.10, 0.045)], 22)
    hub = lathe([(0, -0.030), (0.105, -0.036), (0.105, 0.036), (0, 0.030)], 18)
    out.add("rubber", wheel.rot(x=66, z=-20).at(0.24, -0.27, 0.165), tint=(0.09, 0.09, 0.09), rough=0.85, dirt=0.9)
    out.add("rust", hub.rot(x=66, z=-20).at(0.24, -0.27, 0.165), tint=TEAL, wear=0.6, dirt=0.9)
    # Torn plates.
    plate = box(0.44, 0.32, 0.006, 0.001, cuts=0.11).dented(0.09, 0.3, 6)
    out.add("rust", plate.picture("hazard", (0, 0, 1), (0, 1, 0), box=(-0.2, -0.05, 0.2, 0.02), near=0.8).rot(x=38, z=16).at(-0.18, -0.22, 0.17), tint=OCHRE, wear=0.55, dirt=0.9)
    out.add("rust", box(0.30, 0.24, 0.005, 0.001, cuts=0.1).dented(0.07, 0.25, 11).rot(x=-20, y=48, z=70).at(-0.56, 0.05, 0.16), tint=SLATE, wear=0.5, dirt=0.9)
    out.put(gear(0.10, 0.022, 14, 0.022, DARK).rot(x=70, z=30).at(0.02, -0.43, 0.075), coil(0.05, 0.13, 7).rot(y=80, z=30).at(-0.40, -0.42, 0.055))
    pick = dice(17)
    for n in range(13):
        a, r = pick.uniform(math.pi * 0.98, math.pi * 2.02), pick.uniform(0.42, 0.95)
        x, y = 0.66 * r * math.cos(a), -0.05 + 0.50 * r * math.sin(a)
        z = 0.24 * max(0, 1 - r) ** 0.75 * (1 + 0.5 * math.sin(a))
        thing = (lambda: tin(n % 6).rot(x=88), lambda: crumpled(0.13, n, (0.42, 0.40, 0.35)), lambda: bottle(n).rot(x=86), lambda: crumpled(0.09, n + 5, (0.36, 0.24, 0.15)))[n % 4]()
        out.put(thing.rot(z=pick.uniform(0, 360)).at(x, y, z + (0.045 if n % 2 == 0 else 0.04)))
    out.put(wires([[(-0.58, -0.35, 0.03), (-0.42, -0.30, 0.16), (-0.25, -0.40, 0.09), (-0.10, -0.52, 0.015), (0.10, -0.54, 0.012), (0.25, -0.46, 0.03)], [(0.60, -0.20, 0.015), (0.45, -0.34, 0.012), (0.52, -0.42, 0.013), (0.62, -0.32, 0.014), (0.50, -0.24, 0.10), (0.30, -0.10, 0.30), (0.20, 0.10, 0.42)]], 0.011, (BLACK, (0.30, 0.11, 0.07)), 6, 4))
    # A cloth over the boxes' edge.
    rag = draped(grid(11, 13, lambda u, v: (-0.62 + 0.55 * u, -0.16 + 0.46 * v, 0.52)), lambda j, i: False, [ground, box(0.42, 0.34, 0.30, 0).at(z=0.15).rot(x=-12, z=18).at(-0.38, 0.14, 0.04), box(4, 4, 0.2, 0).at(0, 0, -0.1)], 40, 5)
    return out.cloth(rag, 0.008, tint=SMOKE, dirt=1.0, rough=0.95).size(0.92, 0.92, 1.02)


def life_cables():
    """Loose cables and hoses that lie on the ground, at most 6 cm high."""
    pick, out = dice(31), Thing()
    lines = [(0.017, BLACK, 0.0), (0.013, (0.30, 0.11, 0.07), 0.022), (0.011, (0.36, 0.30, 0.14), 0.012), (0.014, (0.20, 0.21, 0.21), 0.028), (0.008, BLACK, 0.0)]
    for n, (r, tint, up) in enumerate(lines):
        base = -0.24 + n * 0.12
        path = []
        for k, x in enumerate(np.linspace(-1.23, 1.23, 9)):
            y = np.clip(base + pick.uniform(-0.17, 0.17), -0.37, 0.37)
            end = min(k, 8 - k)
            path.append((x + (pick.uniform(-0.05, 0.05) if end else 0), y, r + up * min(1, end / 2)))
        out.put(wires([path], r, (tint,), 7, 4, wear=0.5, dirt=0.9))
    # A loop that somebody left lying.
    loop = [(0.35 + (0.20 + 0.012 * k) * math.cos(a), 0.10 + (0.17 + 0.008 * k) * math.sin(a), 0.010 + 0.001 * k) for k, a in enumerate(np.linspace(0.4, 4 * math.pi, 26))]
    out.add("rubber", tube(loop[:-1], 0.0095, 6), tint=BLACK, rough=0.55, dirt=0.9)
    out.add("steel", *[lathe([(0.0, -0.05), (0.018, -0.05), (0.022, -0.045), (0.022, -0.01), (0.026, -0.008), (0.026, 0.012), (0.018, 0.016), (0.018, 0.045), (0, 0.045)], 10).rot(y=90).rot(z=t).at(x, y, 0.026) for x, y, t in ((-1.19, -0.24, 0), (1.18, 0.0, 170))], key="coupling", tint=BARE, wear=0.5)
    # A flat box where three of them meet.
    out.add("paint", box(0.26, 0.20, 0.050, 0.008, inset=("t", 0.025, 0.003)).picture("mark1", (0, 0, 1), (0, 1, 0), box=(-0.09, -0.045, 0.09, 0.045)).at(-0.36, 0.05, 0.028), tint=OCHRE, wear=0.8, dirt=0.9)
    out.put(*[bolt(0.007, 0.004).at(-0.36 + sx * 0.115, 0.05 + sy * 0.085, 0.053) for sx in (-1, 1) for sy in (-1, 1)])
    out.add("rubber", box(0.03, 0.16, 0.004, 0.001).rot(z=6).at(0.80, -0.02, 0.040), tint=(0.42, 0.42, 0.41), rough=0.6)
    return out


def life_cargo():
    """Five crates and a drum, half under a net."""
    stack = [((0.90, 0.70, 0.48), OLIVE, 0, (-0.52, 0.33, 0.0), 2), ((0.80, 0.60, 0.62), SLATE, 1, (0.40, 0.40, 0.0), -3),
             ((0.80, 0.60, 0.54), OCHRE, 3, (-0.50, 0.34, 0.482), -5), ((0.70, 0.56, 0.46), TEAL, 2, (0.34, 0.38, 0.622), 6), ((0.60, 0.46, 0.46), OXIDE, 0, (-0.46, 0.34, 1.024), 9)]
    out, solids = Thing(), []
    for n, ((x, y, z), tint, mark, at, turn) in enumerate(stack):
        crate = steel_crate(x, y, z, tint, mark, 2) if n == 0 else plain_crate(x, y, z, tint, mark)
        out.put(crate.rot(z=turn).at(*at))
        solids.append(box(x, y, z, 0, cuts=0.2).at(z=z / 2).rot(z=turn).at(*at))
    out.put(drum().rot(z=30).at(0.62, -0.34, 0), case(0.36, 0.26, 0.24, OCHRE, 1).rot(z=-12).at(0.02, -0.30, 0))
    # The net hangs over the left stack and is tied to it.
    rows, columns = 19, 19
    solids.append(box(5, 5, 0.2, 0).at(0, 0, -0.1))
    net = draped(grid(rows, columns, lambda u, v: (-1.40 + 1.80 * u, -0.95 + 2.1 * v, 1.50)), lambda j, i: 7 <= i <= 11 and 10 <= j <= 12, solids, 70, 4, weight=0.5)
    net = np.clip(net, [-1.0, -0.72, 0.012], [1.0, 0.74, 1.495])
    lines = [*net, *net.transpose(1, 0, 2)]
    out.add("board", *[tube(line, 0.0055, 3, ends=False) for line in lines], tint=(0.37, 0.33, 0.24), rough=0.9, dirt=0.8, fine=0.7)
    for j, i in ((0, 3), (0, 9), (0, 15)):
        x, y, z = net[j, i]
        out.put(knot_ring().at(x, y, max(z, 0.05)))
    return out


@shared
def knot_ring():
    return Thing().add("steel", ring(0.030, 0.006, 12, 5).rot(x=70), tint=BARE, wear=0.6)
