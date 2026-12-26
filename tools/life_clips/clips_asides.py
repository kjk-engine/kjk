"""What somebody does once in a while in the middle of something long: a seat
grows hard, a guest wants food, a card is played. Each clip begins and ends in
the first pose of the loop it interrupts. Sheet: sheets/asides.md."""
import numpy as np

import clips_counters as bar
import clips_leaning as wall
import rig
from clips_idle import at, fingertips, quiet, shift
from clips_meals import bowl
from clips_sitting import (EASY, EASY_FEET, EASY_KNEES, EDGE, FEET, HIPS, SEAT, TIRED, crate, easy_foot, elbows_on_knees, feet_down,
                           hand_on_thigh, on_edge)
from clips_together import (CARD_HIPS, HIGH, LIES, LIPS, REACH, SURE, THINKS, at_cards, card_legs, card_table, fan, hand, low_cards,
                            nods, on_table, shakes, sure, thigh, thinks)
from clips_trades import (BOWL_RIM, COOK_FEET, EATS, EATS_FEET, FIST_ELBOW, POT, RAG, RIM, STIRS, beside_bowl, chews, counter, drops_food, feet_at,
                          in_pot, on_rag, round_bowl, spoon, stirs, takes_food)
from motion import Clip
from poses import crossed, on_wall
from rig import SIDES, sign

BLEND = 0.5


def around(clip, pose):
    """The clip begins and ends in `pose`."""
    for name, value in pose.items():
        if name in clip.tracks:
            clip.key(name, (0, value), (clip.length, value))
    return clip


def between(clip, **keys):
    """Keys of each track between its first and its last."""
    for name, values in keys.items():
        first, last = clip.tracks[name][0], clip.tracks[name][-1]
        clip.key(name, first, *values, (clip.length, last[1]))
    return clip


# ---- on the bench ------------------------------------------------------------

def sit_tired_shift():
    """It pushes itself up from its knees, moves on the hard seat, bends its
    back and sinks down again."""
    clip = around(crate(Clip("sit_tired_shift", 6.0, seat=SEAT, seed=111)), {**TIRED, "hips": HIPS, "kneeL": 16, "kneeR": 14, "curlL": 0.4, "curlR": 0.45})
    up = (0, HIPS[1] - 0.01, HIPS[2])
    between(clip,
            hips=[(1.2, HIPS), (1.6, (0.02, HIPS[1] - 0.02, HIPS[2] + 0.03)), (1.95, up), (4.2, up), (5.0, HIPS)],
            hips_r=[(0.7, (0, 5, 0)), (1.35, (2, 8, 3)), (1.65, (-3, 6, -3)), (2.1, (0, -5, 0)), (2.9, (0, -9, 0)), (3.9, (0, -3, 0)), (5.2, (0, 11, 0))],
            chest_r=[(0.7, (0, 24, 0)), (1.3, (3, 20, 3)), (1.7, (-3, 18, -3)), (2.2, (0, 8, 0)), (2.8, (0, -9, 0)), (3.3, (3, -8, 3)), (3.9, (-3, 9, 0)),
                     (4.45, (0, 27, 0)), (5.15, (0, 41, 0))],
            head_r=[(0.6, (0, 18, 0)), (1.2, (-14, 8, 0)), (1.8, (0, 12, 0)), (2.7, (2, -13, 0)), (3.2, (14, -10, 7)), (3.6, (-20, -2, -5)), (4.1, (-30, 5, -2)),
                    (4.6, (0, 16, 0)), (5.4, (0, 37, 0))],
            kneeL=[(1.4, 20), (4.6, 18)], kneeR=[(1.4, 17), (4.6, 15)],
            curlL=[(0.7, 0.2), (4.9, 0.25)], curlR=[(0.7, 0.2), (4.9, 0.25)])
    for s, late in (("L", 0.0), ("R", 0.06)):
        clip.key("shrug" + s, (0, (0, 0)), (2.0, (0, 0)), (2.8, (5, -12)), (3.3, (6, -10)), (3.9, (0, 0)), (6.0, (0, 0)))
        x = sign(s)
        hand_on_thigh(clip, s, 0.62 + late, down=-0.2, arc=(0.02 * x, 0.02, 0.03), touch=True)
        hand_on_thigh(clip, s, 1.95 + late, down=-0.2, touch=True)
        hand_on_thigh(clip, s, 2.6 + late, down=-0.08)
        hand_on_thigh(clip, s, 3.5 + late, down=-0.08)
        hand_on_thigh(clip, s, 4.3 + late, down=-0.2)
    elbows_on_knees(clip, 0, touch=True)
    elbows_on_knees(clip, 5.4, arc=(0, 0.04, 0.02), touch=True)
    elbows_on_knees(clip, 6.0, touch=True)
    feet_down(clip, 0)
    clip.foot("R", 1.15, *FEET["R"][:2], yaw=-12).foot("R", 1.5, FEET["R"][0] + 0.02, FEET["R"][1] - 0.05, yaw=-14, arc=0.03)
    clip.foot("R", 4.3, FEET["R"][0] + 0.02, FEET["R"][1] - 0.05, yaw=-14)
    feet_down(clip, 4.6, arc=0.025)
    clip.tracks["jaw"] = [(0, 0), (4.0, 0), (4.35, 0.25), (4.9, 0)]
    yield quiet(clip, sway=0, look=0.7, breath=1.5)


def sit_easy_shift():
    """It scratches the back of its head, looks behind it, and takes its
    weight from one hand to the other."""
    pose = {**EASY, "hips": HIPS, "curlL": 0.3, "curlR": 0.45, "kneeL": EASY_KNEES["L"], "kneeR": EASY_KNEES["R"]}
    clip = around(crate(Clip("sit_easy_shift", 5.6, seat=SEAT, seed=112)), pose)
    between(clip,
            hips=[(2.9, HIPS), (3.25, (-0.02, HIPS[1] + 0.02, HIPS[2] + 0.022)), (3.6, (-0.005, HIPS[1], HIPS[2])), (4.6, HIPS)],
            hips_r=[(0.8, (0, -11, 3)), (2.8, (0, -8, 2)), (3.3, (-3, 0, -5)), (3.8, (0, -8, 0)), (4.8, (0, -12, 3))],
            chest_r=[(0.8, (9, 31, 8)), (2.2, (6, 29, 9)), (3.0, (0, 28, 6)), (3.4, (-6, 27, -4)), (4.0, (-10, 28, 3)), (4.7, (0, 30, 12))],
            head_r=[(0.6, (8, 16, 6)), (0.95, (5, 22, 10)), (2.1, (12, 20, 9)), (2.6, (10, 5, 0)), (3.3, (-14, 16, 0)), (3.8, (-54, 4, -3)), (4.3, (-58, 5, -3)),
                    (4.9, (0, 7, 0))],
            shrugL=[(0.7, (9, 5)), (2.2, (8, 5)), (2.8, (0, 0)), (4.8, (0, 0))],
            shrugR=[(2.9, EASY["shrugR"]), (3.3, (-11, 0)), (4.2, EASY["shrugR"])],
            curlL=[(0.7, 0.35), (1.1, 0.5), (1.35, 0.3), (1.6, 0.5), (1.85, 0.3), (2.1, 0.45), (2.8, 0.3)])
    for s in SIDES:
        easy_foot(clip, s, 0)
    easy_foot(clip, "L", 3.0)
    clip.foot("L", 3.35, EASY_FEET["L"][0] + 0.04, EASY_FEET["L"][1] - 0.07, yaw=12, arc=0.03)
    clip.foot("L", 4.5, EASY_FEET["L"][0] + 0.04, EASY_FEET["L"][1] - 0.07, yaw=12)
    easy_foot(clip, "L", 4.85, arc=0.025)
    on_edge(clip, "R", 0, touch=True)
    hand_on_thigh(clip, "L", 0, down=-0.16, touch=True)
    for t, slide in ((0.75, 0.0), (1.05, 0.025), (1.3, -0.01), (1.55, 0.028), (1.8, -0.005), (2.1, 0.02)):
        clip.hand("L", t, "head", (-0.075, -0.115 - slide * 0.3, -0.005 + slide), (0.85, -0.3, 0.35), (0.25, 1, -0.1), (-1, 0.7, -1.5),
                  arc=(-0.1, 0.1, 0) if t == 0.75 else (0, 0, 0), touch=t > 0.75)
    hand_on_thigh(clip, "L", 2.75, down=-0.16, arc=(-0.08, 0.12, 0), touch=True)
    hand_on_thigh(clip, "L", 5.6, down=-0.16, touch=True)
    yield quiet(clip, sway=0, look=0.8)


# ---- at the counter ------------------------------------------------------------

def eat_shift():
    """A guest turns round with a full mouth to see who is there, one hand
    still round the bowl."""
    clip = around(counter(Clip("eat_shift", 6.4, seed=113), bowl=True), {**EATS, "curlL": 0.42, "curlR": 0.3})
    turned = {"hips": (0.03, 0.085, 0.918), "hips_r": (-24, 1, 0), "chest_r": (-34, 2, 2)}
    at(clip, 0.7, {"hips": (0.01, 0.12, 0.915), "hips_r": (0, 5, 0), "chest_r": (0, 8, 0), "head_r": (-10, 6, 0)})
    at(clip, 1.5, {**turned, "head_r": (-92, 2, -4)}, 2.9)
    at(clip, 3.4, {**turned, "chest_r": (-28, 3, 0), "head_r": (-58, 6, 3)}, 4.0)
    at(clip, 4.9, {"hips": (0.0, 0.12, 0.915), "hips_r": (0, 6, 0), "chest_r": (0, 9, 0), "head_r": (6, 14, 0)})
    feet_at(clip, 0, EATS_FEET)
    feet_at(clip, 0.85, EATS_FEET, "R")
    clip.foot("R", 1.25, 0.17, -0.1, yaw=-48, arc=0.035).foot("R", 4.1, 0.17, -0.1, yaw=-48)
    feet_at(clip, 4.55, EATS_FEET, "R", arc=0.035)
    round_bowl(clip, 0)
    round_bowl(clip, 6.4)
    beside_bowl(clip, 0)
    beside_bowl(clip, 0.55)
    hand(clip, "R", 1.45, "hip")
    hand(clip, "R", 4.0, "hip")
    beside_bowl(clip, 5.1, arc=(0.05, -0.05, 0.05))
    beside_bowl(clip, 6.4)
    clip.key("curlR", (0, 0.3), (1.0, 0.2), (1.5, 0.45), (4.0, 0.45), (4.9, 0.3), (6.4, 0.3)).key("curlL", (0, 0.42))
    chews(clip, 0.2, 4.4)
    nods(clip, (2.3, 5), (3.2, 6))
    yield quiet(clip, sway=0.0, look=0.9)


# Where a guest's bowl stands on the far side of the counter.
GUEST = (-0.05, 0.75)


def at_pot(name, length, seed):
    """The cook, who stirs before and after."""
    clip = around(counter(Clip(name, length, seed=seed)).hold("R", "spoon"), {**STIRS, "curlL": 0.2, "curlR": 0.85})
    feet_at(clip, 0, COOK_FEET)
    for t in (0, length):
        clip.hand("R", t, "world", *in_pot(0), FIST_ELBOW, touch=True)
        on_rag(clip, t)
    return clip


def counter_taste():
    """The cook tastes from the spoon, thinks about it, and nods."""
    clip = at_pot("counter_taste", 5.2, 135)
    at(clip, 0.7, {"hips_r": (-3, 6, 0), "chest_r": (-5, 11, 0), "head_r": (-12, 34, 2)})
    at(clip, 1.45, {"hips_r": (-2, 5, 0), "chest_r": (-3, 15, 0), "head_r": (-7, 25, -2)}, 1.8)
    at(clip, 2.4, {"hips": (0.0, 0.095, 0.916), "hips_r": (-1, 3, 0), "chest_r": (-2, 5, 0), "head_r": (8, -5, 4)}, 3.1)
    at(clip, 4.2, {"hips": (0.0, 0.1, 0.913), "hips_r": (0, 7, 0), "chest_r": (0, 13, 0), "head_r": (0, 34, 0)})
    nods(clip, (3.1, 7), (3.5, 5))
    drip = (POT[0], POT[1] - 0.01, RIM + 0.055)
    for t, down in ((0.55, 0.0), (0.72, 0.02), (0.87, 0.0)):
        clip.hand("R", t, "world", *spoon(np.subtract(drip, (0, 0, down)), (0.1, -0.5, 0.87)), FIST_ELBOW)
    taste = spoon(LIPS + [0.0, 0.012, 0.0], (0.85, 0.5, -0.15), (-0.1, 0.3, 0.9))
    for t, off in ((1.42, 0.0), (1.75, 0.0), (2.0, 0.05)):
        clip.hand("R", t, "head", np.add(taste[0], (off, off, -off)), *taste[1:], (0.85, -0.2, -0.7), arc=(0.03, 0.02, 0.0) if t == 1.42 else (0, 0, 0))
    clip.hand("R", 4.1, "world", *spoon((POT[0], POT[1] - 0.01, RIM + 0.07), (0.1, -0.5, 0.87)), FIST_ELBOW)
    clip.add("jaw", (0, 0), (1.2, 0), (1.42, 0.5), (1.7, 0.1), (2.1, 0.15), (2.4, 0), (2.7, 0.12), (3.0, 0), (5.2, 0))
    yield quiet(clip, sway=0, look=0.8)


def counter_food():
    """The left hand takes what is cut from the board, twice, and lets it fall
    into the pot. The spoon leans on the rim meanwhile."""
    clip = at_pot("counter_food", 6.0, 136)
    at(clip, 0.9, {"hips": (-0.01, 0.11, 0.912), "hips_r": (5, 9, 0), "chest_r": (9, 17, -2), "head_r": (28, 42, 0)}, 1.15)
    at(clip, 1.9, {"hips": (0.02, 0.11, 0.912), "hips_r": (-6, 8, 0), "chest_r": (-14, 15, 2), "head_r": (-16, 40, 2)}, 2.15)
    at(clip, 2.75, {"hips": (-0.005, 0.11, 0.912), "hips_r": (3, 9, 0), "chest_r": (8, 17, -1), "head_r": (22, 42, 0)}, 2.95)
    at(clip, 3.6, {"hips": (0.02, 0.11, 0.912), "hips_r": (-6, 8, 0), "chest_r": (-14, 14, 2), "head_r": (-18, 38, 4)}, 3.8)
    shift(clip, (0, 0), (1.0, -0.75), (2.0, 0.3), (2.8, -0.6), (3.7, 0.35), (5.2, 0), (6.0, 0))
    stirs(clip, [(0, 0, 0), (0.8, 0, 0.6), (1.4, 0, 1), (3.8, 0, 1), (4.3, 0, 0), (5.0, 1, 0), (6.0, 2, 0)])
    on_rag(clip, 0.35)
    takes_food(clip, 1.0, arc=(0, 0, 0.05))
    takes_food(clip, 1.25)
    drops_food(clip, 1.95, arc=(0, -0.03, 0.05))
    drops_food(clip, 2.2, up=0.02)
    takes_food(clip, 2.8, arc=(0, -0.02, 0.05))
    takes_food(clip, 2.98)
    drops_food(clip, 3.6, arc=(0, -0.03, 0.05))
    drops_food(clip, 3.8, up=0.01)
    on_rag(clip, 4.6, arc=(-0.02, -0.03, 0.04))
    clip.key("curlL", (0.5, 0.2), (0.9, 0.3), (1.2, 0.62), (1.95, 0.6), (2.12, 0.12), (2.7, 0.3), (2.95, 0.62), (3.6, 0.6), (3.72, 0.1), (4.5, 0.2))
    yield quiet(clip, sway=0, look=0.8)


def counter_wipe():
    """The rag goes over the counter in a few long strokes, and once back over
    a spot that does not come off."""
    clip = at_pot("counter_wipe", 5.6, 137)
    at(clip, 0.8, {"hips": (0.0, 0.1, 0.914), "hips_r": (3, 8, 0), "chest_r": (6, 16, -2), "head_r": (16, 42, 0)})
    clip.tracks["chest_r"] += [(1.3, (10, 16, -3)), (2.0, (-3, 16, 1)), (2.6, (9, 15, -3)), (3.2, (0, 18, 0))]
    clip.tracks["head_r"] += [(1.4, (26, 40, 0)), (2.1, (2, 43, 0)), (2.7, (24, 40, 0)), (3.3, (4, 44, 0)), (3.9, (2, 45, 2))]
    shift(clip, (0, 0), (1.0, -0.3), (3.2, -0.35), (4.6, 0), (5.6, 0))
    clip.hand("R", 0.8, "world", *in_pot(0), FIST_ELBOW, touch=True)
    clip.hand("R", 4.8, "world", *in_pot(0), FIST_ELBOW, touch=True)
    for t, x, y, bow in ((0.6, *RAG, 0.0), (1.3, -0.4, 0.51, -0.03), (2.0, 0.05, 0.52, -0.03), (2.6, -0.36, 0.5, 0.02), (3.2, -0.1, 0.57, -0.02),
                         (3.42, -0.16, 0.55, 0.0), (3.6, -0.1, 0.57, 0.0), (3.8, -0.16, 0.55, 0.0), (4.4, *RAG, 0.0)):
        on_rag(clip, t, x, y, arc=(0, bow, 0))
    clip.key("curlL", (0.7, 0.35), (4.2, 0.35))
    yield quiet(clip, sway=0, look=0.7)


def counter_greet():
    """Somebody new stands at the counter: the cook looks up, nods, and says
    with an open hand what there is."""
    clip = at_pot("counter_greet", 4.4, 138)
    at(clip, 0.55, {"hips": (0.0, 0.09, 0.917), "hips_r": (0, 3, 0), "chest_r": (0, 6, 0), "head_r": (0, 0, 0)}, 0.9)
    at(clip, 1.5, {"hips": (0.0, 0.11, 0.914), "hips_r": (2, 5, 0), "chest_r": (4, 8, 0), "head_r": (0, -2, 4)}, 2.7)
    at(clip, 3.4, {"hips": (0.0, 0.103, 0.912), "hips_r": (0, 7, 0), "chest_r": (0, 13, 0), "head_r": (0, 30, 0)})
    nods(clip, (0.95, 9), (2.3, 5))
    clip.hand("R", 3.6, "world", *in_pot(0), FIST_ELBOW, touch=True)
    on_rag(clip, 0.9)
    hand(clip, "L", 1.5, "offer", (0.05, 0.06, 0.02), arc=(-0.03, 0, 0.05))
    hand(clip, "L", 1.9, "aside", (0.0, 0.02, 0.02))
    hand(clip, "L", 2.4, "aside", (-0.02, 0.0, -0.01))
    on_rag(clip, 3.3)
    clip.key("curlL", (1.4, 0.12), (2.4, 0.15), (3.2, 0.2))
    clip.talk((1.3, 2.6), loud=0.9)
    yield quiet(clip, sway=0, look=0.8)


def counter_serve():
    """The cook ladles something from the pot into a guest's bowl and says
    what it is."""
    clip = around(counter(Clip("counter_serve", 6.0, seed=114)).hold("R", "spoon"), {**STIRS, "curlL": 0.2, "curlR": 0.85})
    at(clip, 0.6, {"hips": (0.02, 0.12, 0.905), "hips_r": (-3, 10, 0), "chest_r": (-8, 20, 1), "head_r": (-20, 42, 2)})
    at(clip, 1.35, {"hips": (0.0, 0.12, 0.913), "hips_r": (1, 7, 0), "chest_r": (0, 12, 0), "head_r": (2, 22, 0)})
    at(clip, 2.05, {"hips": (-0.03, 0.14, 0.905), "hips_r": (3, 13, 0), "chest_r": (6, 22, -2), "head_r": (8, 38, 0)}, 2.55)
    at(clip, 3.1, {"hips": (-0.03, 0.11, 0.915), "hips_r": (2, 3, 0), "chest_r": (3, 5, 0), "head_r": (4, -1, 4)}, 4.2)
    at(clip, 5.0, {"hips": (0.0, 0.105, 0.912), "hips_r": (0, 7, 0), "chest_r": (0, 13, 0), "head_r": (-10, 32, 0)})
    nods(clip, (3.3, 7), (4.0, 5))
    clip.props.append(((*GUEST, 1.0575), (0.15, 0.15, 0.075), (0.7, 0.35, 0.25, 1)))
    shift(clip, (0, 0), (1.3, -0.1), (2.1, -0.7), (4.2, -0.6), (5.2, 0), (6.0, 0))
    feet_at(clip, 0, COOK_FEET)
    clip.hand("R", 0, "world", *in_pot(0), FIST_ELBOW, touch=True)
    clip.hand("R", 0.45, "world", *in_pot(0.5), FIST_ELBOW)
    full, tip = (0.05, -0.45, 0.89), (0.75, -0.35, 0.55)
    clip.hand("R", 0.95, "world", *spoon((POT[0], POT[1] - 0.01, RIM + 0.07), full), FIST_ELBOW)
    clip.hand("R", 1.15, "world", *spoon((POT[0], POT[1] - 0.01, RIM + 0.055), full), FIST_ELBOW)
    clip.hand("R", 1.95, "world", *spoon((*GUEST, BOWL_RIM + 0.07), full), FIST_ELBOW, arc=(0, -0.02, 0.03))
    clip.hand("R", 2.25, "world", *spoon((*GUEST, BOWL_RIM + 0.03), tip), FIST_ELBOW)
    clip.hand("R", 2.42, "world", *spoon((*GUEST, BOWL_RIM + 0.055), tip), FIST_ELBOW)
    clip.hand("R", 2.56, "world", *spoon((*GUEST, BOWL_RIM + 0.03), tip), FIST_ELBOW)
    clip.hand("R", 3.2, "world", *spoon((-0.02, 0.6, RIM + 0.12), (0.2, -0.5, 0.85)), FIST_ELBOW)
    clip.hand("R", 4.1, "world", *spoon((0.0, 0.58, RIM + 0.1), (0.2, -0.5, 0.85)), FIST_ELBOW)
    clip.hand("R", 4.75, "world", *spoon((POT[0], POT[1] - 0.01, RIM + 0.07), (0.1, -0.5, 0.87)), FIST_ELBOW)
    clip.hand("R", 5.2, "world", *in_pot(0), FIST_ELBOW)
    clip.hand("R", 6.0, "world", *in_pot(0), FIST_ELBOW, touch=True)
    on_rag(clip, 0)
    on_rag(clip, 2.7)
    hand(clip, "L", 3.2, "offer", (0.04, 0.05, 0.0))
    hand(clip, "L", 3.55, "offer", (0.07, 0.06, -0.03))
    hand(clip, "L", 3.95, "offer", (0.04, 0.03, 0.0))
    on_rag(clip, 4.8)
    on_rag(clip, 6.0)
    clip.key("curlL", (0, 0.2), (3.2, 0.1), (4.2, 0.2), (6.0, 0.2))
    clip.sound(2.42, "tap").talk((3.0, 4.3), loud=0.9)
    yield quiet(clip, sway=0, look=0.8)


def counter_set():
    """The cook takes a bowl from under the counter and puts it down before
    the guests, with a word. The right hand keeps stirring."""
    clip = around(counter(Clip("counter_set", 5.2, seed=119)).hold("R", "spoon", kept=True).hold("L", "bowl"), {**STIRS, "curlL": 0.2, "curlR": 0.85})
    at(clip, 0.45, {"hips": (0.0, 0.1, 0.91), "hips_r": (0, 9, 0), "chest_r": (0, 16, 0), "head_r": (14, 40, 0)})
    at(clip, 1.05, {"hips": (-0.03, 0.05, 0.86), "hips_r": (6, 24, 0), "chest_r": (10, 26, -6), "head_r": (30, 48, 0)}, 1.3)
    at(clip, 1.95, {"hips": (-0.02, 0.08, 0.912), "hips_r": (4, 6, 0), "chest_r": (6, 9, -2), "head_r": (10, 26, 0)})
    at(clip, 2.65, {"hips": (-0.03, 0.14, 0.905), "hips_r": (-2, 14, 0), "chest_r": (-8, 22, 0), "head_r": (0, 36, 0)}, 2.85)
    at(clip, 3.45, {"hips": (-0.01, 0.11, 0.914), "hips_r": (0, 4, 0), "chest_r": (0, 6, 0), "head_r": (2, 0, 3)}, 3.95)
    at(clip, 4.6, {"hips": (0.0, 0.105, 0.912), "hips_r": (-1, 7, 0), "chest_r": (-3, 13, 0), "head_r": (-14, 30, 2)})
    nods(clip, (3.6, 8))
    feet_at(clip, 0, COOK_FEET)
    for t in (0.0, 2.2, 4.4, 5.2):
        clip.hand("R", t, "world", *in_pot(0.25 * (t == 2.2)), FIST_ELBOW, touch=True)
    on_rag(clip, 0)
    on_rag(clip, 0.3)
    for t, up in ((1.05, 0.0), (1.25, 0.0), (1.62, 0.3)):
        bowl(clip, t, (-0.38 + 0.06 * (up > 0), 0.33, 0.87 + up), arc=(-0.06, -0.1, 0.0) if t == 1.05 else (0, 0, 0))
    bowl(clip, 2.25, (GUEST[0] - 0.06, GUEST[1] - 0.12, BOWL_RIM + 0.07))
    for t in (2.7, 2.86):
        bowl(clip, t, (*GUEST, BOWL_RIM))
    hand(clip, "L", 3.4, "offer", (0.05, 0.05, 0.0))
    hand(clip, "L", 3.9, "offer", (0.04, 0.03, -0.01))
    on_rag(clip, 4.6)
    on_rag(clip, 5.2)
    clip.key("curlL", (0, 0.2), (0.9, 0.12), (1.2, 0.42), (2.76, 0.42), (2.95, 0.12), (5.2, 0.2))
    clip.sound(1.2, "take").sound(2.76, "put").talk((3.2, 4.0), loud=0.9)
    yield quiet(clip, sway=0, look=0.8)


# ---- against a wall ------------------------------------------------------------

BACK_POSE = {"hips": wall.HIPS, "hips_r": (0, -4, 1.5), "chest_r": (0, 1, -1), "head_r": (8, 3, 0), "shrugL": (2, 8), "shrugR": (2, 8)}


def backed(name, length, seed):
    """Somebody whose back stays against the wall, and whose foot does."""
    clip = around(wall.wall_prop(Clip(name, length, wall=wall.WALL, seed=seed)), {**BACK_POSE, "curlL": 0.35, "curlR": 0.35})
    for t in (0, length):
        clip.foot("L", t, -0.07, 0.02, yaw=10)
        on_wall(clip, "R", t, wall.WALL, 0.09, 0.3, arc=0.0)
        crossed(clip, t, touch=True)
    return clip


def lean_back_shift():
    """The right hand leaves the crossed arms, rubs the back of the neck, and
    the head goes round with it."""
    clip = backed("lean_back_shift", 6.4, 121)
    between(clip,
            hips_r=[(1.0, (1, -4, 2)), (4.6, (1, -4, 2))],
            chest_r=[(0.9, (5, 2, 2)), (2.0, (7, 2.5, 3)), (3.4, (6, 2, 2)), (4.6, (2, 0, 0))],
            head_r=[(0.7, (12, 14, 4)), (1.5, (16, 26, 9)), (2.3, (4, 30, 4)), (3.1, (-10, 26, -7)), (3.9, (-6, 8, -4)), (4.8, (-24, 1, -2)), (5.7, (-20, 2, -1))],
            shrugR=[(1.2, (9, 5)), (3.6, (8, 5)), (4.4, (2, 8))],
            curlR=[(0.8, 0.2), (1.5, 0.45), (1.9, 0.3), (2.3, 0.45), (2.7, 0.3), (3.1, 0.45), (4.0, 0.3)])
    crossed(clip, 0.45)
    for t, slide in ((1.3, 0.0), (1.7, 0.025), (2.1, -0.01), (2.5, 0.025), (2.9, -0.005), (3.3, 0.02)):
        clip.hand("R", t, "head", (0.065, -0.1 - slide * 0.3, -0.06 + slide), (-0.85, -0.35, 0.1), (-0.2, 1, -0.1), (1, 0.7, -1.3),
                  arc=(0.1, 0.12, 0) if t == 1.3 else (0, 0, 0), touch=t > 1.3)
    clip.hand("R", 4.1, "chest", (0.1, 0.3, -0.06), (-0.7, 0.5, 0.35), (-0.4, -1, 0), (0.7, 0, -1), arc=(0.09, 0.12, 0))
    crossed(clip, 4.75, touch=True)
    yield quiet(clip, sway=0, look=0.8)


def lean_back_look():
    """Something at the far end of the street: the head comes off the wall to
    see it, and it is nothing."""
    clip = backed("lean_back_look", 5.2, 122)
    between(clip,
            hips_r=[(0.9, (4, -4, 2)), (3.0, (4, -4, 2))],
            chest_r=[(0.8, (9, 3, 1)), (2.8, (10, 3, 1)), (3.7, (2, 0, -1)), (4.3, (0, 2, -1))],
            head_r=[(0.45, (44, 3, 2)), (1.1, (50, -3, 3)), (2.0, (54, -4, 4)), (2.7, (50, -1, 3)), (3.4, (14, 4, 0)), (3.9, (8, 15, -2)), (4.4, (8, 12, -2))],
            shrugL=[(3.2, (3, 8)), (3.6, (10, 5)), (4.1, (1, 8))], shrugR=[(3.2, (3, 8)), (3.6, (10, 5)), (4.1, (1, 8))])
    crossed(clip, 2.6, touch=True)
    yield quiet(clip, sway=0, look=0.8, breath=1.4)


def sided(name, length, seed):
    """Somebody whose shoulder stays against the wall."""
    clip = around(wall.side_wall(Clip(name, length, side=wall.SIDE, seed=seed)), {**wall.SIDE_POSE, "curlL": 0.5, "curlR": 0.45})
    return wall.side_held(clip)


def lean_side_nails():
    """The left hand comes up, the thumb rubs the nails, and the hand turns
    over once."""
    clip = sided("lean_side_nails", 5.8, 123)
    between(clip,
            chest_r=[(0.9, (5, 6, 5)), (3.9, (6, 7, 5)), (4.9, (7, 3, 5))],
            head_r=[(0.8, (12, 26, -6)), (2.2, (14, 29, -7)), (2.8, (10, 28, -4)), (4.0, (13, 27, -6)), (4.9, (24, 6, -3))],
            curlL=[(0.3, 0.5), (1.0, 0.62), (1.4, 0.5), (1.7, 0.66), (2.0, 0.52), (2.3, 0.64), (2.8, 0.2), (3.4, 0.25), (4.0, 0.6)])
    wall.belt(clip, 0.25)
    under, over = ((0.6, 0.15, 0.75), (0.1, -1, 0.35)), ((0.7, 0.5, 0.48), (0.2, 0.5, -0.8))
    for t, x, turned in ((1.1, -0.02, under), (2.2, -0.015, under), (2.8, -0.03, over), (3.4, -0.027, over), (4.0, -0.02, under)):
        clip.hand("L", t, "chest", (x, 0.273, -0.12), *turned, (-0.75, -0.2, -1), arc=(-0.05, 0.05, 0) if t == 1.1 else (0, 0, 0))
    wall.belt(clip, 4.9, arc=(-0.05, 0.05, 0))
    yield wall.pinned(quiet(clip, sway=0, look=0.8), "armR")


def lean_side_shift():
    """The crossed foot comes back, and it stands on both for a moment with a
    deep breath before it crosses over again."""
    clip = sided("lean_side_shift", 6.6, 124)
    over = (0.085, -0.015, 0.9)
    between(clip,
            hips=[(0.4, wall.SIDE_POSE["hips"]), (1.5, over), (4.7, over), (5.8, wall.SIDE_POSE["hips"])],
            hips_r=[(0.4, wall.SIDE_POSE["hips_r"]), (1.5, (4, 0, 1)), (4.7, (3, 0, 1)), (5.8, wall.SIDE_POSE["hips_r"])],
            chest_r=[(0.8, (8, 2, 6)), (1.7, (6, 1, 9)), (2.6, (5, -2, 9)), (3.6, (5, 4, 9)), (4.6, (5, 3, 9)), (5.8, wall.SIDE_POSE["chest_r"])],
            head_r=[(0.7, (30, 1, -1)), (1.8, (28, 2, -2)), (2.7, (12, -5, -2)), (3.7, (8, 8, -4)), (4.6, (6, 14, -4)), (5.9, wall.SIDE_POSE["head_r"])],
            shrugR=[(1.6, (5, 2)), (2.6, (9, 0)), (3.6, (4, 3))], shrugL=[(1.6, (1, 2)), (2.6, (7, 0)), (3.6, (-1, 3))])
    wall.crossed_foot(clip, 0.4)
    clip.foot("L", 0.7, 0.0, 0.14, yaw=6, heel=25, lift=0.05, arc=0.02).foot("L", 1.1, -0.17, 0.03, yaw=12, arc=0.02)
    clip.foot("L", 4.9, -0.17, 0.03, yaw=12).foot("L", 5.25, -0.03, 0.13, yaw=6, heel=30, lift=0.05, arc=0.03)
    wall.crossed_foot(clip, 5.65, arc=0.02)
    yield wall.pinned(quiet(clip, sway=0, look=0.8, breath=1.4), "armR")


# ---- with the back to the counter -------------------------------------------------

def leans_on_bar(name, length, seed):
    clip = around(bar.edge(Clip(name, length, wall=bar.WALL, top=bar.TOP, seed=seed)).hold("R", "cup"), {**bar.LEANS, "curlL": 0.5, "curlR": 0.5})
    for t in (0, length):
        bar.feet(clip, t)
        bar.on_edge(clip, "L", t)
        hand(clip, "R", t, "cup")
    return clip


def drink_lean_sip():
    """It drinks, and tastes it."""
    clip = leans_on_bar("drink_lean_sip", 4.6, 125)
    between(clip)
    hand(clip, "R", 0.5, "cup", (0.01, 0.01, 0.0))
    bar.drinks(clip, 1.35, 2.45, 42)
    hand(clip, "R", 3.5, "cup", (0.03, 0.0, 0.0), arc=(0.02, 0.05, 0))
    at(clip, 3.4, {"chest_r": (2, 2, -1), "head_r": (12, 9, 0)}, 3.9)
    yield quiet(clip, sway=0, look=0.8)


def drink_lean_jaw():
    """The left hand leaves the counter and rubs the jaw."""
    clip = leans_on_bar("drink_lean_jaw", 5.0, 126)
    between(clip,
            chest_r=[(0.5, (2, 2, -1)), (1.2, (3, 5, -2)), (2.7, (3, 5, -2)), (3.7, (-1, 0, 0))],
            head_r=[(0.5, (6, 6, 0)), (1.2, (10, 14, 4)), (2.7, (9, 14, 4)), (3.7, (-12, 0, 0)), (4.3, (-10, 1, 0))],
            curlL=[(0.3, 0.5), (0.7, 0.4), (3.0, 0.4)])
    bar.on_edge(clip, "L", 0.25)
    for t, x in ((1.15, 0.0), (1.55, 0.018), (1.95, -0.004), (2.4, 0.012), (2.75, 0.0)):
        hand(clip, "L", t, "chin", (x, 0.0, -0.4 * x), arc=(-0.05, 0.08, 0) if t == 1.15 else (0, 0, 0))
    bar.on_edge(clip, "L", 3.7, arc=(-0.05, 0.06, 0.05))
    yield quiet(clip, sway=0, look=0.8)


def drink_lean_shift():
    """Something in the crowd is funny: the one with the cup lifts it to
    them, laughs, and takes the weight to the other foot."""
    clip = around(bar.edge(Clip("drink_lean_shift", 6.6, wall=bar.WALL, top=bar.TOP, seed=117)).hold("R", "cup"), {**bar.LEANS, "curlL": 0.5, "curlR": 0.5})
    between(clip,
            hips=[(3.7, bar.HIPS), (4.3, np.add(bar.HIPS, (-0.03, 0, -0.004))), (5.4, np.add(bar.HIPS, (-0.02, 0, -0.002)))],
            hips_r=[(0.6, (3, -7, 1.5)), (1.6, (4, -8, 2)), (3.4, (2, -6, 1)), (4.4, (0, -7, -1.5)), (5.6, (0, -7, 0))],
            chest_r=[(0.6, (5, 0, 0)), (1.3, (9, -3, -2)), (2.1, (7, -4, -2)), (3.1, (3, 5, 0)), (3.8, (0, 7, 0)), (5.0, (-2, 2, 0))],
            head_r=[(0.45, (24, 0, 3)), (1.2, (26, -7, 4)), (1.7, (24, 2, 0)), (2.2, (22, -11, 5)), (2.9, (12, -6, 2)), (3.4, (2, 19, 0)), (3.75, (-9, 20, 0)),
                    (4.1, (8, 18, 0)), (4.5, (-4, 12, 0)), (5.3, (-20, 3, -2))])
    hand(clip, "R", 0, "cup")
    hand(clip, "R", 0.55, "cup", (0.01, 0.02, 0.0))
    hand(clip, "R", 1.15, "cup", (0.03, 0.13, 0.19), arc=(0.03, 0.03, 0))
    hand(clip, "R", 1.5, "cup", (0.03, 0.12, 0.17))
    hand(clip, "R", 2.1, "cup", (0.03, 0.0, 0.02))
    hand(clip, "R", 5.2, "cup", (0.03, 0.0, -0.01))
    hand(clip, "R", 6.6, "cup")
    shakes(clip, 2.2, 0.22, (0.7, 1.0, 0.9, 0.6, 0.35))
    bar.on_edge(clip, "L", 0)
    bar.on_edge(clip, "L", 6.6)
    bar.feet(clip, 0)
    bar.feet(clip, 3.9, "R")
    clip.foot("R", 4.35, 0.1, -0.03, yaw=-10, arc=0.035).foot("R", 5.5, 0.1, -0.03, yaw=-10)
    bar.feet(clip, 5.95, "R", arc=0.03)
    clip.sound(2.15, "laugh").talk((0.9, 1.4), loud=0.8)
    yield quiet(clip, sway=0, look=0.8)


def eat_lean_shift():
    """The one with the bowl wipes the mouth, looks along the crowd and moves
    the feet."""
    clip = around(bar.edge(Clip("eat_lean_shift", 6.0, wall=bar.WALL, top=bar.TOP, seed=118)).hold("L", "bowl"), {**bar.STARTS, "curlL": 0.42, "curlR": 0.35})
    between(clip,
            hips=[(2.2, bar.HIPS), (2.9, np.add(bar.HIPS, (0.028, 0, -0.004))), (4.3, np.add(bar.HIPS, (0.028, 0, -0.004))), (5.1, bar.HIPS)],
            hips_r=[(1.4, (0, -7, 1.5)), (2.9, (2, -8, 3)), (4.3, (2, -8, 3)), (5.2, (0, -7, 1.5))],
            chest_r=[(0.6, (0, 2, 0)), (1.5, (3, 1, 0)), (2.6, (8, 0, -3)), (3.7, (-3, 1, -3)), (5.0, (0, 3, 0))],
            head_r=[(0.6, (0, 9, 0)), (1.2, (6, 2, 0)), (1.8, (24, 2, 2)), (2.6, (38, 0, 3)), (3.0, (36, 1, 2)), (3.7, (-22, 3, -2)), (4.4, (-26, 3, -2)), (5.2, (0, 16, 0))])
    across = ((-0.93, -0.12, 0.2), (0.0, -0.45, -0.9))
    bar.on_rim(clip, 0)
    for t, x in ((0.95, -0.05), (1.1, -0.052), (1.42, 0.035), (1.7, -0.03), (2.0, 0.045)):
        wrist = fingertips(LIPS + [x, 0.014, -0.004], *across)[0]
        clip.hand("R", t, "head", wrist, *across, (0.8, -0.1, -0.65), arc=(0.05, 0.04, 0) if t == 0.95 else (0, 0, 0))
    bar.on_edge(clip, "R", 2.75, arc=(0.08, 0.05, 0.03))
    bar.on_edge(clip, "R", 4.5)
    bar.on_rim(clip, 5.3, arc=(0.07, 0.05, 0.02))
    bar.on_rim(clip, 6.0)
    clip.key("curlR", (0, 0.35), (0.8, 0.45), (2.0, 0.45), (2.5, 0.25), (2.9, 0.5), (4.4, 0.5), (4.8, 0.25), (5.4, 0.35))
    bowl(clip, 0, bar.BOWL)
    bowl(clip, 1.2, np.add(bar.BOWL, (-0.02, 0.01, -0.025)))
    bowl(clip, 4.6, np.add(bar.BOWL, (-0.02, 0.01, -0.025)))
    bowl(clip, 6.0, bar.BOWL)
    chews(clip, 0.4, 1.0)
    bar.feet(clip, 0)
    bar.feet(clip, 2.3, "L")
    clip.foot("L", 2.75, -0.1, 0.02, yaw=17, arc=0.035).foot("L", 4.5, -0.1, 0.02, yaw=17)
    bar.feet(clip, 5.0, "L", arc=0.03)
    yield quiet(clip, sway=0, look=0.9)


# ---- the card game ---------------------------------------------------------------

# How far the wrist goes over the table to lay a card into the middle.
DEEP = LIES + 0.2


def at_table(name, length, seed, pose):
    """A player who has the cards and sits as in `pose`, `THINKS` or `SURE`."""
    clip = around(card_table(name, length, seed), {**pose, "hips": CARD_HIPS, "curlL": 0.5})
    card_legs(clip, pose)
    hands = thinks if pose is THINKS else sure
    hands(clip, 0)
    hands(clip, length)
    return clip, hands


def passes(name, seed, pose, late):
    """It has nothing to play: a last look into the cards, and it knocks on
    the table twice."""
    clip, hands = at_table(name, 4.2, seed, pose)
    k = late
    between(clip,
            hips_r=[(0.9 + k, (0, 6, 0)), (1.5 + k, (0, 10, 0)), (2.0 + k, (0, 9, 0)), (3.1, (0, 0, 0))],
            chest_r=[(0.6, (0, 20, 0)), (1.3 + k, (6, 26, 0)), (1.95 + k, (5, 25, 0)), (3.0, (-3, 9, 0))],
            head_r=[(0.5, (0, 38, 0)), (0.75 + k, (0, 36, 0)), (0.95 + k, (12, 32, 0)), (1.2 + k, (-12, 28, 0)), (1.45 + k, (6, 16, 0)), (2.0 + k, (0, 8, 3)),
                    (2.7, (-28, 2, 5)), (3.3, (-26, 3, 4))])
    low_cards(clip, 1.5 + k)
    low_cards(clip, 3.0)
    on_table(clip, 1.05 + k, 0.15, up=0.03)
    for n, (t, up) in enumerate(((1.3, 0.09), (1.42, 0.0), (1.55, 0.06), (1.68, 0.0), (1.9, 0.0))):
        on_table(clip, t + k, 0.14, up=up, y=LIES + 0.04, touch=not up)
    hand(clip, "R", 2.75, "palm_up", (-0.04, 0.02, 0.02))
    clip.key("curlR", (0.6, 0.4), (1.1 + k, 0.95), (2.1 + k, 0.95), (2.7, 0.15))
    clip.sound(1.42 + k, "tap").sound(1.68 + k, "tap").talk((2.4, 3.1), loud=0.8)
    yield quiet(clip, sway=0, look=0.8)


def cards_passes():
    yield from passes("cards_pass_a", 131, THINKS, 0.25)
    yield from passes("cards_pass_b", 132, SURE, 0.0)


def gathers(name, seed, pose, late):
    """The trick is its own: the hand goes far over the table, sweeps the
    cards together and draws them in, and it looks round at the others."""
    clip, hands = at_table(name, 5.0, seed, pose)
    k = late
    between(clip,
            hips_r=[(0.6 + k, (0, 6, 0)), (1.2 + k, (3, 24, 0)), (1.9 + k, (-2, 24, 0)), (2.6 + k, (0, 10, 0)), (3.0, (0, 10, 0)), (3.8, (0, 0, 0))],
            chest_r=[(0.6 + k, (4, 18, 0)), (1.2 + k, (20, 28, 0)), (1.9 + k, (6, 28, 0)), (2.6 + k, (-4, 24, 0)), (3.0, (-4, 23, 0)), (3.8, (0, 9, 0))],
            head_r=[(0.5 + k, (0, 24, 0)), (1.2 + k, (-6, 14, 0)), (1.9 + k, (-4, 18, 0)), (2.5 + k, (-14, 30, 0)), (2.9 + k, (30, 0, 3)), (3.5, (32, -2, 5)),
                    (3.9, (-20, 0, 0)), (4.3, (-16, 6, 0))])
    low_cards(clip, 0.9 + k)
    low_cards(clip, 3.6)
    on_table(clip, 0.65 + k, 0.2, up=0.08, y=LIES + 0.03)
    on_table(clip, 1.2 + k, -0.06, up=0.0, y=LIES + 0.26, touch=True)
    on_table(clip, 1.55 + k, 0.12, up=0.0, y=LIES + 0.24, touch=True)
    on_table(clip, 1.95 + k, 0.08, up=0.0, y=LIES + 0.14, touch=True)
    on_table(clip, 2.5 + k, 0.2, up=0.0, y=LIES, touch=True)
    on_table(clip, 2.95, 0.2, up=0.0, y=LIES, touch=True)
    clip.key("curlR", (0.6 + k, 0.2), (1.2 + k, 0.05), (1.9 + k, 0.25), (2.4 + k, 0.4), (3.4, 0.4))
    clip.sound(1.3 + k, "card").sound(2.3 + k, "card").talk((3.0, 3.8), loud=0.9)
    yield quiet(clip, sway=0, look=0.8)


def cards_gathers():
    yield from gathers("cards_gather_a", 133, THINKS, 0.2)
    yield from gathers("cards_gather_b", 134, SURE, 0.0)


def cards_play():
    """The one who thinks has made up its mind: takes a card, looks round and
    lays it down."""
    clip = around(card_table("cards_play", 5.4, 115), {**THINKS, "hips": CARD_HIPS, "curlL": 0.5})
    card_legs(clip, THINKS)
    lean, deep = REACH
    between(clip,
            hips_r=[(1.7, (0, 10, 0)), (2.25, lean), (2.85, lean), (3.6, (0, 2, 0)), (4.6, (0, 10, 0))],
            chest_r=[(0.8, (0, 29, 0)), (1.6, (0, 20, 0)), (2.25, deep), (2.85, deep), (3.6, (0, 14, 0)), (4.7, (0, 30, 0))],
            head_r=[(0.7, (0, 38, 0)), (1.15, (0, 34, 0)), (1.4, (34, 6, 0)), (1.65, (-28, 6, 0)), (2.1, (0, 28, 0)), (2.6, (0, 24, 0)), (3.0, (0, 0, 0)),
                    (3.4, (-30, 0, 4)), (3.9, (26, 2, 0)), (4.6, (2, 34, 0))])
    fan(clip, 0)
    fan(clip, 1.3)
    low_cards(clip, 2.2)
    low_cards(clip, 3.6)
    fan(clip, 4.5)
    fan(clip, 5.4)
    on_table(clip, 0, touch=True)
    at_cards(clip, 0.5, arc=(0.03, 0.05, 0))
    at_cards(clip, 0.75)
    at_cards(clip, 1.05, away=0.07)
    clip.hand("R", 1.6, "chest", (0.16, 0.3, 0.12), (-0.25, 0.6, 0.75), (-0.75, -0.2, -0.5), (0.8, -0.3, -0.7))
    on_table(clip, 2.14, 0.08, up=0.12, y=DEEP - 0.02)
    on_table(clip, 2.27, 0.08, y=DEEP, touch=True)
    on_table(clip, 2.8, 0.08, y=DEEP, touch=True)
    thigh(clip, 3.6, HIGH, arc=(0.04, 0, 0.08))
    thigh(clip, 4.4, -0.16)
    on_table(clip, 5.1, touch=True, arc=(0.02, -0.03, 0.1))
    on_table(clip, 5.4, touch=True)
    clip.key("curlR", (0.5, 0.35), (0.8, 0.65), (2.2, 0.6), (2.35, 0.1), (2.9, 0.1), (3.6, 0.3))
    clip.sound(2.27, "card").talk((2.7, 3.6), loud=0.9)
    yield quiet(clip, sway=0, look=0.8)


def cards_throw():
    """The one who is sure throws a card on the table and laughs."""
    clip = around(card_table("cards_throw", 5.2, 116), {**SURE, "hips": CARD_HIPS, "curlL": 0.5})
    card_legs(clip, SURE)
    between(clip,
            hips_r=[(1.1, (0, -9, 0)), (1.5, (-4, -5, 0)), (1.95, (4, 16, 0)), (2.25, (4, 15, 0)), (3.1, (0, -5, 0)), (4.6, (0, -3, 0))],
            chest_r=[(0.8, (0, 13, 0)), (1.5, (-16, 4, 4)), (1.95, (14, 28, -2)), (2.25, (14, 27, -2)), (3.1, (4, 3, 0)), (4.4, (6, 7, 0))],
            head_r=[(0.5, (0, 30, 0)), (1.0, (0, 28, 0)), (1.45, (-8, -2, 0)), (1.95, (0, 22, 0)), (2.3, (0, 10, 0)), (3.0, (2, -12, 0)), (3.6, (34, -8, 5)),
                    (4.2, (36, -4, 6)), (4.8, (0, 2, 0))])
    shakes(clip, 2.95, 0.23, (0.8, 1.0, 0.8, 0.5, 0.3))
    low_cards(clip, 0)
    fan(clip, 0.5, (0.0, 0.03, -0.02))
    fan(clip, 1.1, (0.0, 0.03, -0.02))
    low_cards(clip, 1.7)
    low_cards(clip, 5.2)
    thigh(clip, 0, HIGH)
    at_cards(clip, 0.7, arc=(0, 0.05, 0))
    at_cards(clip, 0.95)
    clip.hand("R", 1.5, "chest", (0.27, 0.27, 0.13), (-0.2, 0.7, 0.68), (-0.75, -0.2, -0.5), (0.85, -0.3, -0.7), arc=(0.05, 0.08, 0))
    on_table(clip, 1.93, 0.04, up=0.01, y=DEEP - 0.04, arc=(0, 0.02, 0.1))
    on_table(clip, 2.2, 0.07, up=0.04, y=DEEP - 0.04)
    hand(clip, "R", 2.75, "palm_up")
    hand(clip, "R", 3.3, "palm_up", (0.02, 0.0, -0.03))
    thigh(clip, 4.1, HIGH)
    thigh(clip, 5.2, HIGH)
    clip.key("curlR", (0.6, 0.4), (0.95, 0.65), (1.85, 0.65), (1.97, 0.08), (2.7, 0.12), (4.1, 0.25))
    clip.sound(1.93, "card").talk((2.5, 2.95), (3.7, 4.2), loud=1.0)
    yield quiet(clip, sway=0, look=0.8)


CLIPS = (sit_tired_shift, sit_easy_shift, eat_shift, counter_taste, counter_food, counter_wipe, counter_greet, counter_serve, counter_set, drink_lean_shift, eat_lean_shift, cards_play, cards_throw, cards_passes, cards_gathers,
         lean_back_shift, lean_back_look, lean_side_nails, lean_side_shift, drink_lean_sip, drink_lean_jaw)
