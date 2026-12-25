"""Cold and rain: the hands over a fire, the arms around the body in the rain,
rain wiped from the face. Motion sheets: sheets/weather.md."""
import numpy as np

from motion import Clip, curve
from poses import ANKLE_Y, hang, stand_feet
from rig import SIDES, sign

STOOD = {"hips": (0, 0, 0.925), "hips_r": (0, 0, 0), "chest_r": (0, 2, 0), "head_r": (0, 0, 0)}
STOOD_FEET = {"L": (-0.1, ANKLE_Y, 9), "R": (0.1, ANKLE_Y - 0.02, -9)}


def stands(clip, t, late=0.25):
    """The end of a clip: the arms hang from `late` seconds before `t`."""
    stand_feet(clip, t)
    for s in SIDES:
        hang(clip, s, t - late)
        hang(clip, s, t)


def moves_foot(clip, side, leave, land, start, stop, arc=0.03):
    """One step from the place `start` to the place `stop`, each x, y and yaw."""
    for t, (x, y, yaw) in ((leave, start), (land, stop)):
        clip.foot(side, t, x, y, yaw=yaw, arc=arc)
    return clip


# ---- the hands over a fire -----------------------------------------------

BARREL, BARREL_TOP = 0.5, 0.85
WARM = {"hips": (-0.025, -0.015, 0.913), "hips_r": (0, 5, 2.5), "chest_r": (2, 13, -2.5), "head_r": (0, 22, 0),
        "shrug": (2, 6)}
WARM_FEET = {"L": STOOD_FEET["L"], "R": (0.15, -0.05, -13)}


def barrel(clip):
    clip.props.append(((0, BARREL + 0.28, BARREL_TOP / 2), (0.56, 0.56, BARREL_TOP), (0.42, 0.24, 0.14, 1)))
    clip.middle = (0, 0.15, 0.9)
    return clip


def over_heat(clip, side, t, turn=0.0, up=0.0, ahead=0.0, **how):
    """A hand over the barrel. `turn` 0 has the palm toward the heat, 1 the
    back of the hand."""
    x = sign(side)
    angle = np.pi * turn
    palm = np.cos(angle) * np.array([0, 0.8, -0.6]) + np.sin(angle) * np.array([-x, 0, 0])
    high, far = (-0.28, 0.37) if side == "R" else (-0.31, 0.33)
    clip.hand(side, t, "free", (-0.055 * x, far + ahead, high + up), (-0.12 * x, 0.6, 0.8), tuple(palm),
              (0.7 * x, -0.45, -0.8), **how)


def rubs(clip, strokes):
    """The right palm on the left one. `strokes` are (time, metres along the
    left hand); the left hand moves a little the other way."""
    for k, (t, slide) in enumerate(strokes):
        come = (0, 0.02, 0.02) if k == 0 else (0, 0, 0)
        clip.hand("L", t, "free", (0.135, 0.28 - 0.25 * slide, -0.27 - 0.2 * slide), (0.45, 0.85, 0.2), (0.85, -0.45, 0),
                  (-0.8, -0.2, -0.8), arc=come)
        clip.hand("R", t, "handL", (slide - 0.007, -0.037, -0.055), (-0.9, 0.4, 0), (0, 0, 1), (0.8, -0.2, -0.8),
                  arc=come, touch=k > 0)


def under_arm(clip, side, t, **how):
    """A hand flat on the ribs under the other arm."""
    x = sign(side)
    clip.hand(side, t, "chest", (-0.09 * x, 0.135, -0.055 if side == "R" else -0.125), (-0.75 * x, -0.65, 0.1),
              (0.65 * x, -0.75, 0), (0.6 * x, 0.1, -1), **how)


def warm_hands():
    base = WARM
    start = barrel(Clip("warm_hands_start", 2.0, seed=41))
    start.key("hips", (0, STOOD["hips"]), (0.45, (-0.035, 0.0, 0.919)), (1.1, (-0.02, -0.02, 0.914)), (2.0, base["hips"]))
    start.key("hips_r", (0, (0, 0, 0)), (0.5, (0, 1, 2)), (1.2, (0, 5, 2)), (2.0, base["hips_r"]))
    start.key("chest_r", (0, STOOD["chest_r"]), (0.45, (0, 4, -2)), (1.2, (4, 15, -2)), (2.0, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.45, (2, 26, 0)), (1.3, (1, 27, 0)), (2.0, base["head_r"]))
    for s in SIDES:
        start.key("shrug" + s, (0, (0, 0)), (0.6, (1, 2)), (1.2, (6, 8)), (2.0, base["shrug"]))
    stand_feet(start, 0)
    moves_foot(start, "R", 0.35, 0.78, STOOD_FEET["R"], WARM_FEET["R"])
    for s, late in (("R", 0.0), ("L", 0.15)):
        hang(start, s, 0)
        hang(start, s, 0.35 + late)
        over_heat(start, s, 1.1 + late, turn=0.3, up=0.03, arc=(0.03 * sign(s), 0.05, 0))
        over_heat(start, s, 1.6 + late)
        over_heat(start, s, 2.0)
        start.key("curl" + s, (0, 0.35), (0.9 + late, 0.4), (1.6 + late, 0.03), (2.0, 0.08))
    start.alive(sway=0.0, look=0.8)
    yield start

    loop = barrel(Clip("warm_hands_loop", 18, loop=True, seed=42))
    right = (0.035, -0.035, 0.915)
    loop.key("hips", (0, base["hips"]), (5.6, base["hips"]), (7.2, (-0.015, -0.02, 0.911)), (9.6, base["hips"]),
             (12.0, (-0.02, -0.025, 0.914)), (13.4, right), (15.2, right), (16.6, base["hips"]))
    loop.key("hips_r", (0, base["hips_r"]), (12.0, base["hips_r"]), (13.4, (2, 1, -3)), (15.2, (2, 1, -3)), (16.6, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (2.7, base["chest_r"]), (3.7, (1, 16, -2)), (5.3, (3, 16, -3)), (6.2, (0, 12, -2)),
             (8.4, (-1, 13, -3)), (10.2, (-5, 9, -2)), (11.4, (-5, 9, -2)), (12.7, (0, 3, 0)), (13.6, (5, 7, 3)), (15.1, (5, 9, 3)),
             (16.4, (1, 16, -2)), (17.4, base["chest_r"]))
    loop.key("head_r", (0, base["head_r"]), (1.6, (-3, 24, 1)), (2.8, (0, 20, 0)), (3.6, (-5, 33, -2)), (5.2, (4, 31, 2)),
             (6.0, (0, 24, 0)), (8.4, (1, 19, 0)), (9.3, (-4, 9, 0)), (10.1, (-38, -2, -1)), (11.3, (-46, 0, -2)), (12.1, (-6, 7, 0)),
             (13.2, (32, 3, 2)), (14.8, (37, 5, 2)), (15.7, (5, 16, 0)), (16.6, (0, 27, 0)))
    for s in SIDES:
        loop.key("shrug" + s, (0, base["shrug"]), (5.4, base["shrug"]), (6.2, (5, 10)), (8.4, (5, 10)), (9.4, (0, 6)), (12.1, (2, 6)),
                 (12.9, (14, 9)), (14.0, (10, 9)), (15.3, (12, 9)), (16.5, (-1, 6)), (17.4, base["shrug"]))
        x, y, yaw = WARM_FEET[s]
        loop.foot(s, 0, x, y, yaw=yaw)
    for s, late in (("R", 0.0), ("L", 0.4)):
        over_heat(loop, s, 0)
        over_heat(loop, s, 1.3 + late, up=0.015, ahead=0.01)
        over_heat(loop, s, 2.8 + late)
        over_heat(loop, s, 3.12 + late, turn=0.5, up=0.01)
        over_heat(loop, s, 3.5 + late, turn=0.95, up=-0.01)
        over_heat(loop, s, 5.1 + late / 2, turn=0.9)
        over_heat(loop, s, 9.35 + late / 3, up=0.02)
        over_heat(loop, s, 10.4 + late, up=-0.005, ahead=0.015)
        over_heat(loop, s, 11.9 + late / 2)
        under_arm(loop, s, 12.65 + late * 0.7, arc=(0.05 * sign(s), 0.03, 0.02), touch=True)
        under_arm(loop, s, 15.45 - late / 2, touch=True)
        over_heat(loop, s, 16.3 - late / 2, up=0.02, arc=(0.05 * sign(s), 0.04, 0))
        loop.key("curl" + s, (0, 0.08), (0.9 + late, 0.22), (1.7 + late, 0.0), (2.8, 0.1), (3.6 + late, 0.3), (4.5, 0.15), (5.9, 0.12),
                 (8.6, 0.12), (9.5, 0.0), (10.6 + late, 0.2), (12.6, 0.3), (15.4, 0.3), (16.4 + late, 0.0))
    rubs(loop, ((5.95, 0.03), (6.2, -0.035), (6.42, 0.035), (6.67, -0.03), (6.9, 0.03), (7.15, 0.0), (7.42, 0.0),
                (7.82, 0.04), (8.15, -0.035), (8.55, 0.03)))
    loop.alive(sway=0.004, look=1.2, breath=1.2)
    yield loop

    end = barrel(Clip("warm_hands_end", 1.8, seed=43))
    end.key("hips", (0, base["hips"]), (0.6, (-0.03, -0.01, 0.916)), (1.2, (-0.005, 0, 0.922)), (1.8, STOOD["hips"]))
    end.key("hips_r", (0, base["hips_r"]), (0.7, (0, 2, 2)), (1.3, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.35, (1, 13, -2)), (0.9, (0, 4, -1)), (1.4, (0, 1, 0)), (1.8, STOOD["chest_r"]))
    end.key("head_r", (0, base["head_r"]), (0.4, (0, 24, 0)), (0.9, (0, 6, 0)), (1.4, (0, 0, 0)))
    for s in SIDES:
        end.key("shrug" + s, (0, base["shrug"]), (0.4, (6, 9)), (1.0, (2, 3)), (1.5, (0, 0)))
        end.key("curl" + s, (0, 0.08), (0.6, 0.12), (1.2, 0.35))
        over_heat(end, s, 0)
    rubs(end, ((0.32, 0.03), (0.52, -0.035), (0.72, 0.03)))
    stand_feet(end, 0, "L")
    moves_foot(end, "R", 0.8, 1.2, WARM_FEET["R"], STOOD_FEET["R"])
    end.foot("R", 0, *WARM_FEET["R"][:2], yaw=WARM_FEET["R"][2])
    hang(end, "L", 1.25, forward=0.1)
    hang(end, "R", 1.4, forward=0.1)
    stands(end, 1.8, late=0.12)
    end.alive(sway=0.0, look=0.8)
    yield end


# ---- the rain ------------------------------------------------------------

RAIN = {"hips": (0.012, -0.02, 0.909), "hips_r": (0, 4, 0), "chest_r": (0, 19, 0), "head_r": (3, 25, 2), "shrug": (17, 14)}
RAIN_FEET = {"L": (-0.065, -0.03, 5), "R": STOOD_FEET["R"]}


def holds_self(clip, side, t, tight=0.0, **how):
    """A hand around the other upper arm, the right forearm over the left."""
    if side == "L":
        clip.hand("L", t, "chest", (0.115, 0.125, -0.115 + tight), (0.88, -0.45, 0.12), (-0.45, -0.88, 0), (-0.55, 0.2, -1), **how)
    else:
        clip.hand("R", t, "chest", (-0.11, 0.175, -0.07 + tight), (-0.88, -0.36, 0.3), (0.36, -0.92, 0), (0.55, 0.2, -1), **how)


# Seconds from the first touch, the right wrist from the head, and the way of
# the fingers: the forehead, the eyes, the cheek, the chin.
WIPE = ((0.0, (0.065, 0.13, 0.05), (-0.5, 0.0, 0.85)), (0.3, (0.05, 0.14, 0.01), (-0.52, 0.02, 0.8)),
        (0.55, (0.055, 0.138, -0.03), (-0.58, 0.06, 0.72)), (0.72, (0.07, 0.125, -0.065), (-0.68, 0.1, 0.6)))


def wipes_face(clip, t, slow=1.0, arc=(0.05, 0.05, 0.0)):
    """The right hand from the forehead to the chin."""
    for k, (late, at, fingers) in enumerate(WIPE):
        clip.hand("R", t + late * slow, "head", at, fingers, (-0.1, -1, 0.1), (0.85, 0.15, -0.8),
                  arc=arc if k == 0 else (0, 0, 0), touch=True)


def shivers(clip, *spans):
    """A shiver through the shoulders and the chest in each span (from, to,
    strength)."""
    strong = np.zeros(clip.frames)
    for start, stop, size in spans:
        strong += curve(clip.t, [(start, 0), (start + 0.25 * (stop - start), size), (stop, 0)])[:, 0]
    wave = np.sin(2 * np.pi * 6.1 * clip.t + 1.3 * np.sin(2 * np.pi * 1.7 * clip.t))
    for track, amount in (("shrugL", (1.9, 1.2)), ("shrugR", (-1.7, 1.4)), ("chest_r", (1.6, 0.9, 1.1)), ("head_r", (1.3, 1.0, 0.8))):
        clip.added.setdefault(track, []).append((strong * wave)[:, None] * np.array(amount))
    return clip


def stamps(clip, side, *lands):
    """The foot stamps where it stands at each time of `lands`, with the
    height it falls from."""
    x, y, yaw = RAIN_FEET[side]
    for t, high in lands:
        clip.foot(side, t - 0.42, x, y, yaw=yaw)
        clip.foot(side, t - 0.14, x, y + 0.01, yaw=yaw, heel=12, lift=high, arc=0)
        clip.foot(side, t, x, y, yaw=yaw, arc=0)
        jolt = high / 0.1
        clip.add("hips", (0, (0, 0, 0)), (t - 0.05, (0, 0, 0)), (t + 0.05, (0, 0, -0.007 * jolt)), (t + 0.3, (0, 0, 0)))
        clip.add("head_r", (0, (0, 0, 0)), (t - 0.05, (0, 0, 0)), (t + 0.08, (0, 3.5 * jolt, 0)), (t + 0.4, (0, 0, 0)))
        clip.sound(t, "step")


def rain_huddle():
    base = RAIN
    start = Clip("rain_huddle_start", 1.8, seed=44)
    start.key("hips", (0, STOOD["hips"]), (0.3, (0.0, 0.0, 0.916)), (0.6, (0.03, -0.005, 0.915)), (1.2, (0.01, -0.01, 0.914)),
              (1.8, base["hips"]))
    start.key("hips_r", (0, (0, 0, 0)), (0.5, (0, 3, -2)), (1.2, base["hips_r"]))
    start.key("chest_r", (0, STOOD["chest_r"]), (0.3, (0, 9, 0)), (0.8, (-3, 11, 0)), (1.3, (3, 14, 0)), (1.8, base["chest_r"]))
    start.key("head_r", (0, (0, 0, 0)), (0.28, (-6, 20, 4)), (0.8, (-4, 17, 3)), (1.3, (2, 22, 2)), (1.8, base["head_r"]))
    for s in SIDES:
        start.key("shrug" + s, (0, (0, 0)), (0.25, (12, 5)), (0.8, (9, 9)), (1.4, (15, 13)), (1.8, base["shrug"]))
    stand_feet(start, 0)
    moves_foot(start, "L", 0.5, 0.88, STOOD_FEET["L"], RAIN_FEET["L"])
    for s, late in (("L", 0.0), ("R", 0.17)):
        hang(start, s, 0)
        hang(start, s, 0.22 + late, forward=0.08, out=0.09)
        holds_self(start, s, 0.95 + late, arc=(0.03 * sign(s), 0.09, 0), touch=True)
        holds_self(start, s, 1.45 + late / 2, tight=0.015, touch=True)
        holds_self(start, s, 1.8, touch=True)
        start.key("curl" + s, (0, 0.35), (0.7, 0.2), (1.2, 0.45))
    start.alive(sway=0.0, look=0.8)
    yield start

    loop = Clip("rain_huddle_loop", 16, loop=True, seed=45, rate=30)
    left, right = (-0.03, -0.012, 0.912), (0.045, -0.012, 0.912)
    loop.key("hips", (0, base["hips"]), (1.6, (-0.015, -0.014, 0.91)), (2.9, (0.015, -0.012, 0.911)), (3.7, left), (5.0, left),
             (6.2, base["hips"]), (9.6, (0.0, -0.014, 0.91)), (12.0, (0.015, -0.01, 0.913)), (12.75, right), (13.6, right),
             (15.0, base["hips"]))
    loop.key("hips_r", (0, base["hips_r"]), (3.7, (0, 3, 2.5)), (5.0, (0, 3, 2.5)), (6.2, base["hips_r"]), (12.75, (0, 3, -2.5)),
             (13.6, (0, 3, -2.5)), (15.0, base["hips_r"]))
    loop.key("chest_r", (0, base["chest_r"]), (1.8, (3, 20, 1)), (3.6, (0, 18, -2)), (5.0, (0, 18, -2)), (5.7, (0, 22, 0)),
             (7.3, (0, 15, 0)), (8.2, (-3, 17, 1)), (9.3, (-2, 14, 0)), (10.3, (0, 14, 0)), (11.1, (3, 6, -2)), (11.9, (3, 7, -2)),
             (12.5, (-1, 16, 1)), (13.6, (0, 15, 2)))
    loop.key("head_r", (0, base["head_r"]), (1.5, (8, 27, 3)), (3.2, (-3, 24, 0)), (4.9, (-2, 26, 0)), (5.8, (0, 31, 1)),
             (7.2, (2, 20, 0)), (8.0, (-7, 27, 3)), (8.7, (-4, 19, 3)), (9.3, (2, 10, 1)), (10.2, (3, 17, 0)), (11.05, (15, -23, -7)),
             (11.8, (18, -21, -8)), (12.2, (-14, 17, 5)), (12.8, (-8, 24, 4)), (13.8, (0, 22, 0)))
    for s in SIDES:
        loop.key("shrug" + s, (0, base["shrug"]), (2.5, (15, 14)), (5.7, (21, 16)), (7.0, base["shrug"]), (10.4, (11, 11)),
                 (11.2, (9, 7)), (12.3, (17, 13)), (14.3, (15, 13)))
        x, y, yaw = RAIN_FEET[s]
        loop.foot(s, 0, x, y, yaw=yaw)
    loop.add("shrugR", (0, (0, 0)), (7.4, (0, 0)), (8.1, (5, 4)), (9.0, (1, 2)), (9.8, (0, 0)))
    stamps(loop, "R", (4.15, 0.09), (4.85, 0.12))
    stamps(loop, "L", (13.2, 0.1))
    shivers(loop, (5.3, 6.5, 1.0), (13.9, 14.8, 0.6))
    holds_self(loop, "L", 0, touch=True)
    holds_self(loop, "R", 0, touch=True)
    holds_self(loop, "R", 7.45, touch=True)
    wipes_face(loop, 8.1, slow=1.2)
    holds_self(loop, "R", 9.75, arc=(0.04, 0.06, 0), touch=True)
    loop.key("curlL", (0, 0.45))
    loop.key("curlR", (0, 0.45), (7.4, 0.45), (8.1, 0.18), (9.0, 0.3), (9.8, 0.45))
    loop.breathe(0.6, seconds=2.6)
    loop.alive(sway=0.003, look=1.2, breath=0.5)
    yield loop

    end = Clip("rain_huddle_end", 1.6, seed=46)
    end.key("hips", (0, base["hips"]), (0.5, (0.03, -0.005, 0.916)), (1.0, (0.005, 0, 0.922)), (1.6, STOOD["hips"]))
    end.key("hips_r", (0, base["hips_r"]), (0.6, (0, 1, -2)), (1.1, (0, 0, 0)))
    end.key("chest_r", (0, base["chest_r"]), (0.35, (0, 11, 0)), (0.9, (0, 2, 0)), (1.3, (0, 1, 0)), (1.6, STOOD["chest_r"]))
    end.key("head_r", (0, base["head_r"]), (0.4, (-3, 5, 1)), (1.0, (0, 1, 0)), (1.4, (0, 0, 0)))
    for s in SIDES:
        end.key("shrug" + s, (0, base["shrug"]), (0.6, (10, 7)), (1.4, (0, 0)))
        end.key("curl" + s, (0, 0.45), (0.5, 0.25), (1.1, 0.35))
    stand_feet(end, 0, "R")
    end.foot("L", 0, *RAIN_FEET["L"][:2], yaw=RAIN_FEET["L"][2])
    moves_foot(end, "L", 0.5, 0.88, RAIN_FEET["L"], STOOD_FEET["L"])
    for s, late in (("R", 0.0), ("L", 0.16)):
        holds_self(end, s, 0, touch=True)
        holds_self(end, s, 0.12 + late, touch=True)
        hang(end, s, 0.82 + late, forward=0.13, out=0.09, arc=(0.05 * sign(s), 0.1, 0))
    stands(end, 1.6)
    end.alive(sway=0.0, look=0.8)
    yield end


def wipe_rain():
    clip = Clip("wipe_rain", 2.8, seed=47)
    clip.key("hips", (0, STOOD["hips"]), (0.5, (-0.022, -0.004, 0.921)), (1.7, (-0.022, -0.004, 0.921)), (2.6, STOOD["hips"]))
    clip.key("hips_r", (0, (0, 0, 0)), (0.6, (-1, 1, 2)), (1.7, (-2, 0, 2)), (2.5, (0, 0, 0)))
    clip.key("chest_r", (0, STOOD["chest_r"]), (0.5, (-3, 8, 1)), (1.0, (-3, 6, 0)), (1.35, (-4, 4, 0)), (1.65, (-10, 9, 3)),
             (2.1, (-3, 5, 0)), (2.7, STOOD["chest_r"]))
    clip.key("head_r", (0, (0, 0, 0)), (0.5, (-9, 32, 4)), (0.8, (-6, 25, 3)), (1.3, (-2, -1, 1)), (1.55, (-14, 14, 3)),
             (1.75, (-4, 14, 0)), (1.88, (20, 13, 0)), (2.02, (-20, 12, 0)), (2.16, (11, 8, 0)), (2.3, (-6, 4, 0)), (2.55, (0, 1, 0)))
    clip.key("shrugR", (0, (0, 0)), (0.6, (9, 6)), (1.2, (4, 4)), (1.7, (0, 3)), (2.4, (0, 0)))
    clip.key("shrugL", (0, (0, 0)), (0.6, (4, 3)), (1.3, (2, 1)), (2.2, (0, 0)))
    stand_feet(clip, 0)
    hang(clip, "L", 0)
    hang(clip, "L", 1.0, forward=0.02, out=0.09)
    hang(clip, "L", 1.75, forward=-0.03, out=0.1)
    hang(clip, "R", 0)
    wipes_face(clip, 0.58, slow=0.95, arc=(-0.02, 0.15, -0.02))
    clip.hand("R", 1.5, "free", (0.02, 0.36, -0.14), (-0.45, 0.6, 0.6), (-0.3, 0.55, -0.7), (0.8, -0.3, -0.7))
    clip.hand("R", 1.7, "free", (0.2, 0.3, -0.36), (0.45, 0.55, -0.75), (-0.55, -0.35, -0.6), (0.8, -0.5, -0.4), arc=(0.02, 0.04, 0.02))
    clip.hand("R", 1.88, "free", (0.17, 0.25, -0.4), (0.25, 0.5, -0.85), (-0.75, -0.2, -0.4), (0.8, -0.6, -0.3))
    clip.key("curlR", (0, 0.35), (0.5, 0.15), (1.1, 0.25), (1.45, 0.55), (1.68, 0.02), (1.95, 0.1), (2.5, 0.35))
    stands(clip, 2.8, late=0.3)
    clip.alive(sway=0.0, look=0.8)
    yield clip


CLIPS = (warm_hands, rain_huddle, wipe_rain)
