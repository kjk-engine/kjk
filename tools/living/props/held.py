"""Things that people hold. Their origin is in their own middle and they stand
along Z. X runs along the fingers, Y out of the palm and Z toward the
thumb."""
import math

import numpy as np

from goods import *
from kit import *
from machines import GREEN, small_light

GRIP = (0.36, 0.12, 0.08)


def life_wrench():
    """24 cm: an open jaw at the top, a ring at the bottom."""
    def arc(x, z, r, start, end, steps):
        return [(x + r * math.cos(a * TURN), z + r * math.sin(a * TURN)) for a in np.linspace(start, end, steps)]
    jaw = [(0.0065, 0.079), *arc(0, 0.099, 0.0205, -65, 52, 7), (0.0075, 0.1145), (0.0075, 0.098), (-0.0075, 0.098), (-0.0075, 0.1145), *arc(0, 0.099, 0.0205, 128, 245, 7), (-0.0065, 0.079)]
    jaw = [(min(max(x, -0.015), 0.015) if abs(x) > 0.012 else x, z) for x, z in jaw]
    out = Thing().add("steel", prism(jaw, 0.011, 0.0015), tint=BARE, rough=0.3, wear=0.5)
    ring_ = prism(arc(0, -0.105, 0.015, 0, 345, 16), 0.010, 0.0015, holes=[arc(0, -0.105, 0.0085, 0, 300, 6)])
    out.add("steel", ring_, prism([(-0.0075, -0.092), (0.0075, -0.092), (0.0065, 0.083), (-0.0065, 0.083)], 0.007, 0.0015), tint=BARE, rough=0.3, wear=0.5)
    return out.add("rubber", box(0.0165, 0.011, 0.105, 0.003).at(z=-0.022), tint=GRIP, rough=0.7, wear=0.8)


def life_cup():
    """A tall white enamel mug without a handle, chipped, with a red band
    round it. Its white upper part stands out above a hand that is round it."""
    r, h = 0.0395, 0.15
    wall = lathe([(0, -h / 2 + 0.004), (r * 0.80, -h / 2 + 0.004), (r * 0.84, -h / 2), (r * 0.88, -h / 2 + 0.003), (r * 0.93, 0.0), (r * 0.955, 0.004), (r * 0.955, 0.010), (r * 0.94, 0.014), (r, h / 2 - 0.002), (r * 0.985, h / 2), (r * 0.95, h / 2 - 0.003)], 20)
    inner = lathe([(r * 0.95, h / 2 - 0.003), (r * 0.80, -h / 2 + 0.030)], 20)
    def bent(shape):
        return shape.dented(0.0035, 0.035, 5)
    out = Thing().add("paint", bent(wall), tint=(0.82, 0.80, 0.74), rough=0.3, wear=0.5, dirt=0.4)
    out.add("paint", lathe([(r * 0.985, h / 2 - 0.062), (r * 1.025, h / 2 - 0.060), (r * 1.025, h / 2 - 0.040), (r * 0.985, h / 2 - 0.038)], 20), tint=(0.42, 0.045, 0.03), rough=0.3, wear=0.3)
    out.add("steel", bent(inner), tint=(0.30, 0.22, 0.14), rough=0.5, wear=0.1, dirt=0.9)
    return out.add("plastic", lathe([(r * 0.90, h / 2 - 0.030), (0, h / 2 - 0.030)], 16), tint=(0.16, 0.08, 0.035), rough=0.08, wear=0.0, dirt=0.0)


def life_bowl():
    """A deep bowl, 7.5 cm high, with soup in it."""
    r, h = 0.078, 0.075
    wall = lathe([(0, 0), (r * 0.52, 0), (r * 0.60, 0.010), (r * 0.88, h * 0.55), (r, h), (r * 0.94, h), (r * 0.80, h * 0.55), (0, h * 0.55)], 20)
    out = Thing().add("plastic", wall.at(z=-h / 2), tint=OXIDE, rough=0.25, wear=0.6, dirt=0.4)
    soup = lathe([(r * 0.87, 0.0), (r * 0.45, 0.002), (0, 0.0)], 18).dented(0.003, 0.04, 3)
    return out.add("plastic", soup.at(z=h * 0.70 - h / 2), tint=(0.36, 0.17, 0.05), rough=0.12, wear=0.0, dirt=0.2)


def life_cards():
    """A wide fan of five cards, large enough to be seen from some metres
    away. The faces look out of the palm, to +Y."""
    out = Thing()
    for n, turn in enumerate((-34, -17, 0, 17, 34)):
        card = box(0.060, 0.0009, 0.112, 0).at(z=0.066)
        card.picture(f"card{n % 4}", (0, 1, 0)).picture("cardback", (0, -1, 0))
        out.add("plastic", card.rot(y=-turn).at(0, -0.0032 + n * 0.0016, -0.052), tint=PAPER, rough=0.4, wear=0.1, dirt=0.1, fine=2.0)
    return out


def life_broom():
    """A push broom, 1.5 m long, mended with tape."""
    out = Thing().add("board", tube([(0, 0, -0.60), (0.003, 0.0, -0.1), (0, 0.002, 0.4), (0, 0, 0.75)], 0.0135, 10), tint=(0.42, 0.31, 0.19), wear=0.6, dirt=0.7)
    out.add("rubber", tube([(0.001, 0, 0.06), (0.001, 0.001, 0.19)], 0.0155, 10), cylinder(0.0155, 0.05, 10).at(0, 0, 0.725), tint=(0.36, 0.36, 0.35), rough=0.6)
    out.add("steel", lathe([(0.0145, -0.52), (0.0185, -0.52), (0.024, -0.60), (0.0145, -0.60)][::-1], 10), tint=BARE)
    out.add("board", box(0.34, 0.055, 0.040, 0.008).at(z=-0.615), tint=(0.34, 0.20, 0.13), wear=0.7, dirt=0.8)
    pick = dice(2)
    for i in range(12):
        for j in range(2):
            x, y = -0.155 + i * 0.0282, -0.014 + j * 0.028
            tuft = lathe([(0.017, -0.115), (0.013, -0.05), (0.010, 0.0)], 6)
            out.add("board", tuft.rot(x=(8 if j else -8) + pick.uniform(-5, 5), y=pick.uniform(-8, 8) - (i - 5.5) * 1.6).at(x, y, -0.632), key="tuft", tint=(0.20, 0.17, 0.12), rough=0.95, dirt=1.0)
            out.add("board", lathe([(0, -0.112), (0.0165, -0.115)], 6).rot(x=8 if j else -8).at(x, y, -0.632), key="end", tint=(0.13, 0.11, 0.08), rough=0.95)
    return out


@shared
def open_crate():
    """A crate to carry, open at the top: the hands take its grips at the two
    Y faces, 0.42 m apart."""
    x, y, z = 0.36, 0.42, 0.32
    out = Thing()
    for s in (-1, 1):
        wide = box(0.016, y - 0.05, z - 0.03, 0.003)
        wide.picture("mark0", (1, 0, 0), box=(-0.15, -0.075, 0.15, 0.075)).picture("tag1", (-1, 0, 0), box=(-0.10, -0.06, 0.04, 0.05))
        out.add("paint", wide.at(s * (x / 2 - 0.016)), tint=TEAL, wear=0.7, dirt=0.75)
        out.add("paint", box(x - 0.05, 0.016, z - 0.03, 0.003).at(0, s * (y / 2 - 0.024)), key="end", tint=TEAL, wear=0.7, dirt=0.75)
        out.add("paint", box(0.030, y - 0.012, 0.035, 0.005).at(s * (x / 2 - 0.015), 0, z / 2 - 0.0175), key="rim", tint=TEAL, wear=0.9)
        out.add("paint", box(x - 0.062, 0.026, 0.035, 0.005).at(0, s * (y / 2 - 0.019), z / 2 - 0.0175), key="short rim", tint=TEAL, wear=0.9)
    out.add("board", box(x - 0.04, y - 0.05, 0.014, 0).at(z=-z / 2 + 0.013), tint=(0.36, 0.30, 0.21), dirt=1.0)
    edge = box(0.035, 0.035, z - 0.035, 0.005)
    out.add("steel", *[edge.at(sx * (x / 2 - 0.0175), sy * (y / 2 - 0.0235), -0.012) for sx in (-1, 1) for sy in (-1, 1)], key="corner", tint=DARK, wear=0.7)
    for s in (-1, 1):
        # A bar in a frame. The bar's outer side is at the hand.
        out.add("steel", box(0.17, 0.004, 0.085, 0.001).at(0, s * (y / 2 - 0.0125), 0.0), key="well", tint=BLACK, dirt=1.0)
        out.add("rubber", tube([(-0.066, s * (y / 2 - 0.0095), 0.012), (0.066, s * (y / 2 - 0.0095), 0.012)], 0.0095, 8), key="bar", tint=GRIP, rough=0.7, wear=0.8)
        out.add("steel", *[box(0.016, 0.018, 0.07, 0.003).at(t * 0.074, s * (y / 2 - 0.009), 0.0) for t in (-1, 1)], key="holder", tint=DARK)
    return out


def life_box():
    """The crate full of food for the kitchen: it stands above the rim."""
    out = Thing().put(open_crate())
    # What lies below is out of sight.
    out.add("board", box(0.31, 0.36, 0.012, 0).at(z=0.034), tint=(0.30, 0.25, 0.18), dirt=0.9)
    sack = cushion(0.17, 0.20, 0.17, 12, 6).dented(0.008, 0.06, 2)
    out.add("board", sack.rot(z=12).at(-0.065, -0.085, 0.115), tint=(0.50, 0.42, 0.28), rough=0.95, wear=0.3)
    out.add("rubber", ring(0.022, 0.006, 10, 5).at(-0.065, -0.085, 0.196), tint=(0.28, 0.20, 0.12))
    out.put(carton(kind=0).rot(z=8).at(0.075, -0.115, 0.04), carton(kind=2).rot(z=-14).at(0.07, -0.108, 0.142))
    out.put(bottle(0).at(-0.105, 0.075, 0.04), bottle(1).at(-0.03, 0.075, 0.04), bottle(2).at(-0.105, 0.150, 0.04))
    out.put(tin(1).at(0.05, 0.03, 0.04), tin(4).at(0.12, 0.05, 0.04), tin(3).at(0.062, 0.12, 0.04), tin(1).rot(z=40).at(0.055, 0.035, 0.15))
    out.add("board", cushion(0.10, 0.09, 0.08, 10, 5).at(0.125, 0.14, 0.085), cushion(0.09, 0.08, 0.075, 10, 5).at(-0.03, 0.155, 0.08), key="root", tint=(0.44, 0.23, 0.12), rough=0.8)
    return out


def life_box_e():
    """The crate after everything has been taken out."""
    out = Thing().put(open_crate())
    out.put(crumpled(0.13, 3).at(0.06, -0.07, -0.10), crumpled(0.09, 8).at(-0.07, 0.10, -0.115))
    return out


def life_credits():
    """Four credit chips, held as a small stack."""
    out = Thing()
    for n, (x, z, turn) in enumerate(((-0.004, -0.002, -9), (0.0, 0.0, 3), (0.002, 0.001, 9), (0.0, 0.0, -2))):
        chip = prism([(-0.021, -0.0125), (0.015, -0.0125), (0.021, -0.006), (0.021, 0.0125), (-0.021, 0.0125)], 0.0021, 0.0005)
        body = Thing().add("steel", chip, tint=[(0.62, 0.52, 0.30), (0.55, 0.56, 0.57)][n % 2], rough=0.22, wear=0.3)
        body.add("paint", box(0.006, 0.0025, 0.0252, 0).at(-0.011), tint=[OXIDE, TEAL][n % 2])
        out.put(body.rot(y=turn).at(x, -0.0037 + n * 0.0025, z))
    return out


def life_datapad():
    """A small slab with a lit screen that looks out of the palm, to +Y."""
    x, z = 0.12, 0.17
    frame = box(x, 0.012, z, 0.004, 2, inset=("b", 0.010, 0.002))
    out = Thing().add("plastic", frame.at(y=-0.001), tint=(0.17, 0.18, 0.19), rough=0.45, wear=0.7, dirt=0.6)
    screen = Shape([(0.047, 0.0036, -0.052), (-0.047, 0.0036, -0.052), (-0.047, 0.0036, 0.073), (0.047, 0.0036, 0.073)], [(0, 1, 2, 3)])
    out.add("screen", screen.picture("screen1", (0, 1, 0)), glow=0.6, fine=4.0)
    out.add("rubber", *[box(0.014, 0.010, 0.022, 0.003).at(sx * (x / 2 - 0.006), -0.001, sz * (z / 2 - 0.010)) for sx in (-1, 1) for sz in (-1, 1)], key="corner", tint=GRIP, rough=0.7)
    out.add("plastic", *[box(0.016, 0.004, 0.008, 0.001).at(px, 0.0045, -0.066) for px in (-0.030, -0.008, 0.014)], key="key", tint=CREAM, rough=0.4)
    out.put(small_light(GREEN, 0.0028).rot(z=180).at(0.038, 0.0045, -0.066))
    return out.add("plastic", box(0.07, 0.003, 0.05, 0.001).at(0, -0.0065, 0.02), tint=(0.10, 0.10, 0.10))
