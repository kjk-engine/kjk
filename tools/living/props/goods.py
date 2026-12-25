"""Small things that several props share: bolts, tins, bottles, boxes, lamps
and pots. Each is painted once (`kit.shared`)."""
import math

import numpy as np

from kit import (Thing, bar, box, cylinder, dice, joined, lathe, prism, ring, shared, smooth_path, tube)

BARE = (0.53, 0.52, 0.50)
DARK = (0.26, 0.26, 0.27)
OLIVE, OCHRE, TEAL = (0.34, 0.35, 0.26), (0.55, 0.41, 0.19), (0.24, 0.34, 0.34)
OXIDE, CREAM, SLATE = (0.42, 0.20, 0.14), (0.58, 0.55, 0.46), (0.29, 0.32, 0.35)
BLACK = (0.10, 0.10, 0.105)
WARM, HOT = (1.0, 0.62, 0.26), (1.0, 0.30, 0.06)
PAPER = (0.86, 0.83, 0.74)
TINS = [CREAM, OXIDE, TEAL, OCHRE, OLIVE, (0.62, 0.61, 0.58)]


@shared
def bolt(r=0.011, h=0.008, sides=6, surface="steel"):
    """A bolt's head on a washer. It stands on the ground plane, along Z."""
    head = lathe([(r * 1.15, 0), (r, h), (0, h)], sides)
    return Thing().add(surface, head, tint=BARE, wear=0.6, fine=1.5)


def row(thing, a, b, count):
    """Copies of a thing in a row from a to b."""
    a, b = np.array(a, float), np.array(b, float)
    return Thing().put(*(thing.at(*(a + (b - a) * (k / max(count - 1, 1)))) for k in range(count)))


@shared
def tin(kind=0, r=0.042, h=0.11):
    body = lathe([(0, 0), (r, 0.0), (r * 0.965, h - 0.010), (r, h), (r * 0.90, h - 0.005), (0, h - 0.005)], 9)
    return Thing().add("paint", body.wrapped(f"label{kind % 6}", 0.012, h - 0.012), tint=TINS[kind % 6], wear=0.45, rough=0.4, fine=2.0)


@shared
def bottle(kind=0, r=0.034, h=0.24):
    shapes = [[(1, 0.62), (0.88, 0.71), (0.40, 0.82), (0.36, 0.93), (0.46, 0.94)],
              [(1, 0.45), (0.76, 0.60), (0.38, 0.74), (0.34, 0.92), (0.44, 0.93)],
              [(1.0, 0.74), (0.62, 0.84), (0.55, 0.94), (0.64, 0.95)]]
    glass = [(0.13, 0.26, 0.17), (0.36, 0.19, 0.07), (0.45, 0.50, 0.50), (0.16, 0.24, 0.36)][kind % 4]
    shape = lathe([(0, 0), (r * 0.96, 0), *[(r * a, h * b) for a, b in shapes[kind % 3]], (r * shapes[kind % 3][-1][0], h), (0, h)], 7)
    return Thing().add("plastic", shape.wrapped(f"label{(kind * 2 + 1) % 6}", h * 0.12, h * 0.42), tint=glass, rough=0.16, wear=0.3, dirt=0.5, fine=2.0)


@shared
def carton(x=0.16, y=0.12, z=0.10, kind=0):
    """A small box of pressed board with a paper on it. It stands on the
    ground plane."""
    body = box(x, y, z, 0.003).at(z=z / 2)
    body.picture(f"tag{kind % 3}", box=(-x * 0.34, z * 0.2, x * 0.16, z * 0.78))
    lid = box(x * 1.0, 0.022, 0.0012, 0).at(z=z + 0.0006)
    return Thing().add("board", body, tint=[(0.50, 0.39, 0.25), (0.42, 0.40, 0.36), (0.55, 0.47, 0.30)][kind % 3], fine=1.5).add("plastic", lid, tint=(0.55, 0.50, 0.38), wear=0.4)


@shared
def case(x=0.24, y=0.16, z=0.14, tint=OLIVE, mark=None):
    """A small metal case with a lid, a clasp and feet."""
    lower = box(x, y, z * 0.68, 0.005, inset=("lr", 0.018, 0.004)).at(z=z * 0.34 + 0.004)
    lid = box(x * 1.03, y * 1.04, z * 0.27, 0.007).at(z=z * 0.85 + 0.004)
    if mark is not None:
        lower.picture(f"mark{mark}", box=(-x * 0.42, z * 0.06, x * 0.42, z * 0.6))
    out = Thing().add("paint", lower, lid, tint=tint, wear=0.62, fine=1.3)
    for side in (-1, 1):
        out.add("steel", box(0.022, 0.006, z * 0.3, 0.002).at(side * x * 0.3, -y * 0.53, z * 0.72), tint=BARE, fine=1.5)
        out.add("rubber", box(0.02, y * 0.9, 0.008, 0.002).at(side * x * 0.4, 0, 0.004), tint=BLACK)
    return out


@shared
def bowl(kind=0, r=0.075, h=0.055):
    tint = [CREAM, TEAL, OXIDE][kind % 3]
    return Thing().add("plastic", lathe([(0, 0), (r * 0.52, 0), (r * 0.86, h * 0.55), (r, h), (r * 0.94, h), (r * 0.78, h * 0.55), (r * 0.42, 0.013), (0, 0.012)], 11), tint=tint, rough=0.25, wear=0.6, dirt=0.4, fine=1.6)


@shared
def mug(tint=BARE):
    r, h = 0.036, 0.085
    return Thing().add("steel", lathe([(0, 0), (r * 0.96, 0), (r, h), (r * 0.93, h), (r * 0.9, 0.008), (0, 0.007)], 11), tint=tint, rough=0.35, wear=0.3, fine=1.6)


@shared
def pot(r=0.16, h=0.2, lid=True, soup=(0.36, 0.17, 0.05)):
    """A cooking pot with two handles, and a lid that lies askew or none."""
    wall = lathe([(0, 0), (r * 0.93, 0), (r, 0.012), (r, h - 0.006), (r * 1.045, h), (r * 0.96, h + 0.002), (r * 0.95, h * 0.74), (0, h * 0.74)], 18)
    out = Thing().add("steel", wall, tint=(0.40, 0.39, 0.38), rough=0.38, wear=0.35, dirt=0.75)
    for side in (-1, 1):
        out.add("steel", tube(smooth_path([(side * r * 0.98, -0.045, h * 0.78), (side * (r + 0.035), -0.04, h * 0.8), (side * (r + 0.035), 0.04, h * 0.8), (side * r * 0.98, 0.045, h * 0.78)], 3), 0.006, 6), tint=BARE)
    if lid:
        cover = lathe([(r * 1.03, 0.004), (r * 1.04, 0.010), (r * 0.9, 0.022), (r * 0.3, 0.040), (0.012, 0.043), (0.012, 0.056), (0.022, 0.060), (0.022, 0.070), (0, 0.073)], 18)
        out.add("steel", joined(cover, lathe([(0, 0.004), (r * 1.03, 0.004)], 18)).rot(y=7).at(0.02, 0.01, h + 0.012), tint=(0.44, 0.43, 0.41), rough=0.34, wear=0.3)
    else:
        out.add("plastic", lathe([(r * 0.95, h * 0.80), (r * 0.5, h * 0.81), (0, h * 0.8)], 18).dented(0.004, 0.05), tint=soup, rough=0.12, wear=0.0, dirt=0.2)
        ladle = tube(smooth_path([(0.02, 0.0, h * 0.7), (0.07, -0.02, h * 1.2), (r * 1.25, -0.05, h * 1.9), (r * 1.4, -0.055, h * 1.88)], 5), 0.005, 6)
        out.add("steel", ladle, tint=BARE, rough=0.3)
    return out


@shared
def hanging_lamp(drop=0.4, r=0.13, tint=OLIVE, glow=0.9):
    """A lamp on a cable: the cable starts at the origin and goes down. The
    lamp's light stands at z -drop - 0.10."""
    shade = lathe([(0.026, 0.0), (0.030, -0.012), (0.055, -0.035), (r, -0.095), (r + 0.004, -0.102), (r - 0.004, -0.102), (0.050, -0.043), (0.0, -0.036)][::-1], 14)
    out = Thing().add("paint", shade.at(z=-drop), tint=tint, wear=0.6, rough=0.42)
    out.add("steel", lathe([(0, 0.045), (0.018, 0.043), (0.024, 0.035), (0.026, 0.0), (0.0, 0.0)][::-1], 9).at(z=-drop), tint=DARK)
    out.add("glow", lathe([(0, -0.118), (0.022, -0.113), (0.036, -0.092), (0.032, -0.066), (0.018, -0.045), (0, -0.044)], 9).at(z=-drop), tint=WARM, glow=glow)
    return out.add("rubber", tube([(0, 0, 0), (0.003, 0.002, -drop * 0.5), (0, 0, -drop + 0.04)], 0.005, 6, ends=False), tint=BLACK)


@shared
def gas_bottle(r=0.11, h=0.55, tint=OXIDE):
    body = lathe([(0, 0.01), (r * 0.7, 0.0), (r, 0.03), (r, h * 0.42), (r * 1.02, h * 0.435), (r, h * 0.45), (r, h * 0.78), (r * 0.86, h * 0.88), (r * 0.45, h * 0.94), (0.03, h * 0.95), (0.03, h), (0, h)], 13)
    out = Thing().add("paint", body.wrapped("mark1", h * 0.45, h * 0.78), tint=tint, wear=0.65)
    out.add("steel", cylinder(0.017, 0.05, 8).at(z=h + 0.025), cylinder(0.028, 0.012, 8).rot(x=90).at(0, -0.03, h + 0.03), tint=BARE)
    return out.add("steel", ring(0.075, 0.006, 10, 5).at(z=h + 0.055), *[bar((0.075 * math.cos(a), 0.075 * math.sin(a), h + 0.055), (0.08 * math.cos(a), 0.08 * math.sin(a), h * 0.9), 0.012, 0.004) for a in (0.6, 2.7, 4.8)], tint=DARK)


@shared
def gear(r=0.09, thick=0.025, teeth=14, hole=0.02, tint=BARE):
    outline = []
    for k in range(teeth):
        for share, reach in ((0.0, 0.84), (0.22, 0.84), (0.32, 1.0), (0.62, 1.0), (0.72, 0.84)):
            a = (k + share) * 2 * math.pi / teeth
            outline.append((r * reach * math.cos(a), r * reach * math.sin(a)))
    eye = [(hole * math.cos(a), hole * math.sin(a)) for a in np.linspace(0, 2 * math.pi, 12, endpoint=False)]
    out = Thing().add("steel", prism(outline, thick, 0.0, holes=[eye]), tint=tint, wear=0.5, dirt=0.8)
    return out.add("steel", *[lathe([(hole, -s * thick * 0.5), (hole * 1.9, -s * thick * 0.5), (hole * 1.7, -s * thick * 0.78), (hole, -s * thick * 0.78)][::-s], 14).rot(x=90) for s in (-1, 1)], tint=DARK)


@shared
def coil(r=0.05, h=0.12, turns=7, wire=(0.52, 0.27, 0.12)):
    """A wound motor coil between two discs, along Z."""
    profile = [(r * 0.8, -h / 2)]
    for k in range(turns):
        z = -h / 2 + h * (k + 0.5) / turns
        profile += [(r * 0.92, z - h / turns * 0.3), (r, z), (r * 0.92, z + h / turns * 0.3), (r * 0.8, -h / 2 + h * (k + 1) / turns)]
    out = Thing().add("steel", lathe(profile, 16), tint=wire, rough=0.35, wear=0.15)
    return out.add("steel", *[cylinder(r * 1.12, 0.008, 16, 0.002).at(z=s * h / 2) for s in (-1, 1)], cylinder(r * 0.22, h * 1.5, 10).at(), tint=DARK)


@shared
def crumpled(size=0.12, seed=0, tint=(0.45, 0.42, 0.36)):
    pick = dice(seed)
    lump = box(size, size * pick.uniform(0.7, 1), size * pick.uniform(0.5, 0.8), 0.01, cuts=size / 3)
    return Thing().add("board", lump.dented(size * 0.4, size * 0.6, seed), tint=tint)


def wires(paths, r=0.006, tints=(BLACK,), sides=6, steps=5, **look):
    """Soft cables along rows of points, each in the next colour."""
    out = Thing()
    for n, path in enumerate(paths):
        out.add("rubber", tube(smooth_path(path, steps), r, sides), tint=tints[n % len(tints)], rough=0.5, **look)
    return out


@shared
def hand_wheel(r=0.05, tint=OXIDE):
    out = Thing().add("paint", ring(r, r * 0.12, 18, 6), cylinder(r * 0.2, r * 0.4, 8), tint=tint, wear=0.7)
    return out.add("paint", *[bar((0, 0, 0), (r * math.cos(a), r * math.sin(a), 0), r * 0.13, r * 0.1, 0.001) for a in (0.3, 2.4, 4.5)], tint=tint, wear=0.7)


@shared
def leg_channel(h=0.4, wide=0.06, deep=0.04, tint=SLATE, surface="paint"):
    """A piece of U-shaped steel that stands along Z, open toward +Y."""
    w, d, t = wide / 2, deep, 0.005
    outline = [(-w, 0), (w, 0), (w, d), (w - t, d), (w - t, t), (-w + t, t), (-w + t, d), (-w, d)]
    return Thing().add(surface, prism(outline, h, 0.0015).rot(x=-90).at(z=h / 2), tint=tint, wear=0.65)


@shared
def corner_caps(x, y, z, size=0.075, tint=DARK, heights=None):
    """Steel caps on the corners of a box that stands on the ground."""
    cap = box(size, size, size, 0.009, 2)
    out = Thing()
    for sx in (-1, 1):
        for sy in (-1, 1):
            for level in heights or (size / 2, z - size / 2):
                out.add("steel", cap.at(sx * (x - size) / 2, sy * (y - size) / 2, level), key="cap", tint=tint, wear=0.55)
    return out


@shared
def clasp(tint=BARE):
    """A lever clasp, in front of the plane y 0."""
    out = Thing().add("steel", box(0.07, 0.006, 0.10, 0.002).at(0, -0.003, 0), box(0.045, 0.009, 0.075, 0.002).rot(x=-4).at(0, -0.010, -0.006), tint=tint)
    return out.add("steel", tube([(-0.028, -0.009, 0.04), (0.028, -0.009, 0.04)], 0.005, 6), tint=DARK)


@shared
def grip(wide=0.16, out_by=0.026, tint=DARK):
    """A bent handle in front of the plane y 0, on two plates."""
    w = wide / 2
    path = smooth_path([(-w, 0, 0), (-w, -out_by * 0.8, 0.0), (-w * 0.75, -out_by, 0), (w * 0.75, -out_by, 0), (w, -out_by * 0.8, 0), (w, 0, 0)], 3)
    return Thing().add("steel", tube(path, 0.008, 8), *[box(0.045, 0.006, 0.05, 0.002).at(s * w, -0.003, 0) for s in (-1, 1)], tint=tint)


__all__ = [name for name in globals() if not name.startswith("_")]
