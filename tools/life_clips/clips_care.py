"""What people do about a crime: somebody kneels beside one who was struck
down, and the law hears people out and asks them. Sheets: sheets/care.md."""
import numpy as np

from clips_idle import at, on_hip, quiet, shift, stands
from clips_reactions import loose, once, settled, step, step_home
from clips_together import nods, shakes
from clips_working import KNEE, ON_KNEE, ON_THIGH, kneels_down, knelt, rises
from motion import Clip
from poses import hang

# ---- beside one who lies there -----------------------------------------------

# The one who lies there: the middle of the chest and its height, with the
# head to the left.
CHEST = (0.0, 0.66, 0.2)
CARES = {"hips": (0.02, 0.1, 0.45), "hips_r": (6, 30, 0), "chest_r": (10, 35, 2), "head_r": (26, 58, 4)}


def one_lies_there(clip):
    x, y, z = CHEST
    for at_, size in (((x + 0.05, y, z / 2), (0.62, 0.36, z)), ((x - 0.42, y, 0.13), (0.2, 0.18, 0.22)), ((x + 0.75, y, 0.09), (0.8, 0.3, 0.17))):
        clip.props.append((at_, size, (0.42, 0.36, 0.32, 1)))
    clip.middle, clip.far = (0, 0.25, 0.6), 3.4
    return clip


def on_shoulder(clip, t, up=0.0, x=-0.13, **how):
    """The right hand on the near shoulder of the one who lies there."""
    clip.hand("R", t, "world", (x + 0.16, CHEST[1] - 0.2, CHEST[2] + 0.08 + up), (-0.6, 0.75, -0.25), (-0.1, -0.2, -1), (0.8, -0.45, -0.5),
              touch=not up, **how)


def aid():
    start = one_lies_there(Clip("aid_start", 2.6, seed=131))
    kneels_down(start)
    at(start, 2.2, CARES)
    at(start, 2.6, CARES)
    start.hand("L", 1.2, *ON_KNEE, touch=True)
    start.hand("L", 2.6, *ON_KNEE, touch=True)
    start.hand("R", 1.0, "free", (0.12, 0.2, -0.46), (0, 0.5, -1), (-1, 0, 0), (0.7, -1, 0))
    start.hand("R", 1.5, "free", (0.06, 0.3, -0.4), (-0.2, 0.8, -0.6), (-0.6, 0, -0.8), (0.7, -1, 0))
    on_shoulder(start, 2.15, arc=(0.02, -0.03, 0.05))
    on_shoulder(start, 2.6)
    start.key("curlR", (0, 0.35), (1.6, 0.2), (2.2, 0.25)).key("curlL", (0, 0.35), (1.1, 0.25))
    start.sound(1.45, "knee")
    yield quiet(start, sway=0, look=0.7)

    loop = one_lies_there(Clip("aid_loop", 14, loop=True, seed=132))
    at(loop, 0, CARES, 3.6)
    # It speaks to them, looks round for help, and bends to them again.
    at(loop, 4.7, {"hips": (0.02, 0.05, 0.45), "hips_r": (-4, 15, 0), "chest_r": (-14, 18, 0), "head_r": (-42, 6, -2)}, 5.9)
    at(loop, 6.8, {"hips_r": (4, 14, 0), "chest_r": (8, 19, 0), "head_r": (38, 4, 2)}, 7.4)
    at(loop, 8.4, {"hips": (0.02, 0.1, 0.45), "hips_r": (6, 33, 0), "chest_r": (11, 39, 3), "head_r": (28, 62, 6)}, 11.6)
    at(loop, 13.0, CARES)
    nods(loop, (2.3, 6), (9.9, 7), (10.3, 5))
    shakes(loop, 12.0, 0.3, (0.6, 0.5, 0.4))
    loop.key("kneeL", (0, 12)).key("kneeR", (0, 4))
    loop.kneel("R", *KNEE, (0, 1))
    knelt(loop, 0)
    # The hand shakes the shoulder a little, and later pats it.
    for t, slide in ((0, 0), (0.9, 0), (1.15, 0.025), (1.4, 0), (1.62, 0.022), (1.9, 0), (3.6, 0)):
        on_shoulder(loop, t, x=-0.13 + slide)
    loop.hand("R", 4.5, *ON_THIGH, arc=(0.03, -0.03, 0.05), touch=True)
    loop.hand("R", 7.2, *ON_THIGH, touch=True)
    on_shoulder(loop, 8.3, arc=(0.02, 0, 0.05))
    on_shoulder(loop, 9.2)
    for t in (9.55, 9.95):
        on_shoulder(loop, t, up=0.045)
        on_shoulder(loop, t + 0.2)
    on_shoulder(loop, 13.2)
    # The other hand says to lie still.
    loop.hand("L", 0, *ON_KNEE, touch=True)
    loop.hand("L", 8.6, *ON_KNEE, touch=True)
    for t, drop in ((9.3, 0.0), (9.75, 0.05), (10.15, 0.0), (10.6, 0.055), (11.2, 0.01)):
        loop.hand("L", t, "world", (-0.12, 0.5, 0.5 - drop), (0.15, 1, 0.05), (0, 0.1, -1), (-0.8, -0.4, -0.6),
                  arc=(-0.03, 0.02, 0.05) if t == 9.3 else (0, 0, 0))
    loop.hand("L", 12.3, *ON_KNEE, arc=(-0.03, 0, 0.05), touch=True)
    loop.key("curlR", (0, 0.25)).key("curlL", (0, 0.25), (9.3, 0.1), (11.2, 0.1), (12.3, 0.25))
    loop.talk((0.5, 2.6), (8.9, 11.0))
    yield quiet(loop, sway=0, look=1.2, breath=1.2)

    end = one_lies_there(Clip("aid_end", 2.2, seed=133))
    rises(end)
    at(end, 0, CARES)
    end.hand("L", 0, *ON_KNEE, touch=True)
    end.hand("L", 0.72, *ON_KNEE, touch=True)
    end.hand("L", 1.02, "free", (-0.09, 0.12, -0.47), (0, 0.4, -1), (1, 0, 0), (-0.7, -1, 0))
    on_shoulder(end, 0)
    end.hand("R", 0.45, "free", (0.08, 0.2, -0.42), (0, 0.6, -0.9), (-1, 0, 0), (0.7, -1, 0), arc=(0.03, -0.03, 0.04))
    for s in "LR":
        hang(end, s, 1.45, forward=0.08)
        hang(end, s, 2.2)
    end.key("curlR", (0, 0.25), (1.2, 0.35)).key("curlL", (0, 0.25), (1.2, 0.35))
    yield quiet(end, sway=0, look=0.7)


# ---- the law -------------------------------------------------------------------

GUARD_FEET = {"L": (-0.15, 0.02, 16), "R": (0.15, -0.07, -20)}


def hear_out():
    """Stands and listens. The left hand is on the hip, and the right arm
    hangs all the time, for it may have a weapon."""
    clip = Clip("hear_out", 14, loop=True, seed=134)
    stands(clip, 0)
    for s, (x, y, yaw) in GUARD_FEET.items():
        clip.foot_keys[s].clear()
        clip.foot(s, 0, x, y, yaw=yaw)
    clip.tracks["chest_r"] += [(1.4, (3, -2, 0)), (4.6, (4, 0, 0)), (5.8, (-3, 6, 0)), (7.6, (-3, 6, 0)), (9.0, (2, -1, 0)), (12.6, (2, 0, 0))]
    clip.tracks["hips_r"] += [(1.4, (4, -2, 0)), (12.4, (3, -2, 0))]
    clip.tracks["head_r"] += [(1.2, (0, -4, 0)), (3.0, (2, -2, 7)), (4.8, (1, 0, 8)), (5.6, (0, 9, 2)), (7.4, (0, 8, 1)), (8.4, (-34, 2, 0)),
                              (9.3, (-38, 3, 0)), (10.2, (0, -3, 0)), (12.4, (2, 0, -5))]
    shift(clip, (0, 0), (1.3, 0.8), (6.9, 0.85), (8.2, -0.6), (12.4, -0.65), (13.6, 0))
    nods(clip, (3.4, 7), (3.85, 5), (6.3, 9), (10.9, 6), (11.3, 6))
    hang(clip, "L", 0.35)
    on_hip(clip, "L", 1.05, arc=(-0.09, 0.02, 0))
    on_hip(clip, "L", 12.5)
    hang(clip, "L", 13.3, forward=0.08, arc=(-0.06, 0.02, 0))
    # A weapon in it points at the ground.
    clip.hand_keys["R"].clear()
    for t, forward, out in ((0, 0.05, 0.07), (5.4, 0.02, 0.09), (11.0, 0.07, 0.08)):
        hang(clip, "R", t, forward=forward, out=out, tips=-0.6)
    clip.key("curlL", (0, 0.35), (1.0, 0.3), (12.6, 0.3)).key("curlR", (0, 0.35))
    clip.key("shrugL", (0, (0, 0)), (1.1, (3, -3)), (12.5, (3, -3)), (13.4, (0, 0)))
    yield quiet(clip, sway=0.004, look=1.2)


def demand():
    """Asks somebody to their face where another one went. Only the left arm
    speaks: the right one may have a weapon."""
    clip = once(
        "demand", 3.4, 135,
        hips=[(0.3, (0.0, 0.05, 0.92)), (0.6, (0.0, 0.1, 0.915)), (1.9, (0.0, 0.09, 0.916)), (2.7, (0.0, 0.02, 0.922))],
        hips_r=[(0.3, (-4, 2, 0)), (0.7, (-6, 4, 0)), (1.6, (6, 1, 0)), (2.2, (6, 1, 0)), (2.9, (0, 0, 0))],
        chest_r=[(0.28, (-6, 0, 0)), (0.55, (-9, 11, 0)), (0.95, (-6, 6, 0)), (1.35, (10, 3, 0)), (2.1, (12, 5, 0)), (2.8, (0, 2, 0))],
        head_r=[(0.3, (0, -6, 0)), (0.6, (2, 8, 0)), (0.95, (0, 2, 0)), (1.3, (6, -5, 6)), (2.1, (4, -4, 8)), (2.6, (0, -3, 0))],
        shrugL=[(0.5, (6, 8)), (1.3, (10, -2)), (2.1, (9, -2)), (2.8, (0, 0))], shrugR=[(1.3, (6, 0)), (2.1, (5, 0)), (2.8, (0, 0))],
        curlL=[(0.4, 0.75), (1.0, 0.7), (1.3, 0.12), (2.2, 0.15), (2.9, 0.35)])
    clip.key("indexL", (0, 0), (0.35, 0), (0.5, 1), (1.0, 1), (1.25, 0))
    # Two jabs of the finger at the floor between them, then the open hand.
    down = {"fingers": (-0.05, 0.75, -0.7), "palm": (-0.5, -0.2, -1), "elbow": (0.8, -0.4, -0.7)}
    for t, reach, low in ((0.42, 0.34, 0.22), (0.58, 0.37, 0.33), (0.76, 0.35, 0.25), (0.93, 0.38, 0.34)):
        loose(clip, "L", t, 0.0, reach, low, **down)
    wide = {"fingers": (0.45, 0.85, 0.15), "palm": (0.2, 0.0, 1), "elbow": (0.6, -0.6, -0.9)}
    for t, out, low in ((1.32, 0.2, 0.2), (1.6, 0.23, 0.24), (1.85, 0.2, 0.2), (2.15, 0.22, 0.23)):
        loose(clip, "L", t, out, 0.3, low, **wide)
    step(clip, "L", 0.2, 0.55, -0.12, 0.13, yaw=12, roll=10, arc=0.04)
    step_home(clip, "L", 2.45, 2.85, arc=0.04)
    clip.talk((0.45, 1.05), (1.25, 2.2), loud=1.1)
    yield settled(clip, L=2.8, R=2.9)


def claim():
    """Tells somebody whose place this is: points along it, and then warns
    them with a finger. Only the left arm speaks, as in `demand`."""
    clip = once(
        "claim", 4.0, 141,
        hips=[(0.35, (0.03, 0.0, 0.92)), (0.7, (0.035, 0.01, 0.918)), (1.4, (0.02, 0.03, 0.92)), (1.8, (0.0, 0.09, 0.915)), (2.6, (0.0, 0.08, 0.916)), (3.2, (0.0, 0.02, 0.922))],
        hips_r=[(0.35, (5, 0, 0)), (0.75, (9, 0, 0)), (1.5, (2, 2, 0)), (1.85, (-5, 4, 0)), (2.6, (-4, 3, 0)), (3.2, (0, 0, 0))],
        chest_r=[(0.3, (6, -2, 0)), (0.7, (17, -2, 1)), (1.15, (15, -1, 1)), (1.6, (-3, 6, 0)), (1.85, (-7, 11, 0)), (2.55, (-6, 10, 0)), (3.2, (0, 2, 0))],
        head_r=[(0.25, (4, -3, 0)), (0.6, (26, -3, -3)), (0.95, (22, -2, -3)), (1.3, (-8, -4, 0)), (1.8, (2, -4, 0)), (2.1, (3, 2, 0)), (2.4, (3, -5, 4)), (3.0, (0, -3, 0))],
        shrugL=[(0.6, (10, 2)), (1.2, (6, 0)), (1.75, (8, 4)), (2.6, (6, 3)), (3.2, (0, 0))], shrugR=[(0.6, (-2, 0)), (1.8, (4, 0)), (3.0, (0, 0))],
        curlL=[(0.35, 0.6), (0.6, 0.72), (1.2, 0.6), (1.7, 0.8), (2.6, 0.75), (3.4, 0.35)])
    clip.key("indexL", (0, 0), (0.4, 0), (0.6, 1), (1.1, 1), (1.4, 0.2), (1.65, 1), (2.6, 1), (3.0, 0))
    # The arm goes out along the place, a little past it and back.
    along = {"fingers": (0.95, 0.35, 0.05), "palm": (0.05, 0.1, -1), "elbow": (0.3, -0.7, -0.7)}
    for t, out, forward, low in ((0.6, 0.47, 0.24, 0.06), (0.85, 0.5, 0.17, 0.03), (1.1, 0.48, 0.2, 0.08)):
        loose(clip, "L", t, out, forward, low, **along)
    # The finger between the two faces, which shakes twice.
    warns = {"fingers": (-0.1, 0.45, 0.9), "palm": (-0.75, 0.55, -0.2), "elbow": (0.7, -0.3, -1)}
    for t, out, forward, low in ((1.72, 0.0, 0.33, 0.1), (1.9, 0.02, 0.4, 0.14), (2.08, 0.0, 0.34, 0.09), (2.26, 0.02, 0.4, 0.15), (2.55, 0.01, 0.36, 0.12)):
        loose(clip, "L", t, out, forward, low, **warns)
    step(clip, "L", 1.45, 1.8, -0.12, 0.12, yaw=12, roll=10, arc=0.04)
    step_home(clip, "L", 2.8, 3.2, arc=0.04)
    clip.talk((0.4, 1.25), (1.6, 2.5), loud=1.1)
    yield settled(clip, L=3.4, R=3.3)


CLIPS = (aid, hear_out, demand, claim)
