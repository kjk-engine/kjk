"""Work: repairing something low on one knee or standing at a wall panel,
typing at a console, sweeping, moving crates and checking a shelf. Sheets:
sheets/working.md."""
import numpy as np

import rig
from clips_idle import at, fingertips, from_hand, on_hip, quiet, shift, small_of_back, stands
from clips_moving import turnings
from motion import FPS, Clip, curve, ease
from poses import ANKLE_Y, hang, stand_feet
from rig import sign, unit

# ---- helpers ---------------------------------------------------------------


def follow(clip, side, start, stop, place, elbow=None, space="world", touch=True):
    """A hand on a path: one key for every frame, `place(t)` says where the
    wrist is, where the fingers point and where the palm faces."""
    for t in clip.t[(clip.t >= start - 1e-6) & (clip.t <= stop + 1e-6)]:
        clip.hand(side, t, space, *place(t), elbow, touch=touch)
    return clip


def track(*keys):
    """A smooth function of time through `keys` (time, value)."""
    keys = list(keys)
    return lambda t: curve(np.array([t]), keys)[0]


def gripped(side, point, thumb, fingers):
    """The wrist of a fist around a handle: `point` is the middle of the
    handle in the fist, `thumb` the way the thumb's side of the handle
    points, `fingers` roughly where the fingers point."""
    u = unit(thumb)
    f = np.asarray(fingers, float)
    f = unit(f - np.dot(f, u) * u)
    palm = np.cross(u, f) * sign(side)
    return np.asarray(point, float) - 0.075 * f - 0.035 * palm, f, palm


def flat(clip, side, t, x, z, face, **how):
    """The palm on an upright face ahead at y = `face`."""
    s = sign(side)
    clip.hand(side, t, "world", (x, face - 0.045, z), (-0.35 * s, 0.25, 1), (0, 1, -0.25),
              (0.8 * s, -0.5, -0.8), **how)


# How far the wrench's jaws are from the middle of the fist.
JAWS = 0.17


def on_bolt(bolt, angle, off=0.0):
    """The right fist on a wrench whose jaws sit on `bolt`, on a face ahead.
    `angle` is how far (degrees) the handle hangs under the level line to
    the right, `off` how far it is drawn off the bolt."""
    a = np.radians(float(angle))
    way = np.array([np.cos(a), 0, -np.sin(a)])
    return gripped("R", np.asarray(bolt, float) + JAWS * way - [0, 0.012 + float(off), 0], -way, (-0.15, 1, 0.12))


def turn_bolt(clip, start, bolt, strokes, last, pull=1.0):
    """Turns a bolt with a wrench. `strokes` are (seconds before it, seconds
    of the pull, angle from, angle to, seconds back); each begins slowly, as
    the bolt gives way, and the wrench is lifted off to go back. `last` is
    (time, angle) of where the hand waits then. `pull` is how much the chest
    goes with it."""
    angle, off, body = [(start, strokes[0][2])], [(start, 0)], [(start, 0)]
    t = start
    for n, (wait, seconds, a, b, back) in enumerate(strokes):
        t += wait
        angle += [(t, a), (t + 0.4 * seconds, a + 0.14 * (b - a)), (t + seconds, b)]
        body += [(t, 0), (t + 0.35 * seconds, -0.5), (t + seconds, 1)]
        t += seconds
        after = strokes[n + 1][2] if n + 1 < len(strokes) else last[1]
        if back:
            off += [(t + 0.05, 0), (t + 0.05 + back / 2, 0.03), (t + 0.05 + back, 0)]
            t += 0.05 + back
        else:
            t = last[0]
        angle.append((t, after))
        body.append((t, 0))
    angle.append(last)
    angle_at, away = track(*angle), track(*off, (last[0] + 0.01, 0))
    follow(clip, "R", start, last[0], lambda t: on_bolt(bolt, angle_at(t)[0], away(t)[0]), elbow=(0.75, -0.55, -0.6))
    clip.add("chest_r", (0, (0, 0, 0)), *[(t, (-2.0 * b * pull, 2.4 * b * pull, 2.6 * b * pull)) for t, b in body],
             (last[0] + 0.1, (0, 0, 0)))
    clip.add("shrugR", (0, (0, 0)), *[(t, (-2.5 * b * pull, 2 * b * pull)) for t, b in body], (last[0] + 0.1, (0, 0)))


# ---- on one knee -----------------------------------------------------------

# The kneeling knee is the right one. The machine stands 0.54 m ahead.
KNEE = (0.13, -0.08)
KNEEL_FEET = {"L": (-0.13, 0.24, 12), "R": (0.13, KNEE[1] - 0.545, -6)}
KNEEL_HIPS = (0.02, 0.02, 0.45)
KNEEL = {"hips_r": (4, 14, 0), "chest_r": (0, 24, 0), "head_r": (0, 38, 3)}
MACHINE = 0.54
HIGH, LOW = (0.0, MACHINE, 0.63), (0.05, MACHINE, 0.5)
# On top of the raised thigh, and on the front of the other one by the hip.
ON_KNEE = ("kneeL", (0.0, -0.11, 0.075), (0.4, 1, -0.15), (0, -0.1, -1), (-0.8, 0, -0.6))
ON_THIGH = ("thighR", (0.07, 0.12, 0.01), (-0.45, 0.15, -1), (-0.3, -1, 0), (0.9, -0.6, -0.4))


def machine(clip):
    clip.hold("R", "wrench")
    clip.props.append(((0, MACHINE + 0.2, 0.42), (0.9, 0.4, 0.84), (0.3, 0.38, 0.36, 1)))
    for x, y, z in (HIGH, LOW):
        clip.props.append(((x, y - 0.004, z), (0.03, 0.03, 0.03), (0.75, 0.6, 0.2, 1)))
    clip.middle, clip.far = (0, 0.05, 0.6), 3.4
    return clip


def knelt(clip, t):
    clip.foot("L", t, *KNEEL_FEET["L"][:2], yaw=12)
    clip.foot("R", t, *KNEEL_FEET["R"][:2], yaw=-6, heel=58, arc=0.02)


def waits(clip, t, angle=8, **how):
    """The right hand with the wrench on the upper bolt."""
    clip.hand("R", t, "world", *on_bolt(HIGH, angle), (0.75, -0.55, -0.6), touch=True, **how)


def kneels_down(clip):
    """The body of somebody who goes down on the right knee, in 2.2 seconds."""
    clip.key("hips", (0, (0, 0, 0.925)), (0.3, (0.005, 0, 0.92)), (0.9, (0.0, 0.02, 0.76)), (1.45, (0.02, 0.0, 0.47)),
              (2.2, KNEEL_HIPS), (2.6, KNEEL_HIPS))
    clip.key("hips_r", (0, (0, 0, 0)), (0.5, (0, 10, 0)), (1.0, (0, 26, 0)), (1.5, (0, 20, 0)), (2.2, KNEEL["hips_r"]), (2.6, KNEEL["hips_r"]))
    clip.key("chest_r", (0, (0, 2, 0)), (0.45, (0, 12, 0)), (1.0, (0, 24, 0)), (1.5, (0, 22, 0)), (2.2, KNEEL["chest_r"]), (2.6, KNEEL["chest_r"]))
    clip.key("head_r", (0, (0, 0, 0)), (0.3, (0, 24, 0)), (0.9, (-6, 44, 0)), (1.4, (-4, 42, 0)), (2.2, KNEEL["head_r"]), (2.6, KNEEL["head_r"]))
    clip.key("kneeL", (0, 0), (1.4, 12)).key("kneeR", (0, 0), (1.4, 4))
    clip.kneel("R", *KNEE, (0, 0), (1.05, 0), (1.45, 1), (2.6, 1))
    stand_feet(clip, 0)
    clip.foot("L", 0.2, -0.1, ANKLE_Y, yaw=9).foot("L", 0.62, *KNEEL_FEET["L"][:2], yaw=12, arc=0.06)
    clip.foot("R", 0.55, 0.1, -0.056, yaw=-9).foot("R", 1.35, *KNEEL_FEET["R"][:2], yaw=-6, heel=58, arc=0.02)
    knelt(clip, 2.6)
    for s in "LR":
        hang(clip, s, 0)
        hang(clip, s, 0.4)


def rises(clip):
    """The body of somebody who gets up from the right knee, in 1.6 seconds."""
    clip.key("hips", (0, KNEEL_HIPS), (0.35, (0.0, 0.01, 0.47)), (0.7, (-0.02, 0.05, 0.62)), (1.1, (0, 0.03, 0.84)), (1.45, (0, 0.0, 0.915)),
            (2.0, (0, 0, 0.925)))
    clip.key("hips_r", (0, KNEEL["hips_r"]), (0.45, (0, 22, 0)), (0.8, (0, 27, 0)), (1.3, (0, 8, 0)), (1.65, (0, 0, 0)), (2.0, (0, 0, 0)))
    clip.key("chest_r", (0, KNEEL["chest_r"]), (0.55, (0, 17, 0)), (0.9, (0, 15, 0)), (1.45, (0, -2, 0)), (2.0, (0, 2, 0)))
    clip.key("head_r", (0, KNEEL["head_r"]), (0.4, (0, 24, 0)), (0.9, (0, 12, 0)), (1.4, (0, 0, 0)), (2.0, (0, 0, 0)))
    clip.key("kneeL", (0, 12), (1.2, 0)).key("kneeR", (0, 4), (1.2, 0))
    clip.kneel("R", *KNEE, (0, 1), (0.3, 1), (0.6, 0), (2.0, 0))
    knelt(clip, 0)
    clip.foot("R", 0.45, *KNEEL_FEET["R"][:2], yaw=-6, heel=58).foot("R", 1.15, 0.1, -0.056, yaw=-9, arc=0.07).foot("R", 2.0, 0.1, -0.056, yaw=-9)
    clip.foot("L", 1.15, *KNEEL_FEET["L"][:2], yaw=12).foot("L", 1.55, -0.1, ANKLE_Y, yaw=9, arc=0.05).foot("L", 2.0, -0.1, ANKLE_Y, yaw=9)


def repair():
    start = machine(Clip("kneel_repair_start", 2.6, seed=31))
    kneels_down(start)
    start.hand("L", 1.2, *ON_KNEE, touch=True)
    start.hand("L", 1.65, *ON_KNEE, touch=True)
    flat(start, "L", 2.2, -0.17, 0.6, MACHINE, arc=(-0.03, -0.05, 0.05), touch=True)
    flat(start, "L", 2.6, -0.17, 0.6, MACHINE, touch=True)
    start.hand("R", 1.0, "free", (0.12, 0.2, -0.46), (0, 0.5, -1), (-1, 0, 0), (0.7, -1, 0))
    start.hand("R", 1.4, "free", (0.08, 0.22, -0.42), (0, 0.6, -0.8), (-1, 0, 0), (0.7, -1, 0))
    waits(start, 2.15, arc=(0.03, -0.05, 0.02))
    waits(start, 2.6)
    start.key("curlR", (0, 0.7), (1.6, 0.75), (2.1, 0.88)).key("curlL", (0, 0.35), (1.1, 0.25), (1.7, 0.25), (2.2, 0.15))
    start.sound(1.45, "knee").sound(2.15, "tool")
    yield quiet(start, sway=0, look=0.7)

    loop = machine(Clip("kneel_repair_loop", 20, loop=True, seed=32))
    loop.key("hips", (0, KNEEL_HIPS), (6.2, KNEEL_HIPS), (7.6, (0.02, -0.02, 0.45)), (9.4, (0.03, -0.03, 0.45)),
             (10.6, (0.06, -0.24, 0.45)), (11.25, (0.06, -0.24, 0.45)), (11.8, (0.04, -0.17, 0.45)),
             (12.5, (0.02, 0.0, 0.45)), (13.2, (0.02, 0.01, 0.45)), (15.4, (0.01, 0.01, 0.45)), (17, (0.02, -0.01, 0.45)),
             (18.6, KNEEL_HIPS))
    loop.key("hips_r", (0, KNEEL["hips_r"]), (6.2, (4, 14, 0)), (7.5, (-8, 4, 0)), (9.6, (-8, 5, 0)), (10.7, (-18, 46, 0)), (11.25, (-18, 46, 0)),
             (12.0, (4, 22, 2)), (15.3, (6, 22, 2)), (17, (4, 6, 0)), (19.2, KNEEL["hips_r"]))
    loop.key("chest_r", (0, KNEEL["chest_r"]), (3.2, (3, 26, 2)), (6.2, (0, 24, 0)), (7.6, (-14, 8, 0)), (9.4, (-12, 9, 0)),
             (10.8, (30, 46, 0)), (11.2, (30, 46, 0)), (11.9, (8, 24, 6)), (12.9, (8, 30, 8)), (15.2, (7, 31, 9)), (16.8, (0, 8, 0)), (18.0,
                                                                                                                                       (0, 12, 0)),
             (19.2, KNEEL["chest_r"]))
    loop.key("head_r", (0, KNEEL["head_r"]), (2, (2, 40, -3)), (3.8, (6, 38, 6)), (5.9, (0, 38, 0)), (7.1, (-40, 6, 0)), (9.3, (-46, 5, -2)),
             (10.2, (-24, 50, 4)), (11.2, (-20, 66, 8)), (12.2, (6, 50, 14)), (13.6, (10, 52, 17)), (15.2, (6, 48, 12)), (16.6, (0, 24, 0)),
             (18, (-4, 30, -5)), (19.2, KNEEL["head_r"]))
    loop.key("kneeL", (0, 12)).key("kneeR", (0, 4))
    loop.kneel("R", *KNEE, (0, 1))
    knelt(loop, 0)
    # Five uneven strokes with the wrench. Each begins slowly and is set back.
    turn_bolt(loop, 0, HIGH, ((0.45, 0.75, 8, 46, 0.5), (0.15, 0.6, 2, 42, 0.42), (0.1, 0.85, 0, 50, 0.75), (0.3, 0.55, 6, 36, 0.4),
                              (0.1, 0.9, 0, 48, 0)), (6.3, 48))
    # Someone passes: both hands rest and the head follows.
    loop.hand("R", 7.4, *ON_THIGH, arc=(0.05, -0.04, 0.04), touch=True)
    loop.hand("R", 9.7, *ON_THIGH, touch=True)
    # The wrench goes to the ground, the hand takes it again the other way round.
    ground = gripped("R", (0.34, 0.1, 0.02), (0.35, 1, 0), (-0.1, 0.1, -1))
    loop.hand("R", 10.8, "world", *ground, (0.9, -0.6, 0.1), arc=(0.05, 0, 0.03), touch=True)
    loop.hand("R", 11.2, "world", *ground, (0.9, -0.6, 0.1), touch=True)
    # Bent low, it turns the lower bolt by small turns of the wrist.
    quick = [(0.0, 0.34, a, b, 0.22) for a, b in ((20, 44), (16, 42), (22, 48))] + [(0.55, 0.4, 14, 44, 0.25), (0.05, 0.36, 18, 46, 0.25)]
    turn_bolt(loop, 12.2, LOW, quick, (15.6, 20), pull=0.35)
    # It straightens, wipes the forehead with the back of the wrist and looks at the work.
    wipe = ((-0.8, 0.35, 0.45), (0.2, 0.85, -0.5), (1, 0.1, -0.3))
    loop.hand("R", 16.5, "head", (0.11, 0.14, 0.12), *wipe, arc=(0.08, 0.02, 0))
    loop.hand("R", 17.1, "head", (0.03, 0.15, 0.125), *wipe)
    loop.hand("R", 17.35, "head", (0.05, 0.15, 0.12), *wipe)
    waits(loop, 18.9, arc=(0.06, -0.02, 0))
    flat(loop, "L", 0, -0.17, 0.6, MACHINE, touch=True)
    flat(loop, "L", 6.4, -0.17, 0.6, MACHINE, touch=True)
    loop.hand("L", 7.3, *ON_KNEE, arc=(0, -0.06, 0.05), touch=True)
    loop.hand("L", 11.5, *ON_KNEE, touch=True)
    flat(loop, "L", 12.3, -0.15, 0.5, MACHINE, arc=(-0.03, -0.05, 0.05), touch=True)
    flat(loop, "L", 15.7, -0.15, 0.5, MACHINE, touch=True)
    loop.hand("L", 16.6, *ON_KNEE, arc=(0, -0.06, 0.05), touch=True)
    loop.hand("L", 18.3, *ON_KNEE, touch=True)
    flat(loop, "L", 19.2, -0.17, 0.6, MACHINE, arc=(-0.03, -0.05, 0.05), touch=True)
    loop.key("curlR", (0, 0.88), (6.4, 0.88), (7.3, 0.6), (10.5, 0.7), (10.85, 0.35), (11.15, 0.85), (15.6, 0.88), (16.4, 0.7), (17.4, 0.7),
             (18.7, 0.88))
    loop.key("curlL", (0, 0.15), (6.5, 0.15), (7.2, 0.25), (11.5, 0.25), (12.2, 0.15), (15.7, 0.15), (16.5, 0.25), (18.3, 0.25), (19.1, 0.15))
    for t in (1.1, 2.5, 3.9, 10.85, 13.0, 14.4):
        loop.sound(t, "tool")
    yield quiet(loop, sway=0, look=1.2, breath=1.2)

    end = machine(Clip("kneel_repair_end", 2.0, seed=33))
    rises(end)
    flat(end, "L", 0, -0.17, 0.6, MACHINE, touch=True)
    end.hand("L", 0.35, *ON_KNEE, arc=(0, -0.06, 0.05), touch=True)
    end.hand("L", 0.72, *ON_KNEE, touch=True)
    end.hand("L", 1.02, "free", (-0.09, 0.12, -0.47), (0, 0.4, -1), (1, 0, 0), (-0.7, -1, 0))
    waits(end, 0)
    end.hand("R", 0.5, "free", (0.1, 0.02, -0.44), (0, 0.4, -1), (-1, 0, 0), (0.7, -1, 0), arc=(0.03, -0.06, 0))
    end.hand("R", 0.9, "free", (0.1, 0.02, -0.5), (0, 0.4, -1), (-1, 0, 0), (0.7, -1, 0))
    for s in "LR":
        hang(end, s, 1.4, forward=0.08)
        hang(end, s, 2.0)
    end.key("curlR", (0, 0.88), (0.6, 0.7)).key("curlL", (0, 0.15), (0.4, 0.25), (1.2, 0.35))
    yield quiet(end, sway=0, look=0.7)


# ---- at a wall panel -------------------------------------------------------

PANEL = 0.52
PANEL_FEET = {"L": (-0.14, 0.05, 10), "R": (0.13, -0.1, -16)}
AT_PANEL = {"hips": (0.0, 0.03, 0.905), "hips_r": (-4, 8, 0), "chest_r": (0, 13, 0), "head_r": (0, 16, 3)}
COVER, INNER = (0.03, PANEL, 1.33), (0.0, PANEL, 1.17)
CABLE = (-0.19, PANEL - 0.025, 1.24)


def panel(clip):
    clip.hold("R", "wrench")
    clip.props.append(((0, PANEL + 0.06, 1.3), (0.8, 0.12, 0.95), (0.35, 0.38, 0.42, 1)))
    clip.props.append(((CABLE[0], CABLE[1], 1.3), (0.02, 0.02, 0.6), (0.15, 0.15, 0.17, 1)))
    for x, y, z in (COVER, INNER):
        clip.props.append(((x, y - 0.004, z), (0.03, 0.03, 0.03), (0.75, 0.6, 0.2, 1)))
    clip.middle, clip.far = (0, 0.1, 0.95), 4.4
    return clip


def feet_at(clip, t, feet, sides="LR", **how):
    for s in sides:
        x, y, yaw = feet[s]
        clip.foot(s, t, x, y, yaw=yaw, **how)


def cable(clip, t, **how):
    """The left hand around the cable."""
    clip.hand("L", t, "world", *gripped("L", CABLE, (0, 0, 1), (0.75, 0.65, 0)), (-0.8, -0.4, -0.7), touch=True, **how)


def loose_wrench(clip, t, **how):
    clip.hand("R", t, "free", (0.09, 0.07, -0.51), (0, 0.3, -1), (-1, -0.1, 0), (0.6, -1, 0), **how)


def panel_repair():
    start = panel(Clip("panel_repair_start", 2.0, seed=41))
    stands(start, 0)
    at(start, 0.3, {"hips": (0.02, -0.005, 0.92), "head_r": (0, 6, 0), "chest_r": (0, 3, 0)})
    at(start, 1.35, AT_PANEL, 2.0)
    feet_at(start, 0.75, PANEL_FEET, "L", arc=0.05)
    stand_feet(start, 0.3, "L")
    stand_feet(start, 0.8, "R")
    feet_at(start, 1.15, PANEL_FEET, "R", arc=0.03)
    feet_at(start, 2.0, PANEL_FEET)
    hang(start, "L", 0.55)
    flat(start, "L", 1.25, -0.17, 1.36, PANEL, arc=(-0.04, -0.03, 0.03), touch=True)
    flat(start, "L", 2.0, -0.17, 1.36, PANEL, touch=True)
    loose_wrench(start, 0.75)
    for t in (1.65, 2.0):
        start.hand("R", t, "world", *on_bolt(COVER, 10), (0.75, -0.55, -0.6), arc=(0.05, -0.08, 0) if t < 2 else (0, 0, 0), touch=True)
    start.key("curlR", (0, 0.75), (1.5, 0.88)).key("curlL", (0, 0.35), (1.1, 0.15))
    start.sound(1.65, "tool")
    yield quiet(start, sway=0.0, look=0.8)

    loop = panel(Clip("panel_repair_loop", 18, loop=True, seed=42))
    inside = {"hips": (0.0, -0.04, 0.87), "hips_r": (-2, 24, 2), "chest_r": (4, 18, 6), "head_r": (6, 12, 14)}
    back = {"hips": (0.03, -0.14, 0.905), "hips_r": (-8, -3, 0), "chest_r": (2, 1, -2), "head_r": (4, 9, -9)}
    at(loop, 0, AT_PANEL, 5.9)
    at(loop, 7.3, inside, 8.9)
    at(loop, 9.8, {**inside, "hips": (0.0, 0.01, 0.875), "head_r": (0, 22, 8)}, 12.9)
    at(loop, 14.2, back, 15.9)
    loop.tracks["head_r"] += [(3.1, (4, 18, -4)), (8.1, (-14, 14, 12)), (11.4, (-4, 24, 11)), (15.0, (10, 13, 8))]
    at(loop, 17.1, AT_PANEL)
    feet_at(loop, 0, PANEL_FEET)
    feet_at(loop, 13.35, PANEL_FEET, "R")
    behind = {"R": (0.15, -0.31, -20)}
    feet_at(loop, 13.85, behind, "R", arc=0.04)
    feet_at(loop, 16.15, behind, "R")
    feet_at(loop, 16.65, PANEL_FEET, "R", arc=0.04)
    loop.key("kneeL", (0, 0), (6.4, 0), (7.4, 8), (12.8, 8), (14, 0)).key("kneeR", (0, 0))
    turn_bolt(loop, 0, COVER, ((0.5, 0.7, 10, 52, 0.45), (0.12, 0.62, 4, 46, 0.4), (0.5, 0.95, 0, 55, 0.6), (0.1, 0.5, 8, 40, 0)), (5.6, 40))
    loose_wrench(loop, 6.6, arc=(0.05, -0.08, 0))
    loose_wrench(loop, 9.0)
    turn_bolt(loop, 9.9, INNER, [(w, 0.32, a, b, 0.2) for w, a, b in ((0.1, 14, 40), (0.05, 12, 36), (0.45, 16, 44), (0.02, 14, 38))],
              (12.9, 14), pull=0.3)
    loose_wrench(loop, 13.9, arc=(0.05, -0.1, 0))
    loose_wrench(loop, 16.4)
    loop.hand("R", 17.35, "world", *on_bolt(COVER, 10), (0.75, -0.55, -0.6), arc=(0.05, -0.08, 0), touch=True)
    for t in (0, 5.7):
        flat(loop, "L", t, -0.17, 1.36, PANEL, touch=True)
    cable(loop, 6.7, arc=(-0.02, -0.07, 0))
    cable(loop, 12.8)
    # It steps back and wipes the hand on the thigh.
    for t, ahead, down in ((13.9, 0.17, -0.45), (14.35, 0.12, -0.52), (14.85, 0.17, -0.46), (15.2, 0.12, -0.52)):
        loop.hand("L", t, "free", (-0.02, ahead, down), (0.1, 0.35, -1), (1, -0.4, 0), (-0.7, -1, 0),
                  arc=(-0.06, -0.06, 0) if t == 13.9 else (0, 0, 0))
    hang(loop, "L", 16.0)
    flat(loop, "L", 17.2, -0.17, 1.36, PANEL, arc=(-0.04, -0.03, 0.03), touch=True)
    loop.key("curlR", (0, 0.88), (5.7, 0.88), (6.6, 0.75), (9.2, 0.75), (9.8, 0.88), (13, 0.88), (13.8, 0.75), (16.5, 0.75), (17.2, 0.88))
    loop.key("curlL", (0, 0.15), (5.8, 0.15), (6.3, 0.2), (6.75, 0.85), (12.8, 0.85), (13.2, 0.3), (14, 0.15), (15.3, 0.15), (16, 0.35),
             (17.0, 0.15))
    for t in (1.2, 2.5, 4.3, 10.3, 11.5):
        loop.sound(t, "tool")
    yield quiet(loop, sway=0.004, look=1.3)

    end = panel(Clip("panel_repair_end", 1.8, seed=43))
    at(end, 0, AT_PANEL)
    at(end, 0.5, {"hips": (0.02, 0.0, 0.915), "hips_r": (-2, 3, 0), "chest_r": (0, 5, 0), "head_r": (0, 12, 0)})
    stands(end, 1.45, 1.8)
    feet_at(end, 0, PANEL_FEET)
    feet_at(end, 0.25, PANEL_FEET, "L")
    stand_feet(end, 0.7, "L", arc=0.04)
    feet_at(end, 0.75, PANEL_FEET, "R")
    stand_feet(end, 1.1, "R", arc=0.03)
    flat(end, "L", 0, -0.17, 1.36, PANEL, touch=True)
    end.hand("R", 0, "world", *on_bolt(COVER, 10), (0.75, -0.55, -0.6), touch=True)
    loose_wrench(end, 0.8, arc=(0.04, -0.08, 0))
    end.hand("L", 0.95, "free", (-0.09, 0.02, -0.52), (0, 0.2, -1), (1, -0.2, 0), (-0.5, -1, 0), arc=(-0.03, -0.08, 0))
    end.key("curlR", (0, 0.88), (0.8, 0.75)).key("curlL", (0, 0.15), (0.8, 0.35))
    yield quiet(end, sway=0.0, look=0.8)


# ---- at a console ----------------------------------------------------------

EDGE, SLOPE = (0.42, 0.98), 0.1 / 0.28
CONSOLE_FEET = {"L": (-0.12, 0.01, 10), "R": (0.12, -0.07, -12)}
AT_CONSOLE = {"hips": (0.0, 0.03, 0.915), "hips_r": (0, 6, 0), "chest_r": (0, 11, 0), "head_r": (0, 33, 0)}
READING = {"hips": (0.01, 0.05, 0.915), "hips_r": (2, 9, 0), "chest_r": (0, 9, 0), "head_r": (3, 9, 2)}


def console(clip):
    tilt = np.degrees(np.arctan(SLOPE))
    top = [round(float(v), 5) for v in rig.about((1, 0, 0), tilt)]
    clip.props.append(((0, 0.566, 1.014), (0.8, 0.297, 0.04), (0.32, 0.36, 0.42, 1), False, top))
    clip.props.append(((0, 0.62, 0.48), (0.7, 0.22, 0.96), (0.25, 0.28, 0.32, 1)))
    clip.props.append(((0, 0.78, 1.32), (0.6, 0.04, 0.4), (0.2, 0.42, 0.5, 1)))
    clip.middle, clip.far = (0, 0.15, 0.95), 4.4
    return clip


def on_top(y):
    """The height of the console's slanted top at `y`."""
    return EDGE[1] + SLOPE * (y - EDGE[0])


def over_keys(side, x, y, press=0.0):
    """A hand whose bent fingers are over the keys at x, y; `press` 1 is on
    them."""
    s = sign(side)
    lift = 0.014 * (1 - float(press))
    return ((x + 0.03 * s, y - 0.125, on_top(y) + 0.062 + lift), (-0.2 * s, 1, -0.22 - 0.1 * float(press)), (-0.12 * s, -0.25, -1))


ELBOW_OUT = {s: (0.75 * sign(s), -0.7, -0.6) for s in "LR"}


def types(clip, side, taps, stop):
    """Single uneven presses, `taps` (time, x, y): the hand hovers from the
    one to the next and dips on each."""
    first, last = taps[0], taps[-1]
    start = first[0] - 0.12
    spots = [(start, first[1:])] + [(t, (x, y)) for t, x, y in taps] + [(stop, last[1:])]
    spot = track(*spots)
    dips = np.array([t for t, _, _ in taps])

    def place(t):
        press = np.max(np.clip(1 - np.abs(t - dips) / 0.085, 0, 1))
        return over_keys(side, *spot(t), press=ease(press))

    return follow(clip, side, start, stop, place, elbow=ELBOW_OUT[side])


def burst(rng, start, stop, x, y, gap=(0.13, 0.3)):
    """Presses at uneven moments around x, y."""
    out, t = [], start
    while t < stop:
        out.append((t, x + rng.uniform(-0.045, 0.045), y + rng.uniform(-0.02, 0.03)))
        t += rng.uniform(*gap) + (rng.uniform(0.25, 0.5) if rng.random() < 0.15 else 0)
    return out


def on_edge(clip, side, t, **how):
    """The heel of the hand on the console's front edge, the fingers on top."""
    s = sign(side)
    clip.hand(side, t, "world", (0.18 * s, EDGE[0] - 0.025, EDGE[1] + 0.045), (-0.3 * s, 1, 0.3), (0, 0.3, -1), ELBOW_OUT[side], touch=True, **how)


HOME = {"L": (-0.1, 0.52), "R": (0.1, 0.52)}


def console_type():
    rng = np.random.default_rng(7)
    start = console(Clip("console_type_start", 1.7, seed=51))
    stands(start, 0)
    at(start, 0.35, {"hips": (0.015, 0, 0.92), "head_r": (0, 22, 0)})
    at(start, 1.2, AT_CONSOLE, 1.7)
    stand_feet(start, 0.25, "L")
    stand_feet(start, 0.65, "R")
    feet_at(start, 0.6, CONSOLE_FEET, "L", arc=0.03)
    feet_at(start, 0.95, CONSOLE_FEET, "R", arc=0.02)
    feet_at(start, 1.7, CONSOLE_FEET)
    for s, t in (("L", 1.35), ("R", 1.2)):
        hang(start, s, 0.4)
        start.hand(s, t, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], arc=(0.02 * sign(s), -0.03, 0.03), touch=True)
        start.hand(s, 1.7, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], touch=True)
        start.key("curl" + s, (0, 0.35), (1.1, 0.45))
    yield quiet(start, sway=0.0, look=0.8)

    loop = console(Clip("console_type_loop", 17, loop=True, seed=52))
    at(loop, 0, AT_CONSOLE, 4.3)
    at(loop, 5.2, READING, 7.0)
    at(loop, 7.9, {"hips": (0.02, 0.03, 0.915), "hips_r": (-3, 7, 0), "chest_r": (-4, 13, 2), "head_r": (-9, 32, 0)}, 8.8)
    at(loop, 9.6, {"hips": (-0.01, 0.04, 0.914), "hips_r": (0, 6, 0), "chest_r": (2, 9, 0), "head_r": (0, 9, 0)}, 10.2)
    at(loop, 11.1, {"hips": (0.02, 0.055, 0.908), "hips_r": (2, 9, 0), "chest_r": (5, 13, 1), "head_r": (12, 27, 9)}, 12.9)
    loop.tracks["head_r"] += [(2.2, (0, 12, 0)), (2.9, (0, 14, 0)), (3.5, (0, 33, 0)), (6.0, (-6, 11, -2)), (12.0, (4, 26, 13))]
    at(loop, 14.0, READING, 14.6)
    at(loop, 15.6, AT_CONSOLE)
    feet_at(loop, 0, CONSOLE_FEET)
    shift(loop, (0, 0), (4.4, 0), (5.4, 0.5), (8.9, 0.6), (9.7, 0.1), (11.0, 0.8), (13.2, 0.8), (14.8, 0))
    # Both hands type in uneven bursts and stop while the eyes check the screen.
    left = burst(rng, 0.35, 1.9, -0.12, 0.52) + burst(rng, 3.3, 4.2, -0.11, 0.53)
    right = burst(rng, 0.25, 2.1, 0.1, 0.52) + burst(rng, 3.2, 4.5, 0.12, 0.53)
    for s, taps, stop in (("L", left, 4.4), ("R", right, 4.7)):
        loop.hand(s, 0, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], touch=True)
        types(loop, s, taps, stop)
    on_edge(loop, "L", 5.0)
    on_edge(loop, "L", 10.2)
    # The right hand waits over the keys, then presses three far buttons one by one.
    loop.hand("R", 5.6, "world", *over_keys("R", 0.17, 0.52), ELBOW_OUT["R"], arc=(0, 0, 0.01))
    types(loop, "R", [(7.5, 0.22, 0.58), (8.05, 0.25, 0.6), (8.9, 0.19, 0.59)], 9.1)
    on_edge(loop, "R", 9.8, arc=(0, -0.02, 0.03))
    on_edge(loop, "R", 14.4)
    # The left hand rubs the back of the neck.
    for n, (t, slide) in enumerate(((11.15, 0.0), (11.6, 0.03), (12.0, -0.02), (12.55, 0.03), (12.95, 0.0))):
        loop.hand("L", t, "head", (-0.06 - slide, -0.115, -0.055 + slide * 0.4), (0.95, -0.12, 0.3), (-0.12, 1, -0.05), (-0.6, 0.75, 0.1),
                  arc=(-0.12, 0.1, 0) if n == 0 else (0, 0, 0), touch=n > 0)
    loop.hand("L", 14.3, "world", *over_keys("L", -0.14, 0.52), ELBOW_OUT["L"], arc=(-0.1, 0.1, 0), touch=True)
    for s in "LR":
        ends = burst(rng, 15.3 + 0.2 * (s == "L"), 16.5, *HOME[s]) + [(16.75, *HOME[s])]
        types(loop, s, ends, loop.t[-2])
    loop.key("curlL", (0, 0.45), (4.4, 0.45), (5.0, 0.2), (10.2, 0.2), (11.1, 0.25), (13, 0.25), (14.2, 0.45))
    loop.key("curlR", (0, 0.45), (7.0, 0.45), (7.4, 0.6), (9, 0.6), (9.8, 0.2), (14.4, 0.2), (15.2, 0.45))
    for t in (0.35, 3.3, 7.5, 8.05, 8.9, 15.4):
        loop.sound(t, "keys")
    yield quiet(loop, sway=0.003, look=1.2)

    end = console(Clip("console_type_end", 1.6, seed=53))
    at(end, 0, AT_CONSOLE)
    at(end, 0.45, {"hips": (-0.01, 0.0, 0.92), "head_r": (0, 14, 0), "chest_r": (0, 4, 0)})
    stands(end, 1.3, 1.6)
    feet_at(end, 0, CONSOLE_FEET)
    feet_at(end, 0.3, CONSOLE_FEET, "L")
    stand_feet(end, 0.65, "L", arc=0.03)
    feet_at(end, 0.7, CONSOLE_FEET, "R")
    stand_feet(end, 1.0, "R", arc=0.02)
    for s, t in (("L", 0.95), ("R", 0.85)):
        end.hand(s, 0, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], touch=True)
        end.hand(s, 0.12, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s])
        hang(end, s, t, forward=0.08, arc=(0.03 * sign(s), -0.06, 0.02))
        end.key("curl" + s, (0, 0.45), (0.9, 0.35))
    yield quiet(end, sway=0.0, look=0.8)


def console_stuck():
    """The console does not answer: a second press, two knocks with the fist,
    a step back with the hands on the hips, and on with it."""
    clip = console(Clip("console_stuck", 9.6, seed=54))
    back = {"hips": (0.02, -0.09, 0.918), "hips_r": (2, -2, 0), "chest_r": (-2, 0, 0), "head_r": (0, 8, 0)}
    knocks = {"hips": (0.03, 0.05, 0.905), "hips_r": (3, 10, 4), "chest_r": (4, 14, 8), "head_r": (0, 20, -6)}
    at(clip, 0, AT_CONSOLE, 1.0)
    at(clip, 1.5, {**READING, "head_r": (0, 6, 0)}, 2.0)
    at(clip, 2.95, knocks, 3.6)
    at(clip, 4.0, READING, 4.7)
    at(clip, 5.7, back, 7.7)
    clip.tracks["head_r"] += [(6.3, (-10, 7, 2)), (7.0, (32, 6, 0)), (7.4, (30, 7, 0))]
    at(clip, 8.6, AT_CONSOLE, 9.6)
    behind = {"L": (-0.13, -0.15, 12), "R": (0.17, -0.2, -20)}
    feet_at(clip, 0, CONSOLE_FEET)
    for side, leaves, returns in (("R", 4.8, 7.9), ("L", 5.2, 7.5)):
        feet_at(clip, leaves, CONSOLE_FEET, side)
        feet_at(clip, leaves + 0.4, behind, side, arc=0.03)
        feet_at(clip, returns, behind, side)
        feet_at(clip, returns + 0.4, CONSOLE_FEET, side, arc=0.03)
    for s in "LR":
        clip.hand(s, 0, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], touch=True)
    types(clip, "R", [(0.45, 0.17, 0.57), (0.95, 0.17, 0.57), (1.2, 0.17, 0.57)], 1.7)
    on_edge(clip, "L", 0.8)
    on_edge(clip, "L", 4.8)

    def fist(t, height, **how):
        """The fist over the right side of the console, its little finger down."""
        clip.hand("R", t, "world", (0.25, 0.44, on_top(0.5) + 0.05 + height), (-0.1, 1, -0.1), (-1, -0.1, 0), (0.9, -0.6, -0.3), **how)

    for up, down in ((2.45, 2.75), (3.05, 3.3)):
        fist(up, 0.24 if up < 3 else 0.17)
        fist(down, 0, touch=True)
        clip.sound(down, "thud")
    fist(3.45, 0.01)
    on_edge(clip, "R", 4.1, arc=(0, -0.02, 0.03))
    on_edge(clip, "R", 4.7)
    for s, t in (("R", 5.7), ("L", 5.9)):
        on_hip(clip, s, t, arc=(0.06 * sign(s), -0.05, 0))
        on_hip(clip, s, 7.7)
        clip.hand(s, 8.75, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], arc=(0.05 * sign(s), -0.03, 0.03), touch=True)
        clip.hand(s, 9.6, "world", *over_keys(s, *HOME[s]), ELBOW_OUT[s], touch=True)
    clip.key("curlL", (0, 0.45), (0.8, 0.2), (4.8, 0.2), (5.7, 0.3), (7.7, 0.3), (8.7, 0.45))
    clip.key("curlR", (0, 0.45), (0.45, 0.6), (1.7, 0.6), (2.3, 1.0), (3.6, 1.0), (4.1, 0.2), (4.8, 0.2), (5.7, 0.3), (7.7, 0.3), (8.7, 0.45))
    for t in (0.45, 0.95, 1.2):
        clip.sound(t, "keys")
    yield quiet(clip, sway=0.003, look=1.0)


# ---- with a broom ----------------------------------------------------------

# From the middle of the right fist to the lower end of the broom.
BROOM = 0.85
SWEEP_FEET = {"L": (-0.19, 0.08, 14), "R": (0.18, -0.17, -20)}
TO_BUCKET = {"hips": (0.055, -0.02, 0.895), "hips_r": (-10, 3, 5), "chest_r": (-16, 6, 16), "head_r": (-44, 34, 6)}
SWEEPING = {"hips": (0.02, -0.025, 0.84), "hips_r": (0, 16, 2), "chest_r": (0, 13, 5), "head_r": (0, 25, 0)}


def broom(clip):
    clip.hold("R", "broom")
    clip.middle, clip.far = (0, 0.2, 0.85), 4.6
    return clip


def on_broom(end, grip, lift=0.0, turn=139):
    """The right fist on the broom: its lower end over the floor at `end`
    (x, y), the fist over `grip`. The fingers, and the broom's head with
    them, point `turn` degrees round from the character's right."""
    way = np.array([grip[0] - end[0], grip[1] - end[1], 0.0])
    way[2] = np.sqrt(BROOM ** 2 - way @ way)
    points = np.radians(float(turn))
    return gripped("R", np.array([end[0], end[1], 0.02 + float(lift)]) + way, way, (np.cos(points), np.sin(points), 0))


def sweeps(clip, start, stop, *keys):
    """The broom through keys (time, end x, y, grip x, y, lift and, if it is
    not 139, turn)."""
    where = track(*[(k[0], (*k[1:], 139)[:6]) for k in keys])
    return follow(clip, "R", start, stop, lambda t: on_broom(where(t)[:2], where(t)[2:4], *where(t)[4:6]), elbow=(0.8, -0.5, -0.5))


def higher(clip, t, up=0.36, **how):
    """The left fist on the same handle, `up` over the right one."""
    clip.hand("L", t, "handR", *gripped("L", (0.075, up, -0.035), (0, 1, 0), (0.15, 0, 1)), (-0.9, 0.05, -0.45), touch=True, **how)


# The broom in its bucket and over it, at the start of a stroke, at its end,
# and leaned on.
BUCKET, OVER = (0.56, -0.12, 0.56, -0.12, 0.0, 100), (0.5, 0.06, 0.46, 0.05, 0.3, 105)
NEAR, FAR = (0.5, 0.33, 0.21, 0.37, 0.0), (-0.22, 0.345, 0.09, 0.395, 0.0)
PROPPED = (0.36, 0.33, 0.07, 0.335, 0.0)


def sweep():
    # Bends to the bucket at its right, takes the broom out and steps up.
    start = broom(Clip("sweep_start", 2.6, seed=61))
    stands(start, 0)
    start.hand_keys["R"].clear()
    at(start, 0.28, {"head_r": (-46, 24, 0), "chest_r": (-9, 5, 2)})
    at(start, 0.66, TO_BUCKET, 0.8)
    at(start, 1.2, {"hips": (0.02, -0.005, 0.905), "hips_r": (-4, 2, 0), "chest_r": (-7, 3, 2), "head_r": (-22, 24, 0)})
    at(start, 2.1, SWEEPING, 2.6)
    start.add("chest_r", (0, (0, 0, 0)), (1.4, (0, 0, 0)), (2.1, (-9, 0, 0)), (2.6, (-9, 0, 0)))
    start.add("hips_r", (0, (0, 0, 0)), (1.4, (0, 0, 0)), (2.1, (-3.15, 0, 0)), (2.6, (-3.15, 0, 0)))
    stand_feet(start, 1.2, "R")
    feet_at(start, 1.6, SWEEP_FEET, "R", arc=0.05)
    stand_feet(start, 1.55, "L")
    feet_at(start, 1.95, SWEEP_FEET, "L", arc=0.05)
    feet_at(start, 2.6, SWEEP_FEET)
    hang(start, "R", 0)
    start.hand("R", 0.4, "free", (0.24, 0.02, -0.43), (0.25, 0.6, -0.8), (-0.9, 0.1, 0.1), (0.5, -1, 0))
    sweeps(start, 0.64, 2.6, (0.64, *BUCKET), (0.84, *BUCKET), (1.32, *OVER), (1.75, 0.45, 0.36, 0.27, 0.36, 0.08), (2.15, *NEAR), (2.6, *NEAR))
    hang(start, "L", 0.7, forward=0.1, out=0.1)
    hang(start, "L", 1.05)
    higher(start, 1.72, arc=(-0.02, 0.05, 0.03))
    higher(start, 2.6)
    start.key("curlR", (0, 0.35), (0.45, 0.12), (0.64, 0.85)).key("curlL", (0, 0.35), (1.45, 0.25), (1.75, 0.85))
    shift(start, (0, 0), (0.6, 0.5), (0.85, 0.5), (1.6, 0), (2.1, 0.2), (2.6, 0.2))
    start.sound(0.66, "grip").sound(2.15, "sweep")
    yield quiet(start, sway=0.0, look=0.8)

    loop = broom(Clip("sweep_loop", 16, loop=True, seed=62))
    at(loop, 0, SWEEPING, 8.6)
    propped = {"hips": (0.03, 0.035, 0.865), "hips_r": (-4, 14, -1), "chest_r": (-4, 16, 8), "head_r": (4, 6, -2)}
    at(loop, 9.9, propped, 13.3)
    at(loop, 14.6, SWEEPING)
    loop.tracks["head_r"] += [(4.6, (8, 38, 0)), (5.0, (14, 30, 0)), (10.6, (34, 3, -3)), (11.6, (38, 4, -3)), (12.4, (-24, 4, 0)),
                              (13.2, (-26, 8, 0))]
    moved = {"L": (-0.26, 0.11, 16), "R": (0.12, -0.15, -18)}
    feet_at(loop, 0, SWEEP_FEET)
    feet_at(loop, 4.2, SWEEP_FEET, "L")
    feet_at(loop, 4.65, moved, "L", arc=0.05)
    feet_at(loop, 4.75, SWEEP_FEET, "R")
    feet_at(loop, 5.15, moved, "R", arc=0.04)
    feet_at(loop, 13.6, moved, "R")
    feet_at(loop, 14.05, SWEEP_FEET, "R", arc=0.04)
    feet_at(loop, 14.2, moved, "L")
    feet_at(loop, 14.65, SWEEP_FEET, "L", arc=0.05)
    # (start, seconds, how far to the left the feet stand, how long the stroke is)
    strokes = ((0.35, 0.72, 0.0, 1.0), (1.75, 0.6, 0.0, 0.85), (2.9, 0.78, 0.0, 1.05), (5.2, 0.62, 0.05, 0.9), (6.3, 0.55, 0.05, 0.8),
               (7.45, 0.8, 0.05, 1.0))
    keys, yaw, side = [(0, *NEAR)], [(0, -9)], [(0, 0.2)]
    near, far = np.array(NEAR), np.array(FAR)
    for n, (t, seconds, left, size) in enumerate(strokes):
        aside = np.array([-left, 0, -left, 0, 0])
        end = near + (far - near) * size
        over = near + (far - near) * 0.5 + [0, -0.04, 0, 0.025, 0.06]
        keys += [(t, *(near + aside)), (t + seconds, *(end + aside))]
        yaw += [(t, -9), (t + seconds, 15 * size)]
        side += [(t, 0.35), (t + seconds, -0.8 * size)]
        if n + 1 < len(strokes):
            after = strokes[n + 1]
            back = min(after[0] - 0.05, t + seconds + 0.62)
            keys += [((t + seconds + back) / 2, *(over + aside)), (back, *(near + [-after[2], 0, -after[2], 0, 0]))]
            yaw.append((back, -9))
            side.append((back, 0.35))
        loop.sound(t + 0.1, "sweep")
    keys += [(8.9, 0.1, 0.38, 0.1, 0.42, 0.05), (9.6, *PROPPED), (13.5, *PROPPED), (14.1, 0.43, 0.35, 0.14, 0.37, 0.06), (14.8, *NEAR), (16, *NEAR)]
    yaw += [(9.7, 0), (13.6, 0), (14.8, -9), (16, -9)]
    side += [(9.8, 0.3), (13.4, 0.5), (14.8, 0.2), (16, 0.2)]
    sweeps(loop, 0, loop.t[-2], *keys)
    loop.add("chest_r", *[(t, (v, 0, 0)) for t, v in yaw])
    loop.add("hips_r", *[(t, (0.35 * v, 0, 0)) for t, v in yaw])
    shift(loop, *side)
    higher(loop, 0)
    higher(loop, 9.1)
    higher(loop, 9.9, up=0.5)
    higher(loop, 13.4, up=0.5)
    higher(loop, 14.2)
    loop.key("curlR", (0, 0.85)).key("curlL", (0, 0.85), (9.1, 0.85), (9.5, 0.5), (9.9, 0.8), (13.4, 0.8), (13.8, 0.5), (14.2, 0.85))
    yield quiet(loop, sway=0.002, look=1.2, breath=1.4)

    end = broom(Clip("sweep_end", 2.5, seed=63))
    at(end, 0, SWEEPING, 0.15)
    end.add("chest_r", (0, (-9, 0, 0)), (0.2, (-9, 0, 0)), (0.9, (0, 0, 0)))
    end.add("hips_r", (0, (-3.15, 0, 0)), (0.2, (-3.15, 0, 0)), (0.9, (0, 0, 0)))
    shift(end, (0, 0.2), (0.2, 0.2), (0.8, 0), (1.45, 0.5), (1.8, 0.5), (2.3, 0))
    at(end, 1.0, {"hips": (0.02, -0.005, 0.905), "hips_r": (-4, 2, 0), "chest_r": (-7, 3, 2), "head_r": (-34, 26, 0)})
    at(end, 1.55, TO_BUCKET, 1.76)
    stands(end, 2.3, 2.5)
    end.hand_keys["R"].clear()
    feet_at(end, 0, SWEEP_FEET)
    feet_at(end, 0.4, SWEEP_FEET, "L")
    stand_feet(end, 0.8, "L", arc=0.05)
    feet_at(end, 0.75, SWEEP_FEET, "R")
    stand_feet(end, 1.15, "R", arc=0.05)
    sweeps(end, 0, 1.76, (0, *NEAR), (0.2, *NEAR), (0.65, 0.45, 0.36, 0.27, 0.36, 0.08), (1.1, *OVER), (1.6, *BUCKET), (1.78, *BUCKET))
    end.hand("R", 1.98, "free", (0.22, 0.03, -0.44), (0.25, 0.6, -0.8), (-0.9, 0.1, 0.1), (0.5, -1, 0))
    hang(end, "R", 2.3)
    hang(end, "R", 2.5)
    end.hand_keys["L"].clear()
    higher(end, 0)
    higher(end, 0.4)
    hang(end, "L", 1.05, forward=0.1)
    hang(end, "L", 1.6, forward=0.1, out=0.1)
    hang(end, "L", 2.3)
    hang(end, "L", 2.5)
    end.key("curlR", (0, 0.85), (1.76, 0.85), (1.92, 0.15), (2.3, 0.35)).key("curlL", (0, 0.85), (0.4, 0.8), (0.65, 0.3), (1.2, 0.35))
    end.sound(1.6, "tap").sound(1.8, "lets_go")
    yield quiet(end, sway=0.0, look=0.8)


# ---- with a crate ----------------------------------------------------------

# The crate's middle on the ground (its near side is 0.27 m from the origin)
# and before the belly, as (x, y, z, how far its front is up in degrees).
GROUND, BELLY = (0, 0.45, 0.16, 0), (0, 0.3, 1.13, 8)
SQUAT_FEET = {"L": (-0.27, -0.02, 24), "R": (0.27, -0.06, -24)}
SQUAT = {"hips": (0, -0.2, 0.37), "hips_r": (0, 52, 0), "chest_r": (0, 34, 0), "head_r": (0, 52, 0)}
CARRY = {"hips": (0, 0, 0.925), "hips_r": (0, 0, 0), "chest_r": (0, -7, 0), "head_r": (0, 5, 0)}
CRATE_ELBOW = (0.9, -0.35, -0.5)


def crate(clip):
    clip.hold("R", "crate")
    clip.middle, clip.far = (0, 0.15, 0.85), 4.6
    return clip


def on_crate(where):
    """The right palm on the crate's side."""
    x, y, z, up = (float(v) for v in where)
    a = np.radians(up)
    fingers = np.array([0, np.cos(a), np.sin(a)])
    return np.array([x + 0.22, y, z]) - 0.03 * fingers, fingers, (-1, 0, 0)


def moves_crate(clip, start, stop, *keys):
    """Both hands on the crate while it goes through keys (time, place)."""
    where = track(*keys)
    follow(clip, "R", start, stop, lambda t: on_crate(where(t)), elbow=CRATE_ELBOW)
    for t in (start, stop):
        clip.hand("L", t, "handR", (0, 0, -0.44), (1, 0, 0), (0, 0, 1), (-0.9, -0.35, -0.5), touch=True)


def open_hands(clip, t, x, y, z, high, **how):
    """Both hands on their way to or from the crate's sides: they hang at
    the time `high` and are beside the crate at `t`."""
    for s in "LR":
        clip.hand(s, high, "free", (0.13 * sign(s), 0.17, -0.47), (0, 0.45, -1), (-sign(s), 0, 0), (0.8 * sign(s), -0.8, -0.2))
        clip.hand(s, t, "world", (x * sign(s), y, z), (-0.1 * sign(s), 0.8, -0.6), (-sign(s), 0, 0), (0.9 * sign(s), -0.4, -0.5), **how)


def squat_feet(clip, t, heel=0.0):
    feet_at(clip, t, SQUAT_FEET, heel=heel)


def knees_out(clip, *keys):
    for s in "LR":
        clip.key("knee" + s, *keys)


def crate_lift():
    clip = crate(Clip("crate_lift", 3.4, seed=71))
    stands(clip, 0)
    at(clip, 0.45, {"hips": (0.0, -0.02, 0.905), "hips_r": (0, 10, 0), "chest_r": (0, 9, 0), "head_r": (0, 34, 0)})
    at(clip, 1.4, SQUAT, 1.72)
    at(clip, 2.1, {"hips": (0, -0.16, 0.54), "hips_r": (0, 44, 0), "chest_r": (0, 16, 0), "head_r": (0, 26, 0)})
    at(clip, 2.5, {"hips": (0, -0.05, 0.8), "hips_r": (0, 18, 0), "chest_r": (0, 0, 0), "head_r": (0, 10, 0)})
    at(clip, 2.85, {"hips": (0, 0.01, 0.905), "hips_r": (0, -2, 0), "chest_r": (0, -10, 0), "head_r": (0, 3, 0)})
    at(clip, 3.15, CARRY, 3.4)
    stand_feet(clip, 0.15, "R")
    feet_at(clip, 0.5, SQUAT_FEET, "R", arc=0.04)
    stand_feet(clip, 0.5, "L")
    feet_at(clip, 0.85, SQUAT_FEET, "L", arc=0.04)
    squat_feet(clip, 1.05)
    squat_feet(clip, 1.4, heel=14)
    squat_feet(clip, 1.85, heel=14)
    squat_feet(clip, 2.15)
    feet_at(clip, 2.5, SQUAT_FEET, "R")
    stand_feet(clip, 2.8, "R", arc=0.03)
    feet_at(clip, 2.85, SQUAT_FEET, "L")
    stand_feet(clip, 3.15, "L", arc=0.03)
    stand_feet(clip, 3.4)
    knees_out(clip, (0, 0), (0.6, 4), (1.4, 26), (1.9, 26), (2.6, 4), (3.0, 0))
    for s in "LR":
        hang(clip, s, 0.35)
    open_hands(clip, 1.18, 0.3, 0.38, 0.27, high=0.85)
    # The hands settle on the sides, the crate is tested, and the legs lift it.
    moves_crate(clip, 1.4, 3.4, (1.4, GROUND), (1.66, GROUND), (2.1, (0, 0.42, 0.42, 3)), (2.5, (0, 0.35, 0.84, 9)), (2.9, (0, 0.3, 1.145, 10)),
                (3.2, BELLY), (3.4, BELLY))
    for s in "LR":
        clip.key("curl" + s, (0, 0.35), (1.0, 0.1), (1.3, 0.12), (1.5, 0.22))
        clip.key("shrug" + s, (0, (0, 0)), (1.3, (-2, 8)), (1.9, (-3, 6)), (2.7, (3, 2)), (3.2, (1, 2)))
    clip.sound(1.66, "take")
    yield quiet(clip, sway=0.0, look=0.7, breath=1.4)


def before_belly(clip, place):
    """Both hands on the crate all the time, which is at `place(t)`."""
    follow(clip, "R", 0, clip.t[-2], lambda t: on_crate(place(t)), elbow=CRATE_ELBOW)
    clip.hand("L", 0, "handR", (0, 0, -0.44), (1, 0, 0), (0, 0, 1), (-0.9, -0.35, -0.5), touch=True)
    return clip


def crate_carry():
    # Two steps of the game's walk take 1.2 s. The clip has eight of them.
    clip = crate(Clip("crate_carry", 4.8, loop=True, upper=True, seed=72))
    at(clip, 0, CARRY)
    stand_feet(clip, 0)
    step = 0.5 - 0.5 * np.cos(2 * np.pi * clip.t / 0.6)
    side = np.sin(2 * np.pi * clip.t / 1.2)
    clip.added["chest_r"] = [np.stack([1.2 * side, 1.3 * step, 0.9 * side], -1)]
    clip.added["head_r"] = [np.stack([0 * step, -0.6 * step, 0 * step], -1)]
    clip.add("head_r", (0, (0, 0, 0)), (1.1, (0, 0, 0)), (1.6, (16, 4, 0)), (2.3, (13, 4, 0)), (2.8, (0, 0, 0)), (4.0, (-4, 5, 0)))
    # Once the arms hitch the crate up a little.
    hitch = track((0, 0), (3.1, 0), (3.28, 1), (3.55, 0), (4.8, 0))
    for s in "LR":
        clip.key("curl" + s, (0, 0.22)).key("shrug" + s, (0, (1, 2)), (3.1, (1, 2)), (3.28, (5, 3)), (3.6, (1, 2)))
        clip.add("shrug" + s, *[(0.6 * k + 0.3 * h, (-1.2 * h, 0)) for k in range(8) for h in (0, 1)])

    def place(t):
        k = min(int(round(t * FPS)), clip.frames - 1)
        x, y, z, up = BELLY
        h = float(hitch(t)[0])
        return x - 0.006 * side[k], y, z - 0.013 * step[k] + 0.03 * h, up + 2 * h

    yield before_belly(clip, place)


def crate_turns():
    """On the spot with the crate, which goes with the hips."""
    def arms(clip):
        moved = clip.added["hips"][0]
        crate(clip).key("curlL", (0, 0.22)).key("curlR", (0, 0.22))

        def place(t):
            dx, dy, dz = moved[min(int(round(t * FPS)), clip.frames - 1)]
            x, y, z, up = BELLY
            return x + dx, y + dy, z + dz, up

        before_belly(clip, place)

    yield from turnings(74, "crate_turn", CARRY["chest_r"][1], arms)


def crate_put():
    clip = crate(Clip("crate_put", 5.2, seed=73))
    at(clip, 0, CARRY, 0.15)
    at(clip, 0.75, {"hips": (0, -0.05, 0.84), "hips_r": (0, 16, 0), "chest_r": (0, 0, 0), "head_r": (0, 24, 0)})
    at(clip, 1.2, {"hips": (0, -0.16, 0.55), "hips_r": (0, 42, 0), "chest_r": (0, 18, 0), "head_r": (0, 40, 0)})
    at(clip, 1.6, SQUAT, 1.85)
    at(clip, 2.35, {"hips": (0, -0.16, 0.58), "hips_r": (0, 46, 0), "chest_r": (0, 18, 0), "head_r": (0, 34, 0)})
    at(clip, 2.85, {"hips": (0, -0.05, 0.85), "hips_r": (0, 20, 0), "chest_r": (0, 8, 0), "head_r": (0, 18, 0)})
    # It stretches the back with the hands on the hips' back.
    at(clip, 3.55, {"hips": (0.01, 0.075, 0.905), "hips_r": (0, -9, 1), "chest_r": (0, -13, 1), "head_r": (0, -26, 2)}, 4.05)
    stands(clip, 4.85, 5.2)
    stand_feet(clip, 0)
    stand_feet(clip, 0.1, "L")
    feet_at(clip, 0.45, SQUAT_FEET, "L", arc=0.04)
    stand_feet(clip, 0.45, "R")
    feet_at(clip, 0.8, SQUAT_FEET, "R", arc=0.04)
    squat_feet(clip, 1.25)
    squat_feet(clip, 1.6, heel=14)
    squat_feet(clip, 2.0, heel=14)
    squat_feet(clip, 2.35)
    feet_at(clip, 2.75, SQUAT_FEET, "R")
    stand_feet(clip, 3.1, "R", arc=0.04)
    feet_at(clip, 4.3, SQUAT_FEET, "L")
    stand_feet(clip, 4.65, "L", arc=0.04)
    knees_out(clip, (0, 0), (0.6, 4), (1.6, 26), (2.1, 24), (2.9, 4), (3.3, 0))
    moves_crate(clip, 0, 1.8, (0, BELLY), (0.2, BELLY), (0.75, (0, 0.35, 0.9, 8)), (1.2, (0, 0.42, 0.42, 3)), (1.55, GROUND), (1.8, GROUND))
    open_hands(clip, 2.05, 0.3, 0.38, 0.25, high=2.4)
    for s, early in (("L", 0.0), ("R", 0.1)):
        clip.hand(s, 2.7 - early, "free", (0.12 * sign(s), 0.14, -0.47), (0, 0.3, -1), (-sign(s), 0, 0), (0.7 * sign(s), -1, 0))
        small_of_back(clip, s, 3.35 - early, arc=(0.12 * sign(s), 0, 0), touch=True)
        small_of_back(clip, s, 4.15 + early, touch=True)
        clip.key("curl" + s, (0, 0.22), (1.8, 0.2), (2.1, 0.12), (2.7, 0.35), (3.4, 0.2), (4.2, 0.2), (4.8, 0.35))
        clip.key("shrug" + s, (0, (1, 2)), (1.6, (-2, 8)), (2.6, (0, 2)), (3.6, (3, -8)), (4.1, (3, -8)), (4.7, (0, 0)))
    clip.sound(1.55, "put")
    yield quiet(clip, sway=0.0, look=0.8, breath=1.4)


# ---- at a shelf ------------------------------------------------------------

SHELF, BOARDS = 0.5, (1.0, 1.35, 1.7)
GOODS = ((-0.3, 1.0, 0.24, 0.2), (0.1, 1.0, 0.3, 0.17), (-0.2, 1.35, 0.15, 0.16), (0.02, 1.35, 0.15, 0.16), (0.24, 1.35, 0.15, 0.16),
         (-0.15, 1.7, 0.2, 0.12), (0.2, 1.7, 0.18, 0.15))
FRONT = 0.53
SHELF_FEET = {"L": (-0.12, 0.0, 10), "R": (0.12, -0.08, -14)}
AT_SHELF = {"hips": (0.0, 0.02, 0.918), "hips_r": (2, 2, 0), "chest_r": (0, 5, 0), "head_r": (6, 36, 2)}
PAD = {"at": (-0.12, 0.25, -0.175), "fingers": (0.75, 0.55, 0.2), "palm": (0.1, -0.55, 0.85)}


def shelf(clip):
    clip.hold("L", "datapad")
    for z in BOARDS:
        clip.props.append(((0, SHELF + 0.17, z - 0.0125), (1.1, 0.34, 0.025), (0.4, 0.42, 0.45, 1)))
    for x, z, wide, high in GOODS:
        clip.props.append(((x, FRONT + 0.1, z + high / 2), (wide, 0.2, high), (0.5, 0.38, 0.24, 1)))
    clip.middle, clip.far = (0, 0.15, 1.0), 4.4
    return clip


def pad(clip, t, **how):
    """The datapad on the left palm before the chest."""
    clip.hand("L", t, "chest", PAD["at"], PAD["fingers"], PAD["palm"], (-0.7, -0.45, -0.8), **how)


def on_pad(clip, t, along=0.0, up=0.0, off=0.0, **how):
    """The right fingertips on the datapad, `off` metres over it."""
    turned = from_hand("L", PAD["fingers"], PAD["palm"], (-0.75, 0.45, -0.5), (-0.1, -0.6, -0.8))
    point = (-0.09 - along, 0.03 + up, -0.042 - off)
    clip.hand("R", t, "handL", *fingertips(point, *turned), (0.8, -0.35, -0.7), **how)


def notes(clip, *taps):
    """Presses on the datapad at uneven moments, (time, along, up)."""
    for t, along, up in taps:
        on_pad(clip, t - 0.09, along, up, off=0.02)
        on_pad(clip, t, along, up)
        on_pad(clip, t + 0.1, along, up, off=0.015)


def goods(clip, t, x, z, back=0.0, **how):
    """The right fingertips on the front of something on a board."""
    clip.hand("R", t, "world", *fingertips((x, FRONT - back, z), (-0.15, 1, 0.12 + 1.2 * max(z - 1.5, 0)), (-0.35, -0.1, -1)),
              (0.75, -0.6, -0.6), **how)


def shelf_check():
    start = shelf(Clip("shelf_check_start", 1.7, seed=81))
    stands(start, 0)
    at(start, 0.4, {"hips": (0.015, 0, 0.92), "head_r": (0, 4, 0)})
    at(start, 1.2, AT_SHELF, 1.7)
    stand_feet(start, 0.2, "L")
    feet_at(start, 0.55, SHELF_FEET, "L", arc=0.03)
    stand_feet(start, 0.6, "R")
    feet_at(start, 0.95, SHELF_FEET, "R", arc=0.03)
    feet_at(start, 1.7, SHELF_FEET)
    hang(start, "L", 0.25)
    pad(start, 0.95, arc=(-0.04, 0.05, 0))
    pad(start, 1.7)
    hang(start, "R", 0.6)
    on_pad(start, 1.35, 0.0, 0.02, off=0.02, arc=(0.02, 0.03, 0))
    on_pad(start, 1.7, 0.0, 0.02, off=0.02)
    start.key("curlL", (0, 0.4), (0.9, 0.3)).key("curlR", (0, 0.35), (1.3, 0.45))
    yield quiet(start, sway=0.0, look=0.8)

    loop = shelf(Clip("shelf_check_loop", 18, loop=True, seed=82))
    at(loop, 0, AT_SHELF, 1.7)
    counting = {"hips": (-0.02, 0.05, 0.915), "hips_r": (8, 5, 0), "chest_r": (14, 6, 0), "head_r": (24, 12, 0)}
    at(loop, 2.5, counting, 2.9)
    at(loop, 4.3, {"hips": (0.02, 0.05, 0.915), "hips_r": (-2, 5, 0), "chest_r": (2, 6, 0), "head_r": (-12, 11, 0)}, 4.7)
    at(loop, 5.7, AT_SHELF, 7.3)
    at(loop, 9.0, {"hips": (0.03, 0.085, 0.93), "hips_r": (4, 7, 0), "chest_r": (8, 2, -4), "head_r": (-4, -24, 0)}, 9.7)
    at(loop, 10.7, {"hips": (0.03, 0.02, 0.918), "hips_r": (-2, 2, 0), "chest_r": (-3, 2, 0), "head_r": (6, -10, 5)}, 11.1)
    at(loop, 12.3, {"hips": (0.02, -0.03, 0.885), "hips_r": (-4, 19, 0), "chest_r": (-4, 13, 4), "head_r": (4, 32, 10)}, 13.3)
    at(loop, 14.6, AT_SHELF, 15.1)
    loop.tracks["head_r"] += [(3.5, (6, 11, 0)), (6.4, (2, 34, -3)), (15.9, (12, 4, -8)), (16.6, (16, 6, -8))]
    at(loop, 17.4, AT_SHELF)
    feet_at(loop, 0, SHELF_FEET)
    feet_at(loop, 8.2, SHELF_FEET)
    feet_at(loop, 8.9, SHELF_FEET, heel=17)
    feet_at(loop, 9.8, SHELF_FEET, heel=17)
    feet_at(loop, 10.4, SHELF_FEET)
    shift(loop, (0, 0), (1.8, 0), (2.7, -0.7), (4.3, 0.4), (5.6, 0.7), (7.9, 0.6), (8.9, 0), (10.2, 0.8), (12.0, 0.2), (13.4, 0),
          (14.8, -0.9), (16.9, -0.8), (17.7, 0))
    pad(loop, 0)
    # Reads, counts three things on the middle board, notes the number.
    on_pad(loop, 0, 0.0, 0.02, off=0.02)
    notes(loop, (0.6, 0.0, 0.02), (1.0, 0.015, -0.01), (1.65, -0.01, 0.03))
    for n, (t, x) in enumerate(((2.65, -0.17), (3.4, 0.04), (4.45, 0.24))):
        goods(loop, t - 0.14, x, 1.44, back=0.035, arc=(0, -0.05, 0) if n else (0.03, -0.02, 0))
        goods(loop, t, x, 1.44, touch=True)
        goods(loop, t + 0.16, x, 1.44, back=0.025)
    notes(loop, (5.75, -0.02, 0.04), (5.98, 0.0, 0.04), (6.35, 0.02, 0.035), (7.1, 0.0, -0.02))
    # Pushes something straight on the top board and rests the hand on the middle one.
    goods(loop, 8.95, 0.2, 1.765, back=0.02, arc=(0.05, -0.02, 0))
    goods(loop, 9.2, 0.2, 1.765, touch=True)
    goods(loop, 9.6, 0.2, 1.765, touch=True)
    rest = ("world", (0.31, SHELF - 0.075, 1.38), (-0.25, 1, -0.1), (0, -0.1, -1), (0.8, -0.6, -0.6))
    loop.hand("R", 10.4, *rest, arc=(0.03, -0.05, 0), touch=True)
    loop.hand("R", 11.3, *rest, touch=True)
    # Bends to the low board and turns something there a little.
    goods(loop, 12.25, 0.08, 1.1, arc=(0.05, -0.1, 0), touch=True)
    goods(loop, 12.6, 0.08, 1.1, touch=True)
    goods(loop, 13.0, 0.13, 1.1, touch=True)
    goods(loop, 13.3, 0.13, 1.1, touch=True)
    # Thinks with the fingers at the chin, then reads again.
    on_pad(loop, 14.3, 0.0, 0.0, off=0.03, arc=(0.04, -0.06, 0.02))
    on_pad(loop, 14.9, 0.01, 0.0, off=0.02)
    chin = ("head", (0.075, 0.15, -0.1), (-0.65, -0.12, 0.75), (-0.25, -0.95, -0.1), (0.75, -0.2, -0.9))
    loop.hand("R", 15.6, *chin, arc=(0.02, 0.05, 0), touch=True)
    loop.hand("R", 16.6, *chin, touch=True)
    on_pad(loop, 17.4, 0.0, 0.02, off=0.02, arc=(0.02, 0.05, 0))
    loop.key("curlL", (0, 0.3))
    loop.key("curlR", (0, 0.45), (8, 0.45), (8.9, 0.3), (9.7, 0.3), (10.4, 0.15), (11.4, 0.15), (12.2, 0.4), (14.9, 0.45), (15.6, 0.6),
             (16.6, 0.6), (17.4, 0.45))
    loop.talk((2.6, 2.95), (3.4, 3.7), (4.45, 4.8), loud=0.35)
    loop.sound(9.25, "crate").sound(12.75, "crate")
    yield quiet(loop, sway=0.003, look=1.2)

    end = shelf(Clip("shelf_check_end", 1.6, seed=83))
    at(end, 0, AT_SHELF)
    at(end, 0.5, {"hips": (-0.01, 0.0, 0.92), "hips_r": (0, 1, 0), "chest_r": (0, 3, 0), "head_r": (4, 10, 0)})
    stands(end, 1.3, 1.6)
    feet_at(end, 0, SHELF_FEET)
    feet_at(end, 0.3, SHELF_FEET, "R")
    stand_feet(end, 0.6, "R", arc=0.03)
    feet_at(end, 0.65, SHELF_FEET, "L")
    stand_feet(end, 1.0, "L", arc=0.03)
    on_pad(end, 0, 0.0, 0.02, off=0.02)
    hang(end, "R", 0.75, forward=0.08, arc=(0.05, 0.03, 0))
    pad(end, 0)
    pad(end, 0.35)
    hang(end, "L", 1.05, forward=0.08, arc=(-0.04, 0.04, 0))
    end.key("curlL", (0, 0.3), (1.0, 0.4)).key("curlR", (0, 0.45), (0.8, 0.35))
    yield quiet(end, sway=0.0, look=0.8)


CLIPS = (repair, panel_repair, console_type, console_stuck, sweep, crate_lift, crate_carry, crate_turns, crate_put, shelf_check)
