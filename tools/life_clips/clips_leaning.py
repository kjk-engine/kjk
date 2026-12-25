"""Leaning: the back against a wall with one foot up, a shoulder against a
wall, the forearms on a railing. Motion sheets: sheets/leaning.md."""
import numpy as np

import rig
from motion import Clip
from poses import ANKLE_Y, crossed, hang, on_wall, stand_feet

WALL = -0.42
HIPS = (0.0, WALL + rig.BACK + 0.02, 0.905)


def wall_prop(clip):
    clip.props.append(((0, WALL - 0.05, 1.1), (2.4, 0.1, 2.2), (0.42, 0.45, 0.5, 1)))
    return clip


def lean_back():
    def settled(clip, t):
        clip.foot("L", t, -0.07, 0.02, yaw=10)
        on_wall(clip, "R", t, WALL, 0.09, 0.3, arc=0.0)
        crossed(clip, t, touch=True)

    start = wall_prop(Clip("lean_back_start", 2.6, wall=WALL, seed=11))
    start.key("hips", (0, (0, 0, 0.925)), (0.35, (-0.02, -0.03, 0.92)), (0.95, (-0.01, -0.24, 0.905)),
              (1.1, (0, HIPS[1] - 0.012, 0.895)), (1.4, HIPS), (2.6, HIPS))
    start.key("hips_r", (0, (0, 0, 0)), (0.4, (-12, 6, 0)), (0.95, (-4, -6, 0)), (1.5, (0, -4, 1)), (2.6, (0, -4, 1.5)))
    start.key("chest_r", (0, (0, 2, 0)), (0.4, (-16, 6, 0)), (0.85, (-4, 9, 0)), (1.12, (0, -3, 0)), (1.35, (0, 2, 0)), (2.6, (0, 1, -1)))
    start.key("head_r", (0, (0, 0, 0)), (0.32, (-48, 14, 0)), (0.62, (-40, 16, 0)), (1.0, (-4, 10, 0)), (1.12, (0, 2, 0)),
              (1.7, (4, 8, 0)), (2.6, (8, 3, 0)))
    start.key("shrugL", (0, (0, 0)), (1.1, (3, 6)), (2.6, (2, 8)))
    start.key("shrugR", (0, (0, 0)), (1.1, (3, 6)), (2.6, (2, 8)))
    stand_feet(start, 0)
    start.foot("L", 0.95, -0.1, -0.036, yaw=9).foot("L", 1.25, -0.07, 0.02, yaw=10, arc=0.02)
    start.foot("L", 2.6, -0.07, 0.02, yaw=10)
    start.foot("R", 0.3, 0.1, -0.056, yaw=-9).foot("R", 0.72, 0.11, -0.22, yaw=-10, arc=0.05)
    start.foot("R", 1.2, 0.11, -0.22, yaw=-10)
    on_wall(start, "R", 1.72, WALL, 0.09, 0.3, arc=0.03)
    on_wall(start, "R", 2.6, WALL, 0.09, 0.3)
    for s, x in (("L", -1), ("R", 1)):
        hang(start, s, 0)
        hang(start, s, 0.5, forward=0.0, out=0.1)
        for t in (1.0, 1.3):
            start.hand(s, t, "world", (0.25 * x, WALL + 0.05, 0.96), (0.2 * x, 0.2, -1), (0, -1, -0.1))
    start.hand("L", 1.75, "chest", (-0.08, 0.27, -0.16), (0.7, 0.5, 0.2), (0.4, -1, 0), (-0.7, 0, -1))
    start.hand("R", 1.85, "chest", (0.1, 0.3, -0.12), (-0.7, 0.5, 0.3), (-0.4, -1, 0), (0.7, 0, -1))
    crossed(start, 2.25, touch=True)
    crossed(start, 2.6, touch=True)
    start.alive(sway=0.0, look=0.8)
    yield start

    loop = wall_prop(Clip("lean_back_loop", 16, loop=True, wall=WALL, seed=12))
    loop.key("hips", (0, HIPS), (5, HIPS), (6.2, (0.012, HIPS[1], 0.9)), (10.8, (0.012, HIPS[1], 0.9)),
             (11.4, (0.004, HIPS[1] + 0.012, 0.912)), (12.2, HIPS))
    loop.key("hips_r", (0, (0, -4, 1.5)), (6.2, (2, -4, 3)), (10.8, (2, -4, 3)), (12.2, (0, -4, 1.5)))
    loop.key("chest_r", (0, (0, 1, -1)), (2.6, (3, 1, -1)), (4.6, (1, 1, -1)), (6.2, (0, 2, -3)), (8.6, (0, 3, -3)), (10.8, (-1, 1, -3)),
             (11.4, (0, -3, -1)), (12.2, (-2, 1, -1)), (14.6, (-3, 1, 0)))
    loop.key("head_r", (0, (8, 3, 0)), (1.4, (10, 3, 0)), (2.3, (38, 1, 2)), (4.4, (34, 2, 2)), (5.2, (6, 4, 0)), (6.6, (2, 6, -2)),
             (7.4, (-3, 22, -2)), (9.3, (-5, 24, -3)), (10.2, (-2, 4, 0)), (11.4, (0, -4, 0)), (12.1, (-30, 1, -2)),
             (14.4, (-36, 2, -2)), (15.3, (2, 4, 0)))
    for s in "LR":
        loop.key("shrug" + s, (0, (2, 8)), (10.8, (2, 8)), (11.4, (9, 6)), (12.1, (1, 8)))
    settled(loop, 0)
    loop.alive(sway=0.0, look=1.4)
    yield loop

    end = wall_prop(Clip("lean_back_end", 2.0, wall=WALL, seed=13))
    end.key("hips", (0, HIPS), (0.5, (0, HIPS[1] - 0.005, 0.9)), (0.92, (0.0, -0.2, 0.905)), (1.4, (0.0, 0.0, 0.92)), (2.0, (0, 0, 0.925)))
    end.key("hips_r", (0, (0, -4, 1.5)), (0.6, (0, 4, 0)), (0.95, (-3, 9, 0)), (1.5, (0, 1, 0)), (2.0, (0, 0, 0)))
    end.key("chest_r", (0, (0, 1, -1)), (0.5, (0, 5, 0)), (0.9, (0, 14, 0)), (1.45, (0, 0, 0)), (2.0, (0, 2, 0)))
    end.key("head_r", (0, (8, 3, 0)), (0.35, (-14, 6, 0)), (0.9, (-10, 5, 0)), (1.5, (0, 0, 0)), (2.0, (0, 0, 0)))
    for s in "LR":
        end.key("shrug" + s, (0, (2, 8)), (0.6, (1, 2)), (2.0, (0, 0)))
    end.foot("L", 0, -0.07, 0.02, yaw=10).foot("L", 1.15, -0.07, 0.02, yaw=10)
    end.foot("L", 1.55, -0.1, -0.036, yaw=9, arc=0.03).foot("L", 2.0, -0.1, -0.036, yaw=9)
    on_wall(end, "R", 0, WALL, 0.09, 0.3)
    on_wall(end, "R", 0.2, WALL, 0.09, 0.3)
    end.foot("R", 0.62, 0.11, -0.2, yaw=-8, heel=12, arc=0.0).foot("R", 0.95, 0.11, -0.2, yaw=-8, heel=22)
    end.foot("R", 1.32, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 2.0, 0.1, -0.056, yaw=-9)
    crossed(end, 0, touch=True)
    crossed(end, 0.12)
    for s, x in (("L", -1), ("R", 1)):
        for t, arc in ((0.5, (0.05 * x, 0.14, 0)), (0.68, (0, 0, 0))):
            end.hand(s, t, "world", (0.26 * x, WALL + 0.05, 0.98), (0.3 * x, 0.1, -1), (0, -1, 0), arc=arc)
        hang(end, s, 1.1, forward=-0.14, out=0.12)
        hang(end, s, 1.4, forward=0.1 if s == "L" else 0.02)
        hang(end, s, 1.75)
        hang(end, s, 2.0)
    end.alive(sway=0.0, look=0.8)
    yield end


def pinned(clip, joint, axes=(1, 1, 0)):
    """Moves the hips so that `joint` stays where it is at the clip's
    beginning, along the `axes` that are 1."""
    for _ in range(3):
        at = clip.pose().at[joint]
        clip.added.setdefault("hips", []).append((at[0] - at) * np.array(axes, float))
    return clip


def poled(chest_pitch, way):
    """An elbow's `way` as the character sees it, along the axes of a chest
    that is bent forward by `chest_pitch` degrees."""
    return tuple(rig.rot(rig.about((1, 0, 0), chest_pitch), np.array(way, float)))


SIDE = 0.42
SIDE_POSE = {"hips": (0.1, -0.01, 0.911), "hips_r": (8, 0, 5), "chest_r": (6, 2, 5), "head_r": (12, 4, -3),
             "shrugR": (5, 2), "shrugL": (0, 2)}
SIDE_FEET = {"R": (-0.02, -0.04, -4), "L": (0.1, 0.1, 4)}
TOES = 52


def side_wall(clip):
    clip.props.append(((SIDE + 0.05, 0, 1.1), (0.1, 2.0, 2.2), (0.42, 0.45, 0.5, 1)))
    clip.middle = (0.05, 0, 0.9)
    return clip


def pocket(clip, t, **how):
    """The right hand in the trouser pocket on the wall's side."""
    clip.hand("R", t, "hips", (0.178, 0.05, 0.005), (-0.1, 0.32, -1), (-1, -0.1, 0), (0.1, -1, -0.1), **how)


def belt(clip, t, **how):
    """The left thumb on the belt, the fingers down."""
    clip.hand("L", t, "hips", (-0.155, 0.115, 0.075), (0.3, 0.12, -1), (0.35, -1, 0), (-0.9, -0.55, -0.2), **how)


def crossed_foot(clip, t, **how):
    x, y, yaw = SIDE_FEET["L"]
    clip.foot("L", t, x, y, yaw=yaw, heel=TOES, **how)


def side_held(clip):
    """The feet and hands of one who leans with the shoulder, as they stay."""
    x, y, yaw = SIDE_FEET["R"]
    for t in sorted({0, 0 if clip.loop else clip.length}):
        clip.foot("R", t, x, y, yaw=yaw)
        crossed_foot(clip, t)
        pocket(clip, t)
        belt(clip, t)
    return clip


def lean_side():
    base = SIDE_POSE
    start = side_wall(Clip("lean_side_start", 2.6, side=SIDE, seed=14))
    start.key("hips", (0, (0, 0, 0.925)), (0.35, (-0.03, 0, 0.915)), (0.7, (0.03, -0.005, 0.915)), (1.05, (0.094, -0.01, 0.9)),
              (1.35, base["hips"]), (2.6, base["hips"]))
    start.key("hips_r", (0, (0, 0, 0)), (0.4, (-4, 0, -2)), (1.05, (6, 0, 4)), (1.4, base["hips_r"]), (2.6, base["hips_r"]))
    start.key("chest_r", (0, (0, 2, 0)), (0.4, (-10, 3, -1)), (0.8, (-4, 4, 3)), (1.1, (4, 2, 5)), (1.4, base["chest_r"]),
              (2.6, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.32, (-42, 8, 0)), (0.75, (-34, 9, 2)), (1.2, (-6, 6, 0)), (1.8, (14, 12, -3)),
              (2.4, base["head_r"]))
    start.key("shrugR", (0, (0, 0)), (0.8, (0, 0)), (1.1, (6, 5)), (1.5, base["shrugR"]), (2.6, base["shrugR"]))
    stand_feet(start, 0)
    x, y, yaw = SIDE_FEET["R"]
    start.foot("R", 0.3, 0.1, -0.056, yaw=-9).foot("R", 0.7, x, y, yaw=yaw, arc=0.04).foot("R", 2.6, x, y, yaw=yaw)
    start.foot("L", 1.25, -0.1, ANKLE_Y, yaw=9).foot("L", 1.55, -0.04, 0.12, yaw=4, heel=30, lift=0.05, arc=0.03)
    crossed_foot(start, 1.85, arc=0.02)
    crossed_foot(start, 2.6)
    hang(start, "R", 0)
    hang(start, "R", 0.95, out=-0.04, forward=0.1)
    hang(start, "R", 1.3, out=-0.06, forward=0.1)
    pocket(start, 1.8, arc=(0, 0.03, 0.03))
    pocket(start, 2.6)
    hang(start, "L", 0)
    hang(start, "L", 1.05, out=0.12, forward=0.1)
    hang(start, "L", 1.5)
    belt(start, 2.1, arc=(-0.04, 0.03, 0.02))
    belt(start, 2.6)
    start.key("curlR", (0, 0.35), (1.8, 0.45)).key("curlL", (0, 0.35), (2.1, 0.5))
    start.alive(sway=0.0, look=0.8)
    yield start

    loop = side_wall(Clip("lean_side_loop", 12.5, loop=True, side=SIDE, seed=15))
    loop.key("hips", (0, base["hips"]), (6.8, base["hips"]), (8.0, (0.1, -0.01, 0.907)), (10.6, (0.1, -0.01, 0.908)), (11.8, base["hips"]))
    loop.key("hips_r", (0, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (1.9, (8, 2, 5)), (2.9, (12, 2, 5)), (4.6, (11, 2, 5)), (6.8, (3, 2, 5)), (8.2, (5, 4, 5)),
             (10.2, (6, 4, 5)), (11.6, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (1.6, (13, 4, -3)), (2.3, (50, 3, -1)), (4.5, (56, 2, 0)), (5.4, (30, 4, -1)),
             (6.7, (-8, 5, -3)), (8.0, (10, 17, -5)), (10.0, (14, 19, -5)), (11.4, base["head_r"]))
    for s in "LR":
        loop.key("shrug" + s, (0, base["shrug" + s]))
    side_held(loop)
    loop.key("curlR", (0, 0.45)).key("curlL", (0, 0.5), (4.0, 0.44), (8.0, 0.56))
    pinned(loop.alive(sway=0.0, look=1.4), "armR")
    yield loop

    end = side_wall(Clip("lean_side_end", 2.1, side=SIDE, seed=16))
    end.key("hips", (0, base["hips"]), (0.4, (0.1, -0.005, 0.9)), (0.75, (0.045, 0.0, 0.912)), (1.1, (-0.035, 0.0, 0.918)),
            (1.6, (0.005, 0, 0.925)), (2.1, (0, 0, 0.925)))
    end.key("hips_r", (0, base["hips_r"]), (0.6, (4, 2, 2)), (1.1, (0, 0, -3)), (1.6, (0, 0, 0)), (2.1, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.45, (2, 5, 7)), (0.85, (0, 4, 1)), (1.2, (0, 2, -2)), (1.7, (0, 2, 0)), (2.1, (0, 2, 0)))
    end.key("head_r", (0, base["head_r"]), (0.35, (-2, 3, 0)), (0.9, (0, 6, 1)), (1.5, (0, 0, 0)), (2.1, (0, 0, 0)))
    end.key("shrugR", (0, base["shrugR"]), (0.4, (9, 6)), (0.9, (0, 0)), (2.1, (0, 0)))
    crossed_foot(end, 0)
    crossed_foot(end, 0.12)
    end.foot("L", 0.35, -0.02, 0.1, yaw=6, heel=25, lift=0.05, arc=0.02).foot("L", 0.65, -0.1, ANKLE_Y, yaw=9, arc=0.02)
    end.foot("L", 2.1, -0.1, ANKLE_Y, yaw=9)
    end.foot("R", 0, x, y, yaw=yaw).foot("R", 1.0, x, y, yaw=yaw)
    end.foot("R", 1.42, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 2.1, 0.1, -0.056, yaw=-9)
    belt(end, 0)
    belt(end, 0.4)
    hang(end, "L", 0.95, forward=0.1, out=0.12, arc=(-0.03, 0.03, 0))
    pocket(end, 0)
    pocket(end, 0.75)
    hang(end, "R", 1.3, forward=0.1, out=0.1, arc=(0.02, 0.02, 0.04))
    for s in "LR":
        hang(end, s, 1.75)
        hang(end, s, 2.1)
    end.alive(sway=0.0, look=0.8)
    yield end


RAIL, RAIL_TOP = 0.45, 1.15
RAIL_POSE = {"hips": (-0.02, -0.015, 0.908), "hips_r": (0, 15, -1), "chest_r": (0, 29, 1), "head_r": (0, 11, 0),
             "shrugR": (9, 6), "shrugL": (9, 6)}
RAIL_FEET = {"L": (-0.07, -0.2, 8), "R": (-0.1, -0.38, 2)}
RAIL_ELBOW = (0.7, -0.15, -0.75)


def railing(clip):
    color = (0.5, 0.47, 0.42, 1)
    clip.props.append(((0, RAIL + 0.04, RAIL_TOP - 0.03), (2.4, 0.08, 0.06), color))
    post = RAIL_TOP - 0.06
    clip.props.extend((((k, RAIL + 0.04, post / 2), (0.05, 0.05, post), color)) for k in (-0.9, 0.9))
    clip.middle = (0, 0.1, 0.85)
    return clip


def on_rail(clip, side, t, pitch=44, **how):
    """A forearm on the railing, the hand loose on the other side of it."""
    x = rig.sign(side)
    at = {"L": (-0.05, 0.63, RAIL_TOP + 0.08), "R": (0.055, 0.65, RAIL_TOP + 0.088)}[side]
    clip.hand(side, t, "world", at, (-0.75 * x, 0.55, -0.5), (-0.25 * x, -0.45, -0.85),
              poled(pitch, (RAIL_ELBOW[0] * x, *RAIL_ELBOW[1:])), **how)


def holds_rail(clip, side, t, pitch, **how):
    """A hand around the railing."""
    x = rig.sign(side)
    clip.hand(side, t, "world", (0.23 * x, RAIL - 0.03, RAIL_TOP + 0.045), (-0.25 * x, 1, 0.05), (0, -0.05, -1),
              poled(pitch, (0.8 * x, -0.6, -0.5)), **how)


def behind_foot(clip, t, **how):
    x, y, yaw = RAIL_FEET["R"]
    clip.foot("R", t, x, y, yaw=yaw, heel=60, **how)


def lean_rail():
    base = RAIL_POSE
    start = railing(Clip("lean_rail_start", 2.8, seed=17))
    start.key("hips", (0, (0, 0, 0.925)), (0.5, (-0.02, 0.0, 0.922)), (1.1, (0.01, -0.075, 0.91)), (1.9, (-0.015, -0.01, 0.9)),
              (2.8, base["hips"]))
    start.key("hips_r", (0, (0, 0, 0)), (0.6, (0, 4, 0)), (1.2, (0, 9, 0)), (1.9, (0, 16, -1)), (2.8, base["hips_r"]))
    start.key("chest_r", (0, (0, 2, 0)), (0.7, (0, 8, 0)), (1.2, (0, 15, 0)), (1.85, (0, 31, 0)), (2.8, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.35, (0, 24, 0)), (1.2, (0, 28, 0)), (1.8, (0, 24, 0)), (2.5, (0, 9, 0)), (2.8, base["head_r"]))
    for s in "LR":
        start.key("shrug" + s, (0, (0, 0)), (1.2, (1, 4)), (2.2, (11, 6)), (2.8, base["shrug" + s]))
    start.key("kneeR", (0, 0), (1.8, 0), (2.3, -8))
    stand_feet(start, 0)
    start.foot("L", 0.7, -0.1, ANKLE_Y, yaw=9)
    start.foot("L", 1.1, *RAIL_FEET["L"][:2], yaw=8, arc=0.04).foot("L", 2.8, *RAIL_FEET["L"][:2], yaw=8)
    start.foot("R", 1.55, 0.1, -0.056, yaw=-9).foot("R", 1.9, 0.02, -0.24, yaw=-4, heel=35, lift=0.05, arc=0.03)
    behind_foot(start, 2.25, arc=0.01)
    behind_foot(start, 2.8)
    for s, t in (("L", 0.75), ("R", 0.9)):
        hang(start, s, 0)
        hang(start, s, 0.2)
        holds_rail(start, s, t, 11, arc=(0, 0.02, 0.05))
        holds_rail(start, s, t + 0.4, 24)
        on_rail(start, s, t + 1.0, arc=(0, 0, 0.03))
        on_rail(start, s, 2.8)
    start.key("curlL", (0, 0.35), (0.6, 0.2), (0.8, 0.6), (1.3, 0.5), (2, 0.35)).key("curlR", (0, 0.35), (0.7, 0.2), (0.95, 0.6),
              (1.4, 0.5), (2, 0.4))
    start.alive(sway=0.0, look=0.8)
    yield start

    loop = railing(Clip("lean_rail_loop", 20, loop=True, seed=18))
    over = (0.05, -0.02, 0.908)
    loop.key("hips", (0, base["hips"]), (12.0, base["hips"]), (13.4, over), (17.3, over), (18.6, base["hips"]))
    loop.key("hips_r", (0, base["hips_r"]), (12.2, base["hips_r"]), (13.5, (0, 15, 4)), (17.2, (0, 15, 4)), (18.7, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (2.9, base["chest_r"]), (4.0, (-7, 28, 0)), (6.2, (-8, 28, 0)), (7.4, (-2, 30, 1)),
             (8.6, (-3, 33, 3)), (10.8, (-3, 33, 2)), (12.0, (0, 28, 1)), (13.5, (3, 28, -3)), (14.6, (7, 29, -3)), (16.8, (7, 30, -2)),
             (18.7, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (1.4, (4, 17, 0)), (2.9, (-3, 13, 0)), (3.7, (-46, 6, 2)), (4.9, (-58, 5, 3)),
             (6.2, (-54, 7, 3)), (7.2, (-8, 24, 0)), (8.2, (-8, 45, 5)), (9.4, (-9, 49, 6)), (10.7, (-7, 41, 5)), (11.8, (0, 15, 0)),
             (13.4, (6, 14, 0)), (14.3, (36, 26, -2)), (16.0, (28, 31, -2)), (17.0, (14, 24, 0)), (18.6, (0, 9, 0)))
    for s in "LR":
        loop.key("shrug" + s, (0, base["shrug" + s]), (12.0, base["shrug" + s]), (12.8, (12, 6)), (14, base["shrug" + s]))
    loop.key("kneeR", (0, -8), (12.2, -8), (12.8, 2), (17.6, 2), (18.4, -8))
    loop.foot("L", 0, *RAIL_FEET["L"][:2], yaw=8)
    behind_foot(loop, 0)
    behind_foot(loop, 12.2)
    loop.foot("R", 12.8, 0.11, -0.2, yaw=-12, arc=0.05).foot("R", 17.6, 0.11, -0.2, yaw=-12)
    behind_foot(loop, 18.2, arc=0.05)
    on_rail(loop, "L", 0, touch=True)
    on_rail(loop, "R", 0, touch=True)
    on_rail(loop, "R", 7.3, touch=True)
    # The forehead, the eyes, the cheek and the mouth, then the hand sinks back.
    face = [(8.2, (0.05, 0.13, 0.055), (-0.4, 0.05, 0.9)), (8.75, (0.03, 0.135, 0.035), (-0.45, 0.05, 0.85)), (9.2, (0.055, 0.13, 0.05),
            (-0.4, 0.05, 0.9)),
            (9.75, (0.035, 0.135, 0.01), (-0.4, 0.05, 0.9)), (10.5, (0.035, 0.13, -0.05), (-0.45, 0.1, 0.85))]
    for t, at, fingers in face:
        loop.hand("R", t, "head", at, fingers, (-0.1, -1, 0.1), poled(48, (0.75, 0.1, -1)),
                  arc=(0.03, 0, 0.02) if t == 8.2 else (0, 0, 0), touch=t > 8.2)
    on_rail(loop, "R", 11.4, arc=(0.02, 0, 0.03), touch=True)
    loop.key("curlL", (0, 0.35), (5, 0.42), (9, 0.35)).key("curlR", (0, 0.4), (7.4, 0.4), (8.2, 0.22), (10.4, 0.3), (11.4, 0.4))
    loop.alive(sway=0.0, look=1.4, breath=1.2)
    yield loop

    end = railing(Clip("lean_rail_end", 2.4, seed=19))
    end.key("hips", (0, base["hips"]), (0.45, (-0.015, -0.06, 0.908)), (1.0, (0.01, -0.09, 0.912)), (1.6, (0, 0.0, 0.92)),
            (2.4, (0, 0, 0.925)))
    end.key("hips_r", (0, base["hips_r"]), (0.5, (0, 14, 0)), (1.0, (0, 8, 0)), (1.6, (0, 1, 0)), (2.4, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.5, (0, 24, 0)), (1.05, (0, 10, 0)), (1.6, (0, 0, 0)), (2.0, (0, 2, 0)), (2.4, (0, 2, 0)))
    end.key("head_r", (0, base["head_r"]), (0.45, (4, 21, 0)), (1.0, (2, 15, 0)), (1.6, (0, 0, 0)), (2.4, (0, 0, 0)))
    for s in "LR":
        end.key("shrug" + s, (0, base["shrug" + s]), (0.7, (8, 6)), (1.3, (0, 0)), (2.4, (0, 0)))
    end.key("kneeR", (0, -8), (0.6, 0), (2.4, 0))
    behind_foot(end, 0)
    behind_foot(end, 0.25)
    end.foot("R", 0.75, 0.1, -0.16, yaw=-9, arc=0.04).foot("R", 1.55, 0.1, -0.16, yaw=-9).foot("R", 1.85, 0.1, -0.056, yaw=-9, arc=0.03)
    end.foot("R", 2.4, 0.1, -0.056, yaw=-9)
    end.foot("L", 0, *RAIL_FEET["L"][:2], yaw=8).foot("L", 1.0, *RAIL_FEET["L"][:2], yaw=8).foot("L", 1.45, -0.1, ANKLE_Y, yaw=9, arc=0.04)
    end.foot("L", 2.4, -0.1, ANKLE_Y, yaw=9)
    for s, t in (("L", 0.45), ("R", 0.55)):
        on_rail(end, s, 0)
        holds_rail(end, s, t, 38, arc=(0, 0, 0.04))
        holds_rail(end, s, 2 * t + 0.1, 16)
        hang(end, s, 2 * t + 0.7, forward=0.1)
        hang(end, s, 2.2)
        hang(end, s, 2.4)
    end.key("curlL", (0, 0.35), (0.45, 0.6), (1.0, 0.5), (1.3, 0.3)).key("curlR", (0, 0.4), (0.55, 0.6), (1.2, 0.5), (1.5, 0.3))
    end.alive(sway=0.0, look=0.8)
    yield end


CLIPS = (lean_back, lean_side, lean_rail)
