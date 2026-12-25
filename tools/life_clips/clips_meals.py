"""Food to take away: a bowl is taken off a counter, carried through the
street in one hand, eaten from on a seat, and brought back. Sheets:
sheets/meals.md."""
import numpy as np

from clips_idle import at, fingertips, quiet, stands
from clips_moving import STEPS, WALK, turnings
from clips_sitting import FEET, HIPS, arms_down, crate, feet_down, hand_on_thigh, sits_down, stands_up
from clips_together import LIPS, nods
from clips_trades import BOWL, BOWL_RIM, ELBOW_OUT, chews, counter, round_bowl
from motion import Clip
from poses import ANKLE_Y, hang, stand_feet

# Where the middle of the bowl's rim is on somebody who stands with it, from
# the left shoulder, and in the world on somebody who sits.
CARRIED = (0.16, 0.36, -0.3)
SITS = (0.0, -0.1, 0.85)
# The hand on the left side of the bowl, from the middle of the rim.
HOLDS = np.array((-0.115, -0.09, -0.028))
LEVEL = ((0.16, 1, 0), (1, -0.16, 0))
ELBOW = (-0.6, -0.6, -0.9)
# The right elbow of somebody who eats stays low.
LOW = (0.45, -0.3, -1)


def bowl(clip, t, rim, space="world", **how):
    """The left hand round the bowl whose rim's middle is at `rim`. The bowl
    stays level."""
    clip.hand("L", t, space, np.add(rim, HOLDS), *LEVEL, ELBOW, touch=space == "world", **how)


def carried(clip, *times, up=0.0):
    for t in times:
        bowl(clip, t, np.add(CARRIED, (0, 0, up)), "free")


def right_side(clip, t, rim=(*BOWL, BOWL_RIM), **how):
    """The right hand on the other side of the bowl."""
    clip.hand("R", t, "world", np.add(rim, HOLDS * (-1, 1, 1)), (-0.16, 1, 0), (-1, -0.16, 0), (0.8, -0.65, -0.6), touch=True, **how)


TAKES = {"hips": (0.0, 0.1, 0.914), "hips_r": (0, 9, 0), "chest_r": (0, 12, 0), "head_r": (0, 28, 0)}


def bowl_take():
    clip = counter(Clip("bowl_take", 2.6, seed=141), bowl=True)
    stands(clip, 0)
    at(clip, 0.35, {"head_r": (0, 24, 0), "chest_r": (0, 4, 0)})
    at(clip, 0.95, TAKES, 1.15)
    at(clip, 1.75, {"hips": (0, 0.03, 0.92), "hips_r": (0, 0, 0), "chest_r": (0, -2, 0), "head_r": (0, 30, 0)})
    at(clip, 2.3, {"hips": (0, 0, 0.925), "hips_r": (0, 0, 0), "chest_r": (0, 1, 0), "head_r": (0, 22, 0)}, 2.6)
    stand_feet(clip, 0)
    stand_feet(clip, 2.6)
    for s in "LR":
        hang(clip, s, 0.25)
    round_bowl(clip, 0.9, arc=(-0.05, -0.05, 0.03))
    round_bowl(clip, 1.1)
    right_side(clip, 0.98, arc=(0.05, -0.05, 0.03))
    right_side(clip, 1.12)
    for t, rim in ((1.35, (0.04, 0.58, BOWL_RIM + 0.06)), (1.75, (0.01, 0.4, BOWL_RIM + 0.03))):
        bowl(clip, t, rim)
        right_side(clip, t, rim)
    carried(clip, 2.15, 2.6)
    hang(clip, "R", 2.35, forward=0.08, arc=(0.05, -0.03, 0))
    clip.key("curlL", (0, 0.35), (0.7, 0.15), (1.0, 0.42)).key("curlR", (0, 0.35), (0.75, 0.15), (1.05, 0.4), (1.85, 0.3))
    clip.sound(1.12, "grip")
    yield quiet(clip, sway=0, look=0.8)


def bowl_put():
    clip = counter(Clip("bowl_put", 2.4, seed=142), bowl=True)
    stands(clip, 0)
    at(clip, 0.55, {"hips": (0, 0.05, 0.92), "hips_r": (0, 4, 0), "chest_r": (0, 6, 0), "head_r": (0, 28, 0)})
    at(clip, 0.95, TAKES, 1.1)
    at(clip, 1.6, {"hips": (0, 0.0, 0.924), "hips_r": (0, 0, 0), "chest_r": (0, 1, 0), "head_r": (0, -2, 0)}, 1.85)
    stand_feet(clip, 2.4)
    for s in "LR":
        clip.hand_keys[s].clear()
    carried(clip, 0, 0.2)
    bowl(clip, 0.7, (0.03, 0.52, BOWL_RIM + 0.05))
    round_bowl(clip, 0.95)
    round_bowl(clip, 1.08)
    hang(clip, "L", 1.75, forward=0.08, arc=(-0.06, -0.04, 0.02))
    hang(clip, "L", 2.4)
    hang(clip, "R", 0)
    hang(clip, "R", 2.4)
    clip.key("curlL", (0, 0.42), (1.02, 0.42), (1.2, 0.12), (1.8, 0.35))
    nods(clip, (1.65, 9))
    clip.sound(1.02, "lets_go")
    yield quiet(clip, sway=0, look=0.8)


def bowl_walk():
    """Over the game's walk: the left hand has the bowl in front of the
    chest, the eyes go to it and back to the way."""
    count = 8
    loop = Clip("bowl_walk", WALK * count, loop=True, upper=True, seed=143).hold("L", "bowl")
    loop.key("chest_r", (0, (3, 1, 0)), (4.4, (3, 1, 0)), (5.2, (0, 4, 0)), (7.4, (0, 4, 0)), (8.6, (3, 1, 0)))
    loop.key("head_r", (0, (0, 20, 0)), (0.9, (0, 26, 0)), (1.6, (0, 4, 0)), (3.2, (-8, 3, 0)), (3.9, (22, 3, 2)), (4.7, (0, 8, 0)),
             (5.3, (-2, 32, 0)), (6.6, (-2, 30, 0)), (7.3, (0, 4, 0)), (8.7, (0, 6, 0)))
    for k in range(count):
        # It gives a little at each step, so that nothing spills.
        for part, up in ((0.0, 0.0), (0.25, 0.012), (0.5, 0.0), (0.75, 0.01)):
            carried(loop, (k + part) * WALK, up=up)
        if k in (4, 5):
            continue
        hang(loop, "R", (k + 0.25) * WALK, forward=0.16, out=0.08)
        hang(loop, "R", (k + 0.75) * WALK, forward=-0.07, out=0.09)
    # The other hand steadies it for a while.
    rim = np.subtract(CARRIED, (0.36, 0, 0)) + HOLDS * (-1, 1, 1)
    for t in (5.45, 6.0, 6.7):
        loop.hand("R", t, "free", rim, (-0.16, 1, 0), (-1, -0.16, 0), (0.7, -0.6, -0.8), arc=(0.05, 0.02, 0) if t == 5.45 else (0, 0, 0))
    stand_feet(loop, 0)
    loop.key("curlL", (0, 0.42)).key("curlR", (0, 0.35), (5.2, 0.2), (5.5, 0.4), (6.7, 0.4), (7.2, 0.35))
    loop.noise("head_r", (1.4, 0.9, 0.6), 0.9)
    loop.breathe(0.8, 2.9)
    yield loop


def bowl_turns():
    """On the spot with the bowl in the left hand."""
    def arms(clip):
        clip.hold("L", "bowl").key("curlL", (0, 0.42)).key("curlR", (0, 0.35))
        for k in range(3):
            for part, up in ((0.25, 0.0), (0.75, 0.01)):
                carried(clip, (k + part) * STEPS, up=up)
            hang(clip, "R", (k + 0.25) * STEPS, forward=0.0, out=0.08)
            hang(clip, "R", (k + 0.75) * STEPS, forward=0.08, out=0.09)

    yield from turnings(148, "bowl_turn", 2, arms)


# ---- on a seat -------------------------------------------------------------------

EATS = {"hips": HIPS, "hips_r": (0, 6, 0), "chest_r": (0, 24, 0), "head_r": (0, 34, 0)}
UP = {"hips_r": (0, 2, 0), "chest_r": (0, 14, 0)}


def rests(clip, t, **how):
    hand_on_thigh(clip, "R", t, down=-0.24, touch=True, **how)


# How somebody on a seat eats: where the bowl is between two bites, how far it
# comes up, how far the chest is bent before a bite and at it, and the head.
SEATED = {"rim": SITS, "lift": 0.1, "chest": (24, 30), "head": (44, 36)}


def bites(clip, t, deep=0.0, how=SEATED):
    """The left hand brings the bowl up, the head comes down to it, and the
    right hand puts the food into the mouth at `t`."""
    rests_at, chest, head = how["rim"], how["chest"], how["head"]
    rim = np.add(rests_at, (0.0, -0.05, how["lift"] + 0.02 * deep))
    bowl(clip, t - 1.35, rests_at)
    bowl(clip, t - 0.55, rim)
    bowl(clip, t + 0.2, rim)
    bowl(clip, t + 0.95, rests_at)
    at(clip, t - 0.95, {"chest_r": (0, chest[0] + 3 * deep, 0), "head_r": (0, head[0], 0)})
    at(clip, t - 0.1, {"chest_r": (0, chest[1] + 7 * deep, 1), "head_r": (-2, head[1] + 6 * deep, 0)}, t + 0.15)
    dip = fingertips(rim + (0.02, 0.0, -0.012), (-0.5, 0.7, -0.5), (-0.35, -0.7, -0.6))
    clip.hand("R", t - 0.9, "world", np.add(dip[0], (0.04, -0.03, 0.03)), *dip[1:], LOW, arc=(0.03, 0.0, 0.0))
    clip.hand("R", t - 0.62, "world", *dip, LOW)
    clip.hand("R", t - 0.42, "world", np.add(dip[0], (0, 0, 0.006)), *dip[1:], LOW)
    lips = fingertips(LIPS + [0.004, 0.01, -0.006], (-0.62, -0.3, 0.55), (-0.25, -0.85, -0.25))
    for when, away in ((t - 0.05, 0.0), (t + 0.08, 0.0), (t + 0.3, 0.05)):
        clip.hand("R", when, "head", np.add(lips[0], (away, away, -away)), *lips[1:], LOW)
    clip.tracks["curlR"] += [(t - 0.9, 0.3), (t - 0.6, 0.35), (t - 0.42, 0.62), (t + 0.05, 0.6), (t + 0.25, 0.35)]


def eat_sit():
    start = crate(Clip("eat_sit_start", 2.8, seed=144, seat=0.48)).hold("L", "bowl")
    sits_down(start)
    start.hand_keys["L"].clear()
    start.key("hips_r", (0, (0, 0, 0)), (0.35, (-4, 4, 0)), (0.8, (0, 26, 0)), (1.12, (0, 30, 0)), (1.5, (0, 16, 0)), (2.1, EATS["hips_r"]))
    start.key("chest_r", (0, (0, 1, 0)), (0.4, (-10, 8, 0)), (0.85, (0, 14, 0)), (1.2, (0, 18, 0)), (1.7, (0, 14, 0)), (2.4, EATS["chest_r"]))
    start.key("head_r", (0, (0, 22, 0)), (0.3, (-26, 26, 0)), (0.65, (-10, 30, 0)), (1.1, (0, 34, 0)), (1.7, (0, 18, 0)), (2.4, EATS["head_r"]))
    carried(start, 0, 0.45)
    bowl(start, 1.05, (0.0, 0.0, 1.0))
    bowl(start, 1.5, np.add(SITS, (0, 0.02, 0.03)))
    bowl(start, 2.2, SITS)
    bowl(start, 2.8, SITS)
    rests(start, 1.95, arc=(0.03, 0.02, 0.05))
    rests(start, 2.8)
    start.key("curlL", (0, 0.42)).key("kneeL", (0, 0), (1.2, 6), (2.6, 9)).key("kneeR", (0, 0), (1.2, 5), (2.6, 8))
    feet_down(start, 2.8)
    yield quiet(start, sway=0, look=0.7)

    loop = crate(Clip("eat_sit_loop", 18, loop=True, seed=145, seat=0.48)).hold("L", "bowl")
    at(loop, 0, EATS)
    loop.key("curlR", (0, 0.35)).key("curlL", (0, 0.42)).key("kneeL", (0, 9)).key("kneeR", (0, 8))
    feet_down(loop, 0)
    rests(loop, 0)
    bowl(loop, 0, SITS)
    bites(loop, 1.9)
    bites(loop, 4.1, 0.6)
    # It chews, looks up at the street and back, and wipes the mouth.
    at(loop, 5.6, {**UP, "head_r": (4, 6, 0)})
    at(loop, 6.5, {**UP, "chest_r": (7, 13, 0), "head_r": (36, 2, 0)}, 7.6)
    rests(loop, 5.3, arc=(0.03, 0.02, 0.03))
    rests(loop, 7.9)
    bites(loop, 9.6, 0.3)
    bites(loop, 11.7, 1.0)
    at(loop, 13.0, {**UP, "chest_r": (-3, 15, 0), "head_r": (-6, 12, 0)})
    at(loop, 14.0, {**UP, "chest_r": (-8, 14, 0), "head_r": (-34, 3, -2)}, 14.9)
    for t, slide in ((13.0, 0.035), (13.2, 0.03), (13.55, -0.035)):
        loop.hand("R", t, "head", np.add(LIPS, (0.06 + slide, 0.02, 0.008)), (-0.95, 0.16, 0.12), (0.05, 0.3, -0.95), (0.7, -0.1, -0.8))
    rests(loop, 14.5, arc=(0.03, 0.02, 0.03))
    rests(loop, 17.0)
    at(loop, 16.3, EATS)
    for first, last in ((1.9, 3.1), (4.1, 8.3), (9.6, 10.7), (11.7, 15.6)):
        chews(loop, first, last)
    loop.foot("L", 14.8, *FEET["L"][:2], yaw=14).foot("L", 15.1, *FEET["L"][:2], yaw=14, heel=14).foot("L", 15.5, *FEET["L"][:2], yaw=14)
    yield quiet(loop, sway=0, look=1.1)

    end = crate(Clip("eat_sit_end", 2.2, seed=146, seat=0.48)).hold("L", "bowl")
    end.key("hips", (0, HIPS), (0.75, HIPS), (0.95, (0, HIPS[1] + 0.05, HIPS[2] + 0.03)), (1.2, (0, -0.3, 0.75)), (1.42, (0, -0.1, 0.89)),
            (1.62, (0, 0.012, 0.922)), (2.2, (0, 0, 0.925)))
    end.key("hips_r", (0, EATS["hips_r"]), (0.4, (0, 10, 0)), (0.75, (0, 24, 0)), (0.98, (0, 32, 0)), (1.25, (0, 22, 0)), (1.6, (0, 0, 0)))
    end.key("chest_r", (0, EATS["chest_r"]), (0.5, (0, 16, 0)), (1.0, (0, 18, 0)), (1.4, (0, 8, 0)), (1.7, (0, 0, 0)), (2.2, (0, 1, 0)))
    end.key("head_r", (0, EATS["head_r"]), (0.35, (4, 6, 0)), (0.9, (0, 20, 0)), (1.4, (0, 20, 0)), (2.2, (0, 22, 0)))
    end.key("kneeL", (0, 9), (1.4, 0)).key("kneeR", (0, 8), (1.4, 0)).key("curlL", (0, 0.42))
    feet_down(end, 0)
    end.foot("L", 0.35, *FEET["L"][:2], yaw=14).foot("L", 0.6, -0.12, -0.27, yaw=12, arc=0.03)
    end.foot("L", 1.35, -0.12, -0.27, yaw=12).foot("L", 1.7, -0.1, ANKLE_Y, yaw=9, arc=0.05).foot("L", 2.2, -0.1, ANKLE_Y, yaw=9)
    end.foot("R", 1.05, *FEET["R"][:2], yaw=-12).foot("R", 1.42, 0.1, -0.056, yaw=-9, arc=0.05).foot("R", 2.2, 0.1, -0.056, yaw=-9)
    rests(end, 0)
    hand_on_thigh(end, "R", 1.05, down=-0.22, touch=True)
    arms_down(end, "R")
    bowl(end, 0, SITS)
    bowl(end, 0.7, np.add(SITS, (0, 0.03, 0.03)))
    bowl(end, 1.15, (0.0, 0.06, 1.02))
    carried(end, 1.75, 2.2)
    yield quiet(stands_up(end), sway=0, look=0.7)


CLIPS = (bowl_take, bowl_put, bowl_walk, bowl_turns, eat_sit)
