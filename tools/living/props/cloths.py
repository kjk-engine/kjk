"""Cloth roofs, the washing, blankets and a shelter."""
import numpy as np

from goods import *
from kit import *

SAND, RUSTY, SEA, SMOKE = (0.49, 0.43, 0.33), (0.42, 0.20, 0.13), (0.21, 0.29, 0.29), (0.31, 0.31, 0.29)


def flutter(free, way, seed=0, swell=0.0):
    """How the wind moves a cloth. `free(points)` says how far each point may
    move in metres, 0 where the cloth is held. `way` is where a gust takes it,
    and `swell` is how much of it is a slow swell and not a flapping edge."""
    way = np.array(way, float) / np.linalg.norm(way)

    def wind(points):
        far = np.clip(free(points), 0, 0.5)[:, None]
        wait = (seed * 17.3 % 40 + (points * [0.55, 0.8, 0.3]).sum(1))[:, None] + 3
        reach = np.concatenate([way * far, np.clip(wait, 0, 290)], 1)
        tilt = np.concatenate([way * np.minimum(far * 3, 0.5), np.full_like(far, swell)], 1)
        return reach, tilt

    return wind


def knot(at, r=0.014, tint=(0.42, 0.37, 0.27)):
    return Thing().add("board", box(r * 2, r * 2, r * 2.2, r * 0.5).dented(r * 0.5, r * 2, 1).at(*at), tint=tint)


def rope(a, b, sag=0.02, r=0.006, steps=6, tint=(0.42, 0.37, 0.27)):
    return Thing().add("board", tube(hanging(a, b, sag, steps), r, 5), tint=tint)


def poles_away(places, near=0.25, over=1.1, most=0.07):
    """How freely a cloth moves that is tied at `places` (x, y)."""
    def free(points):
        away = np.min([np.hypot(points[:, 0] - x, points[:, 1] - y) for x, y in places], 0)
        return most * np.clip((away - near) / over, 0, 1)

    return free


def patch(points, rows, columns, lift=0.008):
    """A piece of another cloth on part of a grid of points."""
    piece = np.array(points)[rows, columns]
    return piece + [0, 0, lift]


@shared
def filled_can(kind=0, r=0.115, h=0.20):
    """A cut can that is filled with stones and mortar, to hold a pole."""
    out = Thing().add("rust", lathe([(0, 0), (r, 0), (r, h * 0.45), (r * 1.03, h * 0.48), (r, h * 0.52), (r, h), (r * 0.96, h), (r * 0.95, h * 0.85)], 16).dented(0.010, 0.1, kind), tint=[TEAL, OXIDE, OCHRE, CREAM][kind % 4], wear=0.6, dirt=0.9)
    return out.add("board", lathe([(r * 0.96, h * 0.86), (r * 0.5, h * 0.92), (0, h * 0.95)], 14).dented(0.012, 0.05, kind), tint=(0.30, 0.29, 0.27))


def cloth_roof(wide, deep, corner_z, colours, stiff=14, sag=0.10, lamp=True):
    """A cloth roof on four thin poles, tied with ropes. `sag` is how much
    lower it is tied at the middle of its edges."""
    high = corner_z + 0.05
    px, py = wide / 2 - 0.07, deep / 2 - 0.07
    places = [(sx * px, sy * py) for sx in (-1, 1) for sy in (-1, 1)]
    rows, columns = (2 * round(side / 0.267) + 1 for side in (deep, wide))
    down, across = rows // 2, columns // 2
    # Every edge longer than this is tied at its middle too.
    long = [side > 3 for side in (wide, deep)]
    middles = {(j, across) for j in (0, rows - 1) if long[0]} | {(down, i) for i in (0, columns - 1) if long[1]}
    corners = {(j, i) for j in (0, rows - 1) for i in (0, columns - 1)}

    def flat(u, v):
        middle = (round(v * (rows - 1)), round(u * (columns - 1))) in middles
        return (u - 0.5) * wide, (v - 0.5) * deep, corner_z - (sag if middle else 0.0)

    fallen = draped(grid(rows, columns, flat), lambda j, i: (j, i) in corners | middles, frames=60, stiff=stiff, shrink=0.0)
    wind = flutter(poles_away(places), (0.3, 0.2, 1.0), 2, 0.7)
    out = Thing().cloth(fallen, 0.005, tint=colours[0], dirt=0.9, wear=0.6, rough=0.9, wind=wind)
    for tint, from_row, from_column, side in ((colours[1], 3, 4, 6), (colours[2], rows - 9, columns - 10, 6)):
        out.cloth(patch(fallen, slice(from_row, from_row + side), slice(from_column, from_column + side)), 0.002, tint=tint, dirt=0.7, rough=0.9, wind=wind)
    for n, (x, y) in enumerate(places):
        out.put(filled_can(n).rot(z=n * 77).at(x, y, 0))
        out.add("paint", tube([(x, y, 0.12), (x + 0.008, y - 0.006, high * 0.52), (x, y, high)], 0.019, 9), key="pole", tint=SLATE, wear=0.75, dirt=0.8)
        out.put(knot((x, y, corner_z - 0.005), 0.024), knot((x, y, corner_z - 0.09), 0.021))
        out.put(rope((x, y, corner_z - 0.05), (x * 0.955, y * 0.94, corner_z - 0.035), 0.0, 0.006, 1))
        # The rope's loose end.
        out.put(rope((x + 0.02, y, corner_z - 0.10), (x + 0.028, y + 0.012, corner_z - 0.42), 0.0, 0.005, 3))
    # Ropes between the poles hold the cloth up at the middle of its long edges.
    for side in (-1, 1):
        for tied, a, b in ((long[0], (-px, side * py), (px, side * py)), (long[1], (side * px, -py), (side * px, py))):
            if tied:
                out.put(rope((*a, corner_z), (*b, corner_z), sag - 0.015, 0.006, 12))
    if lamp:
        # The lamp hangs from a cable over the middle.
        low_point, hook = float(fallen[down, across][2]), high - 0.14
        out.add("rubber", tube(hanging((-px, -py, hook), (px, py, hook), hook - low_point + 0.03, 16), 0.006, 6), tint=BLACK, rough=0.6)
        out.put(hanging_lamp(0.05, 0.12, OXIDE).at(0, 0, low_point - 0.03))
        out.add("rubber", tube([(px + 0.026, py, hook), (px + 0.024, py + 0.008, 1.2), (px + 0.03, py, 0.21), (px + 0.13, py, 0.10), (px + 0.14, py + 0.02, 0.01)], 0.006, 6), tint=BLACK, rough=0.6)
    return out


def life_awning():
    return cloth_roof(3.2, 2.4, 2.45, (SAND, RUSTY, SEA))


def life_canopy():
    """A roof over a table with all its seats, or over a machine and who works at it."""
    return cloth_roof(4.2, 4.2, 2.8, (SMOKE, SAND, RUSTY), stiff=26)


def life_tarp():
    """A higher one over a fire, which is light enough."""
    return cloth_roof(3.2, 3.2, 2.75, (RUSTY, SMOKE, SAND), stiff=20, lamp=False)


def life_shelter():
    """A tarp from a rail on the wall to two short poles, with a bed under it."""
    wide, rows, columns = 2.4, 21, 21
    wall, front = (1.0, 1.88), (-0.60, 1.20)
    edge = 16

    def flat(u, v):
        n, x = v * (rows - 1), (u - 0.5) * wide
        if n <= edge:
            t = n / edge
            return x, wall[0] + (front[0] - wall[0]) * t, wall[1] + (front[1] - wall[1]) * t
        return x * 0.99, front[0] - 0.012 * (n - edge), front[1] - (n - edge) * 0.075

    def held(j, i):
        return (j == 0 and i % 4 == 0) or (j == edge and i in (1, columns - 2))

    fallen = draped(grid(rows, columns, flat), held, frames=60, stiff=7, shrink=-0.025)
    # Its upper side is the one that is painted.
    fallen = np.minimum(fallen, [9, 0.99, 9])[::-1]
    def free(p):
        hem = np.clip((1.15 - p[:, 2]) / 0.3, 0, 1) * (p[:, 1] < -0.5)
        return 0.03 * np.clip((wall[0] - p[:, 1]) / 0.8, 0, 1) * np.clip((p[:, 1] - front[0]) / 0.5, 0, 1) + 0.09 * hem
    wind = flutter(free, (0.2, -1.0, 0.4), 5, 0.5)
    out = Thing().cloth(fallen, 0.005, tint=SEA, dirt=1.0, wear=0.7, rough=0.7, wind=wind)
    out.cloth(patch(fallen, slice(10, 17), slice(11, 18), 0.010), 0.002, tint=SAND, dirt=0.9, rough=0.9, wind=wind)
    out.add("steel", tube([(-1.24, 0.985, 1.89), (1.24, 0.985, 1.89)], 0.014, 8), tint=BARE, wear=0.7)
    for x in (-1.12, 0.0, 1.12):
        out.add("steel", box(0.05, 0.03, 0.08, 0.004).at(x, 0.985, 1.89), key="hook", tint=DARK)
    for n, x in enumerate((-1.08, 1.08)):
        out.add("steel", tube([(x * 1.02, -0.62, 0.0), (x, -0.60, 1.235)], 0.016, 8), key="pole", tint=BARE, wear=0.75, dirt=0.9)
        out.put(knot((x, -0.605, 1.205), 0.022), rope((x, -0.61, 1.21), (x * 1.07, -0.98, 0.09), 0.01, 0.006, 5))
        out.put(crumpled(0.20, n + 3, (0.27, 0.26, 0.25)).at(x * 1.07, -0.98, 0.055))
    # Bedding: a mat of pressed board and foam, two blankets and a bag.
    out.add("board", box(1.95, 0.80, 0.012, 0.002).at(0.05, 0.48, 0.006), tint=(0.36, 0.29, 0.20), dirt=1.0)
    foam = box(1.80, 0.70, 0.055, 0.016, 2, cuts=0.16).dented(0.022, 0.25, 3).at(0.06, 0.49, 0.042)
    out.add("board", foam, tint=(0.44, 0.40, 0.31), rough=0.9, dirt=0.8)
    pillow = cushion(0.32, 0.46, 0.13, 18, 7, 0.55).dented(0.03, 0.16, 8).at(0.72, 0.49, 0.125)
    out.add("cloth", pillow, tint=(0.46, 0.43, 0.36), dirt=0.6, rough=0.9)
    solid = [box(1.80, 0.70, 0.07, 0.0).at(0.06, 0.49, 0.035), box(4, 4, 0.2, 0).at(0, 0, -0.1), cushion(0.75, 0.30, 0.20, 12, 5).at(-0.25, 0.42, 0.10), cushion(0.26, 0.40, 0.17, 12, 5).at(-0.66, 0.60, 0.11)]
    rumpled = draped(grid(17, 25, lambda u, v: (-0.95 + 1.42 * u + 0.12 * (v - 0.5), 0.04 + 0.92 * v, 0.30 + 0.03 * np.sin(u * 13 + v * 5) * np.cos(v * 8))), lambda j, i: False, solid, 45, 5)
    out.cloth(np.maximum(rumpled, [-9, -9, 0.006]), 0.012, tint=RUSTY, picture=("blanket",), dirt=0.6, rough=0.95)
    out.put(bag(SMOKE).rot(z=25).at(-0.98, 0.75, 0), bowl(0).at(0.98, 0.02, 0.0), mug().at(0.86, -0.10, 0), bottle(2).at(1.06, 0.18, 0), tin(4, 0.05, 0.10).at(-0.95, 0.28, 0))
    return out


@shared
def bag(tint=OLIVE):
    """A stuffed bag with a cord round its neck. It stands on the ground."""
    body = lathe([(0, 0), (0.13, 0.0), (0.175, 0.05), (0.18, 0.16), (0.15, 0.27), (0.085, 0.325), (0.055, 0.345), (0.075, 0.375), (0.10, 0.405), (0.06, 0.40), (0, 0.375)], 18)
    out = Thing().add("cloth", body.dented(0.045, 0.14, 2, lambda p: np.clip(p[:, 2] / 0.05, 0, 1)), tint=tint, rough=0.9, dirt=0.85)
    out.add("board", ring(0.066, 0.009, 14, 6).at(0.0, 0, 0.342), tint=(0.42, 0.37, 0.27))
    return out.add("rubber", tube(smooth_path([(0.03, -0.06, 0.34), (0.05, -0.17, 0.27), (0.04, -0.20, 0.14), (0.02, -0.175, 0.04)], 3), [0.010] * 9 + [0.010], 5, flat=0.5), tint=(0.22, 0.15, 0.10))


def life_bedroll():
    """A mat, a rolled blanket at its head and a bag."""
    out = Thing()
    mat = box(1.80, 0.66, 0.035, 0.012, 2, cuts=0.15).dented(0.016, 0.22, 5).at(-0.05, 0, 0.022)
    out.add("board", mat, tint=(0.37, 0.36, 0.28), rough=0.9, dirt=0.95)
    for x in (-0.55, 0.02, 0.55):
        out.add("rubber", box(0.035, 0.668, 0.042, 0.006).at(x, 0, 0.022), key="strap", tint=(0.20, 0.15, 0.11), rough=0.7)
    # A blanket rolled up: a spiral, seen at its two ends.
    spiral = [(0.020 + 0.005 * a) * np.array([np.cos(a), np.sin(a)]) for a in np.linspace(0, 2 * np.pi * 2.75, 40)]
    points = np.array([[(s[0], y + 0.01 * np.sin(n * 0.9 + y * 5), s[1]) for n, s in enumerate(spiral)] for y in np.linspace(0.29, -0.29, 5)])
    low = points[..., 2].min()
    out.cloth(points + [0.70, 0, 0.038 - low], 0.010, tint=RUSTY, picture=("blanket",), dirt=0.6, rough=0.95)
    for y in (-0.17, 0.17):
        out.add("rubber", ring(0.108, 0.006, 18, 5).size(1, 1, 1.8).rot(x=90).at(0.70, y, 0.038 - low), key="belt", tint=(0.22, 0.15, 0.10), rough=0.6)
    flat_blanket = draped(grid(13, 17, lambda u, v: (-0.93 + 0.95 * u + 0.10 * v, -0.36 + 0.74 * v, 0.20 + 0.03 * np.sin(u * 12 + v * 4) * np.cos(v * 7))), lambda j, i: False, [box(1.80, 0.66, 0.045, 0).at(-0.05, 0, 0.022), box(4, 4, 0.2, 0).at(0, 0, -0.1), cushion(0.4, 0.24, 0.14, 12, 5).at(-0.55, 0.06, 0.07)], 45, 5)
    out.cloth(np.maximum(flat_blanket, [-9, -9, 0.006]), 0.010, tint=SMOKE, dirt=0.8, rough=0.95)
    return out.put(bag(OLIVE).rot(z=-60).at(0.62, 0.50, 0), mug().at(0.30, 0.42, 0), carton(0.16, 0.12, 0.10, 1).rot(z=20).at(0.33, -0.47, 0))


LINE = lambda x: 2.5 - 0.20 * (1 - (x / 2.0) ** 2)  # noqa: E731


def hung(thing, x, width, length, tint, seed, outline=lambda v: (0.0, 1.0), fold=0.05, picture=None, rows=9, columns=9):
    """A cloth that hangs from the line, folded over it. `outline(v)` is its
    left and right edge at a depth from 0 to 1."""
    pick = dice(seed)
    waves = [(pick.uniform(5, 11), pick.uniform(0, 6), pick.uniform(0.3, 1)) for _ in range(3)]

    def place(u, v):
        left, right = outline(v)
        across = left + (right - left) * u
        at = x + (across - 0.5) * width
        down = v * length
        out_by = 0.028 * (0.35 + v) * sum(k * np.sin(across * f + p) for f, p, k in waves) / 1.6
        return at + 0.012 * np.sin(across * 9 + seed) * v, -0.012 + out_by * min(1, v * 4), LINE(at) + 0.004 - down - 0.012 * np.sin(across * np.pi * 3 + seed) * v

    points = grid(rows, columns, place)
    behind = np.array([[(p[0], 0.012 + 0.010 * np.sin(p[0] * 21 + seed), p[2] - k * fold) for p in points[0]] for k in (1.0, 0.45)])
    points[0, :, 1:] = np.stack([np.zeros(columns), LINE(points[0, :, 0]) + 0.009], 1)
    top = LINE(x)
    free = lambda p: 0.20 * np.clip((top - 0.03 - p[:, 2]) / 0.8, 0, 1) ** 1.2 * (p[:, 1] < 0.03)  # noqa: E731
    thing.cloth(np.concatenate([behind, points]), 0.004, tint=tint, picture=picture and (picture,), dirt=0.55, rough=0.92, wind=flutter(free, (0.45, -1.0, 0.2), seed, 0.35))
    for side in (-0.38, 0.38):
        at = x + side * width * (outline(0)[1] - outline(0)[0])
        thing.add("board", box(0.012, 0.030, 0.055, 0.003).at(at, 0, LINE(at) - 0.004), key="peg", tint=(0.48, 0.38, 0.24))


def life_laundry():
    """Washing on a rope of 4 m."""
    out = Thing().put(rope((-2, 0, 2.5), (2, 0, 2.5), 0.20, 0.006, 20))
    def shirt(v):
        # Its sleeves are as wide as the row of cloth at the top.
        return (0.0, 1.0) if v < 0.30 else (0.20, 0.80)
    hung(out, -1.52, 0.42, 0.62, SAND, 1)
    hung(out, -0.92, 0.66, 0.66, SEA, 2, shirt, rows=11, columns=11)
    hung(out, -0.33, 0.30, 0.40, RUSTY, 3, rows=7, columns=7)
    for n in (0, 1):
        # Trousers: two legs side by side.
        hung(out, 0.20 + n * 0.005, 0.46, 0.88, SMOKE, 4 + n, (lambda v: (0.0 + 0.03 * v, 0.50 - 0.05 * v)) if n == 0 else (lambda v: (0.50 + 0.05 * v, 1.0 - 0.03 * v)), rows=11, columns=6)
    hung(out, 0.86, 0.62, 0.80, RUSTY, 6, picture="blanket", rows=11, columns=11)
    hung(out, 1.42, 0.24, 0.34, (0.50, 0.47, 0.40), 7, rows=7, columns=6)
    hung(out, 1.74, 0.16, 0.30, SMOKE, 8, lambda v: (0.1, 0.9) if v < 0.7 else (0.1, 1.25), rows=8, columns=5)
    for s in (-1, 1):
        out.put(knot((s * 1.985, 0, 2.497), 0.018), rope((s * 1.97, 0.004, 2.485), (s * 1.95, 0.02, 2.24), 0.0, 0.005, 3))
    return out
