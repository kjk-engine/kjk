"""Sitting on a crate or a ledge: tired, elbows on the knees; talking; and
on the ground against a wall. Motion sheets: sheets/sitting.md."""
import numpy as np

import rig
from motion import Clip
from poses import ANKLE_Y, hang, stand_feet
from rig import SIDES, sign

SEAT = 0.48
EDGE = -0.42
HIPS = (0.0, EDGE - 0.19, SEAT + rig.SEAT)
FEET = {"L": (-0.17, -0.2, 14), "R": (0.18, -0.16, -12)}


def crate(clip, depth=0.7):
    clip.props.append(((0, EDGE - depth / 2, SEAT / 2), (0.9, depth, SEAT)))
    clip.middle = (0, -0.3, 0.72)
    return clip


def feet_down(clip, t, **how):
    for s, (x, y, yaw) in FEET.items():
        clip.foot(s, t, x, y, yaw=yaw, **how)


def hand_on_thigh(clip, side, t, down=-0.27, **how):
    x = sign(side)
    clip.hand(side, t, "thigh" + side, (0.02 * x, 0.085, down), (-0.25 * x, 0.15, -1), (0, -1, 0),
              (0.75 * x, -0.4, -0.7), **how)


def elbows_on_knees(clip, t, **how):
    """The forearms on the thighs, the hands hang between the knees."""
    clip.hand("L", t, "kneeL", (0.125, 0.15, 0.05), (0.8, 0.45, -0.4), (0.3, -0.5, -0.8), (-0.75, 0.25, -1), **how)
    clip.hand("R", t, "kneeR", (-0.1, 0.165, 0.085), (-0.8, 0.42, -0.45), (-0.3, -0.5, -0.8), (0.75, 0.25, -1), **how)


def arms_down(clip, side, t=1.05):
    """The hand leaves the thigh at `t` while the legs push the body up."""
    x = sign(side)
    clip.hand(side, t + 0.22, "free", (0.07 * x, 0.2, -0.43), (0.05 * x, 0.35, -1), (-0.7 * x, -0.5, 0), (0.6 * x, -1, 0))
    hang(clip, side, t + 0.45, forward=0.12)
    hang(clip, side, t + 0.7)
    hang(clip, side, clip.length)


def stands_up(clip):
    """The push off a seat, which the keys have as quick as an athlete's, as
    slow as everybody else's."""
    return clip.slower(0.7, 1.65, 1.7)


def on_edge(clip, side, t, **how):
    """A hand on the front edge of the crate, beside the hip."""
    x = sign(side)
    clip.hand(side, t, "world", (0.235 * x, EDGE - 0.05, SEAT + 0.076), (0.35 * x, 0.9, -0.35), (0, -0.3, -1), (0.6 * x, -1, 0.1), **how)


def sits_down(clip):
    """The hips, the feet and the hands of the first 1.6 seconds of sitting
    down on the crate."""
    clip.key("hips", (0, (0, 0, 0.925)), (0.35, (0, -0.02, 0.92)), (0.75, (0, -0.2, 0.84)), (1.05, (0, -0.4, 0.7)),
             (1.3, (0, HIPS[1] + 0.02, HIPS[2] + 0.02)), (1.42, (0, HIPS[1], HIPS[2] - 0.006)), (1.6, HIPS), (clip.length, HIPS))
    stand_feet(clip, 0)
    clip.foot("R", 0.15, 0.1, -0.056, yaw=-9).foot("R", 0.55, FEET["R"][0], FEET["R"][1] - 0.02, yaw=-12, arc=0.05)
    clip.foot("L", 0.45, -0.1, ANKLE_Y, yaw=9).foot("L", 0.85, FEET["L"][0], FEET["L"][1], yaw=14, arc=0.05)
    for s in SIDES:
        x = sign(s)
        hang(clip, s, 0)
        clip.hand(s, 0.5, "free", (0.12 * x, 0.0, -0.5), (0.05 * x, 0.1, -1), (-x, -0.3, 0), (0.6 * x, -1, 0))
        clip.hand(s, 0.98, "free", (0.08 * x, -0.2, -0.46), (0.1 * x, 0.1, -1), (-0.4 * x, -0.7, -0.4), (0.7 * x, -0.7, 0.2))
        on_edge(clip, s, 1.34, touch=True)


TIRED = {"hips_r": (0, 13, 0), "chest_r": (0, 43, 0), "head_r": (0, 40, 0)}


def tired():
    start = crate(Clip("sit_tired_start", 3.2, seat=SEAT, seed=21))
    sits_down(start)
    start.key("hips_r", (0, (0, 0, 0)), (0.35, (-6, 4, 0)), (0.8, (0, 28, 0)), (1.12, (0, 34, 0)), (1.48, (0, 20, 0)),
              (1.95, (0, -2, 0)), (2.3, (0, 4, 0)), (2.9, TIRED["hips_r"]), (3.2, TIRED["hips_r"]))
    start.key("chest_r", (0, (0, 2, 0)), (0.35, (-16, 10, 0)), (0.8, (0, 20, 0)), (1.15, (0, 28, 0)), (1.52, (0, 27, 0)),
              (1.95, (0, 12, 0)), (2.3, (0, 22, 0)), (2.9, (0, 43, 0)), (3.2, TIRED["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.3, (-34, 24, 0)), (0.62, (-22, 34, 0)), (1.0, (0, 46, 0)), (1.35, (0, 40, 0)),
              (1.85, (3, 12, 0)), (2.4, (0, 20, 0)), (3.2, TIRED["head_r"]))
    start.key("kneeL", (0, 0), (1.2, 6), (3.2, 16)).key("kneeR", (0, 0), (1.2, 6), (3.2, 14))
    start.foot("R", 1.9, FEET["R"][0], FEET["R"][1] - 0.02, yaw=-12).foot("R", 2.2, *FEET["R"][:2], yaw=-12, arc=0.02)
    feet_down(start, 3.2)
    for s, x in (("L", -1), ("R", 1)):
        on_edge(start, s, 1.5, touch=True)
        hand_on_thigh(start, s, 2.2 + 0.06 * x, down=-0.2, arc=(0.03 * x, 0.02, 0.05), touch=True)
        hand_on_thigh(start, s, 2.4 + 0.06 * x, down=-0.2, touch=True)
    elbows_on_knees(start, 2.95, arc=(0, 0.04, 0.02), touch=True)
    elbows_on_knees(start, 3.2, touch=True)
    start.alive(sway=0, look=0.7)
    yield start

    loop = crate(Clip("sit_tired_loop", 18, loop=True, seat=SEAT, seed=22))
    loop.key("hips", (0, HIPS))
    loop.key("hips_r", (0, TIRED["hips_r"]), (4.4, (0, 13, 0)), (5.4, (2, 14, 0)), (7.8, (2, 14, 0)), (9, (0, 13, 1)), (15, (0, 14, 0)))
    loop.key("chest_r", (0, TIRED["chest_r"]), (3, (0, 44, 1)), (4.3, (0, 44, 1)), (5.4, (2, 42, 0)), (7.6, (3, 42, 0)),
             (8.9, (-2, 44, 2)), (9.9, (-4, 45, 3)), (13.0, (-4, 46, 3)), (14.2, (0, 40, 0)), (15, (0, 43, 0)), (16.6, (0, 45, 0)))
    loop.key("head_r", (0, TIRED["head_r"]), (3, (-3, 44, 2)), (4.2, (-3, 43, 2)), (5.2, (22, 4, 0)), (6.6, (30, 3, 1)),
             (7.5, (26, 6, 0)), (8.7, (0, 42, 0)), (9.8, (-6, 52, 4)), (12.8, (-8, 54, 4)), (13.9, (0, 32, 0)), (15.2, (2, 43, 0)))
    loop.key("kneeL", (0, 16), (5, 16), (6, 19), (9, 15)).key("kneeR", (0, 14))
    feet_down(loop, 0)
    loop.foot("L", 15.4, *FEET["L"][:2], yaw=14).foot("L", 15.7, *FEET["L"][:2], yaw=14, heel=16)
    loop.foot("L", 16.0, *FEET["L"][:2], yaw=14)
    elbows_on_knees(loop, 0, touch=True)
    elbows_on_knees(loop, 8.4, touch=True)
    # The right hand rubs the back of the neck while the head hangs.
    keys = [(9.5, 0.0), (9.95, 0.035), (10.4, -0.02), (10.9, 0.035), (11.4, -0.015), (12.0, 0.03), (12.5, 0.0)]
    for t, slide in keys:
        loop.hand("R", t, "head", (0.055 + slide, -0.115, 0.005 + slide * 0.4), (-0.95, -0.12, 0.35), (0.12, 1, -0.05),
                  (0.6, 0.75, 0.1), arc=(0.1, 0.12, 0) if t == 9.5 else (0, 0, 0), touch=t > 9.5)
    loop.hand("R", 13.7, "kneeR", (-0.1, 0.165, 0.085), (-0.8, 0.42, -0.45), (-0.3, -0.5, -0.8),
    (0.75, 0.25, -1), arc=(0.08, 0.14, 0), touch=True)
    elbows_on_knees(loop, 14.2, touch=True)
    loop.key("curlL", (0, 0.4)).key("curlR", (0, 0.45), (9, 0.4), (9.5, 0.25), (12.5, 0.25), (13.6, 0.45))
    loop.alive(sway=0, look=1.2, breath=1.5)
    yield loop

    end = crate(Clip("sit_tired_end", 2.0, seat=SEAT, seed=23))
    end.key("hips", (0, HIPS), (0.75, HIPS), (0.95, (0, HIPS[1] + 0.05, HIPS[2] + 0.03)), (1.2, (0, -0.3, 0.75)),
            (1.42, (0, -0.1, 0.89)), (1.62, (0, 0.012, 0.922)), (2.0, (0, 0, 0.925)))
    end.key("hips_r", (0, TIRED["hips_r"]), (0.3, (0, 0, 0)), (0.7, (0, 22, 0)), (0.98, (0, 34, 0)), (1.25, (0, 24, 0)),
            (1.6, (0, 0, 0)), (2.0, (0, 0, 0)))
    end.key("chest_r", (0, TIRED["chest_r"]), (0.32, (0, 14, 0)), (0.75, (0, 22, 0)), (1.0, (0, 22, 0)), (1.35, (0, 10, 0)),
            (1.65, (0, -1, 0)), (2.0, (0, 2, 0)))
    end.key("head_r", (0, TIRED["head_r"]), (0.3, (6, 6, 0)), (0.8, (2, 18, 0)), (1.05, (0, 20, 0)), (1.5, (0, 3, 0)), (2.0, (0, 0, 0)))
    end.key("kneeL", (0, 16), (1.4, 0)).key("kneeR", (0, 14), (1.4, 0))
    feet_down(end, 0)
    end.foot("L", 0.35, *FEET["L"][:2], yaw=14).foot("L", 0.6, -0.12, -0.27, yaw=12, arc=0.03)
    end.foot("L", 1.35, -0.12, -0.27, yaw=12).foot("L", 1.7, -0.1, ANKLE_Y, yaw=9, arc=0.05).foot("L", 2.0, -0.1, ANKLE_Y, yaw=9)
    end.foot("R", 1.05, *FEET["R"][:2], yaw=-12).foot("R", 1.42, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 2.0, 0.1, -0.056, yaw=-9)
    elbows_on_knees(end, 0, touch=True)
    for s, x in (("L", -1), ("R", 1)):
        hand_on_thigh(end, s, 0.45, down=-0.2, touch=True)
        hand_on_thigh(end, s, 1.05, down=-0.22, touch=True)
        arms_down(end, s)
    stands_up(end).alive(sway=0, look=0.7)
    yield end


EASY = {"hips_r": (0, -12, 3), "chest_r": (4, 30, 14), "head_r": (6, 5, 0), "shrugR": (-9, 0)}
EASY_FEET = {"L": (-0.21, -0.1, 16), "R": (0.17, -0.2, -12)}
EASY_KNEES = {"L": 14, "R": 10}


def easy_foot(clip, side, t, **how):
    x, y, yaw = EASY_FEET[side]
    clip.foot(side, t, x, y, yaw=yaw, **how)


def tap(clip, side, t, x, y, yaw, angle, down=0.17):
    """The toes go up while the heel stays on the ground, and come down."""
    clip.foot(side, t, x, y, yaw=yaw)
    clip.foot(side, t + down, x, y, yaw=yaw, heel=-angle, lift=0.2 * np.sin(np.radians(angle)), arc=0)
    clip.foot(side, t + 2 * down, x, y, yaw=yaw)


def easy():
    base = EASY
    start = crate(Clip("sit_easy_start", 2.8, seat=SEAT, seed=24))
    sits_down(start)
    start.key("hips_r", (0, (0, 0, 0)), (0.35, (-6, 4, 0)), (0.8, (0, 28, 0)), (1.12, (0, 34, 0)), (1.48, (0, 18, 0)), (2.0, (0, -4, 0)),
              (2.8, base["hips_r"]))
    start.key("chest_r", (0, (0, 2, 0)), (0.35, (-16, 10, 0)), (0.8, (0, 18, 0)), (1.15, (0, 24, 0)), (1.52, (1, 23, 6)),
              (1.9, (3, 26, 14)), (2.5, base["chest_r"]), (2.8, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.3, (-34, 24, 0)), (0.62, (-22, 34, 0)), (1.0, (0, 40, 0)), (1.35, (0, 32, 0)),
              (1.9, (-10, 8, 0)), (2.3, (-6, 3, 0)), (2.8, base["head_r"]))
    for s in SIDES:
        start.key("knee" + s, (0, 0), (1.2, 6), (2.4, EASY_KNEES[s]))
    start.foot("L", 1.75, *FEET["L"][:2], yaw=14)
    easy_foot(start, "L", 2.2, arc=0.025)
    start.foot("R", 2.2, FEET["R"][0], FEET["R"][1] - 0.02, yaw=-12)
    easy_foot(start, "R", 2.45, arc=0.015)
    on_edge(start, "R", 2.8, touch=True)
    start.key("shrugR", (0, (0, 0)), (1.0, (0, 0)), (1.34, base["shrugR"]))
    start.key("shrugL", (0, (0, 0)), (1.0, (0, 0)), (1.34, base["shrugR"]), (1.55, base["shrugR"]), (2.0, (0, 0)))
    on_edge(start, "L", 1.55, touch=True)
    hand_on_thigh(start, "L", 2.05, down=-0.16, arc=(-0.03, 0.02, 0.06), touch=True)
    hand_on_thigh(start, "L", 2.8, down=-0.16, touch=True)
    start.alive(sway=0, look=0.7)
    yield start

    loop = crate(Clip("sit_easy_loop", 20, loop=True, seat=SEAT, seed=25))
    loop.key("hips", (0, HIPS), (18.0, HIPS), (18.6, (-0.012, HIPS[1] + 0.012, HIPS[2] + 0.004)), (19.3, HIPS))
    loop.key("hips_r", (0, base["hips_r"]), (11, base["hips_r"]), (12.2, (0, -11, 3)), (15, (0, -11, 3)), (17.9, base["hips_r"]),
             (18.6, (2, -9, -2)), (19.4, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (2.3, (8, 30, 11)), (3.6, (10, 30, 11)), (5.8, (-4, 30, 11)), (7.4, (0, 33, 11)),
             (10.4, (1, 33, 11)), (12.0, (6, 32, 12)), (14.6, (5, 32, 12)), (16.4, (11, 30, 11)), (17.8, (10, 30, 11)),
             (18.7, (4, 31, 13)), (19.5, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (1.7, (4, 4, 0)), (2.4, (44, 3, 1)), (3.4, (42, 4, 1)), (5.4, (-30, 5, -1)),
             (6.0, (-34, 5, -2)), (7.0, (-6, 26, 0)), (10.3, (-2, 28, 0)), (11.2, (-10, 16, 0)), (12.0, (-30, 26, 4)),
             (13.0, (-28, 27, 4)), (13.8, (4, 6, -2)), (15.4, (10, 5, 0)), (16.2, (48, 2, 2)), (17.7, (45, 4, 2)), (18.6, (8, 9, 0)),
             (19.6, base["head_r"]))
    loop.key("shrugL", (0, (0, 0)), (11.2, (0, 0)), (12.0, (4, 14)), (14.6, (4, 14)), (15.4, (0, 0)))
    for s in SIDES:
        loop.key("knee" + s, (0, EASY_KNEES[s]))
        easy_foot(loop, s, 0)
    for t, angle in ((6.9, 11), (7.42, 14), (7.93, 12), (8.47, 14), (8.98, 10), (9.95, 13), (10.45, 9)):
        tap(loop, "R", t, *EASY_FEET["R"], angle)
        loop.add("head_r", (0, (0, 0, 0)), (t, (0, 0, 0)), (t + 0.2, (0, -1.6, 0)), (t + 0.4, (0, 1.2, 0)), (t + 0.55, (0, 0, 0)))
    easy_foot(loop, "L", 18.1)
    easy_foot(loop, "L", 18.5, heel=14)
    easy_foot(loop, "L", 18.95)
    on_edge(loop, "R", 0, touch=True)
    loop.key("shrugR", (0, base["shrugR"]))
    hand_on_thigh(loop, "L", 0, down=-0.16, touch=True)
    hand_on_thigh(loop, "L", 11.0, down=-0.16, touch=True)
    # Four strokes of different length over the right upper arm.
    for t, up in ((12.0, 0.02), (12.3, -0.035), (12.62, 0.015), (12.9, -0.03), (13.3, 0.02), (13.62, -0.035), (14.0, 0.0), (14.3, -0.03)):
        loop.hand("L", t, "chest", (0.105, 0.075, up), (1, -0.35, 0.12), (-0.35, -1, 0), (-0.3, 0.55, -1),
                  arc=(-0.02, 0.1, 0.03) if t == 12.0 else (0, 0, 0), touch=t > 12.0)
    hand_on_thigh(loop, "L", 15.3, down=-0.16, arc=(-0.03, 0.1, 0.03), touch=True)
    loop.key("curlR", (0, 0.45))
    loop.key("curlL", (0, 0.3), (11.0, 0.3), (11.9, 0.5), (12.3, 0.62), (12.6, 0.5), (12.9, 0.62), (13.3, 0.5), (13.6, 0.62),
             (14.3, 0.55), (15.2, 0.3))
    loop.alive(sway=0, look=1.4)
    yield loop

    end = crate(Clip("sit_easy_end", 2.0, seat=SEAT, seed=26))
    end.key("hips", (0, HIPS), (0.75, HIPS), (0.95, (0, HIPS[1] + 0.05, HIPS[2] + 0.03)), (1.2, (0, -0.3, 0.75)),
            (1.42, (0, -0.1, 0.89)), (1.62, (0, 0.012, 0.922)), (2.0, (0, 0, 0.925)))
    end.key("hips_r", (0, base["hips_r"]), (0.35, (0, 4, 0)), (0.7, (0, 22, 0)), (0.98, (0, 34, 0)), (1.25, (0, 24, 0)),
            (1.6, (0, 0, 0)), (2.0, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.4, (0, 18, 2)), (0.75, (0, 22, 0)), (1.0, (0, 22, 0)), (1.35, (0, 10, 0)),
            (1.65, (0, -1, 0)), (2.0, (0, 2, 0)))
    end.key("head_r", (0, base["head_r"]), (0.4, (2, 14, 0)), (0.8, (2, 20, 0)), (1.05, (0, 20, 0)), (1.5, (0, 3, 0)), (2.0, (0, 0, 0)))
    for s in SIDES:
        end.key("knee" + s, (0, EASY_KNEES[s]), (1.4, 0))
        easy_foot(end, s, 0)
    easy_foot(end, "L", 0.1)
    end.foot("L", 0.55, -0.12, -0.25, yaw=12, arc=0.03).foot("L", 1.35, -0.12, -0.25, yaw=12)
    end.foot("L", 1.7, -0.1, ANKLE_Y, yaw=9, arc=0.05).foot("L", 2.0, -0.1, ANKLE_Y, yaw=9)
    easy_foot(end, "R", 1.05)
    end.foot("R", 1.42, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 2.0, 0.1, -0.056, yaw=-9)
    on_edge(end, "R", 0, touch=True)
    on_edge(end, "R", 0.6, touch=True)
    # The shoulder goes down on the hand that pushes.
    end.key("shrugR", (0, base["shrugR"]), (0.3, (-12, 0)), (0.7, (-12, 0)), (1.3, (0, 0)))
    arms_down(end, "R", 1.1)
    hand_on_thigh(end, "L", 0, down=-0.16, touch=True)
    hand_on_thigh(end, "L", 1.05, touch=True)
    arms_down(end, "L")
    end.key("curlR", (0, 0.45), (1.2, 0.3)).key("curlL", (0, 0.3))
    stands_up(end).alive(sway=0, look=0.7)
    yield end


def open_hand(clip, side, t, at, turn=0.0, **how):
    """A hand that talks: the fingers ahead, the palm in and up. `turn` 1
    has the palm straight up, -1 down."""
    x = sign(side)
    clip.hand(side, t, "chest", (at[0] * x, at[1], at[2]), (-0.25 * x, 1, 0.12), (-0.8 * x, 0.1, 0.35 + 0.9 * turn),
    (0.75 * x, -0.35, -1), **how)


def talk():
    base = EASY
    loop = crate(Clip("sit_talk", 20, loop=True, seat=SEAT, seed=27))
    loop.key("hips", (0, HIPS), (10.1, HIPS), (10.8, (0.01, HIPS[1], HIPS[2] + 0.002)), (17.8, (0.01, HIPS[1], HIPS[2] + 0.002)),
             (19.0, HIPS))
    loop.key("hips_r", (0, base["hips_r"]), (0.5, base["hips_r"]), (1.6, (10, -8, 0)), (6.0, (11, -8, 0)), (7.4, (9, -14, 0)),
             (10.2, (9, -14, 0)), (11.4, (11, -6, -1)), (15.0, (11, -6, -1)), (16.0, (10, -13, 0)), (17.9, (9, -12, 1)),
             (19.2, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (0.4, base["chest_r"]), (1.5, (22, 18, 3)), (2.0, (24, 23, 3)), (2.7, (23, 19, 3)),
             (3.2, (24, 24, 4)), (3.9, (22, 19, 2)), (4.5, (29, 21, 0)), (5.5, (24, 21, 2)), (6.8, (18, 25, 3)), (10.1, (17, 25, 3)),
             (10.8, (15, 13, 2)), (11.5, (24, 19, 1)), (12.6, (23, 21, 0)), (13.4, (22, 12, 2)), (14.2, (21, 13, 3)),
             (15.1, (20, 22, 2)), (15.8, (17, 17, 2)), (16.4, (18, 26, 3)), (17.8, (15, 26, 5)), (19.2, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (0.15, base["head_r"]), (0.75, (52, 4, 0)), (1.6, (64, 3, 1)), (2.0, (62, 8, 1)),
             (2.35, (63, 2, 0)), (3.15, (60, 9, 2)), (3.6, (64, 2, 1)), (4.4, (80, 2, 0)), (4.9, (74, 3, 1)), (5.5, (62, 5, 2)),
             (6.6, (60, 5, 6)), (7.1, (60, 5, 6)), (7.32, (60, 12, 6)), (7.6, (60, 4, 6)), (7.82, (60, 10, 6)), (8.1, (61, 4, 5)),
             (9.2, (61, 3, 4)), (9.45, (61, 9, 4)), (9.75, (61, 4, 3)), (10.4, (34, -7, -3)), (10.9, (30, -5, -3)), (11.5, (60, 4, 0)),
             (12.0, (56, 14, 0)), (12.7, (58, 13, 0)), (13.3, (62, 2, -5)), (14.2, (64, 1, -6)), (14.8, (61, 6, 0)), (15.6, (60, 1, 3)),
             (15.9, (59, -4, 3)), (16.4, (58, 10, 4)), (16.9, (60, 5, 4)), (17.15, (60, 11, 4)), (17.5, (60, 5, 3)), (18.0, (56, 5, 2)),
             (18.9, (10, 7, 1)), (19.5, base["head_r"]))
    for s in SIDES:
        loop.key("knee" + s, (0, EASY_KNEES[s]))
        easy_foot(loop, s, 0)
        rests = base.get("shrug" + s, (0, 0))
        loop.key("shrug" + s, (0, rests), (0.75, rests), (1.45, (0, 0)), (12.8, (1, 2)), (13.35, (13, 4)), (14.1, (12, 4)),
                 (14.7, (0, 0)), (15.7, (2, 0)), (15.95, (6, 0)), (16.2, (1, 0)), (16.4, (5, 0)), (16.65, (0, 0)), (17.9, (0, 0)), (18.9, rests))
    # The right hand: three stressed words, then past the other person.
    on_edge(loop, "R", 0, touch=True)
    on_edge(loop, "R", 0.75, touch=True)
    for t, at, turn in ((1.45, (0.13, 0.27, -0.12), 0.1), (1.85, (0.16, 0.33, -0.09), 0.5), (2.02, (0.17, 0.34, -0.17), 0.7),
    (2.55, (0.15, 0.31, -0.14), 0.4),
                        (3.0, (0.13, 0.3, -0.07), 0.3), (3.2, (0.18, 0.35, -0.18), 0.7), (3.75, (0.16, 0.32, -0.15), 0.6),
                        (4.35, (0.04, 0.44, -0.02), 0.0),
                        (4.85, (0.05, 0.43, -0.04), 0.0)):
        open_hand(loop, "R", t, at, turn, arc=(0.03, 0.05, 0.02) if t == 1.45 else (0, 0, 0))
    hand_on_thigh(loop, "R", 5.8, down=-0.2, arc=(0.02, 0.02, 0.04), touch=True)
    hand_on_thigh(loop, "R", 11.05, down=-0.2, touch=True)
    hand_on_thigh(loop, "L", 0, down=-0.16, touch=True)
    hand_on_thigh(loop, "L", 0.6, down=-0.16, touch=True)
    hand_on_thigh(loop, "L", 1.3, down=-0.1, touch=True)
    hand_on_thigh(loop, "L", 11.15, down=-0.1, touch=True)
    # Both hands show how big it was, then the palms turn up.
    for s, late in (("R", 0.0), ("L", 0.09)):
        for t, at, turn in ((11.75, (0.11, 0.33, -0.1), -0.1), (12.05, (0.17, 0.35, -0.14), -0.1), (12.7, (0.155, 0.345, -0.13), -0.1),
                            (13.35, (0.27, 0.29, -0.13), 0.9), (14.1, (0.27, 0.285, -0.145), 0.9)):
            open_hand(loop, s, t + late, at, turn, arc=(0, 0.03, 0.03) if t == 11.75 else (0, 0, 0))
    hand_on_thigh(loop, "R", 14.95, down=-0.2, arc=(0, 0.03, 0), touch=True)
    hand_on_thigh(loop, "R", 17.9, down=-0.2, touch=True)
    on_edge(loop, "R", 18.9, arc=(0.05, 0, 0.05), touch=True)
    hand_on_thigh(loop, "L", 15.15, down=-0.1, arc=(0, 0.03, 0), touch=True)
    hand_on_thigh(loop, "L", 18.3, down=-0.1, touch=True)
    hand_on_thigh(loop, "L", 19.2, down=-0.16, touch=True)
    loop.key("curlR", (0, 0.45), (0.8, 0.4), (1.5, 0.3), (3.0, 0.22), (4.4, 0.12), (5.6, 0.3), (11.2, 0.3), (11.9, 0.25), (13.3, 0.15),
             (15, 0.3), (18, 0.3), (18.8, 0.45))
    loop.key("curlL", (0, 0.3), (11.2, 0.3), (11.9, 0.25), (13.4, 0.15), (15.1, 0.3))
    loop.talk((1.5, 2.45), (2.8, 3.7), (4.1, 5.4), (8.0, 8.25), (11.4, 12.8), (13.3, 14.4), (17.0, 17.3))
    loop.alive(sway=0, look=1.0)
    yield loop


GROUND_WALL = -0.75
GROUND = (0.0, GROUND_WALL + rig.BACK + 0.014, rig.SEAT)
SLUMPED = {"hips_r": (0, -13, 0), "chest_r": (-2, 14, 2), "head_r": (-4, 24, 4)}
UP_FOOT = (0.14, -0.23, -8)
OUT_FOOT = {"x": -0.15, "y": 0.17, "yaw": 16, "heel": -60, "lift": 0.13}
UNDER = {"R": (0.13, -0.3, -10), "L": (-0.13, -0.24, 12)}


class Low(Clip):
    """A clip that comes down to the ground. `Clip` has the knees point
    ahead, and beside a foot that is as low as the hips that way is along
    the leg, so the knee falls to a side. While the track `upL` or `upR` is
    1, the knee points up."""

    def __init__(self, *how, **more):
        super().__init__(*how, **more)
        for s in SIDES:
            self.key("up" + s, (0, 0))

    def pose(self):
        body = super().pose()
        feet, knees, _ = self.targets["feet"]
        for s in SIDES:
            up = self.value("up" + s)
            knees[s] = rig.unit(knees[s] * (1 - up) + np.array([0.12 * sign(s), 0.25, 1.0]) * up)
        rig.legs(body, feet, knees)
        for s in SIDES:
            self.reach(body, s)
        return body


def ground(clip):
    clip.props.append(((0, GROUND_WALL - 0.05, 1.1), (2.4, 0.1, 2.2), (0.42, 0.45, 0.5, 1)))
    clip.middle = (0, -0.25, 0.7)
    return clip


def arm_on_knee(clip, t, **how):
    """The right forearm over the right knee, the hand hangs."""
    clip.hand("R", t, "kneeR", (-0.055, 0.185, -0.03), (-0.45, 0.35, -1), (-0.35, -0.8, -0.3), (0.8, 0.1, -0.6), **how)


def press_knee(clip, t, **how):
    """The right hand flat on the right knee."""
    clip.hand("R", t, "kneeR", (0.0, 0.07, 0.09), (-0.2, 0.7, -0.6), (0, -0.5, -0.8), (0.85, 0.1, -0.7), **how)


def on_ground(clip, t, x=-0.3, y=-0.56, **how):
    """The left hand flat on the ground beside the hip."""
    clip.hand("L", t, "world", (x, y, 0.065), (-0.75, 0.35, -0.12), (0, 0, -1), (-0.5, -1, 0.1), **how)


def out_foot(clip, t, yaw=0.0, **how):
    f = OUT_FOOT
    clip.foot("L", t, f["x"], f["y"], yaw=f["yaw"] + yaw, heel=f["heel"], lift=f["lift"], **how)


def on_the_ground():
    base = SLUMPED
    start = ground(Low("sit_ground_start", 4.4, seat=0.0, wall=GROUND_WALL, seed=28))
    start.key("hips", (0, (0, 0, 0.925)), (0.45, (0, -0.02, 0.92)), (1.0, (0.01, -0.22, 0.86)), (1.55, (0.01, -0.42, 0.52)),
              (1.95, (0.0, -0.5, 0.26)), (2.15, (0.0, -0.52, 0.12)), (2.26, (0, -0.525, rig.SEAT - 0.004)), (2.5, (0, -0.525, rig.SEAT)),
              (3.05, GROUND), (4.4, GROUND))
    start.key("hips_r", (0, (0, 0, 0)), (0.5, (8, 4, 0)), (1.1, (4, 24, 0)), (1.6, (2, 26, -3)), (2.0, (0, 10, -6)), (2.3, (0, -6, -3)),
              (2.8, (0, 0, 0)), (3.1, (0, -12, 0)), (4.4, base["hips_r"]))
    start.key("chest_r", (0, (0, 2, 0)), (0.45, (18, 8, 0)), (1.1, (8, 18, 0)), (1.6, (8, 16, -6)), (2.05, (10, 16, -12)),
              (2.35, (8, 28, -7)), (2.75, (2, 24, 0)), (3.15, (0, 9, 0)), (3.5, (0, 9, 1)), (4.2, base["chest_r"]), (4.4, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.38, (40, 28, 0)), (0.9, (26, 38, 0)), (1.5, (12, 36, 0)), (2.1, (16, 32, -4)),
              (2.4, (6, 40, 0)), (2.9, (0, 20, 0)), (3.3, (-4, 2, 0)), (3.7, (-4, 4, 2)), (4.4, base["head_r"]))
    start.key("kneeL", (0, 0), (1.4, 12), (2.9, 12), (3.8, 8)).key("kneeR", (0, 0), (1.4, 8), (4.4, 6))
    for s in SIDES:
        start.key("up" + s, (0, 0), (1.4, 0), (2.0, 1), (4.4, 1))
    stand_feet(start, 0)
    start.foot("R", 0.3, 0.1, -0.056, yaw=-9).foot("R", 0.72, *UNDER["R"][:2], yaw=UNDER["R"][2], arc=0.05)
    start.foot("L", 0.68, -0.1, ANKLE_Y, yaw=9).foot("L", 1.08, *UNDER["L"][:2], yaw=UNDER["L"][2], arc=0.05)
    start.foot("R", 2.95, *UNDER["R"][:2], yaw=UNDER["R"][2]).foot("R", 3.3, *UP_FOOT[:2], yaw=UP_FOOT[2], arc=0.03)
    start.foot("R", 4.4, *UP_FOOT[:2], yaw=UP_FOOT[2])
    start.foot("L", 3.1, *UNDER["L"][:2], yaw=UNDER["L"][2])
    out_foot(start, 3.75, arc=0.03)
    out_foot(start, 4.4)
    for s in SIDES:
        hang(start, s, 0)
    hang(start, "R", 0.7, out=0.1)
    start.hand("R", 1.2, "free", (0.07, 0.2, -0.46), (0, 0.3, -1), (-0.6, -0.6, 0), (0.7, -1, 0))
    press_knee(start, 1.74, touch=True)
    press_knee(start, 3.1, touch=True)
    arm_on_knee(start, 3.7, arc=(0, 0.02, 0.05), touch=True)
    arm_on_knee(start, 4.4, touch=True)
    start.hand("L", 0.8, "free", (-0.12, -0.06, -0.5), (-0.1, 0, -1), (0.6, -0.7, 0), (-0.6, -1, 0))
    start.hand("L", 1.7, "free", (-0.15, -0.16, -0.48), (-0.4, 0, -0.9), (0.2, -0.6, -0.6), (-0.5, -1, 0.1))
    on_ground(start, 2.2, touch=True)
    on_ground(start, 2.48, touch=True)
    hand_on_thigh(start, "L", 3.6, down=-0.15, arc=(-0.04, 0.02, 0.08), touch=True)
    hand_on_thigh(start, "L", 4.4, down=-0.15, touch=True)
    start.key("curlL", (0, 0.35), (1.6, 0.1), (2.8, 0.1), (3.6, 0.35)).key("curlR", (0, 0.35), (1.3, 0.45), (3.2, 0.45), (3.8, 0.4))
    start.alive(sway=0, look=0.7, breath=1.3)
    yield start

    loop = ground(Low("sit_ground_loop", 20, loop=True, seat=0.0, wall=GROUND_WALL, seed=29))
    loop.key("hips", (0, GROUND))
    loop.key("hips_r", (0, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (3.8, (-2, 13.0, 2)), (5.0, (0, 12.2, 1)), (6.2, (0, 12.2, 1)), (7.4, (0, 12.4, 1)),
             (8.8, (-1, 12, 1)), (9.8, (-4, 12, 2)), (11.6, (-2, 12, 2)), (12.8, (0, 12.8, 0)), (15.2, (1, 12.8, 0)), (16.6, (-1, 13, 1)),
             (18.4, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (2.0, (-3, 27, 4)), (3.8, (-4, 25, 4)), (5.1, (2, -14, -2)), (6.6, (4, -17, -3)),
             (7.6, (2, -10, -2)), (8.6, (-4, 2, 0)), (9.4, (-50, 3, 2)), (10.4, (-46, 4, 3)), (11.6, (-8, 5, 1)), (12.3, (-2, 10, 0)),
             (13.2, (5, 34, -4)), (14.8, (6, 37, -5)), (15.8, (4, 30, -3)), (16.8, (-2, 8, 0)), (18.6, (-4, 21, 4)))
    for s in SIDES:
        loop.key("shrug" + s, (0, (0, 6)), (5.0, (0, 3)), (6.0, (6, 1)), (7.4, (-2, 5)), (9, (0, 6)))
    loop.key("kneeL", (0, 8), (16.8, 8), (17.6, 20), (18.4, 9)).key("kneeR", (0, 6))
    for s in SIDES:
        loop.key("up" + s, (0, 1))
    loop.foot("R", 0, *UP_FOOT[:2], yaw=UP_FOOT[2])
    out_foot(loop, 0)
    out_foot(loop, 16.9)
    out_foot(loop, 17.6, yaw=16, arc=0)
    out_foot(loop, 18.5, arc=0)
    arm_on_knee(loop, 0, touch=True)
    hand_on_thigh(loop, "L", 0, down=-0.15, touch=True)
    hand_on_thigh(loop, "L", 12.4, down=-0.15, touch=True)
    eyes = [(13.3, (-0.045, 0.135, 0.035)), (13.8, (-0.02, 0.14, 0.025)), (14.2, (-0.05, 0.135, 0.04)), (14.65, (-0.025, 0.14, 0.03)),
            (15.3, (-0.03, 0.13, 0.08))]
    for t, at in eyes:
        loop.hand("L", t, "head", at, (0.65, 0.05, 0.75), (0.15, -1, 0.1),
        (-0.8, 0.1, -1), arc=(-0.03, 0.04, 0) if t == 13.3 else (0, 0, 0), touch=t > 13.3)
    hand_on_thigh(loop, "L", 16.4, down=-0.15, arc=(-0.02, 0.06, 0), touch=True)
    loop.key("curlL", (0, 0.35), (12.5, 0.35), (13.2, 0.3), (15.3, 0.3), (16.4, 0.35)).key("curlR", (0, 0.4), (17.3, 0.4), (17.8, 0.75),
             (18.4, 0.2), (19.0, 0.4))
    loop.alive(sway=0, look=1.1, breath=1.6)
    yield loop

    end = ground(Low("sit_ground_end", 3.8, seat=0.0, wall=GROUND_WALL, seed=30))
    end.key("hips", (0, GROUND), (1.0, GROUND), (1.4, (0.0, -0.55, 0.125)), (1.75, (0.01, -0.44, 0.29)), (2.1, (0.02, -0.34, 0.46)),
            (2.55, (0.01, -0.27, 0.7)), (2.95, (0.0, -0.2, 0.88)), (3.35, (0, -0.03, 0.92)), (3.8, (0, 0, 0.925)))
    end.key("hips_r", (0, base["hips_r"]), (0.8, (4, 2, -2)), (1.3, (6, 26, -6)), (1.75, (4, 38, -6)), (2.2, (0, 40, 0)),
            (2.6, (0, 28, 0)), (3.1, (0, 4, 0)), (3.8, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.75, (6, 22, -4)), (1.3, (8, 28, -10)), (1.75, (4, 26, -8)), (2.2, (0, 24, 0)),
            (2.7, (0, 16, 0)), (3.2, (0, 0, 0)), (3.8, (0, 2, 0)))
    end.key("head_r", (0, base["head_r"]), (0.4, (4, 8, 0)), (0.85, (24, 26, 0)), (1.4, (6, 34, 0)), (2.0, (0, 30, 0)),
            (2.6, (0, 20, 0)), (3.2, (0, 4, 0)), (3.8, (0, 0, 0)))
    end.key("kneeL", (0, 8), (0.8, 14), (2.2, 10), (3.0, 0)).key("kneeR", (0, 6), (2.2, 8), (3.0, 0))
    for s in SIDES:
        end.key("up" + s, (0, 1), (1.5, 1), (2.2, 0), (3.8, 0))
    out_foot(end, 0)
    out_foot(end, 0.15)
    end.foot("L", 0.8, *UNDER["L"][:2], yaw=UNDER["L"][2], arc=0.05).foot("L", 2.75, *UNDER["L"][:2], yaw=UNDER["L"][2])
    end.foot("L", 3.12, -0.1, ANKLE_Y, yaw=9, arc=0.05).foot("L", 3.8, -0.1, ANKLE_Y, yaw=9)
    end.foot("R", 0, *UP_FOOT[:2], yaw=UP_FOOT[2]).foot("R", 0.95, *UP_FOOT[:2], yaw=UP_FOOT[2])
    end.foot("R", 1.2, *UNDER["R"][:2], yaw=UNDER["R"][2], arc=0.025).foot("R", 3.1, *UNDER["R"][:2], yaw=UNDER["R"][2])
    end.foot("R", 3.48, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 3.8, 0.1, -0.056, yaw=-9)
    arm_on_knee(end, 0, touch=True)
    arm_on_knee(end, 0.35, touch=True)
    press_knee(end, 0.85, arc=(0, 0, 0.05), touch=True)
    press_knee(end, 2.05, touch=True)
    end.hand("R", 2.5, "free", (0.08, 0.16, -0.46), (0.05, 0.3, -1), (-0.8, -0.4, 0), (0.6, -1, 0))
    hand_on_thigh(end, "L", 0, down=-0.15, touch=True)
    hand_on_thigh(end, "L", 0.3, down=-0.15, touch=True)
    on_ground(end, 0.95, arc=(-0.06, 0, 0.06), touch=True)
    on_ground(end, 1.38, touch=True)
    end.hand("L", 1.9, "free", (-0.13, 0.0, -0.48), (-0.1, 0.2, -1), (0.8, -0.4, 0), (-0.6, -1, 0))
    for s in SIDES:
        hang(end, s, 3.2, forward=0.1 if s == "R" else 0.02)
        hang(end, s, 3.8)
    end.key("curlL", (0, 0.35), (0.6, 0.15), (1.6, 0.1), (2.2, 0.35)).key("curlR", (0, 0.4), (0.9, 0.45), (2.8, 0.35))
    end.alive(sway=0, look=0.7, breath=1.3)
    yield end


CLIPS = (tired, easy, talk, on_the_ground)
