"""Machines: the heater, the generator, the electrical box, the terminal, the
speeder and the line of lamps."""
import math

import numpy as np

from goods import *
from kit import *

COPPER, RED_WIRE, YELLOW_WIRE, GREY_WIRE = (0.50, 0.26, 0.13), (0.42, 0.12, 0.08), (0.52, 0.40, 0.12), (0.34, 0.34, 0.33)
GREEN, AMBER, RED = (0.25, 1.0, 0.45), (1.0, 0.62, 0.12), (1.0, 0.14, 0.06)
WIRES = (BLACK, RED_WIRE, YELLOW_WIRE, GREY_WIRE)


@shared
def small_light(tint=GREEN, r=0.007, glow=0.7):
    """A lamp the size of a button, in front of the plane y 0."""
    out = Thing().add("glow", lathe([(r, 0), (r * 0.8, r * 0.7), (0, r)], 7).rot(x=90).at(y=-0.003), tint=tint, glow=glow)
    return out.add("steel", lathe([(r * 1.5, 0), (r * 1.4, 0.003), (r, 0.003)], 8).rot(x=90), tint=DARK)


@shared
def stud(r=0.012, out_by=0.045):
    """A bolt with its nut that sticks out of the plane y 0."""
    out = Thing().add("steel", cylinder(r * 0.55, out_by, 8, 0.002).rot(x=90).at(y=-out_by / 2), tint=BARE, wear=0.3)
    return out.add("steel", lathe([(r * 1.45, 0), (r * 1.45, 0.003), (0, 0.003)], 12).rot(x=90), lathe([(r, 0.003), (r, 0.013), (r * 0.8, 0.015), (0, 0.015)], 6).rot(x=90), tint=BARE, wear=0.6, fine=1.5)


@shared
def louvres(wide, high, count, tint=DARK):
    """Slanted slats in a frame, in front of the plane y 0, about the origin."""
    out = Thing().add("steel", *[box(wide - 0.01, 0.016, 0.003, 0).rot(x=35).at(0, -0.006, (n + 0.5) * high / count - high / 2) for n in range(count)], key="slat", tint=tint, wear=0.7)
    return out.add("steel", *[box(0.012, 0.018, high, 0.002).at(s * wide / 2, -0.008, 0) for s in (-1, 1)], *[box(wide + 0.012, 0.018, 0.012, 0.002).at(0, -0.008, s * high / 2) for s in (-1, 1)], tint=tint, wear=0.8)


def life_heater():
    """A street heater: a burner on a round foot, with glowing rods in a cage
    under a hood."""
    out = Thing()
    foot = lathe([(0.223, 0.0), (0.223, 0.035), (0.205, 0.055), (0.175, 0.065), (0.165, 0.10), (0.165, 0.36), (0.172, 0.365), (0.172, 0.40), (0.150, 0.415), (0, 0.415)], 28)
    out.add("paint", foot.dented(0.006, 0.15, 1, lambda p: (p[:, 2] < 0.38) * 1.0).wrapped("hazard", 0.115, 0.165, 5), tint=OXIDE, wear=0.72, dirt=0.85, fine=1.1)
    out.put(louvres(0.15, 0.13, 6).at(0, -0.163, 0.245), small_light(AMBER).at(0.115, -0.122, 0.33))
    out.add("rubber", cylinder(0.022, 0.022, 12).rot(x=90).at(0, -0.176, 0.345), tint=BLACK).add("steel", box(0.004, 0.003, 0.018, 0).at(0, -0.188, 0.351), tint=CREAM)
    # The rods stand round a dull mirror.
    out.add("steel", lathe([(0.085, 0.415), (0.075, 0.44), (0.075, 0.90), (0.085, 0.925)], 14), tint=(0.62, 0.60, 0.56), rough=0.22, wear=0.1, dirt=0.4)
    for n in range(7):
        a = n * 2 * math.pi / 7 + 0.2
        x, y = 0.112 * math.cos(a), 0.112 * math.sin(a)
        out.add("glow", cylinder(0.012, 0.41, 8, 0.003).at(x, y, 0.67), key="rod", tint=HOT, glow=0.95)
        out.add("steel", *[cylinder(0.017, 0.03, 8, 0.003).at(x, y, z) for z in (0.445, 0.89)], key="holder", tint=CREAM, rough=0.6)
    for n in range(14):
        a = n * math.pi / 7
        c, s = math.cos(a), math.sin(a)
        out.add("steel", tube([(0.160 * c, 0.160 * s, 0.41), (0.176 * c, 0.176 * s, 0.50), (0.176 * c, 0.176 * s, 0.84), (0.165 * c, 0.165 * s, 0.93)], 0.0038, 4, ends=False), key="cage", tint=DARK, wear=0.9)
    out.add("steel", *[ring(0.179, 0.0045, 28, 5).at(z=z) for z in (0.50, 0.61, 0.73, 0.84)], key="hoop", tint=DARK, wear=0.9)
    hood = lathe([(0.0, 0.925), (0.155, 0.925), (0.205, 0.915), (0.223, 0.905), (0.224, 0.915), (0.200, 0.955), (0.120, 1.010), (0.060, 1.030), (0.055, 1.060), (0.075, 1.068), (0.070, 1.090), (0, 1.098)], 28)
    out.add("paint", hood.dented(0.008, 0.15, 4, lambda p: (p[:, 2] < 1.0) * 1.0), tint=OXIDE, wear=0.85, dirt=0.8)
    # Its gas pipe goes down the back.
    out.add("steel", tube(smooth_path([(0.06, 0.150, 0.08), (0.06, 0.196, 0.13), (0.06, 0.200, 0.28), (0.05, 0.190, 0.36), (0.04, 0.14, 0.43)], 4), 0.011, 8), tint=COPPER, rough=0.35)
    out.put(hand_wheel(0.028).rot(x=90).at(0.06, 0.216, 0.22))
    return out


def life_machine():
    """A generator with its front taken off, for somebody who kneels at it.
    Its inside is a block on a frame, with coils, gears and hoses."""
    deep = 0.45
    out = Thing()
    # A front frame, a shell with the same opening, and a closed back.
    hole = [(-0.34, 0.17), (0.30, 0.17), (0.34, 0.21), (0.34, 0.71), (0.30, 0.75), (-0.34, 0.75)]
    edge = [(-0.45, 0.05), (0.45, 0.05), (0.45, 0.80), (0.40, 0.85), (-0.40, 0.85), (-0.45, 0.80)]
    small = [(x * 0.985, 0.45 + (z - 0.45) * 0.985) for x, z in edge]
    face = prism(edge, 0.035, 0.004, holes=[hole]).at(0, 0.0175).picture("mark1", box=(0.10, 0.76, 0.30, 0.84))
    out.add("paint", face, tint=OCHRE, wear=0.72, dirt=0.85, fine=1.2)
    out.add("paint", prism(small, 0.20, 0.0, holes=[hole]).at(0, 0.135), prism(small, 0.195, 0.006, 2).at(0, 0.3325), tint=OCHRE, wear=0.6, dirt=0.9)
    out.add("paint", prism(edge, 0.03, 0.004).at(0, 0.435), tint=OCHRE, wear=0.72, dirt=0.85)
    out.add("rubber", *[box(0.10, 0.36, 0.05, 0.010).at(s * 0.36, deep / 2, 0.025) for s in (-1, 1)], key="foot", tint=BLACK)
    out.put(louvres(0.20, 0.24, 9).rot(z=90).at(0.444, 0.25, 0.50), louvres(0.36, 0.20, 8).rot(z=180).at(0.10, deep, 0.42))
    for px, pz in ((-0.41, 0.09), (0.41, 0.09), (-0.41, 0.45), (0.41, 0.45), (-0.385, 0.79), (0.385, 0.79), (0.0, 0.79), (0.0, 0.11)):
        out.put(bolt(0.009, 0.006).rot(x=90).at(px, 0, pz))
    return out.put(machine_inside(), machine_cover())


def machine_inside():
    """What the opening shows: a block with two loose bolts, coils, gears, a
    pump and hoses."""
    out, back = Thing(), 0.23
    out.add("steel", box(0.67, 0.006, 0.57, 0).at(0, back, 0.46), tint=(0.13, 0.13, 0.125), wear=0.4, dirt=1.0)
    # One bolt stands at 0.63 m, the other at 0.50 m.
    block = box(0.24, 0.13, 0.27, 0.008, 2, inset=("f", 0.022, 0.006))
    out.add("steel", block.at(0.025, 0.083, 0.565), tint=(0.36, 0.35, 0.33), wear=0.6, dirt=0.9, fine=1.3)
    out.add("steel", *[box(0.20, 0.02, 0.05, 0.003).at(0.025, 0.16, z) for z in (0.46, 0.67)], *[box(0.05, 0.10, 0.03, 0.003).at(0.025, 0.19, z) for z in (0.46, 0.67)], tint=DARK)
    out.put(stud().at(0.0, 0.022, 0.63), stud().at(0.05, 0.022, 0.50))
    out.put(*[bolt(0.007, 0.005).rot(x=90).at(0.025 + sx * 0.108, 0.018, 0.565 + sz * 0.123) for sx in (-1, 1) for sz in (-1, 1)])
    out.put(coil(0.062, 0.19, 9).at(-0.215, 0.11, 0.60), coil(0.040, 0.13, 7).rot(y=90).at(-0.21, 0.10, 0.27))
    out.add("steel", box(0.17, 0.12, 0.012, 0.002).at(-0.215, 0.14, 0.485), box(0.20, 0.10, 0.012, 0.002).at(-0.21, 0.12, 0.222), tint=DARK)
    out.put(gear(0.088, 0.022, 16, 0.018).at(0.240, 0.075, 0.625), gear(0.050, 0.024, 10, 0.012, DARK).rot(y=11).at(0.268, 0.073, 0.490))
    out.add("steel", cylinder(0.016, 0.20, 10).rot(x=90).at(0.240, 0.14, 0.625), cylinder(0.011, 0.20, 10).rot(x=90).at(0.268, 0.14, 0.490), tint=BARE, rough=0.3)
    out.add("paint", lathe([(0, -0.09), (0.050, -0.085), (0.060, -0.06), (0.060, 0.05), (0.048, 0.075), (0.02, 0.085), (0, 0.085)], 16).rot(y=90).at(0.12, 0.10, 0.275), tint=TEAL, wear=0.7, dirt=0.9)
    out.add("steel", *[ring(0.062, 0.005, 16, 5).rot(y=90).at(0.12 + dx, 0.10, 0.275) for dx in (-0.045, 0.035)], key="band", tint=BARE)
    pipes = [[(0.21, 0.10, 0.275), (0.275, 0.09, 0.275), (0.305, 0.09, 0.31), (0.31, 0.11, 0.42), (0.31, 0.17, 0.47), (0.31, 0.23, 0.48)], [(0.03, 0.10, 0.275), (-0.03, 0.09, 0.275), (-0.055, 0.09, 0.31), (-0.055, 0.11, 0.42), (-0.055, 0.15, 0.52), (-0.055, 0.23, 0.56)]]
    out.add("steel", *[tube(smooth_path(p, 3), 0.013, 8) for p in pipes], tint=COPPER, rough=0.32, wear=0.2)
    # Hoses and torn wires that hang out over the frame.
    hoses = [[(-0.30, 0.12, 0.70), (-0.20, 0.03, 0.725), (-0.06, 0.03, 0.735), (0.03, 0.10, 0.715)], [(-0.31, 0.12, 0.48), (-0.28, 0.03, 0.42), (-0.29, -0.03, 0.27), (-0.27, -0.06, 0.10), (-0.20, -0.15, 0.014), (-0.05, -0.20, 0.011), (0.10, -0.17, 0.010)],
             [(0.13, 0.12, 0.42), (0.17, 0.02, 0.37), (0.16, -0.025, 0.24), (0.20, -0.05, 0.10), (0.27, -0.12, 0.012), (0.40, -0.13, 0.010), (0.52, -0.05, 0.010)]]
    out.put(wires(hoses, 0.009, (BLACK, (0.30, 0.11, 0.07), BLACK), 7))
    pick = dice(4)
    for n in range(7):
        x = -0.17 + n * 0.018
        out.put(wires([[(x, 0.08, 0.43), (x + pick.uniform(-0.01, 0.01), 0.03, 0.40), (x + pick.uniform(-0.03, 0.03), -0.01 - 0.02 * pick.random(), 0.35), (x + pick.uniform(-0.05, 0.05), -0.02, 0.31 - 0.05 * pick.random())]], 0.0032, (WIRES[n % 4],), 4, 3))
    out.add("plastic", box(0.15, 0.05, 0.035, 0.003).at(-0.115, 0.09, 0.437), tint=(0.42, 0.40, 0.33), wear=0.4)
    out.put(small_light(RED).at(0.118, 0.017, 0.655), small_light(GREEN).at(0.085, 0.017, 0.655))
    # The work lamp hangs on a hook in the upper left corner.
    out.add("steel", tube(smooth_path([(-0.30, 0.01, 0.80), (-0.30, -0.02, 0.805), (-0.30, -0.045, 0.785), (-0.30, -0.05, 0.75)], 3), 0.004, 5), tint=DARK)
    out.put(cage_lamp().at(-0.30, -0.05, 0.75))
    return out.put(wires([[(-0.30, -0.05, 0.745), (-0.33, -0.05, 0.80), (-0.36, 0.02, 0.857), (-0.38, 0.15, 0.856), (-0.41, 0.35, 0.856), (-0.455, 0.46, 0.78), (-0.46, 0.465, 0.4), (-0.45, 0.46, 0.02)]], 0.006))


@shared
def cage_lamp(glow=0.9):
    """A hand lamp that hangs from its top, with its bulb in a wire cage. The
    light stands at z -0.10."""
    out = Thing().add("rubber", lathe([(0, -0.062), (0.020, -0.060), (0.021, -0.02), (0.012, 0.0), (0, 0.0)], 10), tint=(0.42, 0.25, 0.08), rough=0.6)
    out.add("glow", lathe([(0, -0.135), (0.016, -0.128), (0.021, -0.105), (0.017, -0.075), (0.012, -0.061)], 10), tint=WARM, glow=glow)
    for n in range(5):
        a = n * 2 * math.pi / 5
        out.add("steel", tube([(0.020 * math.cos(a), 0.020 * math.sin(a), -0.055), (0.032 * math.cos(a), 0.032 * math.sin(a), -0.085), (0.030 * math.cos(a), 0.030 * math.sin(a), -0.130), (0.0, 0.0, -0.152)], 0.0018, 4, ends=False), key="wire", tint=BARE)
    return out.add("steel", ring(0.0325, 0.0018, 12, 4).at(z=-0.10), tint=BARE)


def machine_cover():
    """The panel that came off, against the machine's left side."""
    panel = box(0.60, 0.012, 0.56, 0.003, inset=("f", 0.05, 0.004))
    panel.picture("mark3", box=(-0.16, -0.16, 0.16, 0.0))
    out = Thing().add("paint", panel.dented(0.010, 0.3, 9), tint=OCHRE, wear=0.8, dirt=0.8, fine=1.2)
    out.put(louvres(0.34, 0.12, 5).at(0, -0.004, 0.14), grip(0.14).at(0, -0.006, -0.21))
    return out.at(z=0.28).rot(x=-13).rot(z=-90).at(-0.63, 0.22, 0.003)


def life_panel():
    """An electrical box that hangs on a wall with its door open."""
    x, deep, z0, z1 = 0.40, 0.12, 0.83, 1.78
    middle = (z0 + z1) / 2
    out = Thing()
    wall = 0.012
    # The box: a back and four sides.
    out.add("paint", box(2 * x, 0.006, z1 - z0, 0.001).at(0, deep - 0.003, middle), tint=(0.36, 0.37, 0.35), wear=0.3, dirt=0.9)
    for s in (-1, 1):
        out.add("paint", box(wall, deep, z1 - z0, 0.002).at(s * (x - wall / 2), deep / 2, middle), tint=SLATE, wear=0.7, dirt=0.8)
        out.add("paint", box(2 * x, deep, wall, 0.002).at(0, deep / 2, middle + s * ((z1 - z0) / 2 - wall / 2)), tint=SLATE, wear=0.7, dirt=0.8)
        out.add("rubber", box(0.012, 0.010, z1 - z0 - 0.03, 0.002).at(s * (x - 0.018), 0.008, middle), key="seal", tint=BLACK)
    # The door: open to the left, past the wall's own line.
    door = box(0.76, 0.016, 0.93, 0.004, inset=("fb", 0.03, 0.004))
    door.picture("hazard", box=(-0.33, 0.30, 0.33, 0.40)).picture("mark2", box=(-0.16, -0.14, 0.16, 0.02))
    door.picture("label2", (0, 1, 0), box=(-0.14, -0.02, 0.14, 0.24))
    leaf = Thing().add("paint", door, tint=SLATE, wear=0.72, dirt=0.75, fine=1.1)
    leaf.add("steel", box(0.03, 0.03, 0.12, 0.004).at(0.33, -0.02, 0.0), tint=DARK)
    # Closed, the door would lie in front of the box with its hinge at -X.
    out.put(leaf.at(0.38, -0.010, 0).rot(z=-162).at(-x, -0.006, middle))
    out.add("steel", *[cylinder(0.009, 0.09, 10).at(-x - 0.003, -0.008, middle + dz) for dz in (-0.34, 0.0, 0.34)], key="hinge", tint=BARE)
    # Two rails with breakers.
    plate = deep - 0.012
    for z, count, start in ((1.665, 9, -0.05), (0.945, 7, 0.03)):
        out.add("steel", box(0.44, 0.012, 0.035, 0.002).at(0.13, plate, z), key="rail", tint=BARE)
        for n in range(count):
            out.put(breaker(n in (2, 6)).at(start + n * 0.043, plate, z))
    # The bus block that the electrician works on. Its two bolts stand at the
    # heights 1.33 and 1.17.
    out.add("plastic", box(0.17, 0.045, 0.34, 0.006, inset=("f", 0.016, 0.004)).at(0.02, 0.078, 1.25), tint=(0.33, 0.14, 0.09), rough=0.5, wear=0.5, dirt=0.8, fine=1.3)
    out.add("steel", box(0.05, 0.010, 0.10, 0.002).at(0.03, 0.050, 1.33), box(0.05, 0.010, 0.10, 0.002).at(0.0, 0.050, 1.17), key="bus", tint=COPPER, rough=0.3, wear=0.2)
    out.put(stud(0.012, 0.050).at(0.03, 0.045, 1.33), stud(0.012, 0.050).at(0.0, 0.045, 1.17))
    out.put(coil(0.034, 0.10, 6).at(0.20, 0.07, 1.42), coil(0.034, 0.10, 6).at(0.29, 0.07, 1.42))
    out.add("paint", box(0.17, 0.06, 0.20, 0.005, inset=("f", 0.012, 0.004)).at(0.26, 0.08, 1.18), tint=CREAM, wear=0.55, dirt=0.8, fine=1.3)
    out.add("screen", Shape([(0.195, 0.0525, 1.205), (0.325, 0.0525, 1.205), (0.325, 0.0525, 1.265), (0.195, 0.0525, 1.265)], [(0, 1, 2, 3)]).picture("screen2"), glow=0.45, fine=2.0)
    out.put(*[small_light(tint).at(0.205 + n * 0.028, 0.053, 1.175) for n, tint in enumerate((GREEN, GREEN, AMBER, GREEN, RED))])
    out.put(*[small_light(tint, 0.009).at(0.36, 0.09, 1.55 + n * 0.035) for n, tint in enumerate((RED, AMBER))])
    # The thick cable at the left, in front of the box, and the thin ones.
    out.add("rubber", tube(smooth_path([(-0.27, 0.06, 1.768), (-0.26, 0.03, 1.72), (-0.20, -0.028, 1.60), (-0.19, -0.032, 1.45), (-0.19, -0.032, 1.20), (-0.195, -0.028, 1.02), (-0.24, 0.02, 0.90), (-0.25, 0.06, 0.842)], 4), 0.021, 10), tint=(0.13, 0.13, 0.13), rough=0.55, wear=0.4)
    out.add("steel", *[lathe([(0.027, -0.018), (0.030, -0.012), (0.030, 0.012), (0.027, 0.018)], 10).at(-0.19, -0.032, z) for z in (1.10, 1.50)], key="sleeve", tint=BARE)
    pick = dice(12)
    for n in range(9):
        x0, x1 = -0.05 + n * 0.043, pick.choice((-0.06, -0.03, 0.09, 0.17, 0.33))
        out.put(wires([[(x0, 0.085, 1.63), (x0 + 0.005, 0.045 + 0.01 * (n % 3), 1.58), (x1, 0.04 + 0.012 * (n % 3), 1.53), (x1 + 0.01, 0.075, 1.44 + 0.02 * (n % 3))]], 0.0042, (WIRES[n % 4],), 5, 3))
    for n in range(7):
        x0, x1 = 0.03 + n * 0.043, pick.choice((-0.05, -0.02, 0.03, 0.10, 0.22, 0.30))
        out.put(wires([[(x0, 0.085, 0.975), (x0, 0.045 + 0.01 * (n % 3), 1.01), (x1, 0.05, 1.04), (x1, 0.08, 1.085)]], 0.0042, (WIRES[(n + 1) % 4],), 5, 3))
    # Two wires that somebody pulled out.
    out.put(wires([[(-0.06, 0.07, 1.38), (-0.09, 0.0, 1.36), (-0.10, -0.06, 1.29), (-0.08, -0.075, 1.22)], [(-0.06, 0.07, 1.20), (-0.10, 0.01, 1.17), (-0.12, -0.05, 1.10), (-0.115, -0.06, 1.03)]], 0.0045, (RED_WIRE, YELLOW_WIRE), 5, 4))
    out.add("steel", *[tube([a, b], 0.0022, 4) for a, b in (((-0.08, -0.075, 1.22), (-0.077, -0.076, 1.203)), ((-0.115, -0.06, 1.03), (-0.114, -0.061, 1.013)))], tint=COPPER, rough=0.3)
    for px in (-0.30, 0.02, 0.30):
        out.add("steel", lathe([(0.026, 0), (0.026, 0.03), (0.020, 0.032), (0.0, 0.032)], 12).at(px, 0.065, z0 + 0.010), key="gland", tint=DARK)
    out.add("plastic", *[box(0.20, 0.03, 0.028, 0.003).at(-0.24 + 0.0 * n, 0.095, 1.36 - n * 0.22) for n in range(2)], key="block", tint=(0.42, 0.40, 0.33), wear=0.4)
    return out


@shared
def breaker(off=False):
    """A switch on a rail, in front of the plane y 0."""
    out = Thing().add("plastic", box(0.038, 0.045, 0.075, 0.003).at(y=-0.0225), tint=(0.15, 0.15, 0.155), rough=0.5, wear=0.5, fine=1.6)
    out.add("plastic", box(0.014, 0.022, 0.018, 0.002).rot(x=-25 if off else 25).at(0, -0.050, -0.010 if off else 0.010), tint=OXIDE if off else CREAM, rough=0.4, fine=1.6)
    return out


@shared
def key_cap(tint=(0.30, 0.30, 0.29)):
    return Thing().add("plastic", box(0.030, 0.030, 0.012, 0.003, taper=0.82).at(z=0.006), tint=tint, rough=0.45, wear=0.55, dirt=0.7, fine=1.8)


@shared
def lit_key(tint=AMBER):
    return Thing().add("glow", box(0.030, 0.030, 0.010, 0.003, taper=0.82).at(z=0.005), tint=tint, glow=0.4)


def life_console():
    """A terminal to stand at: a sloping desk of keys on a narrow foot, and a
    lit screen under a hood."""
    wide, out = 0.80, Thing()
    slope = math.degrees(math.atan2(0.10, 0.28))
    # Two cheeks hold everything between them.
    cheek = [(0.02, 0.90), (0.0, 0.95), (0.0, 0.985), (0.285, 1.09), (0.33, 1.15), (0.27, 1.55), (0.30, 1.585), (0.46, 1.555), (0.55, 1.10), (0.55, 0.90), (0.46, 0.78), (0.46, 0.0), (0.12, 0.0), (0.12, 0.76)]
    for s in (-1, 1):
        plate = prism(cheek, 0.035, 0.005, 1).rot(z=90)
        out.add("paint", plate.at(s * (wide / 2 - 0.0175)), tint=TEAL, wear=0.7, dirt=0.8)
    inner = wide - 0.07
    def across(outline, tint, surface="paint", **look):
        out.add(surface, prism(outline, inner, 0.002).rot(z=90), tint=tint, **look)
    across([(0.03, 0.915), (0.012, 0.965), (0.285, 1.0625), (0.50, 1.0625), (0.50, 0.915)], SLATE, wear=0.6, dirt=0.85, fine=1.1)
    across([(0.338, 1.06), (0.398, 1.545), (0.46, 1.53), (0.53, 1.06)], SLATE, wear=0.55, dirt=0.8)
    across([(0.14, 0.03), (0.14, 0.915), (0.44, 0.915), (0.44, 0.03)], OLIVE, wear=0.7, dirt=0.95)
    across([(0.255, 1.545), (0.245, 1.565), (0.30, 1.60), (0.47, 1.565), (0.46, 1.53)], DARK, "steel", wear=0.7)
    # The desk: rows of keys, a few of them lit, a wheel and two levers. The
    # keys' tops lie on the surface from 0.98 m at y 0 to 1.08 m at y 0.28.
    desk, pick = Thing(), dice(6)
    for i in range(12):
        for j in range(5):
            if (i, j) in ((3, 4), (10, 0)) or i == 8:
                continue
            lit = pick.random() < 0.11
            desk.put((lit_key(pick.choice((AMBER, GREEN, RED))) if lit else key_cap(((0.30, 0.30, 0.29), (0.45, 0.43, 0.37))[i > 8])).at(-0.30 + i * 0.0365, 0.055 + j * 0.0385, 0))
    desk.add("steel", box(0.45, 0.215, 0.004, 0.001).at(-0.10, 0.132, 0.0005), tint=(0.16, 0.16, 0.16), wear=0.6)
    desk.put(hand_wheel(0.036, OXIDE).at(0.235, 0.20, 0.022)).add("steel", cylinder(0.008, 0.03, 8).at(0.235, 0.20, 0.010), tint=BARE)
    for n, lean in enumerate((-18, 14)):
        x = 0.205 + n * 0.06
        desk.add("rubber", box(0.018, 0.085, 0.003, 0.001).at(x, 0.085, 0.001), key="slot", tint=BLACK)
        desk.add("steel", tube([(0, 0, 0), (0, 0, 0.045)], 0.004, 6).rot(x=lean).at(x, 0.085, 0), key="lever", tint=BARE).add("plastic", cylinder(0.010, 0.016, 8, 0.004).at(z=0.048).rot(x=lean).at(x, 0.085, 0), key="knob", tint=OXIDE)
    desk.put(*[small_light(tint).rot(x=-90).at(0.30, 0.04 + n * 0.03, 0.001) for n, tint in enumerate((GREEN, AMBER, GREEN))])
    out.put(desk.rot(x=slope).at(0, 0.0, 0.965))
    # The screen, its middle at 1.32 m, in a thick frame.
    lean = -math.degrees(math.atan2(0.06, 0.485))
    front = Thing()
    frame = prism([(-0.335, -0.215), (0.335, -0.215), (0.335, 0.215), (-0.335, 0.215)], 0.035, 0.007, 2, holes=[[(-0.290, -0.178), (0.290, -0.178), (0.290, 0.178), (-0.290, 0.178)]])
    front.add("plastic", frame, tint=(0.17, 0.17, 0.17), rough=0.5, wear=0.6, dirt=0.6, fine=1.2)
    front.add("screen", Shape([(-0.292, 0.010, -0.181), (0.292, 0.010, -0.181), (0.292, 0.010, 0.181), (-0.292, 0.010, 0.181)], [(0, 1, 2, 3)]).picture("screen0"), glow=0.75, fine=1.6)
    out.put(front.rot(x=lean).at(0, 0.350, 1.32))
    # The foot: a plate with a vent, a socket and the cables.
    out.put(louvres(0.40, 0.16, 7).at(-0.08, 0.139, 0.28), louvres(0.46, 0.30, 11).rot(z=180).at(0, 0.442, 0.55))
    out.add("paint", box(0.60, 0.010, 0.36, 0.003, inset=("f", 0.02, 0.003)).picture("mark0", box=(-0.24, -0.11, 0.24, 0.13)).at(0, 0.134, 0.62), tint=OCHRE, wear=0.75, dirt=0.85, fine=1.2)
    out.put(*[bolt(0.008, 0.005).rot(x=90).at(sx * 0.28, 0.129, 0.62 + sz * 0.16) for sx in (-1, 1) for sz in (-1, 1)])
    out.add("steel", box(wide, 0.40, 0.03, 0.005).at(0, 0.29, 0.015), tint=DARK, wear=0.8)
    out.put(wires([[(0.26, 0.13, 0.30), (0.28, 0.06, 0.27), (0.29, 0.05, 0.14), (0.31, 0.07, 0.045), (0.34, 0.14, 0.036)], [(-0.15, 0.44, 0.35), (-0.16, 0.50, 0.30), (-0.17, 0.52, 0.10), (-0.20, 0.54, 0.013), (-0.33, 0.55, 0.012)], [(0.10, 0.44, 0.35), (0.12, 0.51, 0.28), (0.13, 0.52, 0.10), (0.16, 0.55, 0.014), (0.36, 0.57, 0.012)]], 0.011, (BLACK, (0.30, 0.11, 0.07), BLACK), 7, 4))
    return out


@shared
def line_lamp(glow=0.9):
    """A small lamp that hangs from a cable at the origin. Its light stands at
    z -0.11."""
    out = Thing().add("rubber", lathe([(0, -0.055), (0.017, -0.053), (0.019, -0.012), (0.010, 0.010), (0, 0.010)], 10), tint=BLACK, rough=0.6)
    out.add("paint", lathe([(0.012, -0.034), (0.020, -0.034), (0.055, -0.058), (0.056, -0.062), (0.020, -0.040), (0.012, -0.040)][::-1], 14), tint=OLIVE, wear=0.7)
    return out.add("glow", lathe([(0, -0.128), (0.017, -0.122), (0.025, -0.102), (0.020, -0.078), (0.011, -0.054)], 10), tint=WARM, glow=glow)


LAMPLINE = [-2.1, -1.27, -0.42, 0.42, 1.27, 2.1]


def life_lampline():
    """Six small lamps on a cable between two points 5 m apart."""
    a, b, sag = (-2.5, 0, 2.9), (2.5, 0, 2.9), 0.35
    height = lambda x: 2.9 - sag * (1 - (x / 2.5) ** 2)  # noqa: E731
    out = Thing().add("rubber", tube(hanging(a, b, sag, 24), 0.007, 6), tint=BLACK, rough=0.6)
    # A second wire winds round the first.
    turns = np.linspace(0, 1, 61)
    out.add("rubber", tube([(-2.5 + 5 * t, 0.011 * math.cos(t * 75), height(-2.5 + 5 * t) + 0.011 * math.sin(t * 75)) for t in turns], 0.004, 4), tint=(0.30, 0.28, 0.22), rough=0.6)
    out.put(*[line_lamp().rot(z=n * 50, y=(-1) ** n * 3).at(x, 0, height(x)) for n, x in enumerate(LAMPLINE)])
    for s in (-1, 1):
        out.add("steel", ring(0.022, 0.005, 12, 5).rot(x=90).at(s * 2.5, 0, 2.9), key="eye", tint=BARE)
        out.add("rubber", cylinder(0.014, 0.07, 8).rot(y=90 + s * 15).at(s * 2.44, 0, height(2.44)), key="tape", tint=(0.38, 0.38, 0.36))
    return out
