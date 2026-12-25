"""The back against a counter, the face to the room: with a cup, and with a bowl
to eat from. Sheets: sheets/counters.md."""
import numpy as np

import rig
from clips_idle import at, quiet
from clips_leaning import WALL
from clips_meals import bites, bowl, carried, right_side
from clips_together import hand, sip
from clips_trades import TOP, chews
from motion import Clip
from poses import ANKLE_Y, hang, stand_feet

# The edge is where the wall is for somebody who leans on one (`lean_back`).
HIPS = (0.0, WALL + rig.BACK + 0.012, 0.876)
LEANS = {"hips": HIPS, "hips_r": (0, -7, 1.5), "chest_r": (0, 1, -1), "head_r": (0, 3, 0)}
FEET = {"L": (-0.09, -0.03, 14), "R": (0.1, -0.12, -16)}
# Where the bowl's rim is between two bites, and the rest of `bites`.
BOWL = (0.0, 0.03, 1.13)
EATS = {"rim": BOWL, "lift": 0.13, "chest": (8, 16), "head": (38, 34)}


def edge(clip):
    """The counter behind, as high as the one of the food stall."""
    clip.props.append(((0, WALL - 0.25, TOP - 0.02), (2.2, 0.5, 0.04), (0.42, 0.44, 0.48, 1)))
    clip.props.append(((0, WALL - 0.29, (TOP - 0.04) / 2), (2.1, 0.42, TOP - 0.04), (0.3, 0.32, 0.36, 1)))
    return clip


def feet(clip, t, sides="LR", **how):
    for s in sides:
        x, y, yaw = FEET[s]
        clip.foot(s, t, x, y, yaw=yaw, **how)


def on_edge(clip, side, t, **how):
    """The heel of the hand on the counter beside the hip, the fingers over
    its edge."""
    x = rig.sign(side)
    clip.hand(side, t, "world", (0.31 * x, WALL - 0.055, TOP + 0.042), (0.35 * x, 0.92, -0.18), (0.05 * x, -0.2, -1), (0.75 * x, -0.65, 0.1),
              touch=True, **how)


def at_cup(clip, t, up=0.0, **how):
    """The right hand round a cup that stands on the counter."""
    clip.hand("R", t, "world", (0.272, WALL - 0.08, TOP + 0.052 + up), (0.6, -0.8, 0), (0.8, 0.6, 0), (0.9, -0.35, -0.3), touch=not up, **how)


def comes_back(clip, over):
    """It looks behind it, takes a step back and comes to lean. `over` is the
    head's way (degrees to the left, down) while it looks."""
    yaw, down = over
    clip.key("hips", (0, (0, 0, 0.925)), (0.35, (-0.02, -0.02, 0.92)), (0.95, (-0.01, -0.21, 0.908)), (1.15, (0, HIPS[1] - 0.008, 0.87)),
             (1.45, HIPS), (clip.length, HIPS))
    clip.key("hips_r", (0, (0, 0, 0)), (0.45, (yaw / 4, 5, 0)), (0.95, (yaw / 10, -5, 0)), (1.5, LEANS["hips_r"]))
    clip.key("chest_r", (0, (0, 2, 0)), (0.45, (yaw / 3, 6, 0)), (0.95, (yaw / 8, 8, 0)), (1.2, (0, -2, 0)), (1.5, LEANS["chest_r"]))
    clip.key("head_r", (0, (0, 0, 0)), (0.36, (yaw, down, 0)), (0.7, (0.85 * yaw, down, 0)), (1.15, (yaw / 5, 9, 0)))
    stand_feet(clip, 0)
    clip.foot("R", 0.28, 0.1, ANKLE_Y - 0.02, yaw=-9).foot("R", 0.72, 0.11, -0.2, yaw=-12, arc=0.05).foot("R", 1.15, 0.11, -0.2, yaw=-12)
    feet(clip, 1.6, "R", arc=0.035)
    clip.foot("L", 1.55, -0.1, ANKLE_Y, yaw=9)
    feet(clip, 1.95, "L", arc=0.035)
    feet(clip, clip.length)


def goes_off(clip):
    """It pushes off and stands upright again."""
    end = clip.length
    clip.key("hips", (0, HIPS), (0.55, (0, HIPS[1] - 0.004, 0.874)), (0.95, (0, -0.19, 0.905)), (1.4, (0, 0.005, 0.921)), (end, (0, 0, 0.925)))
    clip.key("hips_r", (0, LEANS["hips_r"]), (0.6, (0, 3, 0)), (0.95, (-2, 8, 0)), (1.45, (0, 1, 0)), (end, (0, 0, 0)))
    feet(clip, 0)
    feet(clip, 0.2, "R")
    clip.foot("R", 0.6, 0.11, -0.17, yaw=-12, arc=0.035).foot("R", 1.15, 0.11, -0.17, yaw=-12, heel=10)
    clip.foot("R", 1.55, 0.1, ANKLE_Y - 0.02, yaw=-9, arc=0.04).foot("R", end, 0.1, ANKLE_Y - 0.02, yaw=-9)
    feet(clip, 1.35, "L")
    clip.foot("L", 1.7, -0.1, ANKLE_Y, yaw=9, arc=0.03).foot("L", end, -0.1, ANKLE_Y, yaw=9)


# ---- with a cup --------------------------------------------------------------


def drinks(clip, start, stop, deep):
    """`clips_together.drinks` for somebody who leans back: the chest and the
    head go back with the cup."""
    middle = (start + stop) / 2
    sip(clip, start - 0.12, 4, off=(0, 0.03, -0.02), arc=(0.02, 0.04, 0))
    for t, tilt in ((start, 10), (middle, 0.75 * deep), (stop - 0.1, deep)):
        sip(clip, t, tilt, touch=True)
    sip(clip, stop + 0.15, 8, off=(0, 0.03, -0.03))
    at(clip, start - 0.35, {"chest_r": (0, 5, -1), "head_r": (0, 11, 0)})
    at(clip, start, {"head_r": (0, -2, 0)})
    at(clip, stop - 0.1, {"chest_r": (0, -4, -1), "head_r": (0, -deep / 4, 0)})
    at(clip, stop + 0.45, {"chest_r": (0, 2, -1), "head_r": (0, 8, 0)})


def drink_lean():
    start = edge(Clip("drink_lean_start", 3.0, wall=WALL, top=TOP, seed=151)).hold("R", "cup")
    comes_back(start, (-46, 26))
    start.tracks["chest_r"] += [(1.75, (-16, 3, 2)), (2.05, (-14, 3, 2)), (2.6, LEANS["chest_r"])]
    start.tracks["head_r"] += [(1.6, (-50, 30, 0)), (2.0, (-46, 30, 0)), (2.45, (-6, 14, 0)), (3.0, LEANS["head_r"])]
    for s, first in (("L", 1.05), ("R", 1.0)):
        hang(start, s, 0)
        hang(start, s, 0.5, forward=0.0, out=0.12)
        on_edge(start, s, first, arc=(0.05 * rig.sign(s), 0, 0.05))
        on_edge(start, s, 1.3)
    on_edge(start, "L", 3.0)
    at_cup(start, 1.72, arc=(0.05, -0.02, 0.06))
    at_cup(start, 1.92)
    start.hand("R", 2.2, "world", (0.32, -0.36, 1.2), (0.85, 0.5, 0), (-0.5, 0.85, 0), (0.9, -0.3, -0.5))
    hand(start, "R", 2.65, "cup")
    hand(start, "R", 3.0, "cup")
    start.key("curlL", (0, 0.35), (1.0, 0.2), (1.3, 0.5)).key("curlR", (0, 0.35), (1.55, 0.15), (1.9, 0.5))
    start.sound(1.88, "take")
    yield quiet(start, sway=0, look=0.8)

    loop = edge(Clip("drink_lean_loop", 14, loop=True, wall=WALL, top=TOP, seed=152)).hold("R", "cup")
    at(loop, 0, LEANS)
    feet(loop, 0)
    on_edge(loop, "L", 0)
    hand(loop, "R", 0, "cup")
    loop.key("curlR", (0, 0.5)).key("curlL", (0, 0.5), (6.0, 0.45), (9.0, 0.55))
    # The cup rests on the forearm's height while it looks along the crowd.
    hand(loop, "R", 1.4, "cup", (0.05, -0.01, 0.01), arc=(0.02, 0.0, 0), until=5.0)
    at(loop, 2.0, {"hips_r": (3, -7, 2.5), "chest_r": (7, 1, -3), "head_r": (34, 2, 2)}, 4.0)
    at(loop, 4.9, {"hips_r": (0, -7, 1.5), "chest_r": (-3, 2, 0), "head_r": (-26, 4, -2)}, 6.2)
    # It looks into the cup.
    hand(loop, "R", 7.8, "cup", (0.02, 0.02, 0.03), until=9.6)
    at(loop, 8.0, {"chest_r": (0, 5, -1), "head_r": (-6, 26, 0)}, 9.6)
    at(loop, 11.0, {"chest_r": (2, 2, -1), "head_r": (12, 4, 0)}, 12.0)
    # The feet do not stay as they are.
    loop.foot("R", 5.6, *FEET["R"][:2], yaw=FEET["R"][2]).foot("R", 5.95, 0.09, -0.07, yaw=-8, arc=0.03).foot("R", 11.4, 0.09, -0.07, yaw=-8)
    feet(loop, 11.8, "R", arc=0.03)
    loop.foot("L", 2.0, *FEET["L"][:2], yaw=FEET["L"][2]).foot("L", 2.4, *FEET["L"][:2], yaw=FEET["L"][2], heel=16)
    loop.foot("L", 3.1, *FEET["L"][:2], yaw=FEET["L"][2])
    yield quiet(loop, sway=0, look=1.5)

    end = edge(Clip("drink_lean_end", 2.4, wall=WALL, top=TOP, seed=153)).hold("R", "cup")
    goes_off(end)
    end.key("chest_r", (0, LEANS["chest_r"]), (0.45, (-15, 3, 2)), (0.75, (-12, 5, 1)), (1.05, (0, 12, 0)), (1.5, (0, 1, 0)), (2.4, (0, 2, 0)))
    end.key("head_r", (0, LEANS["head_r"]), (0.35, (-48, 30, 0)), (0.7, (-44, 30, 0)), (1.1, (-4, 6, 0)), (1.6, (0, 0, 0)), (2.4, (0, 0, 0)))
    hand(end, "R", 0, "cup")
    end.hand("R", 0.3, "world", (0.33, -0.36, 1.2), (0.85, 0.5, 0), (-0.5, 0.85, 0), (0.9, -0.3, -0.5))
    at_cup(end, 0.58, arc=(0.03, 0, 0.02))
    at_cup(end, 0.74)
    on_edge(end, "L", 0)
    on_edge(end, "L", 0.85)
    for s, t in (("L", 1.3), ("R", 1.15)):
        hang(end, s, t, forward=-0.1, out=0.12)
        hang(end, s, t + 0.4, forward=0.07)
        hang(end, s, 2.4)
    end.key("curlR", (0, 0.5), (0.68, 0.5), (0.82, 0.15), (1.2, 0.35)).key("curlL", (0, 0.5), (0.9, 0.5), (1.2, 0.35))
    end.sound(0.68, "put")
    yield quiet(end, sway=0, look=0.8)


# ---- with a bowl -------------------------------------------------------------


def on_rim(clip, t, **how):
    """The right hand rests at the bowl's other side."""
    right_side(clip, t, BOWL, **how)


STARTS = {**LEANS, "chest_r": (0, 6, 0), "head_r": (0, 30, 0)}
LOOKS = {"chest_r": (0, 2, -1)}


def eat_lean():
    start = edge(Clip("eat_lean_start", 2.8, wall=WALL, top=TOP, seed=154)).hold("L", "bowl")
    comes_back(start, (-44, 22))
    start.tracks["chest_r"] += [(2.4, STARTS["chest_r"])]
    start.tracks["head_r"] += [(1.7, (6, 4, 0)), (2.3, STARTS["head_r"])]
    carried(start, 0, 0.5)
    bowl(start, 1.2, (0.0, 0.02, 1.16))
    bowl(start, 1.8, BOWL)
    bowl(start, 2.8, BOWL)
    hang(start, "R", 0)
    hang(start, "R", 0.5, forward=0.0, out=0.12)
    on_edge(start, "R", 1.02, arc=(0.05, 0, 0.05))
    on_edge(start, "R", 1.65)
    on_rim(start, 2.35, arc=(0.08, 0.05, 0))
    on_rim(start, 2.8)
    start.key("curlL", (0, 0.42)).key("curlR", (0, 0.35), (1.0, 0.2), (1.3, 0.5), (1.8, 0.3), (2.4, 0.35))
    yield quiet(start, sway=0, look=0.8)

    loop = edge(Clip("eat_lean_loop", 18, loop=True, wall=WALL, top=TOP, seed=155)).hold("L", "bowl")
    at(loop, 0, STARTS)
    loop.key("curlL", (0, 0.42)).key("curlR", (0, 0.35))
    feet(loop, 0)
    bowl(loop, 0, BOWL)
    on_rim(loop, 0)
    bites(loop, 1.9, 0.2, EATS)
    bites(loop, 4.0, 0.8, EATS)
    # It chews and looks at who goes by.
    on_rim(loop, 5.0)
    on_rim(loop, 9.1)
    at(loop, 5.6, {**LOOKS, "head_r": (2, 5, 0)})
    at(loop, 6.4, {**LOOKS, "chest_r": (6, 2, -2), "head_r": (32, 2, 2)}, 7.8)
    at(loop, 8.7, {"chest_r": (0, 6, 0), "head_r": (0, 30, 0)})
    bites(loop, 10.6, 0.5, EATS)
    at(loop, 12.0, {**LOOKS, "chest_r": (-4, 2, 0), "head_r": (-28, 3, -2)}, 13.4)
    on_rim(loop, 11.7)
    on_rim(loop, 13.7)
    bites(loop, 15.4, 1.0, EATS)
    on_rim(loop, 16.7)
    at(loop, 17.0, {"chest_r": (0, 4, 0), "head_r": (0, 12, 0)})
    for first, last in ((1.9, 3.0), (4.0, 8.2), (10.6, 13.9), (15.4, 17.8)):
        chews(loop, first, last)
    loop.foot("L", 8.0, *FEET["L"][:2], yaw=FEET["L"][2]).foot("L", 8.4, -0.08, -0.08, yaw=8, arc=0.03).foot("L", 13.9, -0.08, -0.08, yaw=8)
    feet(loop, 14.3, "L", arc=0.03)
    yield quiet(loop, sway=0, look=1.2)

    end = edge(Clip("eat_lean_end", 2.4, wall=WALL, top=TOP, seed=156)).hold("L", "bowl")
    goes_off(end)
    end.key("chest_r", (0, STARTS["chest_r"]), (0.5, (0, 6, 0)), (0.95, (0, 13, 0)), (1.5, (0, 0, 0)), (2.4, (0, 1, 0)))
    end.key("head_r", (0, STARTS["head_r"]), (0.4, (4, 4, 0)), (1.0, (0, 10, 0)), (1.6, (0, 8, 0)), (2.4, (0, 22, 0)))
    bowl(end, 0, BOWL)
    bowl(end, 0.5, BOWL)
    carried(end, 1.5, 2.4)
    on_rim(end, 0)
    on_edge(end, "R", 0.45, arc=(0.06, 0, 0.05))
    on_edge(end, "R", 0.85)
    hang(end, "R", 1.3, forward=-0.1, out=0.12)
    hang(end, "R", 1.7, forward=0.07)
    hang(end, "R", 2.4)
    end.key("curlL", (0, 0.42)).key("curlR", (0, 0.35), (0.5, 0.5), (0.9, 0.5), (1.2, 0.35))
    yield quiet(end, sway=0, look=0.8)


CLIPS = (drink_lean, eat_lean)
