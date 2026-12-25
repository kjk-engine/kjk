"""Somebody on the move: turning on the spot, getting away, walking hurt, and
the breath and the news of somebody who ran. Sheet: sheets/moving.md."""
import numpy as np

import motion
from clips_reactions import (RUN, STAND, Clip, at_ease, loose, on_ribs, once, palm_out, settled, step, step_home, stand_feet, tracks, tremble)
from poses import ANKLE_Y, hang
from rig import SIDES, sign

BLEND = 0.18
BLENDS = {"turn_l": 0.28, "turn_r": 0.28}
# One cycle (two steps) of the game's walk.
WALK = 1.2


# ---- on the spot -------------------------------------------------------------

# How fast the body turns (degrees a second), how long both feet take for a
# step each, and the part of it that a foot stands.
TURNS, STEPS, STANDS = 110.0, 0.7333, 0.62


def turning(side, seed, name="turn", lean=5, arms=None):
    """Steps round to `side`: the body turns all the time, a foot stands while
    it turns over it, and is then set down farther round. `arms` puts the arms
    of somebody who carries something, and they hang without it."""
    way = -sign(side)
    count = 3
    clip = motion.Clip(f"{name}_{side.lower()}", STEPS * count, loop=True, seed=seed)
    clip.turns = way * TURNS
    # Who carries something turns with it, and does not twist as much.
    twist = 0.5 if arms else 1.0
    tracks(clip, chest_r=[(0, (way * 11 * twist, lean, way * -2 * twist))],
           head_r=[(0, (way * 31, 9, way * -3)), (1.1, (way * 37, 6, way * -3))],
           hips_r=[(0, (way * 4, 2, 0))], hips=[(0, (0, -0.005, 0.915))], curlL=[(0, 0.4)], curlR=[(0, 0.4)])
    # The weight goes over the foot that stands, and the body drops as it
    # lands. The hips turn while a foot is in the air, and wait while both
    # stand.
    u = 2 * np.pi * clip.t[:, None] / STEPS
    clip.added["hips"] = [np.sin(u) * [0.034, 0, 0] + np.cos(2 * u) * [0, 0, 0.012]]
    clip.added["hips_r"] = [np.sin(u) * [0, 0, -3.0] + np.cos(u) * [3.0, 0, 0] + np.sin(2 * u) * [way * 5.0, 0, 0]]
    clip.added["chest_r"] = [np.sin(u) * [0, 0, 3.4] + np.cos(u) * [-3.5, 0, 0] + np.sin(2 * u) * [way * -2.5, 1.2, 0]]
    for s in SIDES:
        late = 0.25 if s == "R" else 0.75
        x, y = 0.1 * sign(s), ANKLE_Y - (0.02 if s == "R" else 0)
        for k in range(-1, count + 2):
            middle = (k + late) * STEPS
            turned = np.radians(clip.turns * middle)
            at = (x * np.cos(turned) - y * np.sin(turned), x * np.sin(turned) + y * np.cos(turned))
            yaw = np.degrees(turned) - 9 * sign(s)
            clip.foot(s, middle - STANDS * STEPS / 2, *at, yaw=yaw, arc=0.075)
            clip.foot(s, middle + STANDS * STEPS / 2 - 0.08, *at, yaw=yaw)
            clip.foot(s, middle + STANDS * STEPS / 2, *at, yaw=yaw, heel=24)
        for k in range(0 if arms else count):
            hang(clip, s, (k + late) * STEPS, forward=0.0, out=0.075)
            hang(clip, s, (k + (late + 0.5) % 1) * STEPS, forward=0.09, out=0.09)
        clip.sound((late - STANDS / 2) % 1 * STEPS, "step")
    if arms:
        arms(clip)
    return clip


def turnings(seed, *load):
    """The turn to each side, with what `turning` is told of a load."""
    yield turning("L", seed, *load)
    yield turning("R", seed + 1, *load)


def turns():
    yield from turnings(101)


# ---- away --------------------------------------------------------------------

def strides(loop, count, twist, drop):
    """The chest turns against the legs, `twist` degrees to each side, and
    the body drops at each step."""
    beat = 2 * np.pi * count * loop.t[:, None] / loop.length
    loop.added["chest_r"] = [np.sin(beat) * [twist, 0, 1.4] + np.cos(2 * beat) * [0, drop, 0]]
    loop.added["head_r"] = [np.sin(beat - 0.5) * [1.4, 0, 1.2] + np.cos(2 * beat - 0.6) * [0, drop * 0.8, 0]]


def swings(loop, count, ahead, behind, but=()):
    """Both arms swing with the bent elbows of somebody in a hurry: the
    wrists go from `behind` to `ahead` (out, ahead, up from the chest). `but`
    has the cycles in which a side does something else."""
    cycle = loop.length / count
    for s in SIDES:
        x, late = sign(s), 0.0 if s == "R" else 0.5
        for k in range(count):
            if (s, k) in but:
                continue
            near = 0.012 * ((k * 5 + (s == "L") * 2) % 4 - 1.5)
            t = k * cycle
            out, fore, up = ahead
            loop.hand(s, (t + (0.25 + late) * cycle) % loop.length, "chest", ((out + near) * x, fore + near, up - near), (-0.25 * x, 0.8, 0.6),
                      (-0.9 * x, 0.2, 0.2), (0.8 * x, -0.6, -0.8))
            out, fore, up = behind
            loop.hand(s, (t + (0.75 + late) * cycle) % loop.length, "chest", ((out + near) * x, fore - near, up + near), (0.05 * x, 0.85, -0.45),
                      (-1 * x, 0, -0.1), (0.7 * x, -1, 0.1))


def flee_look():
    """Over the game's run: both arms pump, and the head goes back over the
    left shoulder twice."""
    count = 8
    loop = Clip("flee_look", RUN * count, loop=True, upper=True, seed=103)
    tracks(loop,
           chest_r=[(0, (0, 21, 0)), (1.0, (0, 20, 0)), (1.45, (13, 14, 3)), (2.0, (15, 13, 3)), (2.4, (0, 24, 0)), (3.9, (-2, 20, 0)),
                    (4.3, (11, 15, 2)), (4.6, (11, 16, 2)), (5.0, (0, 23, 0))],
           head_r=[(0, (0, 2, 0)), (0.95, (3, 4, 0)), (1.35, (62, 4, 5)), (1.6, (84, 3, 7)), (2.0, (80, 5, 6)), (2.35, (6, 10, 0)),
                   (3.0, (-14, 4, 0)), (3.7, (4, 3, 0)), (4.2, (70, 5, 6)), (4.55, (72, 4, 6)), (4.9, (0, 8, 0))],
           shrugL=[(0, (12, 5)), (1.6, (16, 0)), (2.5, (12, 6))], shrugR=[(0, (13, 5)), (1.6, (15, 9)), (2.5, (12, 5))],
           curlL=[(0, 0.6), (1.6, 0.4), (2.6, 0.65)], curlR=[(0, 0.65), (3, 0.5)], jaw=[(0, 0.35), (1.7, 0.5), (3, 0.3)])
    strides(loop, count, 9, 2.0)
    swings(loop, count, (0.14, 0.31, 0.04), (0.3, -0.03, -0.2))
    stand_feet(loop, 0)
    loop.noise("head_r", (1.4, 1.0, 0.7), 1.2).noise("chest_r", (1.0, 0.9, 0.7), 1.0)
    yield loop


def walk_look():
    """Over the game's walk: stiff and quick, the shoulders up, with looks
    back over the right shoulder at uneven times."""
    count = 9
    loop = Clip("walk_look", WALK * count, loop=True, upper=True, seed=104)
    tracks(loop,
           chest_r=[(0, (0, 9, 0)), (1.3, (0, 10, 0)), (1.9, (-10, 6, -2)), (2.7, (-12, 6, -2)), (3.3, (0, 11, 0)), (5.7, (2, 10, 0)),
                    (6.1, (-8, 7, -2)), (6.4, (-8, 7, -2)), (6.9, (0, 12, 0)), (9.0, (0, 9, 0))],
           head_r=[(0, (0, 5, 0)), (1.2, (4, 7, 0)), (1.75, (-58, 5, -4)), (2.1, (-80, 4, -6)), (2.75, (-78, 6, -6)), (3.2, (0, 9, 0)),
                   (4.3, (14, 5, 0)), (5.0, (-6, 10, 0)), (5.6, (0, 7, 0)), (6.0, (-66, 5, -5)), (6.35, (-68, 6, -5)), (6.75, (4, 10, 0)),
                   (8.2, (-16, 6, 0)), (9.4, (2, 8, 0))],
           shrugL=[(0, (12, 9)), (2.4, (15, 12)), (4.5, (11, 8)), (6.2, (15, 11))], shrugR=[(0, (13, 9)), (2.4, (14, 3)), (4.5, (11, 8))],
           curlL=[(0, 0.7), (4, 0.6)], curlR=[(0, 0.7), (5, 0.55)], jaw=[(0, 0.1)])
    strides(loop, count, 5, 1.0)
    # From the seventh to the eighth step the left hand wipes the mouth.
    swings(loop, count, (0.13, 0.27, -0.13), (0.23, 0.05, -0.3), but=(("L", 6), ("L", 7)))
    t = 6 * WALK
    loop.hand("L", t + 0.55, "head", (-0.05, 0.16, -0.1), (0.9, 0.0, 0.35), (0.2, -1, 0.1), (-0.5, 0.1, -1), arc=(-0.03, 0.05, 0))
    loop.hand("L", t + 0.95, "head", (-0.12, 0.13, -0.115), (0.85, 0.1, 0.35), (0.25, -1, 0.1), (-0.5, 0.1, -1))
    stand_feet(loop, 0)
    loop.breathe(1.3, 2.1)
    loop.noise("head_r", (1.3, 0.9, 0.7), 1.0).noise("chest_r", (0.8, 0.7, 0.6), 0.8)
    yield loop


def walk_hurt():
    """Over the game's walk, after a blow: bent over the left hand on the
    ribs, the head low. The other arm hangs and hardly swings, and one step in
    two hurts."""
    count = 9
    loop = Clip("walk_hurt", WALK * count, loop=True, upper=True, seed=107)
    tracks(loop,
           chest_r=[(0, (6, 45, 8)), (2.6, (8, 47, 9)), (4.4, (5, 43, 7)), (5.2, (9, 55, 12)), (5.9, (8, 52, 11)), (7.4, (5, 43, 7)),
                    (9.2, (7, 46, 9))],
           head_r=[(0, (-3, 2, 3)), (1.9, (2, 4, 4)), (2.5, (-12, -24, 1)), (3.1, (-14, -24, 1)), (3.7, (0, 3, 3)), (5.2, (3, 12, 6)),
                   (6.0, (0, 6, 4)), (7.3, (9, -21, 1)), (7.9, (10, -20, 1)), (8.5, (-2, 3, 3))],
           shrugL=[(0, (9, 9)), (5.2, (14, 12)), (6.4, (9, 9))], shrugR=[(0, (4, 5)), (5.2, (9, 7)), (6.4, (4, 5))],
           curlL=[(0, 0.25), (5.2, 0.4), (6.4, 0.25)], curlR=[(0, 0.45), (5.2, 0.7), (6.6, 0.4)],
           jaw=[(0, 0.15), (5.1, 0.12), (5.35, 0.5), (6.2, 0.2)])
    strides(loop, count, 2.5, 1.2)
    for k in range(count):
        # The right foot lands, and the body gives way over the hurt side.
        loop.add("chest_r", *[(k * WALK + at, (0, bow, roll)) for at, bow, roll in ((0.0, 0, 0), (0.16, 7, 5), (0.5, 0, 0))])
        near = 0.01 * ((k * 5) % 4 - 1.5)
        hang(loop, "R", (k + 0.25) * WALK, forward=0.15 + near, out=0.09)
        hang(loop, "R", (k + 0.75) * WALK, forward=0.06 - near, out=0.1)
    # The hand feels along the ribs, and presses while the pain is worst.
    for t, up in ((0.0, 0.0), (3.4, 0.01), (5.1, -0.02), (6.1, -0.02), (8.0, 0.015)):
        on_ribs(loop, t, up)
    stand_feet(loop, 0)
    loop.breathe(1.5, 1.9)
    loop.noise("head_r", (1.2, 0.9, 0.7), 1.0).noise("chest_r", (0.7, 0.6, 0.5), 0.8)
    yield loop


# ---- where it ran to -----------------------------------------------------------

def pants(clip, *breaths):
    """Hard breaths, each (time, how deep): the shoulders and the chest go up
    fast and sink again."""
    for n, (t, deep) in enumerate(breaths):
        keys = [(t, 0), (t + 0.2, 1), (t + 0.46, -0.15), (t + 0.6, 0)]
        for track, size in (("chest_r", (0, -5, 0)), ("head_r", (0, -4, 0)), ("shrugL", (7, -2)), ("shrugR", (7, -2)), ("hips", (0, 0, 0.004)),
                            ("jaw", (0.45,))):
            clip.add(track, *[(max(0, at), tuple(deep * v * np.array(size))) for at, v in keys])
    return clip


def on_thigh(clip, side, t, **how):
    """A hand that props the bent body up on the thigh, the elbow out."""
    x = sign(side)
    clip.hand(side, t, "thigh" + side, (0.02 * x, 0.085, -0.25), (-0.3 * x, 0.15, -1), (-0.1 * x, -1, 0), (1.0 * x, -0.1, 0.1), touch=True,
              **how)


def out_of_breath():
    bent = {"hips": (0, -0.17, 0.85), "hips_r": (0, 36, 0), "chest_r": (0, 24, 0), "head_r": (0, 40, 0)}
    clip = once(
        "out_of_breath", 2.6, 105,
        hips=[(0.3, (0, -0.09, 0.885)), (0.55, bent["hips"]), (1.7, bent["hips"]), (2.2, (0, -0.02, 0.918))],
        hips_r=[(0.3, (0, 20, 0)), (0.55, bent["hips_r"]), (1.7, (0, 34, 0)), (2.2, (0, 2, 0))],
        chest_r=[(0.25, (0, 14, 0)), (0.55, bent["chest_r"]), (1.7, (0, 21, 0)), (2.25, (0, 6, 0))],
        head_r=[(0.25, (0, 12, 0)), (0.6, bent["head_r"]), (1.05, (0, 36, 0)), (1.4, (0, 6, 0)), (1.75, (0, 2, 0)), (2.2, (0, 2, 0))],
        shrugL=[(0.5, (9, 4)), (1.8, (8, 4))], shrugR=[(0.5, (9, 4)), (1.8, (8, 4))], curlL=[(0.4, 0.15), (1.7, 0.2)], curlR=[(0.4, 0.15), (1.7, 0.2)],
        kneeL=[(0.6, 9), (1.7, 9)], kneeR=[(0.6, 9), (1.7, 9)])
    for s, late in (("L", 0.05), ("R", 0.0)):
        on_thigh(clip, s, 0.45 + late, arc=(0.03 * sign(s), 0.05, 0))
        on_thigh(clip, s, 1.62 + 2 * late)
    pants(clip, (0.5, 0.9), (1.1, 1.0), (1.72, 0.8))
    yield settled(clip, look=0.4, breath=0, L=2.35, R=2.25)


def tell_back():
    """It tells what it saw: a thumb and then the whole arm back over the
    right shoulder, both hands, and a hand to the chest."""
    clip = once(
        "tell_back", 4.4, 106,
        hips=[(0.3, (0.01, 0.02, 0.92)), (0.8, (0.025, 0.0, 0.916)), (1.9, (0.03, -0.005, 0.915)), (2.5, (-0.02, 0.03, 0.916)),
              (3.5, (-0.02, 0.03, 0.917)), (4.0, (0, 0.01, 0.922))],
        hips_r=[(0.7, (-9, 0, 0)), (1.8, (-12, 0, 0)), (2.4, (2, 2, 0)), (3.6, (2, 2, 0))],
        chest_r=[(0.25, (0, 8, 0)), (0.65, (-22, 1, 0)), (1.1, (-26, 3, 0)), (1.5, (-32, 0, 0)), (1.95, (-28, 2, 0)), (2.35, (4, 10, 0)),
                 (2.7, (0, 5, 0)), (3.0, (3, 11, 0)), (3.5, (0, 7, 0)), (4.0, (0, 4, 0))],
        head_r=[(0.25, (0, -3, 0)), (0.6, (-34, 0, -3)), (0.85, (-62, 0, -4)), (1.15, (-30, 1, 0)), (1.45, (-72, 0, -5)), (1.9, (-70, 2, -5)),
                (2.25, (0, 4, 0)), (2.55, (2, -4, 4)), (2.85, (-6, 4, -2)), (3.1, (5, -2, 3)), (3.6, (0, 5, 0)), (4.0, (0, 0, 0))],
        shrugR=[(0.6, (9, -8)), (1.5, (12, -10)), (2.4, (7, 6)), (3.0, (9, 6)), (3.8, (1, 0))],
        shrugL=[(0.8, (3, 5)), (2.4, (8, 6)), (3.0, (9, 6)), (3.7, (1, 0))],
        curlR=[(0.4, 0.5), (0.8, 0.45), (1.2, 0.4), (1.45, 0.05), (2.0, 0.1), (2.4, 0.12), (3.2, 0.1), (3.9, 0.35)],
        curlL=[(2.1, 0.2), (2.5, 0.1), (3.2, 0.12), (3.8, 0.35)])
    # The first time only the forearm, the second time the straight arm.
    over = {"fingers": (0.5, -1, 0.25), "palm": (0.2, 0.25, 1), "elbow": (0.9, -0.3, -0.6)}
    loose(clip, "R", 0.35, 0.16, 0.24, 0.24, fingers=(0.1, 0.7, 0.6), palm=(-1, 0.1, 0.1))
    loose(clip, "R", 0.78, 0.33, -0.08, 0.02, **over)
    loose(clip, "R", 1.12, 0.29, 0.07, 0.16, fingers=(0.5, 0.2, 0.7), palm=(-0.5, 0.2, 0.7), elbow=(0.8, -0.4, -0.8))
    loose(clip, "R", 1.45, 0.41, -0.3, 0.0, **over)
    loose(clip, "R", 1.68, 0.38, -0.27, 0.05, **over)
    loose(clip, "R", 1.88, 0.41, -0.3, 0.01, **over)
    # Both hands show how it was.
    for s, late in (("R", 0.0), ("L", -0.06)):
        for t, out, reach, down in ((2.4, 0.13, 0.33, 0.2), (2.68, 0.2, 0.3, 0.27), (2.98, 0.12, 0.36, 0.16), (3.3, 0.19, 0.3, 0.27)):
            loose(clip, s, t + late, out, reach, down, fingers=(0.05, 1, 0.35), palm=(-0.75, 0, 0.6), elbow=(0.6, -0.6, -1))
    loose(clip, "L", 1.0, 0.1, 0.12, 0.47)
    # A hand to the chest: it is still out of breath.
    clip.hand("R", 3.62, "chest", (0.08, 0.175, -0.04), (-1, 0.05, 0.35), (0.05, -1, 0), (0.8, -0.1, -0.8))
    step(clip, "R", 0.4, 0.66, 0.14, -0.13, yaw=-34, arc=0.035)
    step_home(clip, "R", 2.02, 2.34, arc=0.035)
    pants(clip, (0.05, 0.6), (1.18, 0.5), (2.1, 0.5), (3.45, 0.8))
    clip.talk((0.3, 1.1), (1.3, 2.05), (2.25, 3.4), loud=1.0)
    yield settled(clip, look=0.8, breath=0, L=3.75, R=4.15)


CLIPS = (turns, flee_look, walk_look, walk_hurt, out_of_breath, tell_back)
