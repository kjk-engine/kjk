"""A food stall and a trader's table: cooking, eating and browsing. Sleeping on
a mat, and a talk to the right on a bench. Sheets: sheets/trades.md."""
import numpy as np

import rig
from clips_idle import at, fingertips, quiet, shift, stands
from clips_sitting import EASY, EASY_KNEES, HIPS, SEAT, Low, crate, easy_foot, hand_on_thigh, open_hand
from clips_sitting import on_edge as on_crate
from clips_together import LIPS, nods, shakes
from clips_working import ELBOW_OUT, ON_KNEE, feet_at, follow, gripped, track
from motion import Clip
from poses import hang, stand_feet
from rig import about, mul, sign, unit

# The new things in the hands, written as `stage.HELD` has them. `pairs.py`
# draws them. No clip here names them until the game has their models.
THINGS = {
    "spoon": ((0.075, 0.035, -0.11), (0.025, 0.014, 0.3), (0.62, 0.6, 0.55, 1)),
    "part": ((0.09, 0.045, 0.0), (0.08, 0.08, 0.08), (0.75, 0.55, 0.25, 1)),
}

# ---- helpers ---------------------------------------------------------------


def on_top_edge(clip, side, t, x, edge, top, **how):
    """The heel of the hand on the near edge of a counter or a table."""
    s = sign(side)
    clip.hand(side, t, "world", (x, edge - 0.02, top + 0.045), (-0.3 * s, 1, 0.2), (0, 0.2, -1), ELBOW_OUT[side], touch=True, **how)


def chews(clip, start, stop, size=0.24):
    """The mouth opens for a bite at `start` and then chews, slower and less
    until `stop`."""
    keys, t = [(0, 0), (start - 0.35, 0), (start - 0.08, 0.6), (start + 0.12, 0.05)], start + 0.45
    while t < stop - 0.3:
        left = (stop - t) / (stop - start)
        keys += [(t, size * (0.45 + 0.55 * left) * clip.random.uniform(0.75, 1.1)), (t + 0.24, 0.02)]
        t += 0.5 + 0.28 * (1 - left) + clip.random.uniform(0, 0.14)
    return clip.add("jaw", *keys, (stop, 0))


def turns_head(clip, *keys):
    """The head goes from side to side: (time, degrees to the left)."""
    first, last = keys[0][0], keys[-1][0]
    return clip.add("head_r", (0, (0, 0, 0)), (first - 0.25, (0, 0, 0)), *[(t, (deg, 0, 0)) for t, deg in keys], (last + 0.35, (0, 0, 0)))


# ---- behind the counter ------------------------------------------------------

COUNTER, TOP = 0.45, 1.02
POT, RIM = (0.25, 0.70), 1.2
BOARD, RAG = (-0.3, 0.64), (-0.1, 0.6)
SPOON = 0.25  # from the middle of the fist to the spoon's tip
COOK_FEET = {"L": (-0.11, 0.07, 9), "R": (0.13, 0.0, -14)}
STIRS = {"hips": (0.01, 0.105, 0.912), "hips_r": (-3, 8, 0), "chest_r": (-6, 15, 1), "head_r": (-22, 38, 3)}
FIST_ELBOW = (0.8, -0.5, -0.55)


def counter(clip, bowl=False):
    """The counter, with a bowl in the left hand of a guest, or with the
    cook's pot and board."""
    clip.props.append(((0.05, COUNTER + 0.3, TOP - 0.02), (1.7, 0.6, 0.04), (0.42, 0.44, 0.48, 1)))
    clip.props.append(((0.05, COUNTER + 0.36, 0.5), (1.6, 0.4, 1.0), (0.3, 0.32, 0.36, 1)))
    if bowl:
        clip.hold("L", "bowl")
    else:
        clip.props.append(((*POT, TOP + 0.02), (0.3, 0.3, 0.04), (0.2, 0.2, 0.22, 1)))
        for x, y, wide, deep in ((0.1, 0, 0.012, 0.2), (-0.1, 0, 0.012, 0.2), (0, 0.1, 0.2, 0.012), (0, -0.1, 0.2, 0.012)):
            clip.props.append(((POT[0] + x, POT[1] + y, 1.13), (wide, deep, 2 * (RIM - 1.13)), (0.55, 0.56, 0.6, 1)))
        clip.props.append(((BOARD[0], BOARD[1] + 0.02, TOP + 0.01), (0.22, 0.2, 0.02), (0.5, 0.36, 0.2, 1)))
        clip.props.append(((BOARD[0], BOARD[1] + 0.02, TOP + 0.035), (0.08, 0.08, 0.03), (0.45, 0.6, 0.25, 1)))
    clip.middle, clip.far = (0.05, 0.2, 1.05), 3.8
    return clip


def spoon(tip, up, fingers=(0, 0.87, 0.5)):
    """The right fist on the spoon whose tip is at `tip`. `up` is the way
    from the tip to the fist."""
    up = unit(up)
    return gripped("R", np.asarray(tip, float) + SPOON * up, up, fingers)


def in_pot(rounds, aside=0.0):
    """The spoon in the pot after so many `rounds`. With `aside` at 1 it
    leans on the pot's right rim."""
    a = 2 * np.pi * float(rounds)
    c, s = np.cos(a), np.sin(a)
    k = float(aside)
    return spoon((POT[0] + 0.045 * c, POT[1] + 0.02 + 0.04 * s, 1.1), (-0.1 * c + 0.45 * k, -0.5 - 0.1 * s + 0.1 * k, 0.87))


def stirs(clip, *spans):
    """The right hand follows the spoon. Each of `spans` has keys (time,
    rounds, aside). The chest moves a little with it."""
    for keys in spans:
        place = track(*[(t, (rounds, aside)) for t, rounds, aside in keys])
        follow(clip, "R", keys[0][0], keys[-1][0], lambda t, place=place: in_pot(*place(t)), elbow=FIST_ELBOW)
    rounds = track(*[(t, n) for keys in spans for t, n, _ in keys])
    a = 2 * np.pi * np.array([rounds(t)[0] for t in clip.t])
    more = np.stack([0.9 * (np.cos(a) - 1), 1.1 * np.sin(a), 0 * a], -1)
    clip.added.setdefault("chest_r", []).append(more)
    clip.added.setdefault("shrugR", []).append(np.stack([0.8 * np.sin(a), 1.6 * np.sin(a)], -1))
    return clip


def on_rag(clip, t, x=RAG[0], y=RAG[1], **how):
    """The left palm on the counter, with the rag under the fingers."""
    clip.hand("L", t, "world", (x - 0.02, y - 0.1, TOP + 0.052), (0.22, 1, -0.12), (0, -0.12, -1), ELBOW_OUT["L"], touch=True, **how)


def lays_spoon(clip, t, up=0.0, **how):
    """The spoon on the counter to the right of the pot, its bowl ahead."""
    place = gripped("R", (0.42, 0.49, TOP + 0.045 + up), (0.12, -1, 0.1), (-1, 0.1, -0.35))
    clip.hand("R", t, "world", *place, (0.85, -0.5, -0.4), touch=not up, **how)


def takes_food(clip, t, over=0.0, **how):
    clip.hand("L", t, "world", *fingertips((*BOARD, TOP + 0.055 + over), (-0.05, 0.75, -0.66), (0.15, -0.5, -0.85)), ELBOW_OUT["L"], **how)


def drops_food(clip, t, up=0.0, **how):
    clip.hand("L", t, "world", *fingertips((POT[0] - 0.055, POT[1], RIM + 0.06 + up), (0.72, 0.5, -0.48), (0.1, -0.4, -0.9)), (-0.8, -0.45, -0.4),
              **how)


def cook():
    start = counter(Clip("counter_work_start", 2.4, seed=101)).hold("R", "spoon")
    stands(start, 0)
    at(start, 0.4, {"hips": (0.012, 0, 0.922), "head_r": (-20, 24, 0), "chest_r": (-2, 3, 0)})
    at(start, 1.05, {"hips": (0.03, 0.085, 0.915), "hips_r": (-3, 9, 1), "chest_r": (-2, 20, 5), "head_r": (-34, 36, 2)}, 1.15)
    at(start, 1.9, STIRS, 2.4)
    stand_feet(start, 0.3, "L")
    feet_at(start, 0.7, COOK_FEET, "L", arc=0.03)
    stand_feet(start, 0.85, "R")
    feet_at(start, 1.15, COOK_FEET, "R", arc=0.02)
    feet_at(start, 2.4, COOK_FEET)
    hang(start, "L", 0.35)
    on_rag(start, 1.15, arc=(-0.03, -0.06, 0.04))
    on_rag(start, 2.4)
    hang(start, "R", 0.4)
    lays_spoon(start, 0.95, arc=(0.05, -0.05, 0.03))
    lays_spoon(start, 1.1)
    start.hand("R", 1.55, "world", *spoon((POT[0], POT[1] - 0.01, RIM + 0.07), (0.1, -0.5, 0.87)), FIST_ELBOW, arc=(0.02, 0, 0.03))
    start.hand("R", 1.9, "world", *in_pot(0), FIST_ELBOW, touch=True)
    start.hand("R", 2.4, "world", *in_pot(0), FIST_ELBOW, touch=True)
    start.key("curlR", (0, 0.35), (0.75, 0.2), (1.02, 0.85)).key("curlL", (0, 0.35), (0.9, 0.12), (1.3, 0.2))
    start.sound(1.02, "take")
    yield quiet(start, sway=0, look=0.8)

    loop = counter(Clip("counter_work_loop", 20, loop=True, seed=102)).hold("R", "spoon")
    at(loop, 0, STIRS, 4.2)
    at(loop, 5.0, {"hips_r": (-3, 6, 0), "chest_r": (-5, 11, 0), "head_r": (-20, 34, 2)})
    at(loop, 5.75, {"hips_r": (-2, 5, 0), "chest_r": (-3, 15, 0), "head_r": (-7, 25, -2)}, 6.05)
    at(loop, 6.65, {"hips": (0.0, 0.095, 0.916), "hips_r": (-1, 3, 0), "chest_r": (-2, 5, 0), "head_r": (6, -5, 2)}, 7.0)
    at(loop, 7.6, {"hips_r": (3, 6, 0), "chest_r": (5, 10, 0), "head_r": (28, 34, 0)})
    at(loop, 8.2, {"hips": (-0.01, 0.11, 0.912), "hips_r": (5, 9, 0), "chest_r": (9, 17, -2), "head_r": (28, 42, 0)}, 8.4)
    at(loop, 9.15, {"hips": (0.02, 0.11, 0.912), "hips_r": (-6, 8, 0), "chest_r": (-14, 15, 2), "head_r": (-16, 40, 2)}, 9.4)
    at(loop, 10.0, {"hips": (-0.005, 0.11, 0.912), "hips_r": (3, 9, 0), "chest_r": (8, 17, -1), "head_r": (22, 42, 0)}, 10.15)
    at(loop, 10.8, {"hips": (0.02, 0.11, 0.912), "hips_r": (-6, 8, 0), "chest_r": (-14, 14, 2), "head_r": (-18, 38, 4)}, 10.95)
    at(loop, 11.6, STIRS, 13.0)
    at(loop, 13.9, {"hips": (0.0, 0.085, 0.918), "hips_r": (-4, 5, 0), "chest_r": (-6, 7, 0), "head_r": (-34, -3, 0)}, 14.45)
    at(loop, 15.1, {"hips_r": (0, 5, 0), "chest_r": (0, 9, -2), "head_r": (30, 0, -2)}, 15.45)
    at(loop, 16.0, {"hips": (0.0, 0.1, 0.914), "hips_r": (3, 8, 0), "chest_r": (6, 16, -2), "head_r": (16, 42, 0)})
    loop.tracks["chest_r"] += [(16.4, (10, 16, -3)), (17.1, (-3, 16, 1)), (17.7, (9, 15, -3)), (18.3, (0, 18, 0))]
    loop.tracks["head_r"] += [(16.5, (26, 40, 0)), (17.2, (2, 43, 0)), (17.8, (24, 40, 0)), (18.4, (2, 40, 0))]
    at(loop, 19.2, STIRS)
    shift(loop, (0, 0), (0.8, 0.45), (4.4, 0.5), (5.8, 0.1), (7.4, -0.1), (8.2, -0.75), (9.2, 0.3), (10.0, -0.6), (10.9, 0.35), (13.0, 0.45),
          (14.0, -0.5), (15.6, -0.6), (18.3, -0.35), (19.4, 0))
    nods(loop, (14.2, -8), (7.0, 5))
    loop.add("head_r", (0, (0, 0, 0)), (6.5, (0, 0, 0)), (6.8, (0, 0, 9)), (7.15, (0, 0, 8)), (7.5, (0, 0, 0)))
    feet_at(loop, 0, COOK_FEET)
    # Uneven rounds, a taste, and two fast rounds after the food has gone in.
    stirs(loop, [(0, 0, 0), (1.1, 1, 0), (2.0, 2, 0), (3.4, 3, 0), (4.4, 4, 0)],
          [(7.0, 4, 0), (7.9, 4, 0.3), (8.7, 4, 1), (11.0, 4, 1), (11.4, 4, 0), (12.25, 5, 0), (13.0, 6, 0), (13.6, 6, 0.6), (18.4, 6, 0.6),
           (18.9, 6, 0), (20, 7, 0)])
    drip = (POT[0], POT[1] - 0.01, RIM + 0.055)
    for t, down in ((4.85, 0.0), (5.02, 0.02), (5.17, 0.0)):
        loop.hand("R", t, "world", *spoon(np.subtract(drip, (0, 0, down)), (0.1, -0.5, 0.87)), FIST_ELBOW)
    taste = spoon(LIPS + [0.0, 0.012, 0.0], (0.85, 0.5, -0.15), (-0.1, 0.3, 0.9))
    for t, off in ((5.72, 0.0), (6.02, 0.0), (6.25, 0.05)):
        loop.hand("R", t, "head", np.add(taste[0], (off, off, -off)), *taste[1:], (0.85, -0.2, -0.7),
                  arc=(0.03, 0.02, 0.0) if t == 5.72 else (0, 0, 0))
    loop.add("jaw", (0, 0), (5.5, 0), (5.72, 0.5), (5.98, 0.1), (6.4, 0.15), (6.7, 0), (7.0, 0.12), (7.3, 0))
    # The left hand takes food twice and wipes the counter.
    on_rag(loop, 0)
    on_rag(loop, 7.55)
    takes_food(loop, 8.2, arc=(0, 0, 0.05))
    takes_food(loop, 8.45)
    drops_food(loop, 9.15, arc=(0, -0.03, 0.05))
    drops_food(loop, 9.45, up=0.02)
    takes_food(loop, 10.0, arc=(0, -0.02, 0.05))
    takes_food(loop, 10.15)
    drops_food(loop, 10.75, arc=(0, -0.03, 0.05))
    drops_food(loop, 10.95, up=0.01)
    on_rag(loop, 11.7, arc=(-0.02, -0.03, 0.04))
    on_rag(loop, 15.75)
    for t, x, y, bow in ((16.4, -0.4, 0.51, -0.03), (17.1, 0.05, 0.52, -0.03), (17.7, -0.36, 0.5, 0.02), (18.2, -0.12, 0.56, -0.02),
                         (18.75, *RAG, 0.0)):
        on_rag(loop, t, x, y, arc=(0, bow, 0))
    loop.key("curlL", (0, 0.2), (7.7, 0.2), (8.1, 0.3), (8.4, 0.62), (9.15, 0.6), (9.35, 0.12), (9.9, 0.3), (10.12, 0.62), (10.75, 0.6),
             (10.88, 0.1), (11.7, 0.2), (15.8, 0.35), (18.6, 0.35), (19.2, 0.2))
    loop.key("curlR", (0, 0.85))
    yield quiet(loop, sway=0.002, look=1.2)

    end = counter(Clip("counter_work_end", 2.0, seed=103)).hold("R", "spoon")
    at(end, 0, STIRS)
    at(end, 0.55, {"hips": (0.03, 0.095, 0.914), "hips_r": (-3, 9, 1), "chest_r": (-2, 20, 5), "head_r": (-32, 36, 2)}, 0.65)
    at(end, 1.15, {"hips": (0.01, 0.0, 0.921), "hips_r": (0, 1, 0), "chest_r": (0, 1, 0), "head_r": (-4, 8, 0)})
    stands(end, 1.7, 2.0)
    feet_at(end, 0, COOK_FEET)
    feet_at(end, 0.85, COOK_FEET, "L")
    stand_feet(end, 1.2, "L", arc=0.03)
    feet_at(end, 1.2, COOK_FEET, "R")
    stand_feet(end, 1.5, "R", arc=0.02)
    end.hand("R", 0, "world", *in_pot(0), FIST_ELBOW, touch=True)
    end.hand("R", 0.28, "world", *spoon((POT[0] + 0.03, POT[1] - 0.02, RIM + 0.07), (0.15, -0.5, 0.87)), FIST_ELBOW)
    lays_spoon(end, 0.6, arc=(0.02, 0, 0.03))
    lays_spoon(end, 0.72)
    hang(end, "R", 1.2, forward=0.08, arc=(0.05, -0.05, 0.03))
    on_rag(end, 0)
    on_rag(end, 0.75)
    hang(end, "L", 1.35, forward=0.08, arc=(-0.03, -0.06, 0.02))
    end.key("curlR", (0, 0.85), (0.62, 0.85), (0.8, 0.2), (1.3, 0.35)).key("curlL", (0, 0.2), (1.3, 0.35))
    end.sound(0.68, "put")
    yield quiet(end, sway=0, look=0.8)


# ---- at the counter with a bowl ------------------------------------------------

BOWL, BOWL_RIM = (0.05, 0.62), 1.1
EATS = {"hips": (0.0, 0.135, 0.912), "hips_r": (2, 10, 0), "chest_r": (0, 15, 0), "head_r": (0, 26, 0)}
EATS_FEET = {"L": (-0.11, 0.09, 10), "R": (0.13, -0.05, -18)}


def round_bowl(clip, t, **how):
    """The left hand around the left side of the bowl, the thumb straight up,
    so that the bowl stands level."""
    clip.hand("L", t, "world", (BOWL[0] - 0.115, BOWL[1] - 0.09, BOWL_RIM - 0.028), (0.16, 1, 0), (1, -0.16, 0), (-0.8, -0.65, -0.6),
              touch=True, **how)


def beside_bowl(clip, t, **how):
    on_top_edge(clip, "R", t, 0.27, COUNTER, TOP, **how)


def bite(clip, t, deep, reach=0.95):
    """The right hand takes food out of the bowl, and the head comes down to
    it: the bite is at `t`. `deep` 1 is a deep bow over the bowl."""
    lean = {"hips": (0.0, 0.135 + 0.01 * deep, 0.912), "hips_r": (1, 10 + 6 * deep, 0), "chest_r": (-1, 17 + 10 * deep, 1),
            "head_r": (-2, 28 + 12 * deep, 0)}
    at(clip, t - reach, {**lean, "chest_r": (-4, 18 + 4 * deep, 2), "head_r": (-2, 38 + 4 * deep, 0)})
    at(clip, t - 0.08, lean, t + 0.14)
    dip = fingertips((BOWL[0] + 0.015, BOWL[1] - 0.005, BOWL_RIM - 0.015), (-0.4, 0.5, -0.78), (-0.25, -0.8, -0.35))
    for when, up in ((t - reach, 0.0), (t - reach + 0.22, 0.004)):
        clip.hand("R", when, "world", np.add(dip[0], (0, 0, up)), *dip[1:], (0.85, -0.45, -0.5), arc=(0, 0, 0.0 if up else 0.05))
    lips = fingertips(LIPS + [0.004, 0.01, -0.006], (-0.62, -0.3, 0.55), (-0.25, -0.85, -0.25))
    for when, away in ((t - 0.04, 0.0), (t + 0.1, 0.0), (t + 0.3, 0.04)):
        clip.hand("R", when, "head", np.add(lips[0], (away, away, -away)), *lips[1:], (0.8, -0.25, -0.85),
                  arc=(0.02, 0.03, 0) if when < t else (0, 0, 0))
    clip.tracks["curlR"] += [(t - reach - 0.35, 0.3), (t - reach, 0.35), (t - reach + 0.2, 0.62), (t + 0.05, 0.6), (t + 0.25, 0.4)]


def eat():
    start = counter(Clip("eat_stand_start", 2.2, seed=104), bowl=True)
    stands(start, 0)
    at(start, 0.4, {"hips": (-0.01, 0.005, 0.922), "head_r": (0, 24, 0), "chest_r": (0, 5, 0)})
    at(start, 1.45, EATS, 2.2)
    stand_feet(start, 0.35, "L")
    feet_at(start, 0.75, EATS_FEET, "L", arc=0.03)
    stand_feet(start, 0.95, "R")
    feet_at(start, 1.35, EATS_FEET, "R", arc=0.025)
    feet_at(start, 2.2, EATS_FEET)
    hang(start, "L", 0.3)
    round_bowl(start, 1.1, arc=(-0.05, -0.05, 0.03))
    round_bowl(start, 2.2)
    hang(start, "R", 0.5)
    beside_bowl(start, 1.4, arc=(0.02, -0.05, 0.04))
    beside_bowl(start, 2.2)
    start.key("curlL", (0, 0.35), (0.8, 0.15), (1.2, 0.42)).key("curlR", (0, 0.35), (1.3, 0.25), (1.7, 0.3))
    start.sound(1.1, "grip")
    yield quiet(start, sway=0, look=0.8)

    loop = counter(Clip("eat_stand_loop", 16, loop=True, seed=105), bowl=True)
    loop.key("curlR", (0, 0.3), (3.0, 0.3), (8.4, 0.3), (13.3, 0.3), (15, 0.3)).key("curlL", (0, 0.42))
    at(loop, 0, EATS)
    beside_bowl(loop, 0)
    beside_bowl(loop, 0.25)
    bite(loop, 1.75, 0.45)
    up = {"hips": (0.0, 0.125, 0.916), "hips_r": (3, 5, 0), "chest_r": (3, 8, 0)}
    at(loop, 2.9, {**up, "head_r": (4, 8, 0)})
    at(loop, 3.7, {**up, "chest_r": (7, 8, 0), "head_r": (38, 2, 0)}, 4.9)
    at(loop, 5.5, {**EATS, "head_r": (4, 36, 0)})
    beside_bowl(loop, 2.75, arc=(0.02, 0.02, 0.02))
    beside_bowl(loop, 5.6)
    bite(loop, 7.0, 1.0)
    at(loop, 8.2, {**up, "head_r": (-6, 10, 0)})
    aside = {"hips": (0.0, 0.115, 0.916), "hips_r": (-6, 4, 0), "chest_r": (-13, 7, 0)}
    at(loop, 9.1, {**aside, "head_r": (-52, 2, 0)}, 9.9)
    at(loop, 10.6, {**aside, "chest_r": (-10, 8, 0), "head_r": (-34, 6, -3)}, 11.0)
    beside_bowl(loop, 8.1, arc=(0.02, 0.02, 0.02))
    beside_bowl(loop, 11.3)
    bite(loop, 12.4, 0.2, reach=0.72)
    # The back of the hand wipes the mouth in one stroke.
    at(loop, 13.4, {**up, "head_r": (2, 14, 0)}, 14.0)
    for t, slide in ((13.35, 0.035), (13.5, 0.03), (13.85, -0.035)):
        loop.hand("R", t, "head", np.add(LIPS, (0.06 + slide, 0.02, 0.008)), (-0.95, 0.16, 0.12), (0.05, 0.3, -0.95), (0.95, -0.1, -0.35))
    beside_bowl(loop, 14.7, arc=(0.03, 0.03, 0.02))
    at(loop, 15.2, EATS)
    for start_, stop in ((1.75, 5.2), (7.0, 10.6), (12.4, 15.0)):
        chews(loop, start_, stop)
    round_bowl(loop, 0)
    feet_at(loop, 0, EATS_FEET)
    loop.foot("R", 8.3, *EATS_FEET["R"][:2], yaw=-18).foot("R", 8.8, *EATS_FEET["R"][:2], yaw=-18, heel=12)
    loop.foot("R", 11.2, *EATS_FEET["R"][:2], yaw=-18, heel=12).foot("R", 11.6, *EATS_FEET["R"][:2], yaw=-18)
    shift(loop, (0, 0), (0.6, 0.35), (5.4, 0.4), (7.2, 0.1), (8.6, -0.8), (11.2, -0.8), (12.2, -0.3), (14, 0.3), (15.6, 0))
    yield quiet(loop, sway=0.002, look=1.2)

    end = counter(Clip("eat_stand_end", 2.2, seed=106), bowl=True)
    at(end, 0, EATS)
    at(end, 0.45, {"hips": (0.0, 0.14, 0.912), "chest_r": (-2, 17, 0), "head_r": (2, 30, 0)})
    at(end, 1.0, {"hips": (0.02, 0.0, 0.92), "hips_r": (0, 2, 0), "chest_r": (0, 3, 0), "head_r": (0, 12, 0)})
    stands(end, 1.8, 2.2)
    feet_at(end, 0, EATS_FEET)
    feet_at(end, 0.8, EATS_FEET, "L")
    stand_feet(end, 1.15, "L", arc=0.03)
    feet_at(end, 1.2, EATS_FEET, "R")
    stand_feet(end, 1.6, "R", arc=0.03)
    round_bowl(end, 0)
    round_bowl(end, 0.5)
    hang(end, "L", 1.3, forward=0.1, arc=(-0.05, -0.05, 0.02))
    beside_bowl(end, 0)
    beside_bowl(end, 0.7)
    hang(end, "R", 1.45, forward=0.08, arc=(0.04, -0.05, 0.02))
    end.key("curlL", (0, 0.42), (0.55, 0.4), (0.8, 0.15), (1.5, 0.35)).key("curlR", (0, 0.3), (1.6, 0.35))
    nods(end, (1.75, 5))
    end.sound(0.5, "lets_go")
    yield quiet(end, sway=0, look=0.8)


# ---- at the trader's table -----------------------------------------------------

TABLE, TABLE_TOP = 0.5, 0.9
PART = (0.18, 0.68, TABLE_TOP + 0.04)
OTHER = (-0.24, 0.86, TABLE_TOP + 0.05)
BROWSES = {"hips": (0.01, 0.115, 0.912), "hips_r": (0, 11, 0), "chest_r": (3, 17, 0), "head_r": (14, 34, 0)}
BROWSES_FEET = {"L": (-0.12, 0.09, 11), "R": (0.12, -0.01, -15)}


def table(clip):
    clip.props.append(((0, TABLE + 0.3, TABLE_TOP - 0.02), (1.6, 0.6, 0.04), (0.45, 0.36, 0.26, 1)))
    for x, y, size in ((-0.24, 0.86, 0.1), (-0.45, 0.7, 0.13), (0.42, 0.8, 0.12), (0.05, 0.95, 0.09)):
        clip.props.append(((x, y, TABLE_TOP + size / 2), (size, size * 0.8, size), (0.4, 0.45, 0.42, 1)))
    clip.middle, clip.far = (0, 0.2, 1.05), 3.8
    return clip


def with_part(point, fingers, palm):
    """The right hand that has the part at `point`."""
    f = unit(fingers)
    p = unit(np.subtract(palm, np.dot(palm, f) * f))
    return np.asarray(point, float) - 0.09 * f - 0.045 * p, f, p


def left_on_table(clip, t, **how):
    on_top_edge(clip, "L", t, -0.2, TABLE, TABLE_TOP, **how)


def both_on_part(clip, t, point, fingers, palm, left=True, **how):
    """The part in front of the chest in the right hand, with the fingers of
    the left hand on its other side."""
    clip.hand("R", t, "chest", *with_part(point, fingers, palm), (0.75, -0.5, -0.9), **how)
    if left:
        f, p = unit((0.6, 0.65, 0.35)), unit((0.75, -0.6, -0.1))
        clip.hand("L", t, "chest", np.asarray(point) - 0.1 * f - 0.065 * p, f, p, (-0.75, -0.45, -0.95), **how)


def points_at_other(clip, t, near=0.0, **how):
    """The right index finger on the way to the other thing."""
    f = unit((-0.5, 0.62, -0.42))
    tip = np.add(OTHER, (0.12, -0.13, 0.1)) + 0.04 * near * f
    clip.hand("R", t, "world", tip - 0.18 * f, f, (-0.45, -0.1, -0.85), (0.85, -0.35, -0.5), **how)


def browse():
    start = table(Clip("browse_start", 2.0, seed=107))
    stands(start, 0)
    at(start, 0.45, {"hips": (0.012, 0, 0.922), "head_r": (4, 28, 0), "chest_r": (0, 5, 0)})
    at(start, 1.4, BROWSES, 2.0)
    stand_feet(start, 0.35, "L")
    feet_at(start, 0.8, BROWSES_FEET, "L", arc=0.035)
    stand_feet(start, 0.95, "R")
    feet_at(start, 1.3, BROWSES_FEET, "R", arc=0.02)
    feet_at(start, 2.0, BROWSES_FEET)
    hang(start, "L", 0.5)
    left_on_table(start, 1.3, arc=(-0.03, -0.05, 0.04))
    left_on_table(start, 2.0)
    start.key("curlL", (0, 0.35), (1.1, 0.15), (1.4, 0.25))
    yield quiet(start, sway=0, look=0.8)

    loop = table(Clip("browse_loop", 18, loop=True, seed=108)).hold("R", "part")
    at(loop, 0, BROWSES)
    hang(loop, "R", 0)
    loop.tracks["head_r"] += [(0.7, (24, 33, 0)), (1.3, (22, 35, 2)), (2.0, (-2, 40, 0)), (2.45, (-4, 40, 0)), (3.0, (-16, 42, 0))]
    at(loop, 2.7, {"chest_r": (0, 17, 0)})
    at(loop, 3.9, {"hips": (0.02, 0.125, 0.91), "hips_r": (4, 14, 0), "chest_r": (8, 21, 3), "head_r": (-14, 46, 2)}, 4.1)
    hang(loop, "R", 2.75)
    take = with_part(PART, (-0.12, 0.72, -0.68), (-0.1, -0.62, -0.75))
    for t, up, arc in ((3.75, 0.035, (0.04, -0.05, 0.03)), (3.95, 0.0, (0, 0, 0)), (4.1, 0.0, (0, 0, 0))):
        loop.hand("R", t, "world", np.add(take[0], (0, 0, up)), *take[1:], ELBOW_OUT["R"], arc=arc, touch=not up)
    # The part is turned over, back again, and comes close to the eyes.
    holds = {"hips": (0.0, 0.1, 0.916), "hips_r": (1, 4, 0), "chest_r": (0, 9, 0)}
    at(loop, 5.1, {**holds, "head_r": (0, 38, 0)}, 7.3)
    at(loop, 8.1, {**holds, "chest_r": (-2, 11, 1), "head_r": (-3, 29, -6)}, 8.9)
    loop.tracks["head_r"] += [(6.0, (-2, 39, 9)), (6.7, (2, 38, -6))]
    both_on_part(loop, 5.0, (0.05, 0.29, -0.02), (-0.7, 0.6, 0.3), (-0.3, -0.4, 0.85), left=False)
    both_on_part(loop, 5.35, (0.03, 0.29, -0.02), (-0.7, 0.6, 0.3), (-0.3, -0.4, 0.85))
    both_on_part(loop, 6.1, (0.02, 0.3, 0.0), (-0.45, 0.55, 0.7), (-0.85, -0.5, -0.1))
    both_on_part(loop, 6.45, (0.02, 0.3, 0.0), (-0.45, 0.55, 0.7), (-0.85, -0.5, -0.1))
    both_on_part(loop, 7.15, (0.03, 0.29, -0.01), (-0.85, 0.35, 0.2), (-0.1, -0.7, 0.7))
    both_on_part(loop, 8.0, (0.02, 0.235, 0.155), (-0.7, 0.4, 0.6), (-0.4, -0.85, 0.2))
    both_on_part(loop, 8.55, (0.02, 0.235, 0.165), (-0.6, 0.5, 0.6), (-0.6, -0.75, 0.05))
    both_on_part(loop, 9.1, (0.03, 0.25, 0.13), (-0.7, 0.4, 0.6), (-0.4, -0.85, 0.2))
    at(loop, 10.25, {"hips": (0.02, 0.125, 0.91), "hips_r": (4, 14, 0), "chest_r": (8, 20, 3), "head_r": (-14, 44, 0)}, 10.4)
    for t, up in ((10.2, 0.02), (10.35, 0.0), (10.5, 0.0)):
        loop.hand("R", t, "world", np.add(take[0], (0, 0, up)), *take[1:], ELBOW_OUT["R"], arc=(0, 0, 0.04) if t == 10.2 else (0, 0, 0),
                  touch=not up)
    loop.sound(4.05, "take").sound(10.42, "put")
    # The index finger points at another thing, and the eyes ask the trader.
    at(loop, 11.1, {**BROWSES, "chest_r": (9, 14, 0), "head_r": (18, 32, 0)})
    at(loop, 11.7, {**BROWSES, "hips_r": (0, 10, 0), "chest_r": (4, 14, -2), "head_r": (4, -3, 0)}, 12.0)
    at(loop, 12.4, {**BROWSES, "hips_r": (1, 11, 0), "chest_r": (6, 16, -2), "head_r": (16, 28, 0)}, 12.6)
    for t, near, arc in ((10.98, 0.0, (0, -0.04, 0.07)), (11.2, 1.0, (0, 0, 0)), (11.75, 0.2, (0, 0, 0)), (12.2, 0.1, (0, 0, 0.01)),
                         (12.4, 1.2, (0, 0, 0)), (12.7, 0.9, (0, 0, 0))):
        points_at_other(loop, t, near, arc=arc)
    # Too much: the customer leans back, shakes the head and shrugs.
    at(loop, 13.5, {"hips": (0.0, 0.01, 0.921), "hips_r": (-3, -2, 0), "chest_r": (-3, -1, 2), "head_r": (-3, 0, 4)}, 14.7)
    turns_head(loop, (13.35, 13), (13.68, -14), (14.0, 10), (14.3, -7))
    for s, up in (("L", 9), ("R", 12)):
        loop.key("shrug" + s, (0, (0, 0)), (13.5, (0, 0)), (13.95, (up, 3)), (14.4, (up - 1, 3)), (14.85, (0, 0)))
    for t, up in ((13.45, -0.02), (13.95, 0.02), (14.5, 0.01)):
        loop.hand("R", t, "chest", (0.31, 0.24, -0.17 + up), (0.4, 0.88, -0.02), (-0.2, 0.2, 1), (0.6, -0.8, -1),
                  arc=(0.05, 0.05, 0) if t == 13.45 else (0, 0, 0))
    feet_at(loop, 0, BROWSES_FEET)
    left_on_table(loop, 0)
    left_on_table(loop, 4.2)
    left_on_table(loop, 10.1, arc=(-0.03, -0.02, 0.02))
    left_on_table(loop, 12.6)
    loop.hand("L", 13.85, "chest", (-0.27, 0.2, -0.24), (-0.25, 0.92, -0.2), (0.35, 0.1, 0.95), (-0.6, -0.8, -1), arc=(-0.05, -0.05, 0.02))
    loop.hand("L", 14.4, "chest", (-0.27, 0.2, -0.245), (-0.25, 0.92, -0.2), (0.35, 0.1, 0.95), (-0.6, -0.8, -1))
    left_on_table(loop, 16.0, arc=(-0.02, -0.03, 0.04))
    hang(loop, "R", 15.5, arc=(0.03, 0.03, 0))
    hang(loop, "R", 17.4)
    at(loop, 15.9, {**BROWSES, "head_r": (-20, 34, 0)}, 16.3)
    at(loop, 17.3, {**BROWSES, "head_r": (2, 37, 0)})
    loop.key("indexR", (0, 0), (10.6, 0), (10.95, 1), (12.75, 1), (13.2, 0))
    loop.key("curlR", (0, 0.35), (3.4, 0.35), (3.75, 0.15), (4.08, 0.55), (10.38, 0.55), (10.55, 0.2), (10.95, 0.75), (12.75, 0.75), (13.4, 0.15),
             (14.5, 0.2), (15.4, 0.35))
    loop.key("curlL", (0, 0.25), (4.5, 0.25), (4.9, 0.15), (5.35, 0.5), (9.1, 0.5), (9.5, 0.2), (13.2, 0.25), (13.9, 0.2), (15.6, 0.25))
    shift(loop, (0, 0), (1.0, -0.5), (2.8, -0.5), (3.9, 0.5), (5.2, 0.7), (9.2, 0.6), (10.4, 0.3), (11.2, -0.4), (12.6, -0.4), (13.6, 0.5),
          (15.0, 0.5), (17.0, 0))
    yield quiet(loop, sway=0.002, look=1.1)

    end = table(Clip("browse_end", 1.8, seed=109))
    at(end, 0, BROWSES)
    at(end, 0.5, {"hips": (0.02, 0.085, 0.917), "hips_r": (0, 5, 0), "chest_r": (0, 9, 0), "head_r": (6, 26, 0)})
    stands(end, 1.4, 1.8)
    feet_at(end, 0, BROWSES_FEET)
    feet_at(end, 0.5, BROWSES_FEET, "L")
    stand_feet(end, 0.9, "L", arc=0.03)
    feet_at(end, 0.95, BROWSES_FEET, "R")
    stand_feet(end, 1.25, "R", arc=0.02)
    left_on_table(end, 0)
    left_on_table(end, 0.3)
    hang(end, "L", 1.0, forward=0.1, arc=(-0.03, -0.05, 0.02))
    end.key("curlL", (0, 0.25), (1.0, 0.35))
    yield quiet(end, sway=0, look=0.8)


# ---- asleep on a mat -------------------------------------------------------------

MAT = 0.03
ASLEEP = {"hips": (-0.1, -0.08, MAT + rig.SEAT), "hips_r": (0, 0, 88), "chest_r": (6, 14, -1), "head_r": (14, 6, 97),
          "shrugL": (2, 16), "shrugR": (20, 14), "upL": -0.12, "upR": -0.05, "layL": 76, "layR": 84, "curlL": 0.14, "curlR": 0.42}
ASLEEP_FEET = {"L": {"x": -0.72, "y": 0.09, "yaw": 48, "lift": 0.004}, "R": {"x": -0.8, "y": -0.01, "yaw": 58, "lift": -0.025}}
KNELT_FEET = {"L": {"x": -0.12, "y": -0.6, "yaw": 4, "heel": 58, "lift": 0.004}, "R": {"x": 0.12, "y": -0.62, "yaw": -4, "heel": 58, "lift": 0.004}}
KNEE_AT = (0.11, -0.15)


class Sleeper(Low):
    """A clip that ends on the side. The tracks `layL` and `layR` are the
    degrees by which a foot lies over to the right. Its breaths are slow."""

    def __init__(self, *how, **more):
        super().__init__(*how, **more)
        for s in rig.SIDES:
            self.key("lay" + s, (0, 0))

    def feet(self):
        feet, planted = super().feet()
        return {s: (place, mul(turn, about((0, 1, 0), self.value("lay" + s)[:, 0]))) for s, (place, turn) in feet.items()}, planted

    def alive(self, sway=0, look=0.6, breath=1.0):
        self.breathe(breath, 4.7)
        return self.noise("head_r", (look, look * 0.6, look * 0.3), 0.6)


def mat(name, length, seed, loop=False):
    clip = Sleeper(name, length, loop=loop, seat=MAT, seed=seed)
    clip.props.append(((-0.02, 0.08, MAT / 2), (1.9, 0.75, MAT), (0.4, 0.34, 0.28, 1)))
    clip.middle, clip.far = (0, 0, 0.55), 4.6
    return clip


def keyed(clip, **tracks):
    for name, keys in tracks.items():
        clip.key(name, *keys)
    return clip


def under_head(clip, t, **how):
    """The right arm on the mat, the upper arm under the head."""
    clip.hand("R", t, "free", (0.2, 0.31, -0.02), (-0.25, 1, -0.02), (-0.35, -0.1, 0.95), (0, -0.25, 1), **how)


def before_chest(clip, t, x=0.33, y=0.23, **how):
    """The left palm on the mat in front of the chest."""
    clip.hand("L", t, "world", (x, y, MAT + 0.06), (0.55, 0.8, -0.05), (0, 0, -1), (-0.7, -0.3, -0.5), touch=True, **how)


def on_mat(clip, side, t, x, y, fingers=(0.35, 1, 0), **how):
    clip.hand(side, t, "world", (x, y, MAT + 0.045), fingers, (0, 0, -1), (0.7 * sign(side), -0.6, 0.1), touch=True, **how)


def on_left_thigh(clip, t, **how):
    clip.hand("L", t, "thighL", (-0.05, 0.11, -0.1), (0.35, 0.2, -1), (0.2, -1, 0), (-0.85, -0.5, -0.4), touch=True, **how)


def lies(clip, t):
    for s, place in ASLEEP_FEET.items():
        clip.foot(s, t, **place)
    under_head(clip, t)
    before_chest(clip, t)


def stood(track):
    return {"hips": (0, 0, 0.925), "chest_r": (0, 2, 0), "shrugL": (0, 0), "shrugR": (0, 0), "curlL": 0.35, "curlR": 0.35}.get(
        track, (0, 0, 0) if track in ("hips_r", "head_r") else 0)


def sleep():
    start = mat("lie_sleep_start", 5.4, 111)
    down = dict(
        hips=[(0.4, (-0.02, -0.005, 0.92)), (1.0, (0.01, -0.14, 0.66)), (1.4, (0.02, -0.18, 0.47)), (2.0, (0.04, -0.18, 0.42)),
              (2.35, (0.06, -0.18, 0.31)),
              (2.75, (0.05, -0.13, 0.155)), (3.05, (0.03, -0.11, 0.1)), (3.7, (-0.02, -0.1, 0.105)), (4.5, (-0.08, -0.08, 0.12))],
        hips_r=[(0.5, (-4, 6, 0)), (1.1, (-4, 24, 0)), (1.5, (-6, 26, 4)), (2.1, (-12, 48, 8)), (2.4, (-12, 44, 14)), (2.75, (-6, 20, 34)),
                (3.1, (-2, 6, 48)), (3.7, (0, 0, 62)), (4.35, (0, 0, 84))],
        chest_r=[(0.9, (-8, 18, 0)), (1.5, (-12, 28, 6)), (2.1, (-14, 38, 8)), (2.4, (-12, 36, 10)), (2.75, (-8, 26, 8)), (3.15, (-4, 14, 0)),
                 (3.7, (2, 14, -4)), (4.35, (6, 15, -5)), (4.9, ASLEEP["chest_r"])],
        head_r=[(0.35, (-30, 36, 6)), (1.2, (-34, 46, 8)), (2.1, (-30, 40, 16)), (3.0, (-10, 22, 32)), (3.7, (0, 14, 52)), (4.4, (8, 8, 84)),
                (4.85, (14, 6, 99))],
        shrugL=[(2.0, (4, 10)), (3.6, (4, 18)), (4.8, ASLEEP["shrugL"])],
        shrugR=[(1.9, (6, 4)), (3.1, (14, 0)), (4.0, (18, 10)), (4.8, ASLEEP["shrugR"])],
        upL=[(2.6, 0), (4.6, ASLEEP["upL"])], upR=[(2.6, 0), (3.4, ASLEEP["upR"])],
        layL=[(2.2, 0), (3.1, 48), (4.8, ASLEEP["layL"])], layR=[(2.2, 0), (3.0, 72), (4.6, ASLEEP["layR"])],
        curlL=[(1.0, 0.2), (2.1, 0.12), (4.6, ASLEEP["curlL"])], curlR=[(1.4, 0.12), (3.4, 0.15), (4.8, ASLEEP["curlR"])])
    keyed(start, **{name: [(0, stood(name)), *keys, (5.4, ASLEEP[name])] for name, keys in down.items()})
    start.kneel("R", *KNEE_AT, (0, 0), (1.0, 0), (1.4, 1), (2.0, 1), (2.4, 0), (5.4, 0))
    stand_feet(start, 0)
    stand_feet(start, 0.45, "R")
    start.foot("R", 1.25, **KNELT_FEET["R"], arc=0.04).foot("R", 2.15, **KNELT_FEET["R"])
    start.foot("R", 2.7, -0.12, -0.42, yaw=20, heel=20, lift=-0.01, arc=0.02).foot("R", 3.15, -0.38, -0.06, yaw=50, lift=-0.045, arc=0.0)
    start.foot("R", 3.9, -0.38, -0.06, yaw=50, lift=-0.045)
    stand_feet(start, 1.45, "L")
    start.foot("L", 1.95, **KNELT_FEET["L"], arc=0.03).foot("L", 2.2, **KNELT_FEET["L"])
    start.foot("L", 2.7, -0.34, -0.46, yaw=20, heel=30, lift=-0.01, arc=0.02).foot("L", 3.2, -0.5, -0.24, yaw=44, lift=-0.045, arc=0.0)
    start.foot("L", 4.1, -0.5, -0.24, yaw=44, lift=-0.045)
    for s in "LR":
        hang(start, s, 0)
        hang(start, s, 0.4)
    start.hand("L", 1.1, *ON_KNEE, touch=True)
    start.hand("L", 1.5, *ON_KNEE, touch=True)
    on_mat(start, "L", 2.36, 0.1, 0.28, arc=(0, 0.02, 0.04))
    on_mat(start, "L", 2.46, 0.1, 0.28)
    on_left_thigh(start, 2.95, arc=(-0.02, 0.05, 0.06))
    on_left_thigh(start, 3.45)
    before_chest(start, 4.15, 0.26, 0.25, arc=(0, 0.03, 0.04))
    start.hand("R", 1.5, "free", (0.12, 0.18, -0.44), (0.1, 0.5, -1), (-0.7, -0.4, -0.5), (0.7, -1, 0))
    on_mat(start, "R", 2.38, 0.42, 0.17, (0.6, 0.9, 0), arc=(0.03, 0.03, 0.02))
    on_mat(start, "R", 3.25, 0.42, 0.17, (0.6, 0.9, 0))
    on_mat(start, "R", 3.95, 0.56, 0.24, (0.35, 1, 0), arc=(0, 0, 0.02))
    under_head(start, 4.6)
    lies(start, 5.4)
    start.sound(1.4, "knee").sound(3.1, "cloth")
    yield quiet(start, look=0.6)

    loop = mat("lie_sleep_loop", 14, 112, loop=True)
    keyed(loop, **{name: [(0, value)] for name, value in ASLEEP.items()})
    lies(loop, 0)
    # The one movement of a sleeper: a hand, a knee and the head.
    move = [(6.3, 0.0), (7.3, 1.0), (11.0, 1.0), (12.6, 0.0)]
    before_chest(loop, 6.2)
    before_chest(loop, 7.4, 0.42, 0.22, arc=(0, 0, 0.03))
    before_chest(loop, 11.0, 0.42, 0.22)
    before_chest(loop, 12.6, arc=(0, 0, 0.012))
    left = ASLEEP_FEET["L"]
    loop.foot("L", 6.5, **left).foot("L", 7.6, **{**left, "x": -0.69, "y": 0.12}, arc=0.0)
    loop.foot("L", 11.4, **{**left, "x": -0.69, "y": 0.12}).foot("L", 13.2, **left, arc=0.0)
    loop.add("head_r", (0, (0, 0, 0)), (6.6, (0, 0, 0)), (7.1, (4, 5, -4)), (7.6, (-3, -3, 1)), (8.1, (2, 2, 0)), (11.2, (2, 2, 0)),
             (13.2, (0, 0, 0)))
    loop.add("chest_r", (0, (0, 0, 0)), *[(t, (0, 4 * k, 0)) for t, k in move])
    loop.add("hips_r", (0, (0, 0, 0)), *[(t + 0.2, (0, 0, 3 * k)) for t, k in move])
    loop.add("curlL", (0, 0), (6.4, 0), (6.8, -0.12), (7.6, 0.14), (11.0, 0.14), (12.6, 0))
    yield quiet(loop, look=0, breath=2.4)

    end = mat("lie_sleep_end", 5.0, 113)
    up = dict(
        hips=[(0.8, (-0.09, -0.08, 0.12)), (1.5, (-0.02, -0.1, 0.102)), (1.95, (0.03, -0.11, 0.1)), (2.2, (0.05, -0.14, 0.17)),
              (2.6, (0.05, -0.18, 0.35)),
              (2.95, (0.03, -0.18, 0.45)), (3.35, (0.0, -0.13, 0.52)), (3.8, (-0.03, -0.05, 0.78)), (4.15, (-0.02, -0.015, 0.905)),
              (4.5, (0, 0.004, 0.921))],
        hips_r=[(0.7, (0, 0, 84)), (1.4, (0, 2, 62)), (1.85, (-2, 8, 46)), (2.2, (-8, 30, 26)), (2.5, (-10, 46, 10)), (2.75, (-6, 42, 4)),
                (3.1, (-2, 26, 0)), (3.45, (0, 34, 0)), (3.9, (0, 20, 0)), (4.3, (0, 1, 0))],
        chest_r=[(0.45, (2, 18, -12)), (1.0, (0, 22, -22)), (1.5, (-2, 18, -12)), (1.95, (-6, 20, -2)), (2.45, (-12, 34, 8)), (2.8, (-6, 26, 4)),
                 (3.3, (0, 24, 0)), (3.9, (0, 18, 0)), (4.35, (0, -5, 0)), (4.6, (0, -4, 0))],
        head_r=[(0.25, (14, 6, 94)), (0.7, (0, 14, 70)), (1.3, (-12, 18, 40)), (1.7, (22, 4, 22)), (2.1, (16, 16, 14)), (2.6, (-16, 40, 6)),
                (3.1, (0, 26, 0)), (3.8, (0, 22, 0)), (4.35, (0, 6, 0)), (4.7, (-10, -4, 0))],
        shrugL=[(0.8, (8, 14)), (1.8, (4, 8)), (4.2, (0, 0)), (4.5, (5, -8))],
        shrugR=[(0.9, (18, 8)), (1.8, (14, 0)), (2.9, (2, 0)), (4.5, (5, -8))],
        upL=[(1.2, 0)], upR=[(1.4, 0)], layL=[(0.7, ASLEEP["layL"]), (1.7, 48), (2.4, 0)], layR=[(0.9, ASLEEP["layR"]), (1.9, 70), (2.5, 0)],
        curlL=[(0.8, 0.12), (2.6, 0.15), (3.1, 0.25)], curlR=[(0.8, 0.2), (1.4, 0.1), (2.8, 0.15), (3.4, 0.35)])
    keyed(end, **{name: [(0, ASLEEP[name]), *keys, (5.0, stood(name))] for name, keys in up.items()})
    end.kneel("R", *KNEE_AT, (0, 0), (2.55, 0), (2.85, 1), (3.15, 1), (3.5, 0), (5.0, 0))
    lies(end, 0)
    end.foot("R", 0.7, **ASLEEP_FEET["R"]).foot("R", 1.7, -0.38, -0.08, yaw=50, lift=-0.045, arc=0.0)
    end.foot("R", 1.95, -0.36, -0.12, yaw=46, lift=-0.045, arc=0.0).foot("R", 2.35, -0.04, -0.5, yaw=16, heel=24, lift=-0.01, arc=0.02)
    end.foot("R", 2.7, **KNELT_FEET["R"], arc=0.0).foot("R", 3.45, **KNELT_FEET["R"])
    stand_feet(end, 4.05, "R", arc=0.05)
    end.foot("L", 0.5, **ASLEEP_FEET["L"]).foot("L", 1.5, -0.5, -0.24, yaw=44, lift=-0.045, arc=0.03)
    end.foot("L", 1.95, -0.5, -0.26, yaw=40, lift=-0.045, arc=0.0).foot("L", 2.4, -0.26, -0.5, yaw=12, heel=34, lift=-0.01, arc=0.02)
    stand_feet(end, 2.95, "L", arc=0.06)
    before_chest(end, 0.35)
    before_chest(end, 0.55, 0.29, 0.18, arc=(0, 0, 0.02))
    before_chest(end, 0.72, 0.29, 0.18)
    on_left_thigh(end, 1.65, arc=(-0.02, 0.04, 0.05))
    on_left_thigh(end, 2.1)
    end.hand("L", 2.45, "free", (0.0, 0.2, -0.4), (0.1, 0.6, -0.8), (0.8, -0.3, -0.4), (-0.7, -0.9, -0.2))
    end.hand("L", 2.95, *ON_KNEE, arc=(0, 0.02, 0.04), touch=True)
    end.hand("L", 3.45, *ON_KNEE, touch=True)
    under_head(end, 0.4)
    on_mat(end, "R", 1.0, 0.5, 0.2, (0.2, 1, 0), arc=(0, 0, 0.02))
    on_mat(end, "R", 1.55, 0.43, 0.17, (0.6, 0.9, 0), arc=(0, 0, 0.03))
    on_mat(end, "R", 2.3, 0.43, 0.17, (0.6, 0.9, 0))
    end.hand("R", 2.95, "free", (0.14, 0.16, -0.46), (0.1, 0.4, -1), (-0.9, -0.3, 0), (0.7, -1, 0))
    for s, t in (("L", 4.1), ("R", 3.7)):
        hang(end, s, t, forward=0.08)
        hang(end, s, 5.0)
    stand_feet(end, 5.0)
    end.sound(2.8, "knee")
    yield quiet(end, look=0.6)


# ---- a talk to the right ------------------------------------------------------------

def points_across(clip, t, near=0.0, **how):
    """The right index finger points ahead and to the left."""
    clip.hand("R", t, "chest", (0.1 - 0.02 * near, 0.37 + 0.06 * near, 0.03 + 0.01 * near), (-0.3, 1, 0.12), (-0.7, -0.15, -0.6),
              (0.75, -0.45, -0.8), **how)


def talk_right():
    loop = crate(Clip("sit_talk_r", 20, loop=True, seat=SEAT, seed=114))
    back = EASY["hips_r"]
    loop.key("hips", (0, HIPS), (10.4, HIPS), (11.1, (0.012, HIPS[1], HIPS[2] + 0.002)), (17.4, (0.012, HIPS[1], HIPS[2] + 0.002)), (18.6, HIPS))
    loop.key("hips_r", (0, back), (0.6, back), (1.8, (-8, -9, 2)), (6.6, (-8, -9, 2)), (7.8, (0, -8, 0)), (9.6, (-1, -8, 0)), (11.0, (-10, -5, 3)),
             (12.9, (-10, -5, 3)), (13.6, (-7, -11, 1)), (17.2, (-7, -10, 1)), (18.8, back))
    loop.key("chest_r", (0, EASY["chest_r"]), (0.4, EASY["chest_r"]), (1.5, (-14, 24, 9)), (2.15, (-16, 32, 10)), (2.7, (-14, 27, 10)),
             (3.7, (-14, 27, 11)),
             (4.1, (-16, 32, 10)), (4.7, (-13, 29, 11)), (5.6, (-9, 29, 11)), (7.2, (-6, 28, 10)), (8.0, (4, 22, 3)), (8.35, (6, 25, 2)),
             (9.0, (3, 21, 3)),
             (9.25, (6, 26, 2)), (10.0, (-6, 22, 4)), (11.0, (-19, 30, 13)), (12.8, (-18, 31, 14)), (13.5, (-13, 20, 8)), (14.6, (-12, 25, 8)),
             (15.4, (-12, 22, 5)), (16.8, (-13, 24, 7)), (18.0, (-4, 29, 10)), (19.2, EASY["chest_r"]))
    loop.key("head_r", (0, EASY["head_r"]), (0.15, EASY["head_r"]), (0.8, (-46, 5, 1)), (1.6, (-58, 3, 3)), (2.2, (-57, 8, 2)), (2.8, (-59, 2, 2)),
             (3.5, (-48, -5, 5)), (4.15, (-60, 9, 2)), (4.8, (-58, 4, 6)), (5.5, (-30, 14, 2)), (6.0, (-8, 27, 0)), (6.9, (-4, 26, 0)),
             (7.4, (10, 6, 0)),
             (8.2, (28, 1, 0)), (8.7, (24, 2, 0)), (9.0, (-44, 3, 1)), (9.25, (-47, 6, 1)), (9.6, (22, 1, 0)), (10.05, (20, 2, 0)),
             (10.6, (-54, 5, 4)),
             (11.2, (-60, 11, 9)), (12.2, (-57, 14, 10)), (12.8, (-60, 9, 8)), (13.4, (-48, -8, 2)), (14.2, (-44, 0, 3)), (14.9, (-57, 4, 2)),
             (16.6, (-55, 4, 4)), (17.3, (-50, 6, 3)), (18.2, (-14, 10, 1)), (19.3, EASY["head_r"]))
    nods(loop, (1.25, 7), (1.75, 5), (5.2, 6), (6.6, 5), (12.35, 5))
    turns_head(loop, (15.45, 7), (15.8, -8), (16.15, 5))
    shakes(loop, 13.4, 0.22, (0.8, 0.9, 0.6, 0.35))
    for s in rig.SIDES:
        loop.key("knee" + s, (0, EASY_KNEES[s]))
        easy_foot(loop, s, 0)
    easy_foot(loop, "R", 10.7)
    easy_foot(loop, "R", 11.1, heel=12)
    easy_foot(loop, "R", 12.9, heel=12)
    easy_foot(loop, "R", 13.4)
    # The left hand talks on two words, and later waves a thing away.
    hand_on_thigh(loop, "L", 0, down=-0.16, touch=True)
    hand_on_thigh(loop, "L", 1.55, down=-0.16, touch=True)
    for t, place, turn in ((2.0, (0.12, 0.3, -0.13), 0.0), (2.2, (0.13, 0.34, -0.19), 0.5), (2.75, (0.12, 0.31, -0.16), 0.35),
                           (3.5, (0.24, 0.27, -0.12), 0.8),
                           (3.9, (0.17, 0.3, -0.06), 0.2), (4.12, (0.2, 0.35, -0.18), 0.6), (4.55, (0.2, 0.33, -0.17), 0.55)):
        open_hand(loop, "L", t, place, turn, arc=(-0.03, 0.05, 0.02) if t == 2.0 else (0, 0, 0))
    hand_on_thigh(loop, "L", 5.3, down=-0.14, arc=(-0.02, 0.03, 0.03), touch=True)
    hand_on_thigh(loop, "L", 14.9, down=-0.14, touch=True)
    waved = ((15.4, (0.05, 0.27, 0.0), (0.75, 0.55, 0.3), (0.4, -0.85, -0.3)), (15.75, (0.27, 0.36, -0.04), (-0.35, 0.9, 0.1), (-0.3, -0.3, -0.9)),
             (16.1, (0.14, 0.3, -0.05), (0.45, 0.8, 0.2), (0.2, -0.75, -0.6)), (16.4, (0.29, 0.34, -0.1), (-0.4, 0.85, -0.1), (-0.3, -0.2, -0.95)))
    for t, (x, y, z), fingers, palm in waved:
        loop.hand("L", t, "chest", (-x, y, z), fingers, palm, (-0.8, -0.35, -0.85), arc=(-0.03, 0.05, 0.03) if t == 15.4 else (0, 0, 0))
    hand_on_thigh(loop, "L", 17.3, down=-0.16, arc=(-0.02, 0.03, 0.02), touch=True)
    # The right index finger points across the street.
    on_crate(loop, "R", 0, touch=True)
    on_crate(loop, "R", 0.6, touch=True)
    hand_on_thigh(loop, "R", 1.5, down=-0.13, arc=(0.03, 0.02, 0.05), touch=True)
    hand_on_thigh(loop, "R", 7.5, down=-0.13, touch=True)
    for t, near in ((8.1, 0.0), (8.35, 1.0), (8.95, 0.2), (9.25, 1.1), (9.9, 0.7)):
        points_across(loop, t, near, arc=(0.05, 0.05, 0.04) if t == 8.1 else (0, 0, 0))
    hand_on_thigh(loop, "R", 10.8, down=-0.15, arc=(0.02, 0.03, 0.02), touch=True)
    hand_on_thigh(loop, "R", 17.6, down=-0.15, touch=True)
    on_crate(loop, "R", 18.6, arc=(0.05, 0, 0.05), touch=True)
    loop.key("shrugR", (0, EASY["shrugR"]), (0.6, EASY["shrugR"]), (1.5, (0, 0)), (17.6, (0, 0)), (18.6, EASY["shrugR"]))
    loop.key("indexR", (0, 0), (7.7, 0), (8.1, 1), (10.0, 1), (10.5, 0))
    loop.key("curlR", (0, 0.45), (0.7, 0.4), (1.4, 0.3), (7.6, 0.3), (8.1, 0.8), (9.95, 0.8), (10.7, 0.3), (17.7, 0.3), (18.5, 0.45))
    loop.key("curlL", (0, 0.3), (1.6, 0.3), (2.1, 0.2), (2.8, 0.28), (3.5, 0.12), (4.1, 0.22), (5.2, 0.3), (15.0, 0.3), (15.35, 0.45),
             (15.75, 0.12), (16.1, 0.35), (16.4, 0.12), (17.2, 0.3))
    loop.talk((1.9, 3.1), (3.5, 4.8), (7.7, 8.7), (9.0, 10.3), (15.2, 16.8)).talk((11.0, 12.9), loud=0.6)
    yield quiet(loop, sway=0, look=1.0)


CLIPS = (cook, eat, browse, sleep, talk_right)
