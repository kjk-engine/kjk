"""People together: talking, listening, laughing, arguing, handing over,
playing cards, drinking and stealing. Sheets: sheets/together.md."""
import numpy as np

import rig
from clips_sitting import EDGE, SEAT, TIRED, crate, elbows_on_knees, feet_down, hand_on_thigh, stands_up
from clips_sitting import HIPS as TIRED_HIPS
from motion import Clip
from poses import ANKLE_Y, crossed, hang, stand_feet

# ---- hands ----------------------------------------------------------------

# Where a right hand is in each gesture: the space, the wrist, the way the
# fingers point, the way the palm faces and the way the elbow points. The left
# hand has them mirrored.
HANDS = {
    "hang": ("free", (0.07, 0.05, -0.525), (0.05, 0.16, -1), (-1, -0.25, 0), (0.5, -1, 0)),
    "low": ("chest", (0.11, 0.24, -0.2), (-0.45, 0.9, 0.05), (-0.75, -0.35, -0.4), (0.5, -0.6, -1)),
    "offer": ("chest", (0.18, 0.31, -0.16), (0.05, 1, 0.1), (-0.45, -0.1, 1), (0.45, -0.6, -1)),
    "aside": ("chest", (0.35, 0.27, -0.14), (0.55, 0.85, 0), (-0.35, 0.25, 1), (0.6, -0.7, -1)),
    "pinch": ("chest", (0.13, 0.3, -0.08), (-0.35, 0.9, 0.25), (-0.75, -0.4, -0.5), (0.5, -0.6, -1)),
    "flat": ("chest", (0.15, 0.31, -0.13), (-0.25, 1, -0.05), (-0.1, 0, -1), (0.7, -0.6, -0.7)),
    "blade": ("chest", (0.14, 0.33, 0.02), (-0.15, 0.9, 0.45), (-1, -0.15, 0), (0.5, -0.6, -1)),
    "point": ("chest", (0.2, 0.44, 0.15), (0.15, 1, 0.5), (-0.95, 0.1, -0.35), (0.6, -0.4, -1)),
    "heart": ("chest", (0.13, 0.175, -0.05), (-1, 0.05, 0.35), (0.05, -1, 0), (0.8, -0.1, -0.8)),
    "belly": ("chest", (0.14, 0.17, -0.21), (-1, 0.1, -0.05), (0, -1, 0.05), (0.9, -0.3, -0.6)),
    "palm_up": ("chest", (0.31, 0.19, -0.2), (0.5, 0.85, -0.05), (-0.2, 0.25, 1), (0.5, -0.8, -1)),
    "wide": ("chest", (0.52, 0.2, 0.08), (0.75, 0.45, 0.5), (-0.2, 0.7, 0.45), (0.6, -0.6, -1)),
    "hip": ("hips", (0.185, -0.02, 0.13), (-0.25, 0.85, -0.45), (-1, -0.2, -0.05), (1, -0.55, -0.1)),
    "pocket": ("hips", (0.19, 0.03, 0.03), (-0.05, 0.2, -1), (-1, 0.05, -0.05), (0.7, -1, 0)),
    "chin": ("head", (0.05, 0.15, -0.115), (-0.45, -0.15, 0.9), (-0.45, -0.85, -0.2), (0.4, 0.3, -1)),
    "brow": ("head", (0.12, 0.145, 0.07), (-0.85, -0.12, 0.5), (0, -1, -0.1), (0.7, 0.5, -0.8)),
    "cup": ("chest", (0.13, 0.27, -0.15), (-0.55, 0.8, 0), (-0.8, -0.55, 0), (0.6, -0.6, -1)),
}


def mirrored(side, v):
    return (v[0] * rig.sign(side), v[1], v[2])


def hand(clip, side, t, name, move=(0, 0, 0), until=None, **how):
    """The gesture `name` at `t`, `move` metres (outward, forward, up) from
    where it usually is. With `until` it waits there and sinks a little."""
    space, at, fingers, palm, elbow = HANDS[name]
    turned = [mirrored(side, v) for v in (fingers, palm, elbow)]
    place = np.add(at, move)
    clip.hand(side, t, space, mirrored(side, place), *turned, **how)
    if until:
        sunk = place if how.get("touch") else place - [0, 0.006, 0.014]
        clip.hand(side, until, space, mirrored(side, sunk), *turned, touch=how.get("touch", False))


# ---- bodies ---------------------------------------------------------------

def standing(name, length, seed, loop=True, cup=()):
    """A clip that begins, and when it plays once also ends, with a person who
    stands at ease. At the times in `cup` (0 or the clip's end) the right hand
    has a cup in front of the belly instead of hanging."""
    clip = Clip(name, length, loop=loop, seed=seed)
    clip.key("hips", (0, (0, 0, 0.925))).key("chest_r", (0, (0, 2, 0)))
    for t in (0,) if loop else (0, clip.length):
        stand_feet(clip, t)
        for s in rig.SIDES:
            hand(clip, s, t, "cup" if s == "R" and t in cup else "hang")
    return clip


def weight(clip, *keys):
    """Keys (time, -1 on the left leg to 1 on the right one): the pelvis moves
    over the leg that carries, its other side sinks, and the chest stays
    upright."""
    clip.add("hips", *[(t, (0.042 * w, 0, -0.006 * abs(w))) for t, w in keys])
    clip.add("hips_r", *[(t, (0, 0, -3.6 * w)) for t, w in keys])
    return clip.add("chest_r", *[(t, (0, 0, 4.4 * w)) for t, w in keys])


def nods(clip, *keys):
    """The head nods at each (time, degrees)."""
    for t, deep in keys:
        clip.add("head_r", (0, (0, 0, 0)), (t - 0.22, (0, 0, 0)), (t, (0, deep, 0)), (t + 0.32, (0, 0, 0)))
    return clip


def shakes(clip, start, gap, sizes):
    """The shoulders and the chest shake, once for each of `sizes`, and the
    mouth opens with them: laughter."""
    ends = [(0, 0), (start - gap / 2, 0)]
    peaks = [(start + k * gap, size) for k, size in enumerate(sizes)]
    keys = ends + [key for t, size in peaks for key in ((t, size), (t + gap / 2, -0.4 * size))]
    keys.append((start + len(sizes) * gap + 0.1, 0))
    for s in rig.SIDES:
        clip.add("shrug" + s, *[(t, (6 * max(v, 0), 2 * v)) for t, v in keys])
    clip.add("chest_r", *[(t, (0, 5 * v, 0)) for t, v in keys])
    clip.add("head_r", *[(t, (0, -4 * v, 0)) for t, v in keys])
    clip.add("hips", *[(t, (0, 0, -0.006 * v)) for t, v in keys])
    return clip.add("jaw", *[(t, 0.55 * max(v, 0.25 if v else 0)) for t, v in keys])


# ---- talking and listening ------------------------------------------------

def talk_a():
    clip = standing("talk_a", 15, 61)
    clip.talk((0.4, 3.3), (4.7, 7.6), (9.9, 12.6), loud=0.8)
    weight(clip, (0, 0.2), (1.4, 0.9), (7.4, 1), (9.0, -0.9), (12.8, -0.8), (14.2, 0.2))
    clip.key("hips_r", (0, (0, 0, 0)), (1.2, (3, 0, 0)), (6.5, (2, 0, 0)), (9, (-3, 0, 0)), (12.5, (-2, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (1.1, (5, 4, 0)), (3.2, (4, 3, 0)), (4.0, (-3, 5, 0)), (5.2, (4, 5, 0)),
             (6.9, (-6, 2, 0)), (8.6, (0, 3, 0)), (10.5, (3, 1, 0)), (11.7, (6, 5, 0)), (13.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (1.2, (2, 2, 3)), (2.4, (-2, 1, 1)), (3.4, (-4, 4, 0)), (4.0, (-24, 17, -2)),
             (4.7, (-3, 2, 0)), (6.0, (2, 3, -3)), (6.9, (-9, 0, -4)), (7.8, (0, 0, -2)), (9.6, (2, 2, 4)), (10.5, (0, -3, 5)),
             (11.7, (3, 6, 0)), (13.2, (0, 1, -1)))
    nods(clip, (1.25, 6), (2.15, 5), (5.25, 6), (6.05, 7), (9.2, 9), (11.65, 5))
    clip.add("shrugR", (0, (0, 0)), (1.2, (2, 4)), (3.4, (0, 0)), (10.1, (0, 0)), (10.5, (7, 3)), (11.2, (1, 1)), (12.8, (0, 0)))
    hand(clip, "R", 0.15, "hang")
    hand(clip, "R", 0.85, "low", arc=(0.03, 0.02, 0))
    hand(clip, "R", 1.2, "offer", until=1.65)
    hand(clip, "R", 1.85, "low", (0.03, 0.02, 0.03))
    hand(clip, "R", 2.1, "offer", (0.03, 0.03, 0.0), until=2.9)
    hand(clip, "R", 3.9, "low", (0.02, -0.05, -0.05), until=4.4)
    hand(clip, "R", 4.95, "pinch", (0, 0, 0.06))
    hand(clip, "R", 5.2, "pinch", (0, 0.03, -0.01), until=5.5)
    hand(clip, "R", 5.8, "pinch", (0.02, 0, 0.05))
    hand(clip, "R", 6.02, "pinch", (0.02, 0.04, -0.02), until=6.5)
    hand(clip, "R", 6.95, "aside", arc=(0, 0.04, 0.02), until=7.7)
    hand(clip, "R", 8.6, "hang", until=9.8)
    hand(clip, "R", 10.45, "offer", (0.08, -0.03, 0.02), until=11.0)
    hand(clip, "R", 11.45, "flat", (-0.05, 0, 0.02))
    hand(clip, "R", 11.95, "flat", (0.1, 0.02, -0.01), until=12.3)
    hand(clip, "R", 13.3, "hang")
    # The other arm hangs, and moves a little when the weight changes.
    for t, fore in ((0.8, 0.05), (5.0, 0.09), (7.8, 0.08), (9.2, 0.0), (12.6, 0.03)):
        hang(clip, "L", t, forward=fore)
    clip.key("curlR", (0, 0.35), (1.2, 0.18), (3.2, 0.35), (4.9, 0.72), (6.4, 0.7), (6.9, 0.2), (8.4, 0.4), (10.4, 0.15),
             (11.5, 0.12), (13, 0.35))
    clip.key("curlL", (0, 0.35), (5, 0.45), (9, 0.3))
    clip.alive()
    yield clip


def talk_b():
    clip = standing("talk_b", 14, 62)
    clip.talk((0.3, 3.4), (3.7, 5.1), (5.7, 7.0), (8.1, 10.4), (10.8, 12.7))
    weight(clip, (0, 0.1), (1.0, -0.5), (3.6, 0.7), (4.9, -0.9), (6.2, 0.1), (7.6, -1), (9.6, 0.9), (11.4, -0.4), (12.2, 0.6),
           (13.4, 0.1))
    clip.key("hips", (0, (0, 0, 0.925)), (1.9, (0, 0.012, 0.915)), (3.6, (0, -0.015, 0.922)), (5.0, (0, 0.03, 0.905)),
             (6.2, (0, -0.02, 0.928)), (8, (0, 0, 0.925)), (9.6, (0, -0.02, 0.922)), (11.4, (0, 0.015, 0.92)))
    clip.key("hips_r", (0, (0, 0, 0)), (4.1, (-7, 0, 0)), (5.0, (8, 3, 0)), (6.3, (0, -2, 0)), (9.4, (-12, 0, 0)),
             (10.6, (2, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.8, (0, 4, 0)), (1.4, (0, -1, 0)), (2.1, (0, 10, 0)), (3.2, (0, 6, 0)),
             (4.1, (-12, -2, 3)), (5.02, (10, 14, -3)), (5.5, (8, 12, -2)), (6.2, (0, -5, 0)), (7.4, (0, 4, 0)),
             (9.3, (-14, -1, 3)), (10.4, (0, 4, 0)), (11.4, (6, 6, 0)), (12.2, (-6, 5, 0)), (13.2, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.8, (0, 6, 0)), (1.4, (0, -2, 0)), (2.1, (0, 12, 0)), (2.9, (0, 0, 4)),
             (4.0, (-30, -8, 0)), (5.0, (3, 20, 0)), (5.4, (3, 14, 0)), (6.2, (0, -8, 0)), (7.4, (-3, 3, -4)),
             (8.4, (0, 0, 0)), (9.3, (-44, -3, 0)), (10.2, (-6, 2, 0)), (11.4, (4, 2, 5)), (12.2, (-4, 2, -5)), (13.3, (0, 0, 0)))
    nods(clip, (2.85, 7), (3.25, 5), (5.75, 6), (8.5, 5), (11.4, 5), (12.15, 5))
    # Something big, drawn in the air.
    for s, late, wide in (("L", 0.06, 0.0), ("R", 0.0, 0.02)):
        hand(clip, s, 0.8 + late, "blade", (-0.1, -0.03, 0.06), arc=(0.04, 0.04, 0))
        hand(clip, s, 1.4 + late, "blade", (0.2 + wide, -0.02, 0.1), arc=(0, 0.03, 0.05))
        hand(clip, s, 2.05 + late, "blade", (0.17 + wide, 0.0, -0.22), arc=(0.06, 0, 0))
        hand(clip, s, 2.6 + late, "blade", (0.15 + wide, 0.01, -0.05), arc=(0.02, 0, 0))
        hand(clip, s, 2.85 + late, "blade", (0.16 + wide, 0.03, -0.12))
        hand(clip, s, 3.05 + late, "blade", (0.15 + wide, 0.01, -0.06))
        hand(clip, s, 3.25 + late, "blade", (0.18 + wide, 0.03, -0.13), until=3.4 + late)
    # The right hand flies into the left palm.
    hand(clip, "L", 4.15, "offer", (-0.12, -0.03, 0.02), until=5.5, touch=True)
    clip.hand("R", 4.1, "head", (0.24, 0.2, 0.03), (-0.2, 0.6, 0.7), (-0.6, 0.5, -0.5), (0.9, -0.2, -0.5), arc=(0.08, 0, 0))
    for t in (5.0, 5.45):
        clip.hand("R", t, "handL", (-0.07, -0.09, -0.045), (-0.4, 0.9, 0), (0, 0, 1), (0.8, -0.3, -0.6),
                  arc=(0.12, 0.15, 0.05) if t == 5.0 else (0, 0, 0), touch=True)
    clip.sound(5.0, "clap")
    for s, late, high in (("L", 0.07, -0.03), ("R", 0.0, 0.04)):
        hand(clip, s, 6.1 + late, "wide", (0, 0, high), arc=(0, 0.08, 0.03), until=6.6 + late)
    hand(clip, "L", 7.6, "hang", until=10.7)
    hand(clip, "R", 7.5, "low", (0.05, -0.05, -0.04), until=8.3)
    # Back over the shoulder.
    for t, back in ((9.05, 0.0), (9.4, -0.05), (9.65, 0.0), (9.9, -0.04)):
        clip.hand("R", t, "chest", (0.3, 0.12 + back, 0.17), (0.0, -0.1, 1), (-0.6, -0.75, 0.1), (0.9, 0.0, -0.8),
                  arc=(0.03, 0.08, 0) if t == 9.05 else (0, 0, 0))
    # First the one, then the other.
    hand(clip, "R", 10.9, "offer", (0.03, -0.04, -0.03), arc=(0, 0.06, 0))
    hand(clip, "R", 11.9, "offer", (0.05, -0.04, 0.05))
    hand(clip, "R", 12.15, "offer", (0.07, 0.03, -0.02), until=12.7)
    hand(clip, "R", 13.6, "hang")
    hand(clip, "L", 11.15, "offer", (0.04, -0.03, 0.05))
    hand(clip, "L", 11.4, "offer", (0.06, 0.04, -0.02), until=12.3)
    hand(clip, "L", 13.2, "hang")
    clip.foot("R", 7.0, 0.1, ANKLE_Y - 0.02, yaw=-9).foot("R", 7.45, 0.13, -0.1, yaw=-16, arc=0.04)
    clip.foot("R", 12.7, 0.13, -0.1, yaw=-16).foot("R", 13.1, 0.1, ANKLE_Y - 0.02, yaw=-9, arc=0.035)
    clip.key("curlR", (0, 0.35), (0.9, 0.22), (3.4, 0.2), (4.2, 0.12), (5.5, 0.12), (6.1, 0.08), (7.4, 0.4), (8.9, 0.75),
             (9.9, 0.75), (10.9, 0.2), (13.2, 0.35))
    clip.key("curlL", (0, 0.35), (0.9, 0.22), (3.4, 0.2), (4.2, 0.15), (5.5, 0.15), (6.1, 0.1), (7.4, 0.38), (10.6, 0.38),
             (11.3, 0.18), (13.0, 0.35))
    clip.alive(sway=0.007, look=2.0)
    yield clip


def talk_c():
    clip = standing("talk_c", 16, 63)
    clip.talk((0.5, 2.0), (3.0, 4.4), (5.1, 7.5), (10.4, 12.9), (13.1, 13.7), loud=0.6)
    weight(clip, (0, -0.2), (1.4, -1), (6.8, -0.9), (8.4, 1), (12.4, 0.9), (14.2, -0.2))
    clip.key("hips", (0, (0, 0, 0.925)), (1.5, (0, -0.008, 0.92)), (13.8, (0, -0.005, 0.921)), (15.2, (0, 0, 0.925)))
    clip.key("chest_r", (0, (0, 2, 0)), (1.3, (-2, 9, 0)), (2.3, (-2, 4, 0)), (3.0, (0, 10, 0)), (3.5, (0, 5, 0)),
             (4.9, (0, 11, 0)), (5.8, (6, 11, 0)), (7.6, (4, 10, 0)), (8.8, (-3, 15, 0)), (10, (-3, 14, 0)),
             (11.0, (-6, 9, 0)), (12.9, (0, 10, 0)), (14.2, (0, 9, 0)), (15.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.9, (4, 6, -3)), (1.9, (-6, 13, -3)), (2.4, (0, -2, 0)), (3.0, (0, 8, -2)),
             (3.5, (4, 1, -9)), (4.4, (4, 2, -9)), (5.1, (0, 8, 0)), (5.9, (4, 3, 3)), (7.4, (-3, 5, 2)), (8.6, (-8, 32, 5)),
             (9.9, (-6, 34, 4)), (10.6, (0, 8, 0)), (11.1, (8, 3, 2)), (11.7, (-8, 4, 1)), (12.3, (7, 5, 0)),
             (12.9, (0, 5, 0)), (13.4, (-3, 2, 7)), (14.4, (0, 8, 0)), (15.4, (0, 1, 0)))
    nods(clip, (5.8, 5), (6.7, 6), (11.0, 4))
    lift = [(0, (0, 0)), (1.4, (-2, 4)), (2.3, (5, 1)), (2.85, (-3, 3)), (3.1, (-1, 3))]
    clip.add("shrugL", *lift, (3.55, (12, 5)), (4.3, (10, 5)), (4.7, (-3, 3)), (13.0, (-2, 3)), (15.2, (0, 0)))
    clip.add("shrugR", *lift, (3.5, (14, 5)), (4.25, (11, 5)), (4.75, (-3, 3)), (13.0, (-2, 3)), (13.4, (9, 4)),
             (13.75, (8, 4)), (14.1, (-2, 3)), (15.2, (0, 0)))
    for s, late, move in (("L", 0.08, (0.02, 0, -0.03)), ("R", 0.0, (0, 0.03, 0))):
        hand(clip, s, 2.8 + late, "hang")
        hand(clip, s, 3.45 + late, "palm_up", move, until=4.35 + late)
    hand(clip, "L", 5.15, "hang", until=10.35)
    hand(clip, "R", 5.1, "low", (0.03, -0.03, -0.04))
    hand(clip, "R", 5.55, "offer", (0.0, -0.04, 0.02))
    hand(clip, "R", 5.8, "offer", (0.02, 0.0, -0.05), until=6.2)
    hand(clip, "R", 6.45, "offer", (0.05, -0.04, 0.0))
    hand(clip, "R", 6.72, "offer", (0.09, 0.0, -0.06), until=7.5)
    # The hand rubs the forehead, from one side to the other and back.
    for t, slide in ((8.6, 0.0), (9.0, -0.03), (9.45, 0.015), (9.9, -0.025)):
        hand(clip, "R", t, "brow", (slide, 0, -0.2 * slide), arc=(0.03, 0.08, 0) if t == 8.6 else (0, 0, 0), touch=t > 8.6)
    hand(clip, "R", 11.0, "hang", (0.02, 0.05, 0), arc=(0.03, 0.12, 0), until=12.9)
    hand(clip, "R", 13.45, "palm_up", (-0.02, 0.02, -0.02), until=13.75)
    hand(clip, "R", 14.5, "hang")
    hand(clip, "L", 11.0, "palm_up", (0.04, 0.04, 0.02), until=12.3)
    hand(clip, "L", 13.3, "hang")
    clip.key("curlR", (0, 0.35), (2.8, 0.4), (3.5, 0.18), (4.4, 0.25), (5.7, 0.2), (7.4, 0.3), (8.6, 0.25), (10, 0.3),
             (11, 0.42), (13.4, 0.22), (14.4, 0.4))
    clip.key("curlL", (0, 0.35), (2.8, 0.42), (3.5, 0.22), (4.4, 0.28), (5.1, 0.42), (10.4, 0.42), (11, 0.2), (13.2, 0.4))
    clip.alive(breath=1.3)
    yield clip


def listen():
    clip = standing("listen", 16, 64)
    weight(clip, (0, -0.2), (1.8, -0.4), (3.4, 1), (8.4, 0.9), (9.4, -1), (13.6, -0.8), (15.0, -0.2))
    clip.key("hips_r", (0, (0, 0, 0)), (3.4, (3, 0, 0)), (6.8, (-3, 0, 0)), (9.4, (-4, 0, 0)), (14.5, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (3.2, (2, -1, 0)), (4.8, (2, 3, 0)), (6.6, (-7, 1, 0)), (7.6, (-6, 1, 0)),
             (8.6, (0, 2, 0)), (10.2, (3, 4, 0)), (12, (0, 3, 0)), (14, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (2.4, (0, 1, 2)), (3.6, (2, -2, 3)), (4.6, (3, 2, 7)), (5.7, (2, 1, 6)),
             (6.4, (-32, 1, 0)), (7.4, (-38, -1, -1)), (8.2, (-1, 1, 0)), (10.6, (2, 3, -5)), (12.0, (-2, 5, -4)),
             (13.0, (-9, 9, -2)), (14.0, (0, 1, 0)))
    nods(clip, (1.55, 10), (2.05, 6), (4.85, 9), (9.75, 6), (10.12, 7), (10.5, 5), (14.45, 9))
    hand(clip, "L", 2.7, "hang")
    hand(clip, "R", 2.6, "hang")
    hand(clip, "L", 3.2, "low", (-0.03, 0, 0.03))
    hand(clip, "R", 3.3, "low", (0.0, 0.05, 0.08))
    crossed(clip, 3.85, touch=True)
    crossed(clip, 11.0, touch=True)
    hand(clip, "L", 12.1, "hang", (0, 0.03, 0), arc=(0.02, 0.1, 0))
    hand(clip, "R", 11.9, "chin", (0.01, 0.0, 0.0), arc=(0.02, 0.05, 0), until=12.05, touch=True)
    hand(clip, "R", 12.45, "chin", (0.02, 0.01, -0.025))
    hand(clip, "R", 12.8, "chin", (0.0, 0.0, 0.0), until=13.0, touch=True)
    hand(clip, "R", 14.1, "hang", arc=(0.03, 0.06, 0))
    clip.key("shrugL", (0, (0, 0)), (3.9, (2, 7)), (11, (2, 7)), (12, (0, 0)))
    clip.key("shrugR", (0, (0, 0)), (3.9, (2, 7)), (11, (2, 7)), (12, (1, 4)), (14, (0, 0)))
    clip.key("curlR", (0, 0.35), (3.8, 0.4), (11, 0.4), (11.8, 0.6), (13.2, 0.6), (14, 0.35))
    clip.key("curlL", (0, 0.35), (3.8, 0.5), (11, 0.5), (12, 0.35))
    clip.alive(look=1.8)
    yield clip


# ---- laughing and arguing -------------------------------------------------

def laugh():
    clip = standing("laugh", 3.6, 65, loop=False)
    clip.key("hips", (0, (0, 0, 0.925)), (0.4, (0, 0.012, 0.93)), (0.8, (0, -0.04, 0.9)), (1.2, (0.01, -0.045, 0.9)),
             (1.7, (0.015, -0.07, 0.872)), (2.3, (0, -0.02, 0.912)), (3.1, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.4, (0, -3, 0)), (0.8, (2, 10, 0)), (1.2, (3, 9, 0)), (1.7, (5, 19, -2)),
             (2.3, (2, 4, 0)), (3.1, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.4, (0, -13, 0)), (0.8, (2, 15, 0)), (1.2, (0, 11, 0)), (1.7, (4, 23, -3)),
             (2.3, (0, 6, 0)), (3.1, (0, 3, 0)), (3.6, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.38, (0, -24, 0)), (0.8, (-4, 14, 4)), (1.2, (-8, 6, 6)), (1.7, (4, 32, 3)),
             (2.3, (-5, -3, 4)), (2.9, (-3, 3, 2)), (3.6, (0, 0, 0)))
    shakes(clip, 0.62, 0.21, (1.0, 1.0, 0.85, 0.7, 0.6, 0.8, 0.5))
    shakes(clip, 2.35, 0.23, (0.45, 0.3))
    clip.sound(0.55, "laugh")
    hand(clip, "R", 0.35, "hang", (0.02, 0.02, 0.01))
    hand(clip, "R", 0.88, "belly", arc=(0.02, 0.09, 0), until=2.5, touch=True)
    hand(clip, "R", 3.3, "hang", arc=(0.02, 0.05, 0))
    hand(clip, "L", 0.4, "hang", (0.03, 0, 0.01))
    hand(clip, "L", 1.0, "low", (0.08, -0.06, -0.06))
    hand(clip, "L", 1.42, "low", (0.12, 0.0, 0.0))
    for t in (1.68, 1.8):
        clip.hand("L", t, "thighL", (-0.03, 0.1, -0.13), (0.15, 0.25, -1), (0.1, -1, -0.1), (-0.8, -0.6, 0), touch=True)
    clip.hand("L", 2.12, "free", (-0.12, 0.14, -0.43), (0, 0.35, -1), (0.9, -0.4, 0), (-0.5, -1, 0))
    clip.sound(1.68, "slap")
    hand(clip, "L", 2.75, "hang")
    clip.key("kneeL", (0, 0), (1.7, 6), (2.6, 0)).key("kneeR", (0, 0), (1.7, 5), (2.6, 0))
    clip.key("curlR", (0, 0.35), (0.9, 0.25), (3.2, 0.35)).key("curlL", (0, 0.35), (1.4, 0.3), (1.7, 0.1), (2.7, 0.35))
    clip.alive(sway=0.003, look=1.0, breath=0.5)
    yield clip


def argue_a():
    clip = standing("argue_a", 12, 66)
    clip.talk((0.8, 3.4), (3.8, 5.2), (8.2, 10.2))
    ahead = (0, 0.075, 0.905)
    clip.key("hips", (0, (0, 0, 0.925)), (0.7, ahead), (3.2, (0.01, 0.08, 0.905)), (5.2, (0.02, 0.04, 0.915)),
             (6.0, (0.06, -0.01, 0.915)), (7.5, (0.065, -0.015, 0.915)), (8.2, (0.0, 0.06, 0.91)), (9.7, (0, 0.085, 0.9)),
             (10.4, (0, 0.03, 0.915)), (11.4, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.7, (4, 5, 0)), (2.9, (6, 6, 0)), (3.7, (-9, 1, 0)), (5.1, (-10, 1, 0)),
             (6.0, (-46, 0, -3)), (7.45, (-48, 0, -3)), (8.1, (2, 4, 0)), (9.8, (0, 6, 0)), (10.6, (-3, 1, 0)), (11.6, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.8, (8, 11, 0)), (1.0, (14, 13, 0)), (1.35, (8, 9, 0)), (1.62, (15, 14, 0)),
             (2.2, (8, 8, 0)), (2.52, (17, 16, 0)), (3.0, (14, 13, 0)), (3.6, (-17, 2, 0)), (4.6, (-16, 2, 0)),
             (5.2, (-8, 4, 0)), (6.0, (-14, 7, 3)), (7.4, (-10, 9, 3)), (8.1, (4, 9, 0)), (8.6, (0, 13, 0)), (9.6, (0, 11, 0)),
             (9.95, (3, 16, 0)), (10.7, (0, 4, 0)), (11.5, (0, 3, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.6, (0, 3, 0)), (1.0, (0, 1, 0)), (3.0, (0, 0, 2)), (3.8, (-38, -2, 0)),
             (4.4, (-50, -2, 0)), (4.8, (-6, 0, 0)), (5.3, (-4, 2, 0)), (6.0, (-72, 12, 0)), (6.5, (-86, 14, 2)),
             (6.9, (-66, 13, 0)), (7.3, (-82, 12, 2)), (7.9, (-6, 0, 0)), (8.6, (0, -3, -5)), (9.6, (0, -2, -4)),
             (10.0, (0, 9, 0)), (10.7, (-14, 7, 0)), (11.5, (0, 1, 0)))
    nods(clip, (1.02, 7), (1.64, 7), (2.54, 10), (9.95, 6))
    clip.add("shrugR", (0, (0, 0)), (0.7, (4, 6)), (3.0, (4, 10)), (3.7, (3, -4)), (5.4, (0, 0)), (8.2, (0, 0)), (8.6, (8, 4)),
             (9.6, (6, 4)), (10.0, (-2, 0)), (11.4, (0, 0)))
    clip.add("shrugL", (0, (0, 0)), (0.7, (3, 0)), (3.7, (2, 0)), (8.2, (0, 0)), (8.6, (9, 4)), (9.6, (6, 4)), (10.0, (-2, 0)),
             (11.4, (0, 0)))
    # Three stabs at the other's chest with the index finger. The hand is
    # drawn back before each one.
    hand(clip, "R", 0.75, "point", (0.03, -0.14, 0.03), arc=(0.04, 0.05, 0))
    hand(clip, "R", 1.0, "point", until=1.15)
    hand(clip, "R", 1.38, "point", (0.02, -0.12, 0.05))
    hand(clip, "R", 1.62, "point", (0, 0.0, -0.01), until=1.95)
    hand(clip, "R", 2.25, "point", (0.04, -0.17, 0.08))
    hand(clip, "R", 2.52, "point", (0, 0.01, 0), until=2.95)
    # Thrown out to the side, then the arm points away.
    hand(clip, "R", 3.3, "point", (-0.02, -0.18, -0.02))
    for t, up in ((3.66, -0.06), (4.0, 0.03), (4.7, 0.02)):
        clip.hand("R", t, "chest", (0.63, 0.2, 0.1 + up), (0.95, 0.3, 0.3), (0.3, 0.6, -0.75), (0.2, -1, -0.5),
                  arc=(0, 0.13, 0) if t == 3.66 else (0, 0, 0))
    hand(clip, "R", 5.9, "hip", arc=(0.1, 0.02, 0), until=7.45, touch=True)
    hand(clip, "L", 0.6, "hang", (0.05, -0.04, 0.03), until=3.0)
    hand(clip, "L", 3.7, "hang", (0.08, 0.05, 0.05), until=5.2)
    hand(clip, "L", 6.2, "hang", until=7.5)
    # Both palms up. They stay close to the body, because the other one's hands
    # sweep through the middle at the same time.
    for s, late, move in (("L", 0.09, (0.07, -0.08, 0.04)), ("R", 0.0, (0.05, -0.03, 0.08))):
        hand(clip, s, 8.35 + late, "offer", np.subtract(move, (0, 0.08, 0.03)), arc=(0.04, 0.04, 0))
        hand(clip, s, 8.6 + late, "offer", move, until=9.0 + late)
        hand(clip, s, 9.6 + late, "offer", np.add(move, (0.03, -0.03, 0.08)))
        hand(clip, s, 9.98 + late, "hang", (0.1, 0.12, 0.06), arc=(0.03, 0.1, 0))
        hand(clip, s, 10.9 + late, "hang")
    clip.foot("L", 0.2, -0.1, ANKLE_Y, yaw=9).foot("L", 0.62, -0.1, 0.12, yaw=9, arc=0.05)
    clip.foot("L", 5.45, -0.1, 0.12, yaw=9).foot("L", 5.9, -0.05, 0.08, yaw=-22, arc=0.04)
    clip.foot("L", 7.7, -0.05, 0.08, yaw=-22).foot("L", 8.1, -0.1, 0.12, yaw=9, arc=0.045)
    clip.foot("L", 10.3, -0.1, 0.12, yaw=9).foot("L", 10.8, -0.1, ANKLE_Y, yaw=9, arc=0.04)
    clip.foot("R", 0, 0.1, -0.056, yaw=-9).foot("R", 5.2, 0.1, -0.056, yaw=-9).foot("R", 5.65, 0.15, -0.11, yaw=-58, arc=0.05)
    clip.foot("R", 7.5, 0.15, -0.11, yaw=-58).foot("R", 7.9, 0.1, -0.056, yaw=-9, arc=0.05)
    clip.key("indexR", (0, 0), (0.35, 0), (0.7, 1), (4.75, 1), (5.3, 0))
    clip.key("curlR", (0, 0.35), (0.65, 0.75), (1.35, 0.68), (2.5, 0.82), (3.6, 0.6), (4.7, 0.72), (5.9, 0.35), (7.5, 0.35),
             (8.5, 0.15), (9.6, 0.25), (10.1, 0.3), (11, 0.45))
    clip.key("curlL", (0, 0.35), (0.7, 0.7), (5.2, 0.6), (6.3, 0.4), (7.6, 0.4), (8.6, 0.18), (9.6, 0.25), (10.1, 0.3),
             (11, 0.45))
    clip.alive(sway=0.004, look=1.4, breath=1.9)
    yield clip


def argue_b():
    clip = standing("argue_b", 12, 67)
    clip.talk((1.4, 3.0), (3.4, 4.4), (5.5, 7.6), (8.7, 9.6))
    back = -0.05
    clip.key("hips", (0, (0, 0, 0.925)), (0.7, (0, -0.02, 0.92)), (1.35, (0, back - 0.02, 0.915)), (4.9, (0, back, 0.918)),
             (5.6, (0, 0.03, 0.91)), (7.3, (0, 0.035, 0.908)), (8.2, (0, back + 0.02, 0.92)), (10.2, (0, back, 0.92)),
             (11.3, (0, 0, 0.925)))
    weight(clip, (0, 0.1), (1.3, 0.8), (3.0, 0.3), (4.4, 1), (5.7, -0.6), (7.4, -0.5), (8.6, 0.4), (10.2, 0.8), (11.4, 0.1))
    clip.key("hips_r", (0, (0, 0, 0)), (1.3, (-5, -3, 0)), (4.8, (-5, -1, 0)), (5.7, (6, 5, 0)), (7.3, (6, 5, 0)),
             (8.3, (0, 0, 0)), (10.2, (4, 0, 0)), (11.4, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.6, (0, -3, 0)), (1.3, (-2, -4, 0)), (2.0, (0, 4, 0)), (3.3, (-4, 0, 0)),
             (4.4, (6, 1, 0)), (5.4, (-6, 4, 0)), (5.72, (9, 14, 0)), (6.1, (0, 8, 0)), (6.32, (9, 14, 0)), (6.85, (0, 7, 0)),
             (7.12, (11, 16, 0)), (7.6, (8, 13, 0)), (8.4, (0, -1, 0)), (8.7, (0, 7, 0)), (9.0, (0, 3, 0)), (10.2, (5, 7, 0)),
             (11.4, (0, 3, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.55, (0, -7, 0)), (1.3, (0, -5, 4)), (1.8, (0, 0, 3)), (2.1, (14, 1, 2)),
             (2.45, (-14, 1, 2)), (2.8, (12, 2, 0)), (3.15, (-6, 2, 0)), (3.6, (0, -4, 6)), (4.0, (6, -2, 4)),
             (4.4, (42, -1, 0)), (4.9, (30, 0, 0)), (5.4, (0, 1, 0)), (7.6, (0, 0, -2)), (8.3, (0, -6, 0)), (8.9, (0, 3, 0)),
             (9.15, (-10, 2, 0)), (9.4, (8, 3, 0)), (10.3, (26, 17, 0)), (11.0, (18, 14, 0)), (11.7, (0, 1, 0)))
    nods(clip, (5.74, 9), (6.34, 8), (7.14, 11))
    for s, up in (("L", 5), ("R", 7)):
        clip.add("shrug" + s, (0, (0, 0)), (0.6, (6, 0)), (1.4, (up, 3)), (3.0, (up - 2, 2)), (5.4, (2, 4)), (7.6, (2, 4)),
                 (8.4, (4, 0)), (10.2, (-2, 4)), (11.4, (0, 0)))
    # Palms up, then the hand to the own chest.
    for s, late, move in (("L", 0.0, (0.0, 0.03, 0.04)), ("R", 0.08, (0.0, 0.0, 0.0))):
        hand(clip, s, 0.55 + late, "hang", (0.02, 0.0, 0.0))
        hand(clip, s, 1.15 + late, "palm_up", move, arc=(0.02, 0.04, 0), until=1.6 + late)
        hand(clip, s, 1.95 + late, "palm_up", np.add(move, (0.04, 0.06, 0.02)), until=2.8 + late)
    hand(clip, "R", 3.35, "heart", arc=(0, 0.08, 0), until=4.7, touch=True)
    hand(clip, "L", 3.7, "hang", (0.02, 0.04, 0.0), until=5.3)
    # The edge of the hand comes down on three words.
    for up, down, low, stay in ((5.42, 5.7, 0.0, 5.85), (6.08, 6.3, -0.02, 6.45), (6.8, 7.1, -0.05, 7.6)):
        hand(clip, "R", up, "blade", (0.09, -0.08, 0.1), arc=(0.03, 0.03, 0) if up == 5.42 else (0, 0, 0))
        hand(clip, "R", down, "blade", (0.08, 0.04, -0.13 + low), until=stay)
    hand(clip, "L", 7.5, "hang", (0.03, 0.06, 0.02))
    # "No": the hands cross low and sweep apart.
    for s, over in (("L", 0.0), ("R", 0.045)):
        hand(clip, s, 8.55, "flat", (-0.22, -0.07 + over, -0.03 + over), arc=(0.02, 0.05, 0))
        hand(clip, s, 8.98, "flat", (0.22, -0.07, -0.04), arc=(0, 0.03, 0), until=9.4)
        hand(clip, s, 10.4 + over, "hang", arc=(0.03, 0.03, 0))
    clip.foot("R", 0.75, 0.1, -0.056, yaw=-9).foot("R", 1.2, 0.12, -0.21, yaw=-20, arc=0.05)
    clip.foot("R", 10.5, 0.12, -0.21, yaw=-20).foot("R", 11.0, 0.1, -0.056, yaw=-9, arc=0.05)
    clip.key("curlR", (0, 0.35), (1.2, 0.15), (2.8, 0.2), (3.4, 0.25), (4.8, 0.25), (5.5, 0.12), (7.5, 0.12), (8.6, 0.1),
             (9.4, 0.15), (10.5, 0.4))
    clip.key("curlL", (0, 0.35), (1.2, 0.18), (2.8, 0.22), (3.8, 0.45), (7.5, 0.5), (8.6, 0.1), (9.4, 0.15), (10.5, 0.4))
    clip.alive(sway=0.004, look=1.4, breath=1.6)
    yield clip


# ---- from hand to hand ----------------------------------------------------

MEET, CHANGE = 0.475, 1.15


def give_and_take():
    clip = standing("give", 2.4, 68, loop=False)
    clip.hold("R", "credits")
    clip.key("hips", (0, (0, 0, 0.925)), (0.35, (-0.01, -0.005, 0.923)), (0.98, (-0.02, 0.06, 0.915)),
             (1.3, (-0.02, 0.06, 0.915)), (2.0, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.98, (7, 3, 0)), (1.3, (7, 3, 0)), (2.0, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.35, (-3, 3, 0)), (0.98, (11, 13, 0)), (1.3, (10, 12, 0)), (1.95, (0, 1, 0)),
             (2.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.32, (-9, 22, 0)), (0.62, (-3, 10, 0)), (1.05, (0, 16, 0)), (1.35, (0, 12, 0)),
             (1.75, (0, -2, 2)), (2.4, (0, 0, 0)))
    nods(clip, (1.98, 8))
    clip.add("shrugR", (0, (0, 0)), (0.5, (0, 0)), (1.0, (2, 12)), (1.3, (2, 12)), (1.9, (0, 0)))
    hand(clip, "R", 0.45, "low", (0.05, -0.04, 0.0), arc=(0.02, 0.03, 0))
    for t, lower in ((1.02, 0.0), (CHANGE + 0.1, 0.004)):
        clip.hand("R", t, "world", (0.03, MEET - 0.1, 1.08 - lower), (-0.25, 1, -0.05), (-0.75, -0.2, -0.6), (0.7, -0.6, -0.7),
                  arc=(0.02, 0, 0.02) if t < CHANGE else (0, 0, 0))
    hand(clip, "R", 1.62, "low", (0.05, 0.0, 0.0))
    hand(clip, "R", 2.2, "hang")
    clip.sound(CHANGE, "give")
    clip.key("curlR", (0, 0.6), (CHANGE, 0.6), (CHANGE + 0.13, 0.15), (1.8, 0.2), (2.4, 0.35))
    clip.alive(sway=0.002, look=0.8, breath=0.8)
    yield clip

    clip = standing("take", 2.4, 69, loop=False)
    clip.key("hips", (0, (0, 0, 0.925)), (0.5, (0.01, 0, 0.925)), (1.05, (-0.015, 0.05, 0.915)), (1.3, (-0.015, 0.045, 0.915)),
             (1.9, (0.01, -0.01, 0.924)), (2.4, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (1.05, (6, 3, 0)), (1.3, (6, 3, 0)), (1.9, (-2, 0, 0)), (2.4, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.5, (0, 2, 0)), (1.05, (10, 13, 0)), (1.28, (10, 12, 0)), (1.75, (-3, 6, 0)),
             (2.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.4, (0, -1, 2)), (0.75, (0, 15, 0)), (1.2, (0, 17, 0)), (1.6, (-8, 26, 0)),
             (1.95, (-6, 24, 0)), (2.3, (0, 0, 0)))
    clip.add("shrugR", (0, (0, 0)), (0.6, (0, 0)), (1.05, (1, 12)), (1.3, (1, 11)), (1.8, (0, 0)))
    hand(clip, "R", 0.32, "hang")
    clip.hand("R", 0.78, "chest", (0.17, 0.3, -0.2), (-0.1, 1, 0.05), (-0.35, 0, 1), (0.5, -0.6, -1))
    for t, near in ((1.05, 0.0), (CHANGE + 0.12, 0.012)):
        clip.hand("R", t, "world", (0.03, MEET - 0.09 - near, 0.975), (-0.3, 1, 0.1), (-0.35, 0, 1), (0.5, -0.6, -1))
    hand(clip, "R", 1.62, "offer", (-0.03, -0.06, 0.0), until=1.92)
    hand(clip, "R", 2.35, "hang")
    clip.hold("R", "credits").sound(CHANGE, "take")
    clip.key("curlR", (0, 0.35), (0.8, 0.15), (CHANGE - 0.02, 0.15), (CHANGE + 0.12, 0.65), (1.6, 0.45), (1.95, 0.5),
             (2.2, 0.7), (2.4, 0.6))
    hand(clip, "L", 1.0, "hang", (0.02, -0.03, 0.01), until=1.4)
    clip.alive(sway=0.002, look=0.8, breath=0.8)
    yield clip


# ---- cards ----------------------------------------------------------------

# The edge of the table is so near that the knees are under it. A wrist at
# `LIES` has its forearm on the edge.
TABLE, TOP, HALF_TABLE = 0.17, 0.74, 0.55
LIES = TABLE + 0.09
STOOL = 0.24
CARD_HIPS = (0.0, -STOOL + 0.05, SEAT + rig.SEAT)
CARD_FEET = {"L": (-0.17, 0.2, 14), "R": (0.18, 0.13, -12)}
THINKS = {"hips_r": (0, 9, 0), "chest_r": (0, 24, 0), "head_r": (2, 36, 0), "knees": (14, 12), "curlR": 0.3}
SURE = {"hips_r": (0, -3, 0), "chest_r": (0, 11, 0), "head_r": (0, 0, 0), "knees": (20, 18), "curlR": 0.25}


def with_table(clip):
    """The stool under a player and the table ahead."""
    clip.props.append(((0, -STOOL, SEAT / 2), (0.32, 0.32, SEAT)))
    clip.props.append(((0, TABLE + HALF_TABLE, TOP - 0.02), (2 * HALF_TABLE, 2 * HALF_TABLE, 0.04), (0.4, 0.36, 0.33, 1)))
    clip.props.append(((0, TABLE + HALF_TABLE, TOP / 2 - 0.02), (0.14, 0.14, TOP - 0.04), (0.3, 0.3, 0.32, 1)))
    clip.middle = (0, 0.0, 0.7)
    return clip


def card_table(name, length, seed, loop=False):
    return with_table(Clip(name, length, loop=loop, seat=SEAT, seed=seed)).hold("L", "cards")


def card_foot(clip, side, t, **how):
    x, y, yaw = CARD_FEET[side]
    return clip.foot(side, t, x, y, yaw=yaw, **how)


def card_legs(clip, pose):
    """The legs and the left fingers of a player who sits all the time."""
    for s, knee in zip(rig.SIDES, pose["knees"]):
        card_foot(clip, s, 0)
        clip.key("knee" + s, (0, knee))
    clip.key("curlL", (0, 0.5))


def fan(clip, t, move=(0, 0, 0), **how):
    """The left hand has the cards up in front of the face."""
    clip.hand("L", t, "chest", tuple(np.add((-0.12, 0.27, -0.07), move)), (0.9, 0.15, 0.25), (0.1, -1, 0.05), (-0.6, 0.1, -1),
              **how)


def low_cards(clip, t, **how):
    """The left hand has the cards low against the belly."""
    clip.hand("L", t, "chest", (-0.14, 0.23, -0.2), (0.95, 0.3, -0.05), (0.1, -0.8, 0.6), (-0.7, -0.3, -0.8), **how)


def on_table(clip, t, x=0.19, up=0.0, y=LIES, **how):
    """The right hand over the table, or on it with the forearm on the edge."""
    clip.hand("R", t, "world", (x, y, TOP + 0.055 + up), (-0.45, 1, -0.12), (-0.05, -0.12, -1), (1, -0.5, 0.0), **how)


def at_cards(clip, t, away=0.0, **how):
    """The right fingers at the edge of the cards in the left hand, or `away`
    from it. Along that hand's axes its fingers point to -x, its thumb to y and
    its palm to -z."""
    clip.hand("R", t, "handL", (-0.24 - away, 0.09, -0.08 - away), (0.95, 0.1, 0.2), (0, -0.45, 0.9), (0.8, -0.2, -0.8), **how)


def thigh(clip, t, down=-0.2, **how):
    hand_on_thigh(clip, "R", t, down=down, touch=True, **how)


def thinks(clip, t):
    fan(clip, t)
    on_table(clip, t, touch=True)


HIGH = -0.12  # a hand on the thigh while the back is upright or leans back


def sure(clip, t):
    low_cards(clip, t)
    thigh(clip, t, HIGH)


def sit_to_cards(name, seed, to, hands):
    """Sits down on the front of the crate with the cards in the left hand."""
    clip = card_table(name, 3.2, seed)
    y, z = CARD_HIPS[1:]
    clip.key("hips", (0, (0, 0, 0.925)), (0.35, (0, -0.01, 0.92)), (0.75, (0, -0.1, 0.845)), (1.05, (0, -0.19, 0.715)),
             (1.32, (0, y + 0.01, z + 0.042)), (1.46, (0, y, z + 0.012)), (1.95, (0, y, z + 0.012)), (2.5, CARD_HIPS), (3.2, CARD_HIPS))
    clip.key("hips_r", (0, (0, 0, 0)), (0.35, (-5, 4, 0)), (0.8, (0, 20, 0)), (1.12, (0, 24, 0)), (1.44, (0, 13, 0)),
             (1.8, (0, -2, 0)), (2.4, (0, 0, 0)), (3.0, to["hips_r"]))
    clip.key("chest_r", (0, (0, 2, 0)), (0.35, (-14, 10, 0)), (0.8, (0, 18, 0)), (1.15, (0, 24, 0)), (1.45, (0, 20, 0)),
             (1.85, (0, 6, 0)), (2.4, (0, 12, 0)), (3.05, to["chest_r"]))
    clip.key("head_r", (0, (0, 0, 0)), (0.3, (-32, 24, 0)), (0.62, (-20, 30, 0)), (1.0, (0, 30, 0)), (1.35, (0, 22, 0)),
             (1.9, (4, 2, 0)), (2.4, (2, 14, 0)), (3.1, to["head_r"]))
    for s, knee in zip(rig.SIDES, to["knees"]):
        clip.key("knee" + s, (0, 0), (1.2, 6), (2.4, knee))
        hang(clip, s, 0)
    stand_feet(clip, 0)
    stand_feet(clip, 1.8, "R")
    stand_feet(clip, 1.5, "L")
    card_foot(clip, "R", 2.15, arc=0.03)
    card_foot(clip, "L", 1.85, arc=0.03)
    low_cards(clip, 0.7, arc=(-0.03, 0.04, 0))
    low_cards(clip, 2.3)
    clip.hand("R", 0.5, "free", (0.13, 0.0, -0.5), (0.05, 0.1, -1), (-1, -0.3, 0), (0.6, -1, 0))
    thigh(clip, 0.95)
    thigh(clip, 1.5, -0.17)
    thigh(clip, 2.4, HIGH)
    hands(clip, 3.0)
    hands(clip, 3.2)
    clip.key("curlL", (0, 0.5)).key("curlR", (0, 0.35), (1.0, 0.2), (2.4, 0.3), (3.0, to["curlR"]))
    clip.alive(sway=0, look=0.7)
    return clip


def up_from_cards(name, seed, to, hands):
    """Gets up, the right hand pushes on the thigh."""
    clip = card_table(name, 2.0, seed)
    y, z = CARD_HIPS[1:]
    clip.key("hips", (0, CARD_HIPS), (0.12, CARD_HIPS), (0.45, (0, y, z + 0.016)), (0.72, (0, y, z + 0.018)), (0.95, (0, y + 0.03, z + 0.05)), (1.2, (0, -0.14, 0.75)),
             (1.42, (0, -0.05, 0.89)), (1.62, (0, 0.008, 0.922)), (2.0, (0, 0, 0.925)))
    clip.key("hips_r", (0, to["hips_r"]), (0.3, (0, 2, 0)), (0.7, (0, 20, 0)), (0.98, (0, 27, 0)), (1.25, (0, 19, 0)),
             (1.6, (0, 0, 0)))
    clip.key("chest_r", (0, to["chest_r"]), (0.32, (0, 14, 0)), (0.75, (0, 20, 0)), (1.0, (0, 20, 0)), (1.35, (0, 9, 0)),
             (1.65, (0, -1, 0)), (2.0, (0, 2, 0)))
    clip.key("head_r", (0, to["head_r"]), (0.3, (-10, 6, 0)), (0.8, (-3, 14, 0)), (1.05, (0, 16, 0)), (1.5, (0, 3, 0)),
             (2.0, (0, 0, 0)))
    card_legs(clip, to)
    clip.key("curlR", (0, to["curlR"]), (0.5, 0.3), (2.0, 0.35))
    for s, knee in zip(rig.SIDES, to["knees"]):
        clip.key("knee" + s, (0, knee), (1.4, 0))
    card_foot(clip, "L", 0.3).foot("L", 0.6, -0.12, 0.0, yaw=12, arc=0.03)
    clip.foot("L", 1.45, -0.12, 0.0, yaw=12).foot("L", 1.72, -0.1, ANKLE_Y, yaw=9, arc=0.03).foot("L", 2.0, -0.1, ANKLE_Y, yaw=9)
    card_foot(clip, "R", 0.1)
    stand_feet(clip, 0.42, "R", arc=0.03)
    stand_feet(clip, 2.0, "R")
    hands(clip, 0)
    low_cards(clip, 0.45)
    low_cards(clip, 1.3)
    thigh(clip, 0.45)
    thigh(clip, 0.98)
    clip.hand("R", 1.32, "free", (0.09, 0.17, -0.44), (0.05, 0.3, -1), (-0.8, -0.5, 0), (0.5, -1, 0))
    hang(clip, "R", 2.0)
    hang(clip, "L", 2.0)
    return stands_up(clip).alive(sway=0, look=0.7)


REACH = ((0, 22, 0), (12, 24, 0))


def cards_a():
    yield sit_to_cards("cards_a_start", 71, THINKS, thinks)

    clip = card_table("cards_a_loop", 18, 72, loop=True)
    clip.key("hips", (0, CARD_HIPS))
    clip.key("hips_r", (0, THINKS["hips_r"]), (5.8, (0, 13, 0)), (7.9, (0, 14, 0)), (9.6, (0, 7, 0)), (10.6, (0, 4, 0)), (12.8, (-2, 2, 1)), (13.9, (0, -1, 0)), (15.2, (0, 4, 0)), (17, (0, 12, 0)))
    clip.key("chest_r", (0, THINKS["chest_r"]), (1.4, (-3, 36, 0)), (3.2, (-3, 37, 0)), (4.0, (2, 34, 0)), (5.2, (-5, 34, 0)),
             (6.4, (0, 33, 0)), (8.1, (0, 31, 0)), (9.2, (2, 26, 0)), (10.6, (0, 20, 0)), (12.8, (2, 21, 0)),
             (13.9, (0, 5, 0)), (14.8, (0, 17, 0)), (16.8, (0, 32, 0)))
    clip.key("head_r", (0, THINKS["head_r"]), (2.0, (-3, 45, -4)), (3.1, (-2, 44, -4)), (3.6, (32, 14, 0)), (4.2, (36, 12, 0)),
             (4.7, (-28, 14, 0)), (5.3, (-34, 13, 0)), (5.9, (0, 40, 0)), (7.6, (3, 44, 3)), (8.7, (0, 36, 0)),
             (10.0, (0, 10, 0)), (11.2, (3, 8, 3)), (11.9, (28, 8, 2)), (12.8, (-24, 9, 0)),
             (13.8, (0, -4, 0)), (14.8, (0, 30, 0)), (16.6, (2, 41, 0)))
    card_legs(clip, THINKS)
    card_foot(clip, "R", 13.0).foot("R", 13.4, 0.17, 0.2, yaw=-10, arc=0.03)
    clip.foot("R", 16.0, 0.17, 0.2, yaw=-10)
    card_foot(clip, "R", 16.4, arc=0.03)
    thinks(clip, 0)
    fan(clip, 3.1, (0.0, 0.0, 0.02))
    fan(clip, 3.7, (-0.02, 0.0, -0.05))
    fan(clip, 5.4, (-0.02, 0.0, -0.05))
    fan(clip, 6.0)
    fan(clip, 8.4)
    low_cards(clip, 9.8)
    low_cards(clip, 12.9)
    fan(clip, 14.9)
    on_table(clip, 0.7, touch=True)
    hand(clip, "R", 1.5, "chin", arc=(0.0, 0.06, 0), until=5.5, touch=True)
    # One card half out, back again, another one, and that one back too.
    at_cards(clip, 6.2, arc=(0, 0.04, 0))
    at_cards(clip, 6.5)
    at_cards(clip, 6.8, away=0.045)
    at_cards(clip, 7.2, away=0.04)
    at_cards(clip, 7.5)
    at_cards(clip, 7.75, away=0.01)
    at_cards(clip, 8.2, away=0.035)
    at_cards(clip, 8.6)
    thigh(clip, 9.6, arc=(0.04, 0.03, 0.02))
    thigh(clip, 14.4, -0.17)
    for t, away in ((15.1, 0.02), (15.35, -0.01), (15.6, 0.02), (15.9, -0.01), (16.2, 0.01)):
        at_cards(clip, t, away=away, arc=(0, 0.05, 0) if t == 15.1 else (0, 0, 0))
    clip.key("curlL", (0, 0.5), (8, 0.5), (9, 0.6), (13, 0.6), (15, 0.5))
    clip.key("curlR", (0, THINKS["curlR"]), (1.5, 0.65), (5.5, 0.6), (6.3, 0.4), (7.8, 0.65), (8.7, 0.5), (9.6, 0.3),
             (14.6, 0.35), (15.2, 0.55), (16.4, 0.45))
    clip.alive(sway=0, look=1.2, breath=1.3)
    yield clip

    yield up_from_cards("cards_a_end", 73, THINKS, thinks)


def cards_b():
    yield sit_to_cards("cards_b_start", 74, SURE, sure)

    clip = card_table("cards_b_loop", 17, 75, loop=True)
    clip.key("hips", (0, CARD_HIPS))
    clip.key("hips_r", (0, SURE["hips_r"]), (1.5, (0, -8, 0)), (2.6, (0, 7, 0)), (3.8, (0, 8, 0)), (4.8, (0, -12, 0)),
             (7.9, (0, -9, 0)), (10.2, (0, -12, 0)),
             (12.6, (2, -12, 0)), (14, (0, -11, 0)))
    clip.key("chest_r", (0, SURE["chest_r"]), (1.2, (-6, 11, 0)), (1.7, (-4, 12, 0)), (2.6, (0, 23, 0)), (3.8, (0, 23, 0)),
             (4.8, (0, 11, 0)), (6.6, (0, 17, 0)), (7.9, (0, 15, 0)), (8.8, (2, 11, 0)), (10.2, (3, 9, 0)), (12.6, (7, 10, 0)), (14.4, (-4, 13, 0)))
    clip.key("head_r", (0, SURE["head_r"]), (0.7, (-30, 0, -3)), (1.9, (-34, 1, -4)), (2.7, (-6, 14, 0)), (3.1, (0, 10, 0)),
             (3.8, (2, 3, 4)), (4.8, (0, -4, 3)), (5.8, (3, 0, 0)), (6.4, (0, 33, 0)), (7.2, (0, 35, 0)), (7.9, (0, 28, 0)),
             (8.8, (0, 4, 0)), (10.0, (3, -4, 0)), (10.7, (44, -3, 6)),
             (12.3, (46, -2, 7)), (13.3, (6, -3, 0)), (14.4, (-20, 2, 0)), (15.6, (-16, 3, 0)), (16.4, (0, 2, 0)))
    nods(clip, (7.3, 8), (3.95, 5))
    shakes(clip, 10.9, 0.24, (0.5, 0.45, 0.3))
    card_legs(clip, SURE)
    low_cards(clip, 0)
    low_cards(clip, 5.9)
    fan(clip, 6.5, (0.0, 0.03, -0.02))
    fan(clip, 8.2, (0.0, 0.03, -0.02))
    low_cards(clip, 9.1)
    low_cards(clip, 16)
    thigh(clip, 0, HIGH)
    thigh(clip, 2.0, HIGH)
    # Impatient fingers on the table: two quick taps and a late one.
    for t, up in ((2.7, 0), (2.9, 0), (3.02, 0.035), (3.15, 0), (3.35, 0.05), (3.55, 0), (3.8, 0)):
        on_table(clip, t, up=up, y=LIES - 0.04, touch=not up, arc=(0.02, -0.03, 0.1) if t == 2.7 else (0, 0, 0))
        if t in (3.15, 3.55):
            clip.sound(t, "tap")
    thigh(clip, 4.7, HIGH)
    thigh(clip, 6.8, HIGH)
    at_cards(clip, 7.4, arc=(0, 0.05, 0))
    at_cards(clip, 7.6)
    at_cards(clip, 7.9, away=0.03)
    at_cards(clip, 8.2)
    thigh(clip, 9.1, HIGH, arc=(0.04, 0.03, 0.02))
    for t, down in ((12.8, HIGH), (13.5, -0.18), (14.1, -0.08), (14.6, -0.17), (15.4, HIGH)):
        thigh(clip, t, down)
    clip.key("curlR", (0, 0.25), (7.3, 0.4), (7.7, 0.65), (8.2, 0.5), (9.1, 0.25))
    clip.alive(sway=0, look=1.4, breath=1.2)
    yield clip

    yield up_from_cards("cards_b_end", 76, SURE, sure)


def cards_wait_a():
    """What the one who thinks does another time: it knocks its cards even on
    the table, bends over to see what lies there, and rubs its neck."""
    clip = card_table("cards_wait_a", 13, 77, loop=True)
    clip.key("hips", (0, CARD_HIPS))
    clip.key("hips_r", (0, THINKS["hips_r"]), (1.5, (0, 9, 0)), (3.6, (0, 8, 0)), (4.7, (3, 17, 0)), (6.3, (4, 17, 0)), (7.4, (0, 3, 0)), (9.6, (0, 1, 0)), (10.8, (0, 9, 0)))
    clip.key("chest_r", (0, THINKS["chest_r"]), (1.4, (-3, 23, 0)), (3.4, (2, 20, 0)), (4.7, (9, 27, 0)), (6.2, (-6, 27, 0)), (7.4, (0, 11, 0)), (8.4, (6, 9, 3)),
             (9.7, (4, 10, 3)), (10.9, (0, 21, 0)), (12.2, (0, 24, 0)))
    clip.key("head_r", (0, THINKS["head_r"]), (1.2, (0, 40, 0)), (2.4, (-2, 38, 0)), (3.1, (-26, 14, 0)), (3.6, (-24, 13, 0)), (4.6, (6, 26, 0)), (5.5, (14, 27, 3)),
             (6.2, (-12, 28, -2)), (7.2, (0, 12, 0)), (8.2, (12, 26, 7)), (9.4, (4, 28, 8)), (10.2, (-20, 10, 0)), (11.2, (0, 30, 0)))
    card_legs(clip, THINKS)
    thinks(clip, 0)
    # The cards come down on their edge twice.
    low_cards(clip, 1.1)
    for t, up in ((1.7, 0.0), (1.95, 0.05), (2.15, 0.0), (2.4, 0.05), (2.6, 0.0)):
        clip.hand("L", t, "world", (-0.13, LIES, TOP + 0.12 + up), (0.9, 0.35, 0.05), (0.1, -1, 0.05), (-0.9, -0.4, -0.5), touch=not up)
        if not up and t > 1.8:
            clip.sound(t, "card")
    low_cards(clip, 4.6)
    low_cards(clip, 10.6)
    fan(clip, 12.0)
    on_table(clip, 3.4, touch=True)
    on_table(clip, 4.7, 0.2, y=LIES + 0.05, touch=True)
    on_table(clip, 6.3, 0.2, y=LIES + 0.05, touch=True)
    for t, slide in ((7.9, 0.0), (8.3, 0.025), (8.7, -0.01), (9.1, 0.025), (9.5, 0.0)):
        clip.hand("R", t, "head", (0.065, -0.1 - slide * 0.3, -0.06 + slide), (-0.85, -0.35, 0.1), (-0.2, 1, -0.1), (1, 0.7, -1.3),
                  arc=(0.1, 0.12, 0) if t == 7.9 else (0, 0, 0), touch=t > 7.9)
    on_table(clip, 10.9, touch=True, arc=(0.08, 0.02, 0.05))
    clip.key("curlL", (0, 0.5)).key("curlR", (0, 0.3), (7.2, 0.25), (8.0, 0.45), (9.6, 0.4), (10.9, 0.3))
    yield clip.alive(sway=0, look=1.2, breath=1.2)


def cards_wait_b():
    """What the one who is sure does another time: both forearms on the table,
    it turns a chip in its fingers, says something to the one on its left, and
    leans back to look at the people behind."""
    clip = card_table("cards_wait_b", 12, 78, loop=True)
    clip.key("hips", (0, CARD_HIPS))
    clip.key("hips_r", (0, SURE["hips_r"]), (1.2, (0, 12, 0)), (3.4, (0, 13, 0)), (5.9, (3, 12, 0)), (7.2, (0, 4, 0)), (8.6, (-3, -4, 0)), (10.4, (-2, -3, 0)))
    clip.key("chest_r", (0, SURE["chest_r"]), (1.2, (0, 22, 0)), (3.2, (2, 24, 0)), (4.3, (14, 21, -2)), (6.1, (10, 22, -2)), (7.4, (0, 14, 0)), (8.6, (-12, 6, 0)), (10.2, (-10, 7, 0)))
    clip.key("head_r", (0, SURE["head_r"]), (1.1, (4, 24, 0)), (3.0, (2, 27, 0)), (3.9, (34, 6, 3)), (4.9, (38, 8, 6)), (5.7, (35, 5, 2)), (6.6, (0, 14, 0)),
             (8.2, (-46, 0, 0)), (9.5, (-52, 1, -2)), (10.6, (-10, 2, 0)))
    nods(clip, (5.2, 6))
    card_legs(clip, SURE)
    sure(clip, 0)
    for t in (1.3, 6.1):
        clip.hand("L", t, "world", (-0.16, LIES, TOP + 0.1), (0.85, 0.5, 0.05), (0.1, -0.8, 0.5), (-0.9, -0.4, -0.5), touch=True)
    low_cards(clip, 8.2)
    # A chip goes round in the fingers, a little faster each time.
    for t, x, up in ((1.25, 0.12, 0), (1.7, 0.12, 0.02), (2.05, 0.13, 0), (2.5, 0.12, 0.022), (2.8, 0.13, 0), (3.1, 0.12, 0.02), (3.3, 0.13, 0), (6.2, 0.14, 0)):
        on_table(clip, t, x, up=up, y=LIES + 0.04, touch=not up)
    clip.sound(2.05, "tap").sound(2.8, "tap").sound(3.3, "tap")
    thigh(clip, 7.6, HIGH, arc=(0.05, -0.02, 0.1))
    thigh(clip, 11.4, HIGH)
    clip.key("curlL", (0, 0.5)).key("curlR", (0, 0.25), (1.1, 0.5), (1.7, 0.65), (2.05, 0.5), (2.5, 0.65), (2.8, 0.5), (3.1, 0.65), (3.3, 0.45), (7.4, 0.25))
    clip.talk((4.2, 5.6), loud=0.6)
    yield clip.alive(sway=0, look=1.3, breath=1.1)


# ---- drinking -------------------------------------------------------------

LIPS = np.array((0.0, 0.118, -0.012))
# How far the cup's rim is above the hand round it, and how wide the cup is.
CUP_HIGH, CUP_WIDE = 0.1, 0.079


def sip(clip, t, tilt, off=(0, 0, 0), **how):
    """The rim of the cup at the lips, the cup tilted by `tilt` degrees toward
    the face. The place of the wrist follows from the cup in the hand (`cup`
    in `stage.HELD`)."""
    turn = rig.about((1, 0, 0), tilt)
    fingers, palm, up = (rig.rot(turn, np.array(v)) for v in ((-0.75, 0.66, 0), (-0.66, -0.75, 0), (0, 0, 1.0)))
    toward = rig.rot(turn, np.array((0, -1.0, 0)))
    middle = LIPS - up * CUP_HIGH - toward * CUP_WIDE / 2
    wrist = middle - 0.08 * fingers - 0.05 * palm + off
    clip.hand("R", t, "head", tuple(wrist), tuple(fingers), tuple(palm), (0.45, 0.0, -1), **how)


def drinks(clip, start, stop, deep):
    """The cup at the mouth from `start` to `stop`, tilted more and more."""
    sip(clip, start - 0.12, 4, off=(0, 0.03, -0.02), arc=(0.02, 0.04, 0))
    sip(clip, start, 10, touch=True)
    sip(clip, (start + stop) / 2, 0.75 * deep, touch=True)
    sip(clip, stop - 0.1, deep, touch=True)
    sip(clip, stop + 0.15, 8, off=(0, 0.03, -0.03))


def drink():
    clip = standing("drink_start", 1.4, 81, loop=False, cup=(1.4,))
    clip.key("chest_r", (0, (0, 2, 0)), (0.6, (4, 4, 0)), (1.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.45, (-8, 20, 0)), (0.9, (-4, 14, 0)), (1.4, (0, 0, 0)))
    hand(clip, "R", 0.75, "cup", (0.01, 0.0, 0.02), arc=(0.03, 0.05, 0))
    clip.hold("R", "cup").key("curlR", (0, 0.5))
    clip.alive(sway=0.003, look=0.8)
    yield clip

    clip = standing("drink_loop", 16, 82, cup=(0,))
    clip.hold("R", "cup").key("curlR", (0, 0.5))
    weight(clip, (0, 0), (1.4, 0.8), (3.8, 0.7), (5.2, -1), (8.8, -0.8), (10.6, 0.6), (13.2, 1), (14.8, -0.3))
    clip.key("hips", (0, (0, 0, 0.925)), (2.2, (0, 0.015, 0.925)), (3.3, (0, 0.03, 0.925)), (4.4, (0, -0.01, 0.924)),
             (6.4, (0, -0.012, 0.923)), (8.2, (0, 0.015, 0.925)), (11, (0, -0.01, 0.924)), (13.4, (0, 0.012, 0.923)))
    clip.key("hips_r", (0, (0, 0, 0)), (5.4, (7, 0, 0)), (7.2, (6, 0, 0)), (9, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (1.7, (0, 5, 0)), (2.3, (0, 2, 0)), (3.4, (0, -6, 0)), (4.2, (0, 3, 0)),
             (5.4, (8, 2, 0)), (6.6, (12, 1, 0)), (7.6, (2, 4, 0)), (8.4, (0, -1, 0)), (9.2, (0, 4, 0)), (10.6, (0, -3, 0)),
             (12.2, (-3, 7, 0)), (13.6, (0, 5, 0)), (15.2, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (1.6, (-3, 12, 0)), (2.1, (0, 7, 0)), (2.8, (0, -7, 0)), (3.5, (0, -16, 0)),
             (4.0, (0, 6, 0)), (5.0, (30, 1, 0)), (5.8, (33, 2, 0)), (6.4, (62, -1, 0)), (7.0, (56, 0, 0)), (7.6, (6, 6, 0)),
             (8.1, (0, 4, 0)), (8.6, (0, -8, 0)), (9.1, (0, 5, 0)), (9.7, (-6, 14, 0)), (10.2, (0, 4, 0)), (10.8, (0, -11, 0)),
             (11.3, (0, 4, 0)), (12.3, (-8, 9, 0)), (13.2, (-6, 12, 0)), (13.8, (-7, 27, 2)), (14.8, (-5, 25, 2)),
             (15.6, (0, 1, 0)))
    hand(clip, "R", 1.3, "cup", (0.01, 0.01, -0.01))
    drinks(clip, 2.2, 3.5, 48)
    hand(clip, "R", 4.6, "cup", (0.02, 0.0, 0.04), arc=(0.02, 0.05, 0), until=7.0)
    drinks(clip, 8.1, 8.8, 40)
    hand(clip, "R", 9.35, "cup", (0.0, 0.02, 0.13), until=9.75)
    drinks(clip, 10.25, 11.0, 42)
    hand(clip, "R", 12.0, "cup", (0.04, 0.0, 0.0), arc=(0.02, 0.05, 0), until=13.2)
    hand(clip, "R", 13.8, "cup", (-0.03, 0.02, 0.05), until=14.7)
    # The back of the left hand wipes the mouth.
    hang(clip, "L", 4.4, forward=0.03)
    hang(clip, "L", 11.2, forward=0.06)
    for t, x in ((11.95, 0.03), (12.35, 0.0), (12.7, -0.05)):
        clip.hand("L", t, "head", (x - 0.05, 0.14, -0.005), (0.95, 0.12, 0.1), (0.05, 0.5, -0.85), (-0.7, -0.1, -0.9),
                  arc=(-0.03, 0.06, 0) if t == 11.95 else (0, 0, 0))
    hand(clip, "L", 13.2, "low", (0.05, -0.05, -0.06))
    hang(clip, "L", 13.9)
    clip.key("curlL", (0, 0.35), (11.6, 0.55), (12.8, 0.55), (13.6, 0.35))
    clip.alive(sway=0.009, look=1.8, breath=1.2)
    yield clip

    clip = standing("drink_end", 1.4, 83, loop=False, cup=(0,))
    clip.key("chest_r", (0, (0, 2, 0)), (0.6, (2, 5, 0)), (1.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.4, (-6, 18, 0)), (1.2, (0, 0, 0)))
    hand(clip, "R", 0.45, "cup", (0.03, -0.03, -0.05))
    clip.hold("R", "cup").key("curlR", (0, 0.5))
    clip.alive(sway=0.003, look=0.8)
    yield clip


def cup_on_knee(clip, t, move=(0, 0, 0), **how):
    """As `elbows_on_knees` has the right hand, with the cup upright."""
    clip.hand("R", t, "kneeR", tuple(np.add((-0.1, 0.165, 0.085), move)), (-0.6, 0.8, 0), (-0.8, -0.6, 0), (0.75, 0.25, -1),
              **how)


def drink_sit():
    clip = crate(Clip("drink_sit", 18, loop=True, seat=SEAT, seed=84))
    clip.hold("R", "cup").key("curlR", (0, 0.5)).key("curlL", (0, 0.4))
    clip.key("hips", (0, TIRED_HIPS))
    clip.key("hips_r", (0, TIRED["hips_r"]), (2.2, (0, 13, 0)), (3.3, (0, 6, 0)), (4.9, (0, 4, 0)), (6.4, (0, 12, 0)),
             (10.6, (0, 13, 0)), (11.6, (0, 13, 0)), (13.1, (0, 13, 0)), (13.9, (0, 4, 0)), (15.2, (0, 5, 0)), (16.8, (0, 13, 0)))
    clip.key("chest_r", (0, TIRED["chest_r"]), (2.2, (0, 43, 0)), (3.3, (0, 17, 0)), (4.6, (0, 8, 0)), (5.2, (0, 16, 0)),
             (6.4, (-2, 39, 0)), (9.6, (-3, 42, 1)), (10.6, (0, 40, 0)), (11.7, (0, 43, -1)), (13.0, (0, 43, -1)),
             (13.9, (0, 17, 0)), (14.7, (0, 10, 0)), (15.4, (0, 20, 0)), (17, (0, 43, 0)))
    clip.key("head_r", (0, TIRED["head_r"]), (1.4, (-6, 46, 0)), (2.4, (-5, 44, 0)), (3.2, (0, 14, 0)), (3.9, (0, 0, 0)),
             (4.6, (0, -12, 0)), (5.2, (0, 8, 0)), (6.6, (-7, 46, 2)), (9.8, (-9, 50, 3)), (10.7, (0, 38, 0)),
             (11.4, (28, 8, 0)), (13.0, (34, 5, 1)), (13.8, (2, 12, 0)), (14.3, (0, 4, 0)), (14.8, (0, -5, 0)),
             (15.4, (0, 14, 0)), (16.8, (0, 40, 0)))
    clip.key("kneeL", (0, 16)).key("kneeR", (0, 14))
    feet_down(clip, 0)
    elbows_on_knees(clip, 0, touch=True)
    clip.hand_keys["R"].clear()
    cup_on_knee(clip, 0, touch=True)
    cup_on_knee(clip, 2.4, touch=True)
    drinks(clip, 3.5, 4.7, 45)
    # The cup goes round in a small circle, the eyes follow it.
    cup_on_knee(clip, 6.4, arc=(0, 0.05, 0.03))
    for k, t in enumerate((7.2, 7.5, 7.8, 8.15, 8.5, 8.9, 9.3)):
        cup_on_knee(clip, t, (0.018 * np.cos(1.57 * k), 0.018 * np.sin(1.57 * k), 0.01))
    cup_on_knee(clip, 9.8, touch=True)
    cup_on_knee(clip, 13.0, touch=True)
    drinks(clip, 14.2, 14.9, 42)
    cup_on_knee(clip, 16.8, arc=(0, 0.05, 0.03), touch=True)
    elbows_on_knees_left(clip, 2.1)
    hand_on_thigh(clip, "L", 3.3, down=-0.2, touch=True)
    hand_on_thigh(clip, "L", 5.3, down=-0.2, touch=True)
    elbows_on_knees_left(clip, 7.2)
    elbows_on_knees_left(clip, 12.9)
    hand_on_thigh(clip, "L", 13.9, down=-0.2, touch=True)
    hand_on_thigh(clip, "L", 15.3, down=-0.2, touch=True)
    elbows_on_knees_left(clip, 17.1)
    clip.alive(sway=0, look=1.2, breath=1.5)
    yield clip


def elbows_on_knees_left(clip, t):
    """The left forearm as `elbows_on_knees` has it."""
    right = list(clip.hand_keys["R"])
    elbows_on_knees(clip, t, touch=True)
    clip.hand_keys["R"] = right


# ---- pockets and short signs ----------------------------------------------

POCKET = 0.86


def pick_pocket():
    """The other person stands 0.95 m ahead with the back to the thief. The
    pocket is `POCKET` metres ahead."""
    clip = standing("pick_pocket", 2.5, 91, loop=False)
    clip.key("hips", (0, (0, 0, 0.925)), (0.5, (-0.01, 0, 0.92)), (0.98, (-0.035, 0.17, 0.862)), (1.18, (-0.035, 0.17, 0.862)),
             (1.6, (0, 0.03, 0.905)), (2.4, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.5, (0, 2, 0)), (0.98, (12, 9, 0)), (1.18, (12, 9, 0)), (1.65, (-4, 2, 0)),
             (2.4, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.5, (-4, 5, 0)), (0.98, (15, 22, 3)), (1.18, (15, 22, 3)), (1.65, (-4, 10, 0)),
             (2.0, (0, 7, 0)), (2.4, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.2, (36, 4, 0)), (0.32, (38, 4, 0)), (0.55, (-32, 4, 0)), (0.66, (-32, 5, 0)),
             (0.98, (-4, 27, 0)), (1.2, (-4, 27, 0)), (1.55, (6, 12, 0)), (1.85, (34, -5, 0)), (2.1, (32, -4, 0)),
             (2.45, (0, 0, 0)))
    clip.add("shrugR", (0, (0, 0)), (0.6, (3, 0)), (1.0, (2, 12)), (1.2, (2, 12)), (1.6, (6, 4)), (2.0, (4, 3)), (2.4, (0, 0)))
    clip.add("shrugL", (0, (0, 0)), (0.6, (3, 0)), (1.6, (6, 4)), (2.0, (4, 3)), (2.4, (0, 0)))
    hand(clip, "R", 0.5, "hang", (0, 0.03, 0.01))
    for t, y in ((1.0, POCKET - 0.15), (1.18, POCKET - 0.155)):
        clip.hand("R", t, "world", (0.13, y, 0.985), (0.05, 1, -0.12), (-1, 0.05, -0.1), (0.6, -0.8, -0.5),
                  arc=(0.03, 0, -0.04) if t == 1.0 else (0, 0, 0))
    hand(clip, "R", 1.55, "belly", (0.0, 0.03, 0.0), until=2.02)
    hand(clip, "L", 0.7, "hang", (0.0, 0.02, 0.01))
    hand(clip, "L", 1.3, "low", (0.02, -0.02, -0.02))
    hand(clip, "L", 1.72, "belly", (0.02, 0.07, 0.01), until=2.08)
    clip.foot("L", 0.45, -0.1, ANKLE_Y, yaw=9).foot("L", 0.82, -0.1, 0.24, yaw=7, arc=0.035)
    clip.foot("L", 1.25, -0.1, 0.24, yaw=7).foot("L", 1.68, -0.1, ANKLE_Y, yaw=9, arc=0.03)
    # The index finger goes in alone and hooks the thing.
    clip.key("indexR", (0, 0), (0.6, 0), (0.85, 1), (1.04, 1), (1.18, 0))
    clip.key("curlR", (0, 0.35), (0.85, 0.65), (1.18, 0.65), (2.1, 0.7), (2.5, 0.5)).key("curlL", (0, 0.35), (1.7, 0.4))
    clip.alive(sway=0.002, look=0.8, breath=0.8)
    yield clip


def pat_pockets():
    clip = standing("pat_pockets", 3.0, 92, loop=False)
    clip.key("hips", (0, (0, 0, 0.925)), (0.5, (0, -0.012, 0.918)), (1.5, (0, -0.02, 0.915)), (2.0, (0, 0, 0.923)),
             (3.0, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.6, (4, 2, 0)), (1.0, (-4, 2, 0)), (1.5, (0, 3, 0)), (2.1, (10, 0, 0)),
             (2.6, (-6, 0, 0)), (3.0, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.25, (0, -3, 0)), (0.6, (6, 9, -3)), (0.98, (-7, 10, 4)), (1.5, (0, 14, 0)),
             (1.8, (3, 0, 0)), (2.1, (13, 1, 0)), (2.55, (-10, 1, 0)), (3.0, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.22, (0, -7, 0)), (0.55, (10, 25, -4)), (0.95, (-12, 30, 5)), (1.2, (4, 24, 0)),
             (1.5, (0, 34, 0)), (1.72, (4, 0, 0)), (1.94, (54, -2, 0)), (2.12, (50, -1, 0)), (2.4, (-50, -2, 0)),
             (2.54, (-46, -1, 0)), (2.92, (0, 0, 0)))
    clip.add("shrugL", (0, (0, 0)), (0.3, (6, 0)), (0.7, (1, 0)), (1.75, (7, -2)), (2.6, (3, 0)), (3.0, (0, 0)))
    clip.add("shrugR", (0, (0, 0)), (0.3, (6, 0)), (0.9, (1, 0)), (1.75, (7, -2)), (2.6, (3, 0)), (3.0, (0, 0)))

    def pat(side, t, name, off, move=(0, 0, 0)):
        """The hand comes from `off` metres away, touches, and goes `off`
        again."""
        hand(clip, side, t - 0.13, name, np.add(move, off))
        hand(clip, side, t, name, move, touch=True)
        hand(clip, side, t + 0.07, name, move, touch=True)
        hand(clip, side, t + 0.2, name, np.add(move, np.multiply(off, 0.8)))

    out, away = (0.07, 0.03, 0.02), (0.02, 0.07, 0)
    pat("R", 0.45, "heart", away, (0, -0.02, 0))
    pat("R", 0.95, "pocket", out)
    pat("R", 1.5, "pocket", out, (-0.03, -0.09, 0.0))
    pat("L", 0.62, "pocket", out)
    pat("L", 1.15, "heart", away, (0, -0.035, 0.02))
    pat("L", 1.55, "pocket", out, (-0.03, -0.09, 0.0))
    clip.sound(0.45, "pat").sound(0.95, "pat").sound(1.5, "pat")
    for s, late in (("L", 0.0), ("R", 0.05)):
        hand(clip, s, 2.0 + late, "palm_up", (0.0, -0.1, -0.09), until=2.45 + late)
    clip.key("curlR", (0, 0.35), (0.4, 0.12), (1.6, 0.15), (2.1, 0.3), (3, 0.35))
    clip.key("curlL", (0, 0.35), (0.6, 0.15), (1.6, 0.12), (2.1, 0.28), (3, 0.35))
    clip.alive(sway=0.002, look=0.8, breath=0.8)
    yield clip


def signs():
    clip = standing("wave_off", 1.5, 93, loop=False)
    weight(clip, (0, 0), (0.5, 0.5), (1.1, -0.4), (1.5, 0))
    clip.key("hips_r", (0, (0, 0, 0)), (0.35, (-3, 0, 0)), (0.9, (7, 0, 0)), (1.5, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.32, (-7, -1, 0)), (0.62, (7, 5, 0)), (0.95, (10, 3, 0)), (1.5, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.3, (0, -5, 0)), (0.55, (4, 2, -4)), (0.9, (44, 5, -5)), (1.02, (40, 5, -3)),
             (1.42, (0, 0, 0)))
    clip.add("shrugR", (0, (0, 0)), (0.34, (7, 0)), (0.62, (2, 6)), (1.2, (0, 0)))
    clip.hand("R", 0.36, "chest", (0.2, 0.22, 0.15), (-0.25, 0.1, 0.9), (-0.15, -1, 0.1), (0.8, -0.1, -0.9), arc=(0.05, 0.07, 0))
    clip.hand("R", 0.6, "chest", (0.25, 0.42, 0.07), (0.15, 1, -0.3), (-0.1, -0.35, -1), (0.8, -0.3, -0.7), arc=(0, 0.02, 0.05))
    clip.hand("R", 0.76, "chest", (0.28, 0.4, -0.06), (0.15, 0.7, -0.8), (-0.1, -0.8, -0.6), (0.7, -0.5, -0.7))
    clip.key("curlR", (0, 0.35), (0.35, 0.45), (0.6, 0.12), (1, 0.35))
    clip.alive(sway=0.001, look=0.6, breath=0.4)
    yield clip

    clip = standing("shove", 1.2, 94, loop=False)
    clip.key("hips", (0, (0, 0, 0.925)), (0.18, (0, -0.045, 0.905)), (0.42, (-0.01, 0.225, 0.88)),
             (0.54, (-0.01, 0.245, 0.88)), (0.85, (0, 0.08, 0.91)), (1.2, (0, 0, 0.925)))
    clip.key("hips_r", (0, (0, 0, 0)), (0.18, (-5, -2, 0)), (0.42, (4, 9, 0)), (0.54, (4, 9, 0)), (0.9, (0, 1, 0)),
             (1.2, (0, 0, 0)))
    clip.key("chest_r", (0, (0, 2, 0)), (0.18, (-6, -3, 0)), (0.42, (4, 16, 0)), (0.54, (4, 17, 0)), (0.9, (0, 4, 0)),
             (1.2, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.18, (0, 6, 0)), (0.45, (0, 4, 0)), (0.6, (0, 0, 0)), (1.2, (0, 0, 0)))
    for s, late, up in (("L", 0.025, 0.0), ("R", 0.0, 0.03)):
        x = rig.sign(s)
        clip.add("shrug" + s, (0, (0, 0)), (0.18, (5, -8)), (0.42, (3, 12)), (0.56, (3, 10)), (1.0, (0, 0)))
        clip.hand(s, 0.19, "chest", (0.17 * x, 0.2, 0.0 + up), (-0.05 * x, 0.35, 1), (-0.1 * x, 1, -0.3), (0.7 * x, -0.6, -0.9),
                  arc=(0.02 * x, 0.06, 0))
        clip.hand(s, 0.42 + late, "world", (0.12 * x, 0.74, 1.27 + up), (-0.05 * x, 0.25, 1), (-0.1 * x, 1, -0.2),
                  (0.7 * x, -0.4, -0.8))
        clip.hand(s, 0.52 + late, "world", (0.12 * x, 0.76, 1.265 + up), (-0.05 * x, 0.25, 1), (-0.1 * x, 1, -0.2),
                  (0.7 * x, -0.4, -0.8))
        clip.hand(s, 0.76 + late, "chest", (0.26 * x, 0.28, -0.06 + up), (0.1 * x, 0.8, 0.3), (-0.4 * x, 0.3, -0.9),
                  (0.7 * x, -0.6, -0.8))
    clip.foot("L", 0.12, -0.1, ANKLE_Y, yaw=9).foot("L", 0.38, -0.1, 0.29, yaw=5, arc=0.05)
    clip.foot("L", 0.68, -0.1, 0.29, yaw=5).foot("L", 1.07, -0.1, ANKLE_Y, yaw=9, arc=0.04)
    clip.foot("R", 0.2, 0.1, -0.056, yaw=-9).foot("R", 0.42, 0.1, -0.056, yaw=-9, heel=30).foot("R", 0.6, 0.1, -0.056, yaw=-9,
                                                                                                heel=30)
    clip.foot("R", 0.85, 0.1, -0.056, yaw=-9)
    clip.sound(0.42, "shove")
    clip.key("curlL", (0, 0.35), (0.2, 0.15), (0.55, 0.05), (0.9, 0.35))
    clip.key("curlR", (0, 0.35), (0.2, 0.15), (0.55, 0.05), (0.9, 0.35))
    clip.alive(sway=0.001, look=0.5, breath=0.4)
    yield clip

    clip = standing("beckon", 1.6, 95, loop=False)
    weight(clip, (0, 0), (0.6, -0.5), (1.2, -0.3), (1.6, 0))
    clip.key("chest_r", (0, (0, 2, 0)), (0.38, (7, 4, 0)), (0.66, (1, 0, 0)), (0.86, (4, 2, 0)), (1.02, (1, 1, 0)),
             (1.6, (0, 2, 0)))
    clip.key("head_r", (0, (0, 0, 0)), (0.36, (0, 4, 0)), (0.62, (0, -9, 5)), (0.86, (0, -2, 4)), (1.02, (0, -6, 4)),
             (1.6, (0, 0, 0)))
    clip.add("shrugR", (0, (0, 0)), (0.4, (3, 5)), (1.0, (3, 2)), (1.5, (0, 0)))
    far = ((0.2, 0.4, -0.02), (-0.05, 0.95, 0.3), (-0.3, -0.3, 0.9))
    near = ((0.19, 0.24, 0.1), (-0.15, 0.1, 1), (-0.15, -1, 0.1))
    for t, (at, fingers, palm), more in ((0.4, far, 0), (0.64, near, 0), (0.85, far, -0.06), (1.03, near, -0.03)):
        clip.hand("R", t, "chest", tuple(np.add(at, (0, more, 0))), fingers, palm, (0.6, -0.4, -1),
                  arc=(0.03, 0.03, 0) if t == 0.4 else (0, 0, 0))
    clip.key("curlR", (0, 0.35), (0.4, 0.08), (0.62, 0.6), (0.84, 0.15), (1.02, 0.6), (1.5, 0.35))
    clip.alive(sway=0.001, look=0.6, breath=0.4)
    yield clip


CLIPS = (talk_a, talk_b, talk_c, listen, laugh, argue_a, argue_b, give_and_take, cards_a, cards_b, cards_wait_a, cards_wait_b, drink, drink_sit, pick_pocket,
         pat_pockets, signs)
