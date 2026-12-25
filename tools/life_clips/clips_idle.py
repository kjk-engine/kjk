"""Standing with nothing to do: looking around, waiting with the arms
crossed or the hands on the hips, a stretch, a look at the wrist. Sheets:
sheets/idle.md."""
import numpy as np

import rig
from motion import Clip, ease
from poses import crossed, hang, stand_feet
from rig import sign, unit

# ---- helpers, for clips_working too ----------------------------------------


def quiet(clip, sway=0.006, look=1.6, breath=1.0, fade=0.5):
    """`clip.alive`, but the small movements are zero where the clip meets
    another one: at both ends of a clip that plays once, and at the first
    moment of a loop. So a start's last pose is the loop's first."""
    before = {track: len(more) for track, more in clip.added.items()}
    clip.alive(sway=sway, look=look, breath=breath)
    window = ease(clip.t / fade) * ease((clip.length - clip.t) / fade)
    for track, more in clip.added.items():
        for n in range(before.get(track, 0), len(more)):
            more[n] = more[n] - more[n][0] if clip.loop else more[n] * window[:, None]
    return clip


def at(clip, t, pose, *also):
    """Keys of the hips, chest and head at `t` from a table of them; `also`
    are further times at which the pose is the same."""
    for name, value in pose.items():
        clip.tracks[name] = [k for k in clip.tracks[name] if k[0] != t] + [(u, value) for u in (t, *also)]


def stands(clip, t, *also):
    """The pose of a person who stands at ease, with the hands loose."""
    at(clip, t, {"hips": (0, 0, 0.925), "hips_r": (0, 0, 0), "chest_r": (0, 2, 0), "head_r": (0, 0, 0)}, *also)
    for u in (t, *also):
        stand_feet(clip, u)
        for s in "LR":
            hang(clip, s, u)


def shift(clip, *keys):
    """The body's weight, keys (time, -1 all on the left foot to 1 all on
    the right): the hips go over that foot, the other side of them drops and
    the chest leans back over it."""
    clip.add("hips", *[(t, (0.035 * w, 0, -0.004 * abs(w))) for t, w in keys])
    clip.add("hips_r", *[(t, (2.0 * w, 0, -3.2 * w)) for t, w in keys])
    clip.add("chest_r", *[(t, (-2.0 * w, 0, 4.2 * w)) for t, w in keys])
    return clip


def fingertips(point, fingers, palm):
    """The wrist of a loosely bent hand whose fingertips are at `point`."""
    f = unit(fingers)
    p = np.asarray(palm, float)
    p = unit(p - np.dot(p, f) * f)
    return np.asarray(point, float) - 0.13 * f - 0.055 * p, f, p


def from_hand(side, fingers, palm, *ways):
    """Directions as the hand of `side` has them, for the spaces `handL` and
    `handR`, when that hand points with `fingers` and `palm`."""
    turn = rig.mul(rig.hand_axes(np.array([fingers], float), np.array([palm], float)), rig.conj(rig.rest_hand(side)))
    return [rig.rot(rig.conj(turn), np.array([way], float))[0] for way in ways]


def small_of_back(clip, side, t, **how):
    """The palm on the back of the hip, the fingers down and in."""
    s = sign(side)
    clip.hand(side, t, "hips", (0.135 * s, -0.15, 0.11), (-0.4 * s, 0.1, -1), (0, 1, 0.1), (s, -0.55, -0.1), **how)


# ---- clips -----------------------------------------------------------------


def look_around():
    clip = Clip("look_around", 16, loop=True, seed=91)
    stands(clip, 0)
    at(clip, 15.2, {"hips": (0, 0, 0.925), "hips_r": (0, 0, 0), "chest_r": (0, 2, 0), "head_r": (0, 0, 0)})
    shift(clip, (0, 0), (0.5, 0), (1.7, 0.85), (5.7, 0.95), (7.0, -0.8), (11.9, -0.95), (13.3, 0.25), (15.2, 0))
    # The eyes lead: the head turns first, the chest follows and the hips last.
    clip.tracks["head_r"] += [(1.1, (3, 2, 0)), (1.9, (44, 3, 2)), (2.7, (37, 1, 2)), (4.0, (41, 3, 2)), (4.8, (12, 12, 0)), (5.5, (6, 32, 0)),
                              (6.6, (2, 29, 0)), (7.6, (-26, -14, -3)), (8.5, (-30, -21, -4)), (10.0, (14, -17, 3)), (10.5, (13, -13, 3)),
                              (11.3, (-43, 4, -2)), (12.2, (-49, 6, -2)), (13.6, (-40, 4, -2)), (14.4, (-6, 5, 0))]
    clip.tracks["chest_r"] += [(1.4, (0, 2, 0)), (2.6, (14, 2, 0)), (4.2, (14, 3, 0)), (5.6, (3, 6, 0)), (6.6, (0, 6, 0)), (8.4, (-9, -4, 0)),
                               (10.3, (3, -2, 0)), (11.8, (-16, 2, 0)), (13.7, (-14, 3, 0)), (14.8, (0, 3, 0))]
    clip.tracks["hips_r"] += [(1.8, (0, 0, 0)), (3.0, (5, 0, 0)), (4.4, (5, 0, 0)), (6.0, (0, 0, 0)), (11.4, (0, 0, 0)), (12.4, (-6, 0, 0)),
                              (13.8, (-5, 0, 0))]
    # When the weight goes to the left foot, the right one finds a new place.
    aside = (0.17, -0.02)
    stand_feet(clip, 6.7, "R")
    clip.foot("R", 7.1, *aside, yaw=-24, arc=0.03).foot("R", 13.2, *aside, yaw=-24)
    stand_feet(clip, 13.65, "R", arc=0.03)
    # The arms hang and swing a little with the turns; the fingers are never still for long.
    for s, places in (("L", ((2.4, 0.02, 0.08), (5.8, 0.08, 0.07), (8.0, 0.04, 0.09), (12.4, 0.09, 0.06))),
                      ("R", ((1.6, 0.05, 0.06), (7.0, 0.07, 0.08), (8.2, 0.02, 0.08), (12.0, 0.0, 0.09)))):
        for t, forward, out in places:
            hang(clip, s, t, forward=forward, out=out)
        hang(clip, s, 15.2)
    # The right hand rests on the hip that carries the body, and later the left one rubs the neck.
    on_hip(clip, "R", 2.7, arc=(0.09, 0.02, 0))
    on_hip(clip, "R", 6.1)
    for n, slide in enumerate((0.0, 0.03, 0.004, 0.034, 0.0)):
        clip.hand("L", 9.1 + 0.4 * n, "head", (-0.075, -0.115 - slide * 0.3, -0.005 + slide), (0.85, -0.3, 0.35), (0.25, 1, -0.1), (-1, 0.7, -1.5),
                  arc=(-0.16, 0.1, 0) if n == 0 else (0, 0, 0), touch=True)
    clip.key("curlL", (0, 0.35), (3, 0.42), (6, 0.3), (6.5, 0.6), (7.0, 0.32), (9.0, 0.45), (10.8, 0.45), (12, 0.4))
    clip.key("curlR", (0, 0.35), (2.7, 0.3), (6.1, 0.3), (9, 0.42), (12.3, 0.55), (12.8, 0.3))
    # One deep breath through the nose, as people take when nothing happens.
    for s in "LR":
        clip.key("shrug" + s, (0, (0, 0)), (13.4, (0, 0)), (14.3, (5, -2)), (15.3, (0, 0)))
    clip.add("chest_r", (0, (0, 0, 0)), (13.4, (0, 0, 0)), (14.3, (0, -4, 0)), (15.3, (0, 0, 0)))
    yield quiet(clip, sway=0.004, look=1.2)


WAITING = {"hips": (0, 0.0, 0.925), "hips_r": (0, -1, 0), "chest_r": (0, 0, 0), "head_r": (3, 3, 0)}


def cross(clip, t, **how):
    """The arms cross: the left one first, the right one over it."""
    clip.hand("L", t - 0.45, "chest", (-0.08, 0.27, -0.16), (0.7, 0.5, 0.2), (0.4, -1, 0), (-0.7, 0, -1))
    clip.hand("R", t - 0.38, "chest", (0.1, 0.3, -0.12), (-0.7, 0.5, 0.3), (-0.4, -1, 0), (0.7, 0, -1))
    crossed(clip, t, touch=True)


def wait_crossed():
    start = Clip("wait_crossed_start", 1.6, seed=92)
    stands(start, 0)
    at(start, 0.35, {"head_r": (0, 10, 0), "chest_r": (0, 4, 0)})
    at(start, 1.1, WAITING, 1.6)
    stand_feet(start, 1.6)
    for s in "LR":
        hang(start, s, 0.15)
        start.key("shrug" + s, (0, (0, 0)), (0.7, (3, 6)), (1.1, (1, 6)))
    cross(start, 1.05)
    crossed(start, 1.6, touch=True)
    yield quiet(start, sway=0.0, look=0.7)

    loop = Clip("wait_crossed_loop", 17, loop=True, seed=93)
    at(loop, 0, WAITING)
    at(loop, 16.0, WAITING)
    stand_feet(loop, 0)
    shift(loop, (0, 0), (0.4, 0), (1.5, 0.9), (7.4, 1.0), (8.6, -0.8), (13.6, -0.9), (15.0, 0.2), (16.2, 0))
    loop.tracks["head_r"] += [(1.4, (4, 2, 0)), (2.2, (-34, 3, -2)), (3.4, (-40, 2, -3)), (4.6, (-33, 4, -2)), (5.3, (-2, 24, 0)), (6.8, (2, 27, 4)),
                              (7.6, (4, 4, 0)), (9.4, (27, -3, 5)), (11.3, (32, -1, 6)), (12.1, (8, 2, 0)), (12.9, (2, -8, 0)), (13.8,
                                                                                                                                 (-6, 14,
                                                                                                                                  -7)),
                                                                                                                                  (15.0, (0, 6, 0))]
    loop.tracks["chest_r"] += [(1.8, (0, 0, 0)), (3.0, (-9, 1, 0)), (4.8, (-8, 1, 0)), (6.0, (0, 5, 0)), (7.6, (0, 1, 0)),
                               (9.9, (8, -2, 0)), (11.5, (8, -1, 0)),
                               (12.9, (0, -5, 0)), (13.8, (-1, 5, 0)), (14.8, (0, 3, 0))]
    # The left heel taps while the weight is on the right foot, then the foot goes further out.
    stand_feet(loop, 4.9, "L")
    for t, heel in ((5.05, 11), (5.25, 0), (5.42, 12), (5.64, 0), (5.95, 10), (6.2, 0)):
        stand_feet(loop, t, "L", heel=heel)
    stand_feet(loop, 8.3, "R")
    loop.foot("R", 8.75, 0.18, -0.02, yaw=-26, arc=0.03).foot("R", 14.6, 0.18, -0.02, yaw=-26)
    stand_feet(loop, 15.05, "R", arc=0.03)
    # A sigh: the shoulders go up with the breath and fall.
    for s in "LR":
        loop.key("shrug" + s, (0, (1, 6)), (12.0, (1, 6)), (12.9, (9, 3)), (13.7, (-1, 8)), (14.8, (1, 6)))
    crossed(loop, 0, touch=True)
    loop.key("curlR", (0, 0.35), (9.6, 0.35), (9.75, 0.2), (9.9, 0.36), (10.05, 0.2), (10.25, 0.36), (10.8, 0.22), (11, 0.35)).key("curlL",
                                                                                                                                   (0, 0.35))
    loop.sound(5.25, "step").sound(5.64, "step").sound(13.0, "sigh")
    yield quiet(loop, sway=0.004, look=1.2)

    end = Clip("wait_crossed_end", 1.4, seed=94)
    at(end, 0, WAITING)
    at(end, 0.4, {"head_r": (0, 8, 0), "chest_r": (0, 4, 0)})
    stands(end, 1.1, 1.4)
    stand_feet(end, 0)
    crossed(end, 0, touch=True)
    crossed(end, 0.1)
    for s, t in (("R", 0.38), ("L", 0.5)):
        x = sign(s)
        end.hand(s, t, "chest", (0.17 * x, 0.27, -0.23), (-0.3 * x, 0.8, -0.4), (-0.6 * x, -0.6, -0.3), (0.7 * x, -0.4, -1))
        hang(end, s, t + 0.42, forward=0.09)
        end.key("shrug" + s, (0, (1, 6)), (0.9, (0, 0)))
    yield quiet(end, sway=0.0, look=0.7)


JUDGING = {"hips": (0, 0.015, 0.925), "hips_r": (0, -2, 0), "chest_r": (0, 3, 0), "head_r": (0, 12, 0)}
SURE_FEET = {"L": (-0.14, -0.03, 14), "R": (0.14, -0.05, -16)}


def on_hip(clip, side, t, **how):
    """The hand on the hip bone, the fingers ahead, the elbow out."""
    s = sign(side)
    clip.hand(side, t, "hips", (0.19 * s, -0.03, 0.115), (-0.45 * s, 0.8, -0.5), (-0.8 * s, -0.2, -0.65), (s, -0.5, 0.05), touch=True, **how)


def sure_feet(clip, t, sides="LR", **how):
    for s in sides:
        x, y, yaw = SURE_FEET[s]
        clip.foot(s, t, x, y, yaw=yaw, **how)


def hands_hips():
    start = Clip("hands_hips_start", 1.5, seed=95)
    stands(start, 0)
    at(start, 1.05, JUDGING, 1.5)
    stand_feet(start, 0.2, "L")
    sure_feet(start, 0.5, "L", arc=0.03)
    stand_feet(start, 0.55, "R")
    sure_feet(start, 0.85, "R", arc=0.03)
    sure_feet(start, 1.5)
    for s, t in (("L", 0.85), ("R", 1.0)):
        hang(start, s, 0.2)
        on_hip(start, s, t, arc=(0.09 * sign(s), 0.02, 0))
        on_hip(start, s, 1.5)
        start.key("curl" + s, (0, 0.35), (t, 0.3)).key("shrug" + s, (0, (0, 0)), (t, (3, -3)))
    yield quiet(start, sway=0.0, look=0.7)

    loop = Clip("hands_hips_loop", 15, loop=True, seed=96)
    at(loop, 0, JUDGING)
    at(loop, 14.0, JUDGING)
    sure_feet(loop, 0)
    shift(loop, (0, 0), (0.5, 0), (1.6, -0.8), (5.0, -0.8), (6.2, 0.7), (11.2, 0.8), (12.8, 0), (14.2, 0))
    # It looks the thing over from one side to the other, leans aside to see behind it, and thinks.
    loop.tracks["head_r"] += [(1.2, (24, 14, 0)), (2.4, (28, 19, 3)), (3.2, (2, 25, 0)), (4.5, (-24, 20, -2)), (5.3, (-29, 16, -4)),
                              (6.6, (-12, 15, -13)), (7.7, (-9, 18, -15)),
                              (8.6, (3, 26, 0)), (9.6, (4, 32, 5)), (10.9, (2, 30, 4)), (11.7, (0, 2, 0)), (12.4, (0, 9, 0)), (12.9,
                                                                                                                               (0, 3, 0)),
                                                                                                                               (13.4, (0, 12, 0))]
    loop.tracks["chest_r"] += [(1.6, (7, 3, 0)), (2.8, (7, 4, 0)), (4.6, (-7, 5, 0)), (5.4, (-8, 5, 0)), (6.9, (-6, 8, -9)),
                               (7.8, (-6, 8, -9)), (9.0, (0, 4, 0)), (11.0, (0, 4, 0)),
                               (11.9, (0, -1, 0))]
    loop.tracks["hips_r"] += [(6.0, (0, -2, 0)), (7.0, (0, 5, -2)), (7.8, (0, 5, -2)), (9.0, (0, -2, 0))]
    on_hip(loop, "L", 0)
    on_hip(loop, "R", 0)
    on_hip(loop, "R", 8.2)
    # The right hand scratches the back of the head and goes back to the hip.
    for n, (t, slide) in enumerate(((9.1, 0.0), (9.35, 0.03), (9.55, 0.0), (9.8, 0.035), (10.0, 0.005), (10.45, 0.03), (10.7, 0.0))):
        loop.hand("R", t, "head", (0.1, -0.115 - slide * 0.3, 0.02 + slide), (-0.7, -0.15, 0.7), (-0.35, 0.9, -0.1), (0.8, 0.45, 0.1),
                  arc=(0.16, 0.1, 0) if n == 0 else (0, 0, 0), touch=n > 0)
    on_hip(loop, "R", 11.7, arc=(0.16, 0.06, 0))
    loop.key("curlL", (0, 0.3), (5, 0.25), (9, 0.35)).key("curlR", (0, 0.3), (8.3, 0.3), (9.0, 0.5), (10.7, 0.5), (11.5, 0.3))
    for s in "LR":
        loop.key("shrug" + s, (0, (3, -3)))
    yield quiet(loop, sway=0.004, look=1.2)

    end = Clip("hands_hips_end", 1.4, seed=97)
    at(end, 0, JUDGING)
    at(end, 0.35, {"head_r": (0, 15, 0)})
    stands(end, 1.1, 1.4)
    sure_feet(end, 0)
    sure_feet(end, 0.35, "R")
    stand_feet(end, 0.65, "R", arc=0.03)
    sure_feet(end, 0.7, "L")
    stand_feet(end, 1.0, "L", arc=0.03)
    for s, t in (("R", 0.12), ("L", 0.22)):
        on_hip(end, s, 0)
        on_hip(end, s, t)
        hang(end, s, t + 0.55, forward=0.08, arc=(0.06 * sign(s), 0.02, 0))
        end.key("curl" + s, (0, 0.3), (0.7, 0.35)).key("shrug" + s, (0, (3, -3)), (0.8, (0, 0)))
    yield quiet(end, sway=0.0, look=0.7)


def stretch():
    clip = Clip("stretch", 7.0, seed=98)
    stands(clip, 0)
    at(clip, 0.5, {"hips": (0.01, -0.01, 0.92), "chest_r": (0, 8, 0), "head_r": (0, 18, 0)})
    # The back bends over the hands, a little further with the breath.
    at(clip, 1.7, {"hips": (0.012, 0.07, 0.91), "hips_r": (0, -8, 1), "chest_r": (0, -13, 2), "head_r": (0, -24, 3)})
    at(clip, 2.6, {"hips": (0.012, 0.085, 0.905), "hips_r": (0, -10, 1), "chest_r": (0, -17, 1), "head_r": (0, -32, 0)}, 2.8)
    at(clip, 3.6, {"hips": (0, 0.0, 0.922), "hips_r": (0, 1, 0), "chest_r": (0, 6, 0), "head_r": (0, 16, 0)}, 3.8)
    # The neck: slowly to the left, around, and to the right.
    clip.tracks["head_r"] += [(4.4, (4, 14, -26)), (4.75, (4, 16, -28)), (5.2, (0, 27, -6)), (5.7, (-5, 15, 25)), (6.0, (-5, 13, 26))]
    clip.tracks["chest_r"] += [(4.5, (0, 4, -3)), (5.8, (0, 4, 3))]
    stands(clip, 6.7, 7.0)
    stand_feet(clip, 7.0)
    shift(clip, (0, 0), (3.6, 0), (4.6, 0.5), (5.8, -0.3), (6.6, 0))
    for s, early in (("L", 0.0), ("R", 0.12)):
        hang(clip, s, 0.3 + early)
        small_of_back(clip, s, 1.15 + early, arc=(0.13 * sign(s), 0, 0), touch=True)
        small_of_back(clip, s, 3.15 - early, touch=True)
        hang(clip, s, 3.95 - early, forward=0.08, arc=(0.09 * sign(s), 0, 0))
        clip.key("curl" + s, (0, 0.35), (1.1, 0.2), (3.1, 0.2), (3.8, 0.4), (4.6, 0.25), (6, 0.35))
        # The shoulders draw back with the bend and roll at the end.
        clip.key("shrug" + s, (0, (0, 0)), (1.2, (4, -6)), (2.6, (5, -13)), (3.6, (0, 0)), (5.9, (0, 0)), (6.15, (8, 5)), (6.4, (7, -8)),
                 (6.7, (0, 0)))
    clip.sound(2.5, "groan")
    yield quiet(clip, sway=0.0, look=0.8)


# The left forearm before the chest, its back up toward the eyes.
FOREARM = {"fingers": (1, 0.1, 0.12), "palm": (0.1, 0.6, -0.8)}


def on_device(clip, t, off=0.0, along=0.0, **how):
    """The right fingertips on the device at the left wrist's back."""
    turned = from_hand("L", FOREARM["fingers"], FOREARM["palm"], (-0.55, 0.5, -0.7), (-0.25, -0.6, -0.7))
    clip.hand("R", t, "handL", *fingertips((0.055 + along, 0.0, 0.04 + off), *turned), (0.8, -0.3, -0.7), **how)


def check_wrist():
    clip = Clip("check_wrist", 4.8, seed=99)
    stands(clip, 0)
    at(clip, 0.9, {"hips": (0.0, 0, 0.923), "hips_r": (0, 0, 0), "chest_r": (3, 5, 0), "head_r": (6, 34, -2)}, 1.8)
    at(clip, 2.7, {"chest_r": (3, 7, 0), "head_r": (6, 38, 3)}, 3.0)
    stands(clip, 4.35, 4.8)
    shift(clip, (0, 0), (0.3, 0), (1.3, 0.6), (3.2, 0.6), (4.3, 0))
    hang(clip, "L", 0.2)
    hang(clip, "R", 0.75)
    for t in (0.95, 3.25):
        clip.hand("L", t, "chest", (0.03, 0.27, -0.06), FOREARM["fingers"], FOREARM["palm"], (-0.75, -0.2, -0.75),
                  arc=(-0.05, 0.06, 0) if t < 1 else (0, 0, 0))
    on_device(clip, 1.45, off=0.04, arc=(0.03, 0.05, 0))
    for t, along in ((1.72, 0.0), (2.0, 0.01), (2.75, -0.01)):
        on_device(clip, t, along=along)
        on_device(clip, t + 0.12, off=0.025, along=along)
        clip.sound(t, "beep")
    on_device(clip, 2.62, off=0.03)
    on_device(clip, 3.0, off=0.05)
    hang(clip, "R", 3.7, forward=0.08, arc=(0.04, 0.04, 0))
    hang(clip, "L", 4.05, forward=0.08, arc=(-0.05, 0.05, 0))
    clip.key("curlL", (0, 0.35), (0.9, 0.5), (3.3, 0.5), (4.0, 0.35)).key("curlR", (0, 0.35), (1.4, 0.45), (3.1, 0.45), (3.7, 0.35))
    yield quiet(clip, sway=0.0, look=0.8)


CLIPS = (look_around, wait_crossed, hands_hips, stretch, check_wrist)
