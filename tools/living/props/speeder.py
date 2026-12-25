"""The broken speeder on its two trestles. Its nose is toward +X."""
import math

from goods import *
from kit import *
from machines import AMBER, COPPER, WIRES, louvres, small_light

HULL = OXIDE


def hull_ring(x, y, z, wide, high, corner):
    return [(x, y + a, z + b) for a, b in rounded(wide, high, min(corner, wide / 2.05, high / 2.05))]


def sponson(side):
    """One of the two long bodies at the sides."""
    line = ((-1.30, 0.11, 0.17, 0.75), (-1.16, 0.20, 0.29, 0.75), (-0.62, 0.24, 0.35, 0.75), (-0.05, 0.24, 0.36, 0.75), (0.45, 0.24, 0.35, 0.745), (0.95, 0.20, 0.27, 0.72), (1.24, 0.12, 0.16, 0.69), (1.31, 0.06, 0.08, 0.68))
    body = loft([hull_ring(x, side * 0.50, z, wide, high, 0.055) for x, wide, high, z in line])
    body.picture("mark3", (0, side, 0), box=(0.10, 0.665, 0.42, 0.825))
    out = Thing().add("paint", body, tint=HULL, wear=0.62, dirt=0.85)
    # Bands over the joints, and one plate that came from another speeder.
    for x, wide, high in ((-0.62, 0.254, 0.364), (0.45, 0.254, 0.364)):
        out.add("steel", loft([hull_ring(x + d, side * 0.50, 0.7475, wide, high, 0.06) for d in (-0.022, 0.022)]), key="band", tint=DARK, wear=0.8)
    out.add("rust", box(0.36, 0.006, 0.20, 0.002).at(-0.92, side * 0.612, 0.75).rot(z=side * -1.2), tint=SLATE, wear=0.6)
    out.put(*[bolt(0.008, 0.005).rot(x=-90 * side).at(-0.92 + sx * 0.16, side * (0.634 + sx * 0.0035), 0.75 + sz * 0.08) for sx in (-1, 1) for sz in (-1, 1)])
    out.add("steel", tube([(0.50, side * 0.632, 0.66), (0.72, side * 0.622, 0.66), (0.92, side * 0.605, 0.66)], 0.012, 6), tint=BARE)
    return out


def speeder_nose():
    line = ((0.44, 0.78, 0.54, 1.00), (0.62, 0.78, 0.54, 0.97), (0.92, 0.77, 0.55, 0.89), (1.20, 0.66, 0.575, 0.78), (1.36, 0.50, 0.605, 0.71), (1.40, 0.42, 0.625, 0.69))
    nose = loft([hull_ring(x, 0, (low + top) / 2, wide, top - low, 0.05) for x, wide, low, top in line])
    out = Thing().add("paint", nose, tint=HULL, wear=0.72, dirt=0.75, fine=1.1)
    lean = math.degrees(math.atan2(0.08, 0.30))
    out.put(louvres(0.34, 0.22, 7).rot(x=-90).rot(z=90).rot(y=lean).at(0.77, 0.0, 0.932))
    out.add("paint", box(0.26, 0.20, 0.004, 0.001).picture("mark0", (0, 0, 1), (1, 0, 0), box=(-0.10, -0.13, 0.10, 0.13)).rot(y=21).at(1.06, 0.0, 0.8405), tint=CREAM, wear=0.8)
    for s in (-1, 1):
        lamp = lathe([(0.050, 0), (0.056, 0.03), (0.050, 0.045), (0.040, 0.047), (0.036, 0.030), (0, 0.022)], 14).rot(y=90)
        out.add("steel", lamp.rot(z=s * 14).at(1.285, s * 0.225, 0.685), key="lamp", tint=BARE, rough=0.25, wear=0.3)
    out.add("rubber", tube(smooth_path([(1.27, -0.25, 0.60), (1.375, -0.12, 0.60), (1.375, 0.12, 0.60), (1.27, 0.25, 0.60)], 4), 0.022, 8), tint=BLACK)
    # The rim of the windscreen. Its glass is gone.
    rim = smooth_path([(0.66, -0.37, 0.95), (0.55, -0.365, 1.10), (0.44, -0.33, 1.235), (0.42, -0.20, 1.27), (0.42, 0.20, 1.27), (0.44, 0.33, 1.235), (0.55, 0.365, 1.10), (0.66, 0.37, 0.95)], 4)
    return out.add("steel", tube(rim, 0.012, 7), tint=BARE, wear=0.6)


def speeder_seats():
    out = Thing()
    out.add("steel", box(1.72, 0.80, 0.035, 0.005).at(-0.40, 0, 0.555), tint=(0.30, 0.29, 0.28), wear=0.6, dirt=1.0)
    out.add("rubber", box(0.80, 0.77, 0.012, 0.003).at(0.0, 0, 0.578), tint=(0.12, 0.12, 0.12), rough=0.8, dirt=0.9)
    for n, y in enumerate((-0.20, 0.20)):
        out.add("steel", box(0.34, 0.26, 0.06, 0.005).at(-0.10, y, 0.61), key="foot", tint=DARK)
        tint = (0.24, 0.15, 0.10)
        out.add("rubber", cushion(0.44, 0.36, 0.14, 18, 7, 0.4).dented(0.02, 0.15, n).at(-0.08, y, 0.695), cushion(0.13, 0.35, 0.46, 18, 9, 0.4).dented(0.02, 0.15, n + 4).rot(y=-14).at(-0.33, y, 0.93), tint=tint, rough=0.5, wear=0.85, dirt=0.7)
        out.add("steel", box(0.02, 0.30, 0.40, 0.004).rot(y=-14).at(-0.395, y, 0.92), key="back", tint=DARK)
    out.add("rubber", box(0.10, 0.20, 0.004, 0.001).rot(z=24).at(-0.03, -0.22, 0.767), tint=(0.42, 0.42, 0.41))
    # The board: gauges, a dead screen and a yoke.
    out.add("plastic", box(0.10, 0.76, 0.17, 0.012, 2).rot(y=-18).at(0.41, 0, 0.93), tint=(0.16, 0.16, 0.16), rough=0.6, wear=0.6)
    for y in (-0.29, -0.12):
        dial = lathe([(0.042, 0.0), (0.042, 0.010), (0.036, 0.012), (0.035, 0.007), (0, 0.007)], 14)
        dial.picture("gauge", (0, 0, 1), (0, 1, 0), box=(-0.035, -0.035, 0.035, 0.035))
        out.add("steel", dial.rot(z=90).rot(y=-108).at(0.361, y, 0.955), key="dial", tint=BLACK, fine=1.8)
    out.add("plastic", box(0.006, 0.20, 0.10, 0.002).rot(y=-18).at(0.359, 0.17, 0.945), tint=BLACK, rough=0.12, wear=0.1)
    out.add("steel", tube([(0.40, -0.20, 0.88), (0.24, -0.20, 0.915)], 0.012, 8), tint=DARK)
    out.add("rubber", tube(smooth_path([(0.225, -0.315, 0.99), (0.23, -0.32, 0.92), (0.24, -0.26, 0.905), (0.24, -0.14, 0.905), (0.23, -0.08, 0.92), (0.225, -0.085, 0.99)], 3), 0.012, 7), tint=BLACK)
    return out


def speeder_engine():
    """The open bay at the back."""
    out = Thing()
    out.add("steel", box(0.025, 0.79, 0.40, 0.004).at(-0.47, 0, 0.75), box(0.03, 0.79, 0.30, 0.004).at(-1.25, 0, 0.70), tint=(0.32, 0.31, 0.30), wear=0.6, dirt=0.95)
    for s in (-1, 1):
        out.add("steel", bar((-1.25, s * 0.385, 0.932), (-0.46, s * 0.385, 0.932), 0.035, 0.012), key="rim", tint=BARE, wear=0.7)
        out.put(row(bolt(0.008, 0.007), (-1.20, s * 0.385, 0.938), (-0.52, s * 0.385, 0.938), 5))
    fins = [(0, -0.31), (0.09, -0.31), (0.13, -0.27), (0.13, -0.20)]
    for n in range(6):
        z = -0.19 + n * 0.045
        fins += [(0.165, z), (0.165, z + 0.018), (0.128, z + 0.020), (0.128, z + 0.044)]
    fins += [(0.145, 0.10), (0.145, 0.20), (0.10, 0.26), (0.06, 0.27), (0.06, 0.32), (0, 0.32)]
    out.add("steel", lathe(fins, 20).rot(y=90).at(-0.83, 0, 0.785), tint=(0.42, 0.41, 0.39), rough=0.4, wear=0.5, dirt=0.9)
    out.add("steel", *[ring(0.150, 0.008, 20, 5).rot(y=90).at(x, 0, 0.785) for x in (-0.70, -0.63)], key="clamp", tint=COPPER, rough=0.35)
    for s in (-1, 1):
        jet = lathe([(0, -0.30), (0.05, -0.30), (0.07, -0.26), (0.075, 0.10), (0.085, 0.11), (0.085, 0.15), (0.072, 0.16), (0.095, 0.38), (0.098, 0.38), (0.090, 0.375), (0.062, 0.16), (0, 0.15)], 16).rot(y=-90)
        out.add("steel", jet.at(-1.03, s * 0.255, 0.72), key="jet", tint=(0.33, 0.29, 0.26), rough=0.38, wear=0.5, dirt=0.9)
        for n in range(3):
            x = -0.98 + n * 0.11
            out.add("steel", tube(smooth_path([(x, s * 0.10, 0.87), (x, s * 0.17, 0.915), (x + 0.01, s * 0.235, 0.88), (x + 0.02, s * 0.25, 0.77)], 3), 0.014, 7), key=f"pipe{n}", tint=COPPER if n != 1 else BARE, rough=0.35)
    out.put(coil(0.042, 0.11, 6).rot(y=90).at(-0.84, 0.0, 0.985), gear(0.07, 0.018, 14, 0.015).rot(z=90).at(-0.505, 0.0, 0.785))
    out.add("steel", box(0.16, 0.10, 0.02, 0.003).at(-0.84, 0, 0.945), tint=DARK)
    out.add("plastic", box(0.16, 0.12, 0.10, 0.006).picture("label3", box=(-0.05, -0.04, 0.05, 0.04)).at(-0.58, -0.27, 0.64), tint=(0.42, 0.40, 0.33), wear=0.5)
    # Hoses that somebody took off, over the side.
    out.put(wires([[(-0.62, -0.18, 0.80), (-0.62, -0.30, 0.95), (-0.61, -0.47, 0.965), (-0.60, -0.625, 0.90), (-0.60, -0.665, 0.74), (-0.62, -0.665, 0.50)], [(-0.76, 0.12, 0.84), (-0.72, 0.28, 0.96), (-0.70, 0.46, 0.955), (-0.69, 0.62, 0.90), (-0.68, 0.66, 0.66)]], 0.013, (BLACK, (0.30, 0.11, 0.07)), 7, 4))
    pick = dice(3)
    out.put(wires([[(-0.52, 0.10 + 0.02 * n, 0.90), (-0.60 - 0.02 * n, 0.12, 0.97 + 0.01 * n), (-0.72, 0.08 + 0.02 * n, 0.98), (-0.80 + pick.uniform(-0.03, 0.03), 0.05, 0.96)] for n in range(4)], 0.005, WIRES, 4, 3))
    return out


def speeder_hatch():
    """A small open hatch in the near side, for the one who kneels."""
    out = Thing().add("steel", box(0.30, 0.006, 0.17, 0.001).at(-0.10, -0.6205, 0.735), tint=(0.10, 0.10, 0.10), wear=0.3, dirt=1.0)
    out.add("paint", *[box(0.32, 0.014, 0.014, 0.003).at(-0.10, -0.624, 0.735 + s * 0.09) for s in (-1, 1)], *[box(0.014, 0.014, 0.18, 0.003).at(-0.10 + s * 0.155, -0.624, 0.735) for s in (-1, 1)], tint=HULL, wear=0.85)
    flap = box(0.30, 0.008, 0.17, 0.003, inset=("f", 0.02, 0.002)).at(0, 0, -0.085)
    out.add("paint", flap.rot(x=-14).at(-0.10, -0.636, 0.640), tint=HULL, wear=0.75)
    out.put(*[breaker_like(n).at(-0.20 + n * 0.045, -0.624, 0.765) for n in range(4)], small_light(AMBER).at(0.02, -0.624, 0.785))
    pick = dice(9)
    return out.put(wires([[(-0.20 + n * 0.03, -0.625, 0.745), (-0.20 + n * 0.035, -0.650, 0.72), (-0.19 + n * 0.04, -0.655, 0.69), (-0.17 + n * 0.035, -0.640 - 0.02 * pick.random(), 0.655)] for n in range(6)], 0.0038, WIRES, 4, 3))


@shared
def breaker_like(n=0):
    return Thing().add("plastic", box(0.034, 0.02, 0.045, 0.003).at(y=-0.01), tint=((0.15, 0.15, 0.155), OXIDE, CREAM)[n % 3], wear=0.5, fine=1.5)


@shared
def trestle(high=0.505, wide=1.06):
    out = Thing().add("paint", box(0.09, wide, 0.075, 0.006).at(z=high - 0.0375), tint=OCHRE, wear=0.85, dirt=0.8)
    for s in (-1, 1):
        for t in (-1, 1):
            out.add("paint", bar((t * 0.035, s * (wide / 2 - 0.13), high - 0.05), (t * 0.17, s * (wide / 2 - 0.05), 0.0), 0.045, 0.030), key="leg", tint=OCHRE, wear=0.8, dirt=0.95)
        out.add("steel", bar((-0.12, s * (wide / 2 - 0.082), 0.18), (0.12, s * (wide / 2 - 0.082), 0.18), 0.028, 0.008), key="tie", tint=DARK)
        out.add("rubber", box(0.085, 0.16, 0.034, 0.008).at(0, s * 0.30, high + 0.015), key="pad", tint=BLACK)
    return out


def life_speeder():
    out = Thing().put(sponson(-1), sponson(1), speeder_nose(), speeder_seats(), speeder_engine(), speeder_hatch())
    for x in (-0.95, -0.20, 0.55):
        out.add("steel", lathe([(0, 0), (0.10, 0), (0.13, 0.012), (0.16, 0.018), (0.17, 0.045), (0, 0.045)], 20).at(x, 0.0, 0.503), key="lift", tint=DARK, wear=0.5, dirt=0.9)
    return out.put(trestle().at(-0.72), trestle().rot(z=3).at(0.66))
