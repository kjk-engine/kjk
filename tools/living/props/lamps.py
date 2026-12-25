"""The lamps between the houses, and two small things that people hold
(as in `held.py`)."""
import math

from goods import *
from kit import *
from machines import GREEN, line_lamp, small_light

TAPE = (0.38, 0.38, 0.36)


def life_lamppost():
    """A mended street lamp: a pole in a drum of stone, with two shaded lamps
    3 m up. Their light stands at (-0.52, 0, 2.77) and (0.52, 0, 2.77)."""
    drum = lathe([(0, 0.0), (0.27, 0.0), (0.285, 0.015), (0.28, 0.10), (0.29, 0.115), (0.28, 0.13), (0.285, 0.23), (0.27, 0.245), (0.25, 0.235), (0, 0.23)], 22)
    out = Thing().add("paint", drum.dented(0.012, 0.25, 3), tint=OCHRE, wear=0.8, dirt=0.9)
    out.add("board", lathe([(0.248, 0.236), (0.12, 0.25), (0, 0.255)][::-1], 18), tint=(0.36, 0.35, 0.33), rough=0.95, dirt=0.8)
    top = (0.02, 0, 3.12)
    out.add("steel", tube([(0, 0, 0.2), (0.004, 0.003, 1.2), (0.008, -0.002, 2.1), top], 0.029, 12), tint=DARK, wear=0.7, dirt=0.5)
    out.add("steel", cylinder(0.036, 0.16, 12).at(0.007, 0, 1.92), tint=BARE, wear=0.6)
    out.add("steel", tube([(-0.60, 0, 3.0), (0.60, 0, 3.0)], 0.017, 8), *[tube([(s * 0.42 + 0.02, 0, 2.995), (0.02, 0, 2.66)], 0.011, 6) for s in (-1, 1)], tint=DARK, wear=0.7)
    for s, tint in ((-1, OLIVE), (1, OXIDE)):
        out.put(hanging_lamp(0.13, 0.15, tint).rot(x=s * 4).at(s * 0.52, 0, 3.0))
    # The cable goes from the box up the pole and along the arm.
    out.add("rubber", tube([(0.055, -0.075, 1.55), (0.045, -0.035, 1.75), (0.036, -0.032, 2.4), (0.040, -0.030, 2.9), (0.16, -0.012, 3.03), (0.50, -0.006, 3.022)], 0.006, 6), tube([(0.02, -0.02, 3.03), (-0.2, -0.008, 3.024), (-0.52, 0.004, 3.022)], 0.006, 6), tint=BLACK)
    out.add("rubber", *[cylinder(0.034, 0.05, 10).at(x, 0, z) for x, z in ((0.008, 2.2), (0.014, 2.72))], key="tape", tint=TAPE, rough=0.6)
    case = box(0.20, 0.10, 0.28, 0.006, inset=("f", 0.025, 0.004)).picture("tag1", (0, -1, 0), box=(-0.07, -0.03, 0.05, 0.06))
    out.add("paint", case.at(0.006, -0.075, 1.42), tint=TEAL, wear=0.7, dirt=0.6)
    out.put(small_light(GREEN, 0.006).at(0.075, -0.126, 1.50))
    return out.add("rubber", tube([(0.0, -0.08, 1.29), (-0.03, -0.09, 0.8), (-0.10, -0.2, 0.28), (-0.20, -0.40, 0.012), (-0.30, -0.62, 0.012)], 0.009, 6), tint=BLACK, dirt=0.8)


SPAN, HIGH, SAG = 8.72, 3.9, 0.5
SPANLAMPS = [(n - 3.5) * 1.08 for n in range(8)]


def life_lampspan():
    """Eight small lamps on a cable from wall to wall, 8.72 m apart."""
    end = SPAN / 2
    height = lambda x: HIGH - SAG * (1 - (x / end) ** 2)  # noqa: E731
    out = Thing().add("rubber", tube(hanging((-end, 0, HIGH), (end, 0, HIGH), SAG, 34), 0.008, 6), tint=BLACK, rough=0.6)
    out.put(*[line_lamp().rot(z=n * 50, y=(-1) ** n * 3).at(x, 0, height(x)) for n, x in enumerate(SPANLAMPS)])
    for s in (-1, 1):
        out.add("steel", ring(0.024, 0.006, 12, 5).rot(x=90).at(s * (end - 0.03), 0, HIGH), key="eye", tint=BARE)
        out.add("steel", cylinder(0.05, 0.02, 10).rot(y=90).at(s * (end - 0.01), 0, HIGH), key="foot", tint=DARK)
    return out


def life_spoon():
    """A ladle of 30 cm. Its bowl is on the little finger's side."""
    out = Thing().add("steel", tube([(0, 0, -0.085), (0.002, 0, 0.0), (0, 0, 0.13), (0.012, 0, 0.15), (0.022, 0, 0.142)], 0.0045, 8), tint=BARE, rough=0.3, wear=0.5)
    bowl = lathe([(0, -0.030), (0.018, -0.026), (0.031, -0.012), (0.035, 0.004), (0.032, 0.004), (0.028, -0.010), (0.016, -0.022), (0, -0.025)], 16)
    return out.add("steel", bowl.at(0.034, 0, -0.105), tint=BARE, rough=0.32, wear=0.5, dirt=0.5)


def life_part():
    """A gear on its shaft, small enough for one hand."""
    out = Thing().put(gear(0.038, 0.018, 12, 0.008, (0.62, 0.48, 0.26)))
    return out.add("steel", cylinder(0.009, 0.075, 10).rot(x=90), cylinder(0.018, 0.034, 10).rot(x=90), tint=BARE, wear=0.4)
