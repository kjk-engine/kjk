"""Reactions: bumps, stumbles, fright, a fall and what follows it. Sheets:
sheets/reactions.md."""
import numpy as np

import motion
import rig
from motion import curve
from poses import ANKLE_Y, hang, stand_feet
from rig import SIDES, about, conj, mul, rot, sign

STAND = (0, 0, 0.925)
# The value of each track (by the first letters of its name) at ease.
REST = {"hips": STAND, "hips_r": (0, 0, 0), "chest_r": (0, 2, 0), "head_r": (0, 0, 0),
        "shrug": (0, 0), "curl": 0.35, "index": 0, "knee": 0, "jaw": 0}
# How long (s) a body takes to begin one: a push is felt at once.
BLEND = 0.12
# What one does of one's own accord begins more slowly.
BLENDS = dict.fromkeys(("back_off", "hands_up", "point_call", "glare", "square_up", "dust_off", "get_up"), 0.35)
# The run of every body of this size (`run` of s_male02 and s_female03).
RUN = 0.7333


# ---- helpers ---------------------------------------------------------------

class Clip(motion.Clip):
    """The shared clip, with two additions. The keys of a loop go on around
    it, so a loop's first key need not be at 0. The tracks `tipL` and `tipR`
    are the degrees by which a knee points up from ahead, as it does on
    someone who lies on the back."""

    def spans(self, keys):
        keys = sorted(keys, key=lambda k: k[0])
        if self.loop:
            first, last = keys[0], keys[-1]
            keys = [(last[0] - self.length, *last[1:]), *keys, (first[0] + self.length, *first[1:])]
        return super().spans(keys)

    def reach(self, body, side):
        # The hands are solved after the legs and may lean on them, so the
        # knees turn before the first hand.
        if "tipL" in self.tracks and not self.targets["hands"]:
            feet, knees, _ = self.targets["feet"]
            for s in SIDES:
                tip = np.radians(self.value("tip" + s))
                knees[s] = rig.unit(knees[s] * [1, 1, 0]) * np.cos(tip) + np.array([0, 0, 1.0]) * np.sin(tip + 0.05)
            rig.legs(body, feet, knees)
        super().reach(body, side)


def rest(track):
    return REST[track if track in REST else track[:-1]]


def tracks(clip, **keys):
    for track, values in keys.items():
        clip.key(track, *values)
    return clip


def once(name, length, seed, **keys):
    """A clip that begins and ends at ease, with `keys` in between. Its hands
    and feet still need their way back (`settled`)."""
    clip = Clip(name, length, seed=seed)
    tracks(clip, **{t: [(0, rest(t)), *k, (clip.length, rest(t))] for t, k in keys.items()})
    return at_ease(clip, 0)


def at_ease(clip, t, sides=SIDES):
    stand_feet(clip, t, sides)
    for s in sides:
        hang(clip, s, t)
    return clip


def settled(clip, look=0.7, breath=1.0, **hands):
    """The hands hang from the times `hands` gives for each side, the feet
    stand, and the small movements begin and end at nothing."""
    for s in SIDES:
        hang(clip, s, hands.get(s, clip.length - 0.25))
    at_ease(clip, clip.length)
    return alive(clip, look, breath)


def alive(clip, look=0.7, breath=1.0):
    """`Clip.alive` without sway, with all that it adds at zero in the first
    and the last frame, so that a clip meets the next one exactly."""
    before = {t: len(a) for t, a in clip.added.items()}
    clip.alive(sway=0, look=look, breath=breath)
    u = (clip.t / clip.length)[:, None]
    for track, added in clip.added.items():
        for n in range(before.get(track, 0), len(added)):
            more = added[n]
            added[n] = more - (more[0] + (more[-1] - more[0]) * u)
    return clip


def step(clip, side, leave, land, x, y, yaw=None, roll=16, **how):
    """The foot rolls off its ball, leaves its place at `leave` and stands at
    x, y at `land`."""
    _, x0, y0, yaw0 = clip.foot_keys[side][-1][:4]
    clip.foot(side, max(leave - 0.12, clip.foot_keys[side][-1][0]), x0, y0, yaw=yaw0)
    clip.foot(side, leave, x0, y0, yaw=yaw0, heel=roll)
    return clip.foot(side, land, x, y, yaw=-9 * sign(side) if yaw is None else yaw, **how)


def step_home(clip, side, leave, land, **how):
    return step(clip, side, leave, land, 0.1 * sign(side), ANKLE_Y - (0.02 if side == "R" else 0), **how)


def tremble(clip, track, amount, *strength, low=4.0, high=6.5):
    """A shiver of `amount` between two rates (hertz), as strong as the keys
    `strength` (time, 0 to 1) say."""
    amount = np.atleast_1d(np.asarray(amount, float))
    out = np.zeros((clip.frames, len(amount)))
    waves = np.arange(int(low * clip.length), int(high * clip.length) + 1)
    for k in waves:
        phase = clip.random.uniform(0, 2 * np.pi, len(amount))
        out += clip.random.normal(0, 1, len(amount)) * np.sin(2 * np.pi * k * clip.t[:, None] / clip.length + phase)
    out *= amount / np.maximum(out.std(0), 1e-6)
    clip.added.setdefault(track, []).append(out * curve(clip.t, list(strength), clip.length if clip.loop else None))
    return clip


def ypr(turn):
    """The yaw, pitch and roll of one turn."""
    ahead = rot(turn, (0.0, 1.0, 0.0))
    yaw, pitch = np.degrees(np.arctan2(-ahead[0], ahead[1])), -np.degrees(np.arcsin(np.clip(ahead[2], -1, 1)))
    left = mul(conj(mul(about((0, 0, 1), yaw), about((1, 0, 0), -pitch))), turn)
    return (yaw, pitch, np.degrees(2 * np.arctan2(left[1], left[3])))


def face(turn, nod, tilt=0):
    """The head of someone who lies on the back with the head toward -y:
    turned to the character's right, the chin `nod` degrees to the chest."""
    return ypr(mul(mul(about((0, 0, 1), tilt), about((0, 1, 0), turn)), about((1, 0, 0), 90 - nod)))


def toward(side):
    """Turns written for a movement to `side`: yaw to it, pitch, roll to it."""
    m = sign(side)
    return lambda yaw, pitch=0, roll=0: (-m * yaw, pitch, m * roll)


def across(side):
    """Places written with x toward `side`."""
    m = sign(side)
    return lambda x, y, z: (m * x, y, z)


def palm_out(clip, side, t, at, tilt=0.0, **how):
    """An open hand in front of the chest, its palm to what is ahead."""
    x = sign(side)
    clip.hand(side, t, "chest", (at[0] * x, at[1], at[2]), (0.12 * x, 0.15 - tilt, 1), (-0.1 * x, 1, 0.1 + tilt),
              (0.7 * x, -0.45, -0.9), **how)


def loose(clip, side, t, out, forward, down, fingers=(0.1, 0.35, -1), palm=(-1, -0.2, -0.2), **how):
    """An arm in the air, from its shoulder. x is out to its own side. The
    elbow of a raised arm points down, that of a hanging one back."""
    x = sign(side)
    pole = (0.7, -1, -0.1) if down > 0.4 or forward < 0 else (0.6, -0.5, -1)
    clip.hand(side, t, "free", (out * x, forward, -down), (fingers[0] * x, *fingers[1:]), (palm[0] * x, *palm[1:]),
              how.pop("elbow", (pole[0] * x, *pole[1:])), **how)


# ---- bumps -------------------------------------------------------------------

def brushed(side, seed, length, gaze, back):
    """Someone brushes past the shoulder of `side`. `gaze` is how far the
    head looks after them, `back` how far the foot gives way."""
    far, turn, at = ("R" if side == "L" else "L"), toward(side), across(side)
    k = length / 1.5
    clip = once(
        f"brushed_{side.lower()}", length, seed,
        hips=[(0.11, at(-0.028, -0.035, 0.917)), (0.3 * k, at(-0.045, -0.055, 0.906)), (0.65 * k, at(-0.03, -0.045, 0.914)),
              (1.15 * k, at(-0.004, -0.006, 0.922))],
        hips_r=[(0.13, turn(12, -2, -3)), (0.34 * k, turn(20, -2, -2)), (0.8 * k, turn(17, 0, 0)), (1.2 * k, turn(3))],
        chest_r=[(0.085, turn(34, -7, -7)), (0.26 * k, turn(15, 1, -1)), (0.5 * k, turn(20, 3, 3)), (0.88 * k, turn(17, 3, 2)),
                 (1.2 * k, turn(2, 2))],
        head_r=[(0.09, turn(-10, 9, 12)), (0.25 * k, turn(26, 10, 4)), (0.46 * k, turn(gaze, 6, 4)), (0.9 * k, turn(gaze + 6, 4, 6)),
                (1.2 * k, turn(16, 5, 1))],
        **{"shrug" + side: [(0.07, (10, -32)), (0.28 * k, (3, -14)), (0.55 * k, (10, -6)), (0.85 * k, (2, -3))],
           "shrug" + far: [(0.12, (3, 14)), (0.5 * k, (1, 4))],
           "curl" + side: [(0.12, 0.15), (0.45 * k, 0.5), (0.9 * k, 0.45)],
           "curl" + far: [(0.2, 0.45), (0.7 * k, 0.3)]})
    loose(clip, side, 0.15, 0.17, -0.24, 0.45)
    loose(clip, side, 0.42 * k, 0.13, 0.15, 0.47, fingers=(-0.05, 0.6, -1))
    loose(clip, side, 0.75 * k, 0.09, -0.02, 0.52)
    loose(clip, far, 0.2, 0.1, 0.24, 0.42, fingers=(0, 0.8, -1))
    loose(clip, far, 0.55 * k, 0.07, 0.1, 0.5)
    m = sign(side)
    step(clip, side, 0.13, 0.37 * k, 0.125 * m, ANKLE_Y - back, yaw=-22 * m, arc=0.04)
    step_home(clip, side, 0.93 * k, 1.22 * k, arc=0.04)
    return settled(clip, **{side: 1.2 * k, far: 1.05 * k})


def brushed_both():
    yield brushed("L", 41, 1.5, 70, 0.15)
    yield brushed("R", 42, 1.4, 58, 0.09)


def stumble_fwd():
    clip = once(
        "stumble_fwd", 2.3, 43,
        hips=[(0.1, (0, 0.05, 0.918)), (0.24, (0.01, 0.13, 0.9)), (0.42, (0.02, 0.225, 0.858)), (0.62, (0.005, 0.265, 0.866)),
              (0.9, (-0.01, 0.245, 0.9)), (1.2, (-0.005, 0.21, 0.914)), (1.5, (0.015, 0.15, 0.916)), (1.85, (0, 0.03, 0.92))],
        hips_r=[(0.1, (0, 7, 0)), (0.3, (3, 15, 0)), (0.55, (0, 11, 0)), (0.9, (13, 3, 0)), (1.4, (17, 0, 0)), (1.85, (4, 0, 0))],
        chest_r=[(0.07, (0, -20, 0)), (0.25, (-4, 16, 0)), (0.45, (5, 28, 0)), (0.68, (0, 15, -2)), (0.98, (16, 1, 0)),
                 (1.45, (20, -1, 0)), (1.9, (3, 2, 0))],
        head_r=[(0.1, (0, -30, 0)), (0.3, (0, 14, 0)), (0.48, (0, 34, 0)), (0.7, (8, 12, 0)), (1.0, (60, 3, 3)), (1.2, (68, 6, 4)),
                (1.36, (70, -2, 6)), (1.6, (62, 4, 4)), (1.95, (10, 5, 0))],
        shrugL=[(0.09, (8, -26)), (0.32, (10, 8)), (0.7, (4, 2)), (1.2, (10, 0)), (1.6, (3, 0))],
        shrugR=[(0.09, (8, -26)), (0.34, (12, 10)), (0.75, (3, 2)), (1.6, (1, 0))],
        curlL=[(0.25, 0.1), (0.6, 0.15), (1.1, 0.2), (1.6, 0.35)], curlR=[(0.25, 0.1), (0.65, 0.2), (1.1, 0.4)])
    for s, late in (("L", 0.0), ("R", 0.04)):
        loose(clip, s, 0.13, 0.15, -0.2, 0.46)
        loose(clip, s, 0.37 + late, 0.3, 0.33 - late, 0.16 + late * 2, fingers=(0.5, 1, 0.1), palm=(0, -0.1, -1))
    loose(clip, "L", 0.62, 0.38, 0.1, 0.24, fingers=(1, 0.4, -0.2), palm=(0, 0, -1))
    loose(clip, "R", 0.68, 0.33, 0.14, 0.32, fingers=(1, 0.5, -0.5), palm=(0, 0, -1))
    # The left hand asks what that was, toward the one behind.
    asks = {"palm": (0.1, 0.3, 1), "elbow": (-0.5, 0.2, -1)}
    loose(clip, "L", 1.02, 0.38, -0.07, 0.27, fingers=(1, -0.2, 0.05), **asks)
    loose(clip, "L", 1.2, 0.42, -0.1, 0.17, fingers=(1, -0.3, 0.2), **asks)
    loose(clip, "L", 1.45, 0.37, -0.08, 0.29, fingers=(1, -0.2, -0.1), **asks)
    loose(clip, "R", 1.05, 0.1, 0.1, 0.5)
    step(clip, "R", 0.1, 0.34, 0.12, 0.31, roll=10, arc=0.05)
    step(clip, "L", 0.37, 0.63, -0.12, 0.17, roll=28, arc=0.04)
    step_home(clip, "L", 1.24, 1.54, arc=0.05)
    step_home(clip, "R", 1.56, 1.92, arc=0.05)
    clip.sound(0.34, "step").sound(0.63, "step")
    clip.talk((0.98, 1.62))
    yield settled(clip, L=1.95, R=1.6)


def stumble_back():
    clip = once(
        "stumble_back", 2.3, 44,
        hips=[(0.1, (0, -0.055, 0.918)), (0.26, (0, -0.16, 0.893)), (0.44, (-0.015, -0.255, 0.852)), (0.64, (0, -0.285, 0.86)),
              (0.92, (0.01, -0.25, 0.896)), (1.25, (0.01, -0.215, 0.912)), (1.55, (0.015, -0.15, 0.916)), (1.9, (0, -0.025, 0.92))],
        hips_r=[(0.12, (0, -9, 0)), (0.34, (-4, -3, 0)), (0.56, (0, 15, 0)), (0.85, (0, 10, 0)), (1.3, (-6, 2, 0)), (1.9, (0, 0, 0))],
        chest_r=[(0.08, (8, 18, 0)), (0.27, (-6, 0, 0)), (0.46, (4, 22, 0)), (0.7, (0, 22, 0)), (1.0, (-5, 5, 0)), (1.18, (-8, 9, 0)),
                 (1.45, (-6, 1, 0)), (1.9, (0, 2, 0))],
        head_r=[(0.09, (0, 28, 0)), (0.3, (0, -8, 0)), (0.5, (0, 16, 0)), (0.74, (0, 18, 0)), (1.0, (4, -4, 0)), (1.16, (-4, 5, 5)),
                (1.36, (7, -5, 6)), (1.6, (-3, 0, 4)), (1.95, (0, 3, 0))],
        shrugL=[(0.1, (4, 20)), (0.34, (14, -4)), (0.7, (6, 2)), (1.2, (9, 2)), (1.6, (2, 0))],
        shrugR=[(0.1, (4, 20)), (0.36, (12, -4)), (0.72, (6, 2)), (1.18, (12, 2)), (1.6, (2, 0))],
        curlL=[(0.2, 0.1), (0.65, 0.15), (1.1, 0.3)], curlR=[(0.2, 0.1), (0.7, 0.15), (1.5, 0.15)])
    for s, late in (("L", 0.0), ("R", 0.04)):
        loose(clip, s, 0.14, 0.02, 0.43, 0.22 + late, fingers=(0, 1, -0.2), palm=(-0.3, 0, -1))
        loose(clip, s, 0.36 + late, 0.4, 0.14, 0.05 + 2 * late, fingers=(1, 0.5, 0.4), palm=(0, 0.4, -1))
        loose(clip, s, 0.64 + late, 0.37, 0.16, 0.24, fingers=(1, 0.7, -0.1), palm=(0, 0, -1))
    # Both hands ask the one ahead what that was, the right one higher.
    loose(clip, "R", 1.0, 0.24, 0.32, 0.17, fingers=(0.6, 1, 0.1), palm=(-0.2, 0.1, 1))
    loose(clip, "R", 1.17, 0.25, 0.36, 0.2, fingers=(0.6, 1, -0.05), palm=(-0.2, 0.1, 1))
    loose(clip, "R", 1.45, 0.25, 0.29, 0.21, fingers=(0.6, 1, 0.05), palm=(-0.2, 0.1, 1))
    loose(clip, "L", 1.06, 0.2, 0.24, 0.33, fingers=(0.6, 1, -0.2), palm=(-0.3, 0.1, 1))
    loose(clip, "L", 1.3, 0.19, 0.2, 0.36, fingers=(0.5, 1, -0.4), palm=(-0.4, 0.1, 1))
    step(clip, "L", 0.09, 0.33, -0.12, -0.33, roll=4, arc=0.05)
    step(clip, "R", 0.36, 0.62, 0.13, -0.24, roll=4, arc=0.05)
    step_home(clip, "R", 1.36, 1.66, arc=0.05)
    step_home(clip, "L", 1.64, 1.98, arc=0.05)
    clip.sound(0.33, "step").sound(0.62, "step")
    clip.talk((0.95, 1.55))
    yield settled(clip, L=1.75, R=1.92)


def stumble_side(side, seed, length, wide, hand):
    """Thrown toward `side` by someone who ran into the other side. `wide` is
    how far the first step goes, `hand` whether a hand joins in the
    complaint."""
    far, turn, at = ("R" if side == "L" else "L"), toward(side), across(side)
    k, m = length / 1.8, sign(side)
    clip = once(
        f"stumble_{side.lower()}", length, seed,
        hips=[(0.1, at(0.05, 0, 0.918)), (0.26, at(0.14, -0.01, 0.89)), (0.45 * k, at(wide * 0.63, -0.015, 0.862)),
              (0.66 * k, at(wide * 0.6, -0.005, 0.882)), (0.95 * k, at(wide * 0.42, 0, 0.91)), (1.32 * k, at(0.05, 0, 0.918))],
        hips_r=[(0.12, turn(3, 0, 5)), (0.34 * k, turn(0, 5, -5)), (0.6 * k, turn(-6, 5, -4)), (1.0 * k, turn(-15, 1, 0)), (1.4 * k, turn(-5))],
        chest_r=[(0.075, turn(12, 3, 22)), (0.25, turn(4, 10, -4)), (0.45 * k, turn(-6, 15, -16)), (0.7 * k, turn(-14, 7, -7)),
                 (1.0 * k, turn(-22, 2, 0)), (1.35 * k, turn(-10, 2, 0))],
        head_r=[(0.09, turn(-4, 3, -24)), (0.28, turn(2, 16, 8)), (0.48 * k, turn(-12, 18, 0)), (0.76 * k, turn(-58, 5, 0)),
                (0.95 * k, turn(-66, 7, -5)), (1.12 * k, turn(-68, -1, -6)), (1.4 * k, turn(-26, 4, -2))],
        **{"shrug" + side: [(0.1, (12, 4)), (0.3, (10, -4)), (0.7 * k, (3, 0))],
           "shrug" + far: [(0.08, (16, 12)), (0.35 * k, (8, 2)), (0.8 * k, (3, 0)), (1.0 * k, (8, 0))],
           "curl" + side: [(0.25, 0.1), (0.7 * k, 0.25)], "curl" + far: [(0.3, 0.12), (0.8 * k, 0.25)]})
    loose(clip, side, 0.2, 0.36, 0.02, 0.3, fingers=(1, 0.3, -0.3), palm=(0, 0, -1))
    loose(clip, side, 0.44 * k, 0.42, 0.13, 0.12, fingers=(1, 0.5, 0.2), palm=(0, 0.2, -1))
    loose(clip, side, 0.78 * k, 0.22, 0.12, 0.42, fingers=(0.4, 0.5, -1))
    loose(clip, far, 0.13, 0.0, 0.2, 0.44, fingers=(-0.4, 0.8, -0.6), palm=(-0.4, -1, 0))
    loose(clip, far, 0.4 * k, 0.33, 0.16, 0.26, fingers=(1, 0.6, -0.1), palm=(0, 0, -1))
    if hand:
        loose(clip, far, 0.84 * k, 0.26, 0.15, 0.3, fingers=(1, 0.5, 0), palm=(0, 0.2, 1))
        loose(clip, far, 1.0 * k, 0.29, 0.17, 0.24, fingers=(1, 0.5, 0.15), palm=(0, 0.2, 1))
        loose(clip, far, 1.2 * k, 0.24, 0.12, 0.33, fingers=(1, 0.5, -0.2), palm=(0, 0.2, 1))
    else:
        loose(clip, far, 0.85 * k, 0.12, 0.05, 0.5)
    step(clip, side, 0.08, 0.3, wide * m, ANKLE_Y + 0.01, yaw=-14 * m, roll=0, arc=0.05)
    step(clip, far, 0.36 * k, 0.6 * k, (wide - 0.24) * m, ANKLE_Y - 0.03, yaw=6 * m, roll=20, arc=0.04)
    step_home(clip, far, 0.98 * k, 1.24 * k, arc=0.04)
    step_home(clip, side, 1.24 * k, 1.55 * k, arc=0.05)
    clip.sound(0.3, "step").sound(0.6 * k, "step")
    clip.talk((0.78 * k, 1.28 * k))
    return settled(clip, **{side: 1.2 * k, far: 1.55 * k})


def stumble_sides():
    yield stumble_side("L", 45, 1.8, 0.34, True)
    yield stumble_side("R", 46, 1.7, 0.31, False)


def square_up():
    """That was once too often: one step up to them with the chest out, a
    finger at their face, a long stare, and a wave of the hand that sends them
    off."""
    clip = once(
        "square_up", 5.4, 61,
        hips=[(0.2, (-0.02, 0.0, 0.92)), (0.5, (0.01, 0.13, 0.918)), (0.85, (0, 0.17, 0.926)), (2.0, (0.012, 0.19, 0.922)), (2.6, (-0.02, 0.165, 0.926)),
              (3.3, (-0.024, 0.16, 0.925)), (3.9, (0.02, 0.13, 0.92)), (4.4, (-0.01, 0.05, 0.918)), (4.9, (0, 0.0, 0.924))],
        hips_r=[(0.5, (-6, 2, 0)), (0.95, (6, -4, 0)), (1.5, (12, 0, 0)), (2.3, (2, -4, 0)), (3.3, (-3, -3, 0)), (3.7, (-8, 0, 0)), (4.5, (-3, 0, 0))],
        chest_r=[(0.35, (-3, 6, 0)), (0.85, (4, -7, 0)), (1.12, (10, 2, 0)), (1.32, (8, -3, 0)), (1.55, (12, 5, 0)), (1.75, (9, 0, 0)), (1.98, (13, 7, 0)), (2.45, (0, -8, 0)),
                 (3.2, (-4, -9, 1)), (3.6, (-12, 2, -2)), (3.95, (-16, 1, -2)), (4.6, (-4, 2, 0))],
        head_r=[(0.2, (0, -4, 0)), (0.8, (0, -7, 0)), (1.15, (0, 3, 3)), (1.6, (0, 5, 4)), (2.0, (0, 6, 4)), (2.5, (0, -9, 0)), (3.05, (0, -8, 7)),
                (3.35, (0, -11, 6)), (3.7, (14, 2, -4)), (4.1, (30, 4, -3)), (4.6, (22, 3, 0)), (5.0, (4, 1, 0))],
        shrugL=[(0.8, (3, -5)), (2.4, (4, -8)), (3.2, (4, -7)), (3.8, (1, 0))],
        shrugR=[(0.8, (3, -4)), (1.12, (8, 8)), (2.0, (8, 9)), (2.5, (4, -8)), (3.2, (4, -7)), (3.7, (7, 4)), (4.3, (1, 0))],
        curlL=[(0.5, 0.75), (2.0, 0.8), (3.2, 0.85), (4.2, 0.4)], curlR=[(0.5, 0.7), (0.95, 0.85), (2.1, 0.85), (2.7, 0.8), (3.3, 0.6), (3.62, 0.15), (4.1, 0.2)],
        indexR=[(0.7, 0.0), (0.95, 1.0), (2.1, 1.0), (2.45, 0.0)])
    for t in (0.75, 2.2, 3.3):
        loose(clip, "L", t, 0.19, -0.03, 0.47, fingers=(0, 0.35, -1), palm=(-1, 0.3, 0))
    loose(clip, "R", 0.55, 0.17, 0.05, 0.47)
    # The finger comes down three times, once with each word.
    for t, ahead, up in ((1.02, 0.26, 0.15), (1.18, 0.33, 0.08), (1.4, 0.27, 0.14), (1.58, 0.34, 0.07), (1.8, 0.28, 0.14), (2.0, 0.35, 0.06)):
        clip.hand("R", t, "chest", (0.17, ahead, up), (-0.05, 1, 0.18 + up), (-0.9, 0.05, -0.45), (0.8, -0.3, -0.9))
    for t in (2.55, 3.2):
        loose(clip, "R", t, 0.19, -0.04, 0.47, fingers=(0, 0.35, -1), palm=(-1, 0.3, 0))
    # Off with you.
    loose(clip, "R", 3.48, 0.08, 0.3, 0.2, fingers=(-0.5, 0.8, 0.2), palm=(0.2, -0.8, -0.5))
    loose(clip, "R", 3.74, 0.38, 0.27, 0.16, fingers=(0.9, 0.7, 0.2), palm=(0.4, 0.3, -1))
    loose(clip, "R", 3.98, 0.36, 0.2, 0.27, fingers=(0.8, 0.7, -0.4), palm=(0.2, 0.2, -1))
    step(clip, "L", 0.14, 0.42, -0.12, 0.17, yaw=6, roll=12, arc=0.05).sound(0.42, "step")
    step(clip, "R", 0.5, 0.8, 0.15, 0.1, yaw=-16, roll=20, arc=0.05).sound(0.8, "step")
    step_home(clip, "R", 3.95, 4.27, arc=0.05)
    step_home(clip, "L", 4.35, 4.68, arc=0.05)
    clip.talk((1.0, 1.28), (1.42, 1.66), (1.82, 2.2), (3.4, 4.0))
    yield settled(clip, L=4.4, R=4.75)


# ---- fright ------------------------------------------------------------------

def back_off():
    clip = once(
        "back_off", 2.0, 47,
        hips=[(0.14, (0, -0.03, 0.922)), (0.4, (0.02, -0.12, 0.903)), (0.75, (0.035, -0.165, 0.895)), (1.15, (0.03, -0.155, 0.896)),
              (1.5, (0, -0.07, 0.912)), (1.8, (0, -0.01, 0.922))],
        hips_r=[(0.3, (-4, -4, 0)), (0.8, (-9, 2, 0)), (1.25, (-9, 3, 0)), (1.75, (-1, 0, 0))],
        chest_r=[(0.12, (0, -9, 0)), (0.42, (-4, -6, 0)), (0.85, (-3, 6, 0)), (1.2, (-3, 7, 0)), (1.7, (0, 2, 0))],
        head_r=[(0.1, (0, -10, 0)), (0.42, (3, 3, 0)), (0.8, (4, 9, -2)), (1.25, (3, 8, -3)), (1.7, (1, 2, 0))],
        shrugL=[(0.12, (16, 2)), (0.5, (9, 6)), (1.2, (8, 6)), (1.6, (1, 0))],
        shrugR=[(0.12, (16, 2)), (0.5, (10, 6)), (1.2, (8, 7)), (1.65, (1, 0))],
        curlL=[(0.3, 0.12), (1.2, 0.18)], curlR=[(0.3, 0.1), (1.2, 0.15)])
    palm_out(clip, "R", 0.36, (0.2, 0.33, -0.1), arc=(0.02, 0.05, 0))
    palm_out(clip, "R", 0.72, (0.21, 0.31, -0.05))
    palm_out(clip, "R", 0.98, (0.2, 0.37, -0.12), tilt=0.25)
    palm_out(clip, "R", 1.28, (0.2, 0.32, -0.1), tilt=0.1)
    palm_out(clip, "L", 0.43, (0.23, 0.29, -0.17), arc=(-0.02, 0.05, 0))
    palm_out(clip, "L", 0.8, (0.24, 0.28, -0.12))
    palm_out(clip, "L", 1.18, (0.22, 0.31, -0.17), tilt=0.2)
    step(clip, "R", 0.2, 0.5, 0.14, -0.31, yaw=-20, roll=6, arc=0.04)
    step_home(clip, "R", 1.38, 1.74, arc=0.04)
    yield settled(clip, look=0.4, L=1.66, R=1.74)


def startled():
    clip = once(
        "startled", 1.4, 48,
        hips=[(0.07, (0, -0.012, 0.9)), (0.19, (0.01, -0.055, 0.838)), (0.45, (0.015, -0.065, 0.842)), (0.72, (0.01, -0.05, 0.872)),
              (1.12, (0, -0.01, 0.916))],
        hips_r=[(0.18, (-7, 7, 0)), (0.45, (-10, 8, 0)), (0.8, (-7, 5, 0)), (1.15, (-1, 0, 0))],
        chest_r=[(0.09, (-10, 20, -2)), (0.22, (-14, 26, -5)), (0.5, (-12, 22, -5)), (0.8, (-6, 13, -2)), (1.15, (0, 3, 0))],
        head_r=[(0.07, (-12, 22, 4)), (0.19, (-44, 38, 12)), (0.44, (-40, 32, 12)), (0.64, (-14, 18, 5)), (0.86, (5, 5, 0)),
                (1.12, (7, 2, 0))],
        shrugL=[(0.07, (24, 10)), (0.24, (27, 14)), (0.5, (23, 12)), (0.85, (13, 6)), (1.15, (2, 0))],
        shrugR=[(0.07, (24, 10)), (0.24, (29, 14)), (0.5, (25, 12)), (0.85, (13, 6)), (1.15, (2, 0))],
        curlL=[(0.12, 0.05), (0.45, 0.35), (0.85, 0.4)], curlR=[(0.12, 0.05), (0.45, 0.3), (0.85, 0.45)])
    palm_out(clip, "R", 0.16, (0.13, 0.27, 0.21), arc=(0.03, 0.08, 0))
    palm_out(clip, "R", 0.48, (0.12, 0.24, 0.18))
    palm_out(clip, "R", 0.84, (0.12, 0.24, -0.04))
    palm_out(clip, "L", 0.19, (0.17, 0.25, 0.14), arc=(-0.03, 0.08, 0))
    palm_out(clip, "L", 0.5, (0.15, 0.22, 0.11))
    palm_out(clip, "L", 0.8, (0.15, 0.22, -0.08))
    step(clip, "R", 0.08, 0.24, 0.13, -0.15, yaw=-16, roll=0, arc=0.025)
    step_home(clip, "R", 0.95, 1.22, arc=0.03)
    tremble(clip, "chest_r", (0.5, 0.6, 0.4), (0, 0), (0.25, 0), (0.4, 1), (0.8, 0.5), (1.1, 0), (1.4, 0))
    yield settled(clip, look=0.4, L=1.14, R=1.2)


COWER = {"hips": (0.0, -0.13, 0.4), "hips_r": (4, 28, 0), "chest_r": (2, 52, 0), "head_r": (-6, 80, 4),
         "shrugL": (16, 16), "shrugR": (18, 16), "curlL": 0.4, "curlR": 0.4, "kneeL": 18, "kneeR": 16}
COWER_FEET = {"L": (-0.13, 0.07, 12, 0), "R": (0.13, -0.09, -10, 25)}


def cower_feet(clip, t):
    for s, (x, y, yaw, heel) in COWER_FEET.items():
        clip.foot(s, t, x, y, yaw=yaw, heel=heel)


def over_head(clip, side, t, up=0.0, elbow=(0.35, 0.6, 0.35), **how):
    """A hand over the back of the head, the forearm beside the face."""
    x = sign(side)
    clip.hand(side, t, "head", (0.075 * x, -0.055, (0.17 if side == "R" else 0.12) + up), (-0.75 * x, -0.65, 0.1),
              (-0.35 * x, 0.6, -0.8), (elbow[0] * x, *elbow[1:]), **how)


def beside_face(clip, side, t, out=0.16, ahead=0.06, height=0.1, **how):
    """A hand held off beside the head, its palm to what frightens."""
    x = sign(side)
    clip.hand(side, t, "head", (out * x, ahead, height), (-0.15 * x, 0.1, 1), (-0.3 * x, 1, 0), (0.35 * x, 0.6, -1), **how)


def cower():
    def middle(clip):
        clip.middle = (0, 0, 0.6)
        return clip

    start = middle(Clip("cower_start", 1.2, seed=51))
    tracks(start,
           hips=[(0, STAND), (0.09, (0, -0.01, 0.9)), (0.3, (0, -0.06, 0.72)), (0.55, (0, -0.12, 0.46)), (0.68, (0, -0.13, 0.385)),
                 (0.9, COWER["hips"])],
           hips_r=[(0, (0, 0, 0)), (0.2, (-4, 14, 0)), (0.5, (2, 32, 0)), (0.8, COWER["hips_r"])],
           chest_r=[(0, (0, 2, 0)), (0.12, (-6, 18, 0)), (0.45, (0, 38, 0)), (0.75, (2, 56, 0)), (1.0, COWER["chest_r"])],
           head_r=[(0, (0, 0, 0)), (0.09, (-8, 16, 0)), (0.35, (-14, 54, 6)), (0.7, (-8, 86, 4)), (0.95, COWER["head_r"])])
    for s in SIDES:
        tracks(start, **{"shrug" + s: [(0, (0, 0)), (0.08, (24, 8)), (0.6, (22, 16)), (1.0, COWER["shrug" + s])],
                         "curl" + s: [(0, 0.35), (0.2, 0.05), (0.7, COWER["curl" + s])],
                         "knee" + s: [(0, 0), (0.6, COWER["knee" + s])]})
        hang(start, s, 0)
    at_ease(start, 0)
    palm_out(start, "R", 0.2, (0.14, 0.24, 0.14), arc=(0, 0.06, 0))
    palm_out(start, "L", 0.24, (0.17, 0.24, 0.08), arc=(0, 0.06, 0))
    for s, late in (("R", 0.0), ("L", 0.08)):
        beside_face(start, s, 0.38 + late, out=0.18, ahead=0.14, height=0.1)
        over_head(start, s, 0.58 + late, arc=(0.05 * sign(s), 0.03, 0.04), touch=True)
        over_head(start, s, 1.2, touch=True)
    for s, leave, land in (("R", 0.16, 0.38), ("L", 0.36, 0.56)):
        x, y, yaw, heel = COWER_FEET[s]
        step(start, s, leave, land, x, y, yaw, roll=5, heel=heel, arc=0.03)
    cower_feet(start, 1.2)
    tremble(start, "chest_r", (0.5, 0.5, 0.4), (0, 0), (0.6, 0), (0.9, 1), (1.2, 0))
    yield alive(start, 0.4)

    loop = middle(Clip("cower_loop", 11, loop=True, seed=52, rate=30))
    tracks(loop,
           hips=[(0, COWER["hips"]), (2.4, (0.015, -0.13, 0.395)), (4.6, (0.01, -0.13, 0.4)), (5.5, (0.0, -0.11, 0.435)), (7.0, (0, -0.11, 0.435)),
                 (7.25, (0, -0.135, 0.382)), (8.0, (-0.01, -0.13, 0.39)), (10.2, COWER["hips"])],
           hips_r=[(0, COWER["hips_r"]), (4.6, (4, 28, 0)), (5.5, (2, 21, 0)), (7.0, (2, 21, 0)), (7.25, (3, 32, 0)), (8.2, (4, 28, 0))],
           chest_r=[(0, COWER["chest_r"]), (2.0, (4, 54, 1)), (4.5, (0, 53, 0)), (5.4, (-3, 30, 0)), (6.0, (6, 27, 0)), (6.9, (-9, 29, 0)),
                    (7.2, (0, 59, 0)), (8.0, (2, 54, 0)), (10.0, (2, 52, 0))],
           head_r=[(0, COWER["head_r"]), (1.9, (-2, 82, 6)), (3.4, (-9, 78, 2)), (4.5, (-6, 80, 4)), (5.35, (-3, 26, 0)), (5.7, (10, 18, 2)),
                   (6.15, (30, 17, 4)), (6.45, (24, 20, 2)), (6.85, (-26, 16, -3)), (7.05, (-28, 20, -3)), (7.22, (-8, 84, 4)),
                   (8.2, (-6, 84, 5)), (10.2, COWER["head_r"])])
    for s in SIDES:
        squeeze = COWER["shrug" + s]
        tracks(loop, **{"shrug" + s: [(0, squeeze), (4.5, squeeze), (5.5, (19, 10)), (7.0, (19, 10)), (7.2, (26, 18)), (8.4, squeeze)],
                        "curl" + s: [(0, 0.4), (2.2, 0.55), (3.6, 0.4), (4.8, 0.4), (5.5, 0.2), (7.0, 0.2), (7.3, 0.5), (8.6, 0.4)],
                        "knee" + s: [(0, COWER["knee" + s])]})
        over_head(loop, s, 0, touch=True)
        over_head(loop, s, 4.7 if s == "R" else 4.8, touch=True)
        over_head(loop, s, 7.28 if s == "R" else 7.33, arc=(0.05 * sign(s), 0.08, 0.04), touch=True)
    beside_face(loop, "R", 5.45, arc=(0.04, 0.05, 0))
    beside_face(loop, "R", 7.0, out=0.17, ahead=0.15, height=0.06)
    beside_face(loop, "L", 5.6, out=0.18, height=0.03, arc=(-0.04, 0.05, 0))
    beside_face(loop, "L", 7.03, out=0.18, height=0.05)
    cower_feet(loop, 0)
    shiver = [(0, 0.25), (0.8, 0.9), (1.7, 0.5), (2.6, 0.15), (3.5, 0.8), (4.6, 0.4), (5.5, 0.2), (6.4, 0.35), (7.4, 0.2), (7.7, 1.3),
              (8.9, 0.9), (9.8, 0.3)]
    tremble(loop, "chest_r", (0.8, 0.7, 0.7), *shiver)
    tremble(loop, "head_r", (0.9, 0.8, 0.8), *shiver)
    tremble(loop, "hips", (0.0016, 0.0016, 0.0012), *shiver)
    yield alive(loop, 0.8, breath=1.6)

    end = middle(Clip("cower_end", 2.4, seed=53))
    tracks(end,
           hips=[(0, COWER["hips"]), (0.5, (0, -0.11, 0.435)), (1.0, (0, -0.09, 0.47)), (1.35, (0, -0.06, 0.67)), (1.7, (0, -0.02, 0.86)),
                 (2.0, (0, 0, 0.918)), (2.4, STAND)],
           hips_r=[(0, COWER["hips_r"]), (0.6, (2, 25, 0)), (1.0, (0, 30, 0)), (1.35, (0, 34, 0)), (1.75, (0, 8, 0)), (2.05, (0, 0, 0)),
                   (2.4, (0, 0, 0))],
           chest_r=[(0, COWER["chest_r"]), (0.55, (-2, 30, 0)), (0.95, (6, 28, 0)), (1.25, (0, 42, 0)), (1.8, (0, 12, 0)), (2.1, (0, 4, 0)),
                    (2.4, (0, 2, 0))],
           head_r=[(0, COWER["head_r"]), (0.45, (-4, 26, 0)), (0.68, (-30, 14, -2)), (0.95, (34, 12, 2)), (1.25, (26, 16, 0)), (1.6, (-4, 8, 0)),
                   (1.95, (-10, 3, 0)), (2.4, (0, 0, 0))])
    for s in SIDES:
        tracks(end, **{"shrug" + s: [(0, COWER["shrug" + s]), (0.6, (18, 10)), (1.3, (12, 6)), (1.9, (6, 2)), (2.2, (0, 0)), (2.4, (0, 0))],
                       "curl" + s: [(0, 0.4), (0.6, 0.2), (1.2, 0.35), (2.4, 0.35)],
                       "knee" + s: [(0, COWER["knee" + s]), (1.6, 0)]})
        over_head(end, s, 0, touch=True)
        over_head(end, s, 0.15 if s == "R" else 0.24)
        hang(end, s, 2.4)
    beside_face(end, "R", 0.55, height=0.06, arc=(0.03, 0.04, 0))
    beside_face(end, "L", 0.7, out=0.18, height=0.0, arc=(-0.03, 0.04, 0))
    palm_out(end, "R", 1.05, (0.2, 0.32, 0.0), arc=(0.06, 0.1, 0))
    on_left_knee(end, 1.02, 1.26)
    loose(end, "L", 1.5, 0.1, 0.16, 0.46, fingers=(0, 0.6, -1))
    loose(end, "R", 1.5, 0.12, 0.2, 0.42, fingers=(0, 0.7, -1))
    hang(end, "L", 1.95)
    hang(end, "R", 2.1)
    cower_feet(end, 0)
    cower_feet(end, 1.2)
    end.foot("R", 1.62, 0.1, -0.056, yaw=-9, arc=0.03).foot("R", 2.4, 0.1, -0.056, yaw=-9)
    step_home(end, "L", 1.72, 2.02, arc=0.03, roll=8)
    stand_feet(end, 2.4)
    tremble(end, "chest_r", (0.6, 0.6, 0.5), (0, 0.2), (0.4, 1), (1.2, 0.6), (1.8, 0), (2.4, 0))
    yield alive(end, 0.5)


def flee():
    """Over the game's run. Seven of its cycles, so that the arms keep to its
    steps."""
    count = 7
    loop = Clip("flee", RUN * count, loop=True, upper=True, seed=54)
    n = loop.length
    lean = [(0, (0, 35, 0)), (1.6, (2, 38, 0)), (2.15, (-16, 32, -3)), (2.95, (-20, 30, -4)), (3.4, (2, 40, 0)), (4.4, (3, 36, 1))]
    tracks(loop, chest_r=lean,
           head_r=[(0, (0, 8, 0)), (0.9, (6, 13, 2)), (1.6, (2, 10, 0)), (2.1, (-66, 8, -6)), (2.55, (-84, 6, -8)), (2.95, (-78, 7, -7)),
                   (3.35, (0, 16, 0)), (4.0, (4, 6, 2)), (4.6, (-5, 10, 0))],
           shrugL=[(0, (22, 8)), (2.2, (18, 4)), (3.3, (26, 12)), (4.4, (21, 8))],
           shrugR=[(0, (17, 4)), (2.2, (22, -2)), (3.3, (24, 6)), (4.4, (16, 4))],
           curlL=[(0, 0.35), (2.4, 0.2), (3.4, 0.45)], curlR=[(0, 0.65), (2.4, 0.4), (3.5, 0.7)], jaw=[(0, 0.35), (2.5, 0.55), (4, 0.3)])
    # The shoulders turn against the legs, and the body drops at each step.
    beat = 2 * np.pi * count * loop.t[:, None] / n
    loop.added["chest_r"] = [np.sin(beat) * [8, 0, 1.5] + np.cos(2 * beat) * [0, 2.2, 0]]
    loop.added["head_r"] = [np.sin(beat - 0.5) * [1.5, 0, 1.5] + np.cos(2 * beat - 0.6) * [0, 2.0, 0]]
    for k in range(count):
        t = k * n / count
        near = 0.01 * ((k * 5) % 4 - 1.5)
        behind = 0.05 if k in (3, 4) else 0.0
        loop.hand("R", t + 0.18, "chest", (0.13 + near, 0.31 + near, 0.03 - near), (-0.25, 0.75, 0.7), (-0.9, 0.2, 0.2), (0.8, -0.5, -0.8))
        loop.hand("R", t + 0.55, "chest", (0.3 + behind, -0.02 + near, -0.2 + behind), (0.05, 0.9, -0.3), (-1, 0, -0.1), (0.7, -1, 0.1))
        # The left arm stays over the head and shakes with the steps.
        for late, up in ((0.02, 0.06 + near), (0.39, 0.03 - near)):
            over_head(loop, "L", t + late, up=up, elbow=(0.75, 0.9, -0.5))
    stand_feet(loop, 0)
    loop.noise("head_r", (1.6, 1.2, 0.8), 1.2).noise("chest_r", (1.2, 1.0, 0.8), 1.0)
    yield loop


UP = {"hips": (0, -0.025, 0.92), "hips_r": (0, -2, 0), "chest_r": (0, -3, 0), "head_r": (0, 4, 0), "shrugL": (9, 0), "shrugR": (10, 0),
      "curlL": 0.12, "curlR": 0.1}


def raised(clip, side, t, up=0.0, out=0.0, turn=0.0, **how):
    """A hand at the height of the head, its open palm ahead, the elbow out
    and lower."""
    x = sign(side)
    place = (0.35, 0.12, 0.25) if side == "R" else (0.37, 0.1, 0.22)
    clip.hand(side, t, "chest", ((place[0] + out) * x, place[1], place[2] + up), ((0.1 + turn) * x, -0.02, 1), (-0.12 * x, 1, -0.05),
              (1.0 * x, -0.2, -0.75), **how)


def hands_up():
    start = Clip("hands_up_start", 1.1, seed=55)
    tracks(start,
           hips=[(0, STAND), (0.12, (0, -0.02, 0.921)), (0.35, (0, -0.045, 0.914)), (0.8, UP["hips"])],
           hips_r=[(0, (0, 0, 0)), (0.35, (0, -4, 0)), (0.8, UP["hips_r"])],
           chest_r=[(0, (0, 2, 0)), (0.14, (0, -6, 0)), (0.5, (-2, -7, 0)), (0.9, UP["chest_r"])],
           head_r=[(0, (0, 0, 0)), (0.12, (0, -8, 0)), (0.4, (0, 2, 0)), (0.9, UP["head_r"])])
    for s, late in (("L", 0.09), ("R", 0.0)):
        tracks(start, **{"shrug" + s: [(0, (0, 0)), (0.15, (14, 3)), (0.6, (12, 0)), (0.95, UP["shrug" + s])],
                         "curl" + s: [(0, 0.35), (0.3, 0.05), (0.9, UP["curl" + s])]})
        palm_out(start, s, 0.28 + late, (0.24, 0.34, 0.02), arc=(0.04 * sign(s), 0.05, 0))
        raised(start, s, 0.58 + late, up=0.03)
        raised(start, s, 0.85 + late)
        raised(start, s, 1.1)
    at_ease(start, 0)
    stand_feet(start, 1.1)
    yield alive(start, 0.4)

    loop = Clip("hands_up_loop", 9.2, loop=True, seed=56)
    tracks(loop,
           hips=[(0, UP["hips"]), (1.6, (0.005, -0.03, 0.92)), (2.6, (0.012, -0.05, 0.917)), (4.2, (0.014, -0.045, 0.917)),
                 (5.4, (0.0, -0.025, 0.92)), (6.6, (-0.014, -0.02, 0.919)), (8.2, (-0.006, -0.025, 0.92)), (9.0, UP["hips"])],
           hips_r=[(0, UP["hips_r"]), (2.6, (1, -4, 1)), (4.2, (1, -4, 1)), (6.6, (-1, -1, -1)), (8.8, UP["hips_r"])],
           chest_r=[(0, UP["chest_r"]), (1.4, (0, -2, 0)), (2.5, (-2, -5, 0)), (3.5, (3, -4, 0)), (4.3, (3, -4, 0)), (5.4, (0, -1, 0)),
                    (6.5, (0, 0, 1)), (6.75, (0, -4, 0)), (7.6, (0, -3, 0))],
           head_r=[(0, UP["head_r"]), (1.0, (-1, 4, 0)), (1.24, (-1, 9, 0)), (1.46, (0, 1, 0)), (1.75, (0, 4, 0)), (2.7, (0, 7, 2)),
                   (3.1, (1, 6, 2)), (3.34, (38, 5, 3)), (3.9, (42, 4, 4)), (4.12, (2, 5, 1)), (5.2, (-3, 6, -2)), (6.4, (-2, 9, -3)),
                   (6.72, (0, 0, 0)), (7.5, (1, 4, 0)), (8.7, UP["head_r"])],
           jaw=[(0, 0.08), (1.1, 0.08), (1.24, 0.3), (1.44, 0), (2.2, 0.1), (6.4, 0.2), (7.4, 0.05)])
    # The arms tire and sink, the left one more, until they jerk up again.
    sink = {"L": [(1.8, 0.0, 0.0), (4.6, -0.03, 0.02), (6.45, -0.085, 0.035), (6.7, 0.02, -0.01), (7.2, 0.005, 0), (8.4, 0, 0)],
            "R": [(1.2, 0.0, 0.0), (3.3, -0.015, 0.015), (4.2, 0.005, 0), (6.5, -0.05, 0.02), (6.78, 0.015, 0), (7.4, 0, 0), (8.6, 0, 0)]}
    for s in SIDES:
        up, forward = UP["shrug" + s]
        tracks(loop, **{"shrug" + s: [(0, (up, forward)), (2.6, (up + 2, 0)), (6.4, (up - 4, 2)), (6.7, (up + 6, 0)), (7.6, (up, forward))],
                        "curl" + s: [(0, UP["curl" + s]), (2.0, 0.16), (3.4, 0.1), (6.4, 0.32), (6.75, 0.05), (7.8, UP["curl" + s])]})
        raised(loop, s, 0)
        for t, up, out in sink[s]:
            raised(loop, s, t, up=up, out=out, turn=-up * 2)
    stand_feet(loop, 0)
    shiver = [(0, 0.2), (1.4, 0.2), (2.4, 0.8), (3.4, 0.3), (5.0, 0.5), (6.3, 1.0), (6.8, 0.2), (8.0, 0.4)]
    tremble(loop, "chest_r", (0.25, 0.25, 0.2), *shiver, low=3, high=5)
    yield alive(loop, 0.8, breath=1.7)

    end = Clip("hands_up_end", 1.6, seed=57)
    tracks(end,
           hips=[(0, UP["hips"]), (0.5, (0, -0.02, 0.918)), (1.0, (0, 0, 0.92)), (1.6, STAND)],
           hips_r=[(0, UP["hips_r"]), (0.9, (0, 1, 0)), (1.6, (0, 0, 0))],
           chest_r=[(0, UP["chest_r"]), (0.3, (0, -5, 0)), (0.85, (0, 7, 0)), (1.25, (0, 5, 0)), (1.6, (0, 2, 0))],
           head_r=[(0, UP["head_r"]), (0.4, (0, 2, 0)), (0.85, (-4, 12, 0)), (1.2, (-5, 9, 0)), (1.6, (0, 0, 0))])
    for s, late in (("L", 0.0), ("R", 0.1)):
        tracks(end, **{"shrug" + s: [(0, UP["shrug" + s]), (0.35, (11, 2)), (0.9, (0, 3)), (1.6, (0, 0))],
                       "curl" + s: [(0, UP["curl" + s]), (0.6, 0.25), (1.1, 0.4), (1.6, 0.35)]})
        raised(end, s, 0)
        raised(end, s, 0.12 + late)
        palm_out(end, s, 0.52 + late, (0.24, 0.31, 0.0))
        loose(end, s, 0.88 + late, 0.1, 0.2, 0.44, fingers=(0, 0.7, -1))
        hang(end, s, 1.25 + late)
        hang(end, s, 1.6)
    stand_feet(end, 0)
    stand_feet(end, 1.6)
    yield alive(end, 0.5)


def point_call():
    clip = once(
        "point_call", 2.5, 58,
        hips=[(0.14, (-0.015, -0.02, 0.92)), (0.4, (-0.03, 0.06, 0.916)), (0.75, (-0.035, 0.07, 0.914)), (1.6, (-0.03, 0.06, 0.916)),
              (2.1, (0, 0.01, 0.922))],
        hips_r=[(0.15, (-6, 0, 0)), (0.36, (8, 2, 0)), (0.8, (15, 1, 0)), (1.6, (15, 1, 0)), (2.0, (4, 0, 0))],
        chest_r=[(0.13, (-10, -2, 0)), (0.32, (15, 7, 0)), (0.62, (14, 3, 0)), (0.85, (22, 0, 0)), (1.0, (18, 5, 0)), (1.25, (24, -1, 0)),
                 (1.42, (20, 5, 0)), (1.72, (12, 3, 0)), (2.1, (2, 2, 0))],
        head_r=[(0.12, (0, -4, 0)), (0.34, (0, 5, 0)), (0.56, (4, 3, 0)), (0.8, (74, 0, 2)), (0.98, (80, 6, 4)), (1.2, (82, -4, 5)),
                (1.42, (80, 6, 4)), (1.62, (40, 3, 2)), (1.8, (0, 3, 0)), (2.1, (0, 3, 0))],
        shrugR=[(0.32, (9, 14)), (0.8, (7, 8)), (1.0, (10, 15)), (1.2, (6, 8)), (1.42, (10, 14)), (1.75, (3, 6)), (2.1, (0, 0))],
        shrugL=[(0.8, (3, -4)), (1.0, (8, -2)), (1.6, (2, 0))],
        curlR=[(0.2, 0.5), (0.34, 0.05), (1.6, 0.08), (2.0, 0.4)], curlL=[(0.7, 0.2), (1.1, 0.4), (1.35, 0.2), (1.7, 0.4)])
    ahead = {"fingers": (-0.03, 1, 0.03), "palm": (-0.55, 0, -1), "elbow": (0.8, -0.3, -0.8)}
    loose(clip, "R", 0.14, 0.12, 0.08, 0.44)
    # The straight arm jabs at each stressed word.
    for t, out, reach, down in ((0.34, 0.0, 0.53, 0.0), (0.44, 0.0, 0.51, 0.025), (0.86, 0.01, 0.49, 0.05), (0.99, -0.01, 0.535, 0.0),
                                (1.22, 0.01, 0.49, 0.045), (1.42, -0.01, 0.535, 0.01), (1.66, 0.0, 0.5, 0.05)):
        loose(clip, "R", t, out, reach, down, **ahead)
    loose(clip, "R", 1.95, 0.14, 0.24, 0.43, fingers=(0.1, 0.8, -1))
    # The left hand calls them over.
    loose(clip, "L", 0.3, 0.1, -0.06, 0.5)
    loose(clip, "L", 0.78, 0.24, 0.12, 0.3, fingers=(0.7, 0.6, 0.5), palm=(0.2, -0.5, 1))
    loose(clip, "L", 1.04, 0.15, 0.24, 0.2, fingers=(0, 0.4, 1), palm=(-0.3, -1, 0.3))
    loose(clip, "L", 1.24, 0.25, 0.13, 0.28, fingers=(0.7, 0.6, 0.5), palm=(0.2, -0.5, 1))
    loose(clip, "L", 1.46, 0.15, 0.23, 0.22, fingers=(0, 0.4, 1), palm=(-0.3, -1, 0.3))
    step(clip, "L", 0.16, 0.38, -0.13, 0.13, yaw=14, roll=10, arc=0.04)
    step_home(clip, "L", 1.72, 2.05, arc=0.04)
    clip.talk((0.72, 1.58), loud=1.0)
    yield settled(clip, L=1.9, R=2.25)


# ---- on the ground -------------------------------------------------------------

# On the back, the head toward -y: the left knee is bent, the right leg long.
LIE = {"hips": (0, -0.3, 0.095), "hips_r": (0, -90, 0), "chest_r": (0, 7, 0), "head_r": face(9, 6), "shrugL": (2, 6), "shrugR": (4, 0),
       "curlL": 0.4, "curlR": 0.18, "kneeL": 4, "kneeR": 12, "tipL": 88, "tipR": 88}
FLAT_FOOT = {"x": -0.13, "y": 0.1, "yaw": 8}
LONG_FOOT = {"x": 0.17, "y": 0.45, "yaw": -24, "heel": -72, "lift": 0.168}
# The right hand that props the body up behind it.
PROP = {"x": 0.4, "y": -0.5, "fingers": (0.75, -0.55, 0.08), "height": 0.03, "elbow": (0.8, -0.7, -0.1)}


def lying(name, length, seed, loop=False):
    clip = Clip(name, length, loop=loop, seat=0, seed=seed)
    clip.middle, clip.far = (0, -0.1, 0.72), 5.4
    return clip


def on_ribs(clip, t, up=0.0, **how):
    """The left hand on the right ribs."""
    clip.hand("L", t, "chest", (-0.01, 0.155, -0.12 + up), (1, 0.05, -0.1), (-0.05, -1, 0), (-0.8, 0.05, -0.7), **how)


def on_left_knee(clip, *times):
    """The left hand pushes on the left knee."""
    for t in times:
        clip.hand("L", t, "kneeL", (0.02, 0.1, 0.05), (0.3, 0.8, -0.3), (0, -0.2, -1), (-0.8, 0.1, -0.7), touch=True)


def on_floor(clip, t, x=0.47, y=-0.5, fingers=(0.5, 0.75, 0.22), height=0.055, elbow=(0.8, 0.0, 0.7), **how):
    """The right hand on the ground, the wrist at `height`. The elbow of a
    lying body is on the ground too, out to the side and toward the head."""
    clip.hand("R", t, "world", (x, y, height), fingers, (0, 0, -1), elbow, touch=True, **how)


def lain(clip, t):
    """The pose in which the fall ends, the wounded one lies and rises."""
    clip.foot("L", t, **FLAT_FOOT)
    clip.foot("R", t, **LONG_FOOT)
    on_ribs(clip, t, touch=True)
    on_floor(clip, t)
    return clip


def knocked_down():
    clip = lying("knocked_down", 1.8, 61)
    tracks(clip,
           hips=[(0, STAND), (0.1, (0, -0.045, 0.91)), (0.24, (0, -0.14, 0.81)), (0.38, (0, -0.24, 0.52)), (0.52, (0, -0.31, 0.12)),
                 (0.57, (0, -0.315, 0.102)), (0.7, (0, -0.315, 0.108)), (0.9, (0, -0.305, 0.102)), (1.05, LIE["hips"])],
           hips_r=[(0, (0, 0, 0)), (0.12, (0, -8, 0)), (0.26, (0, 0, 0)), (0.4, (2, -10, 0)), (0.55, (2, -30, 0)), (0.72, (0, -60, 0)),
                   (0.9, (0, -88, 0)), (1.05, LIE["hips_r"])],
           chest_r=[(0, (0, 2, 0)), (0.07, (6, 20, 0)), (0.24, (-4, 14, 0)), (0.4, (-8, 30, 4)), (0.55, (-10, 28, 13)),
                    (0.72, (-6, 24, 14)), (0.88, (0, 10, 5)), (0.98, (0, -2, 0)), (1.14, (0, 9, 0)), (1.4, LIE["chest_r"])],
           head_r=[(0, (0, 0, 0)), (0.09, (0, 26, 0)), (0.26, (0, 18, 0)), (0.44, (0, 18, 0)), (0.6, (0, 2, 0)), (0.74, (0, -28, 0)),
                   (0.9, (0, -72, 0)), (0.98, (0, -88, 0)), (1.12, (0, -68, 0)), (1.35, LIE["head_r"])],
           shrugL=[(0, (0, 0)), (0.1, (6, 22)), (0.4, (12, 12)), (1.0, (6, 4)), (1.4, LIE["shrugL"])],
           shrugR=[(0, (0, 0)), (0.1, (6, 22)), (0.4, (8, -14)), (0.6, (20, -12)), (1.0, (6, 0)), (1.4, LIE["shrugR"])],
           curlL=[(0, 0.35), (0.2, 0.05), (0.8, 0.2), (1.4, LIE["curlL"])], curlR=[(0, 0.35), (0.2, 0.05), (0.6, 0.1), (1.4, LIE["curlR"])],
           kneeL=[(0, 0), (0.4, 8), (1.4, LIE["kneeL"])], kneeR=[(0, 0), (0.4, 8), (1.2, LIE["kneeR"])],
           tipL=[(0, 0), (0.34, 0), (0.56, 40), (0.85, LIE["tipL"])], tipR=[(0, 0), (0.34, 0), (0.56, 40), (0.85, LIE["tipR"])])
    at_ease(clip, 0)
    clip.foot("L", 0.36, -0.1, ANKLE_Y, yaw=9).foot("L", 0.62, -0.14, 0.12, yaw=10, heel=-25, lift=0.14, arc=0.02)
    clip.foot("L", 0.92, -0.14, 0.16, yaw=12, heel=-20, lift=0.33, arc=0.0).foot("L", 1.24, **FLAT_FOOT, arc=0.0)
    clip.foot("R", 0.08, 0.1, -0.056, yaw=-9).foot("R", 0.26, 0.11, 0.03, yaw=-10, heel=-14, lift=0.03, arc=0.02)
    clip.foot("R", 0.6, 0.14, 0.32, yaw=-14, heel=-45, lift=0.26, arc=0.0).foot("R", 0.9, 0.15, 0.38, yaw=-18, heel=-55, lift=0.47, arc=0.0)
    clip.foot("R", 1.2, 0.17, 0.45, yaw=-22, heel=-72, lift=0.17, arc=0.0).foot("R", 1.28, 0.17, 0.45, yaw=-22, heel=-70, lift=0.19, arc=0.0)
    clip.foot("R", 1.4, **LONG_FOOT, arc=0.0)
    for s in SIDES:
        loose(clip, s, 0.15, 0.06, 0.4, 0.26, fingers=(0, 1, -0.2), palm=(-0.3, 0, -1))
    loose(clip, "R", 0.44, 0.24, -0.14, 0.48, fingers=(0.4, -0.4, -1), palm=(0, 0.3, -1))
    for t in (0.6, 0.76):
        on_floor(clip, t, **{**PROP, "y": -0.58, "elbow": (0.8, -0.7, 0.25)})
    on_floor(clip, 1.0)
    loose(clip, "L", 0.42, 0.24, 0.38, 0.02, fingers=(0.4, 1, 0.3), palm=(0, 0.3, -1))
    loose(clip, "L", 0.76, 0.27, 0.3, -0.22, fingers=(0.3, 0.3, 1), palm=(0, 1, 0))
    loose(clip, "L", 1.0, 0.3, 0.15, -0.3, fingers=(0.4, 0.4, 0.6), palm=(0.2, 1, 0.2), elbow=(-1, -0.3, -0.4))
    on_ribs(clip, 1.38)
    lain(clip, 1.8)
    clip.sound(0.56, "body_fall")
    yield alive(clip, 0.5)


def lying_hurt():
    loop = lying("lying_hurt", 7.2, 62, loop=True)
    tracks(loop,
           hips=[(0, LIE["hips"])], hips_r=[(0, LIE["hips_r"])],
           chest_r=[(0, LIE["chest_r"]), (1.1, LIE["chest_r"]), (1.9, (-7, 20, 0)), (2.4, (-9, 23, 1)), (2.75, (-7, 19, 0)), (3.2, (0, 3, 0)),
                    (4.4, (5, 5, 3)), (5.8, (4, 6, 2)), (6.7, LIE["chest_r"])],
           head_r=[(0, LIE["head_r"]), (0.9, face(4, 7)), (1.7, face(6, 52)), (2.35, face(10, 58)), (2.75, face(8, 46)), (3.2, face(5, 3)),
                   (4.0, face(-20, 9)), (4.9, face(-26, 11)), (5.8, face(-14, 8)), (6.7, LIE["head_r"])],
           shrugL=[(0, LIE["shrugL"]), (2.2, (8, 12)), (3.3, (2, 6)), (5, (6, 8)), (6.6, LIE["shrugL"])],
           shrugR=[(0, LIE["shrugR"]), (1.8, (12, -4)), (3.2, (4, 0)), (4.8, (8, 10)), (6.6, LIE["shrugR"])],
           curlL=[(0, LIE["curlL"]), (2.2, 0.6), (3.6, 0.35), (4.6, 0.55), (6.4, LIE["curlL"])],
           curlR=[(0, LIE["curlR"]), (1.6, 0.08), (2.6, 0.28), (3.5, 0.15), (4.4, 0.25), (6.4, LIE["curlR"])],
           kneeL=[(0, LIE["kneeL"]), (1.4, 2), (2.4, -5), (3.6, 9), (5.2, 13), (6.6, LIE["kneeL"])], kneeR=[(0, LIE["kneeR"])],
           tipL=[(0, 88)], tipR=[(0, 88)], jaw=[(0, 0.15), (1.6, 0.15), (2.0, 0.6), (2.6, 0.45), (3.1, 0.1), (4.4, 0.3), (6.4, 0.15)])
    lain(loop, 0)
    for t, up in ((1.0, 0), (1.4, -0.03), (4.0, -0.03), (4.6, 0.02), (6.0, 0.02), (6.6, 0)):
        on_ribs(loop, t, up=up, touch=True)
    # The right hand pushes, gives up, comes to the brow and falls back.
    on_floor(loop, 1.0)
    on_floor(loop, 1.6, x=0.42, y=-0.6, arc=(0, 0, 0.04))
    on_floor(loop, 2.7, x=0.42, y=-0.6)
    on_floor(loop, 3.3, arc=(0, 0, 0.03))
    on_floor(loop, 3.8)
    over = (0.06, 0.08, 0.2)
    for t, slide, arc in ((4.8, 0.0, over), (5.25, 0.025, (0, 0, 0)), (5.7, 0.0, (0, 0, 0))):
        loop.hand("R", t, "head", (0.07 + slide, 0.115, 0.13), (-0.95, 0.1, 0.3), (0, -1, -0.15), (1, 0.2, -0.6), arc=arc, touch=True)
    on_floor(loop, 6.6, arc=over)
    loop.foot("R", 3.4, **LONG_FOOT)
    loop.foot("R", 4.3, 0.17, 0.41, yaw=-20, heel=-62, lift=0.158, arc=0.0).foot("R", 5.3, 0.17, 0.41, yaw=-20, heel=-60, lift=0.156, arc=0.0)
    loop.foot("R", 6.3, **LONG_FOOT, arc=0.0)
    yield alive(loop, 1.0, breath=2.2)


def goes_limp():
    """Struck once more on the ground: a jerk, and everything falls loose. The
    clip has no breath in it, for it is the last one."""
    clip = lying("goes_limp", 1.9, 64)
    tracks(clip,
           hips=[(0, LIE["hips"]), (0.1, (0, -0.29, 0.106)), (0.3, LIE["hips"])],
           hips_r=[(0, LIE["hips_r"]), (0.12, (0, -84, 0)), (0.32, LIE["hips_r"])],
           chest_r=[(0, LIE["chest_r"]), (0.11, (-4, 21, 0)), (0.36, (0, 2, 0)), (0.6, (2, 0, 2)), (1.0, (3, 0, 2))],
           head_r=[(0, LIE["head_r"]), (0.13, face(6, 34)), (0.4, face(12, 0)), (0.75, face(34, 0)), (1.15, face(62, 0)), (1.3, face(60, 0))],
           shrugL=[(0, LIE["shrugL"]), (0.12, (8, 10)), (0.6, (0, 0))], shrugR=[(0, LIE["shrugR"]), (0.12, (9, 4)), (0.6, (0, 0))],
           curlL=[(0, LIE["curlL"]), (0.12, 0.6), (0.8, 0.28)], curlR=[(0, LIE["curlR"]), (0.12, 0.5), (0.7, 0.3)],
           kneeL=[(0, LIE["kneeL"]), (0.35, 6), (0.9, 16)], kneeR=[(0, LIE["kneeR"])], tipL=[(0, 88)], tipR=[(0, 88)],
           jaw=[(0, 0.15), (0.12, 0.6), (0.7, 0.3)])
    lain(clip, 0)
    # The left leg slides out straight, the left hand down from the ribs.
    clip.foot("L", 0.34, **FLAT_FOOT)
    clip.foot("L", 1.15, **{**LONG_FOOT, "x": -0.19, "yaw": 26}, arc=0.0)
    on_ribs(clip, 0.42, touch=True)
    clip.hand("L", 1.05, "world", (-0.45, -0.42, 0.055), (-0.55, 0.7, 0.18), (0.2, 0, -1), (-0.8, 0.0, 0.7), arc=(-0.02, 0, 0.05), touch=True)
    yield clip


def get_up():
    clip = lying("get_up", 3.0, 63)
    clip.middle, clip.far = (0, -0.1, 0.75), 4.9
    ease = {t: rest(t) for t in ("hips", "hips_r", "chest_r", "head_r")}
    tracks(clip,
           hips=[(0, LIE["hips"]), (0.3, (0, -0.3, 0.103)), (0.65, (0.02, -0.29, 0.103)), (0.95, (0.04, -0.27, 0.115)),
                 (1.07, (0.05, -0.23, 0.22)), (1.21, (0.045, -0.16, 0.41)), (1.5, (0.02, -0.09, 0.46)), (1.75, (0.0, -0.02, 0.63)),
                 (2.02, (-0.01, -0.02, 0.84)), (2.2, (-0.01, -0.04, 0.89)), (2.55, (-0.01, -0.045, 0.892)), (2.85, (0, -0.005, 0.922)),
                 (3.0, ease["hips"])],
           hips_r=[(0, LIE["hips_r"]), (0.3, (0, -80, 0)), (0.65, (-12, -44, 8)), (0.95, (-26, -16, 22)), (1.18, (-22, 16, 18)),
                   (1.32, (-16, 30, 8)), (1.5, (-10, 30, 4)), (1.78, (-2, 32, 0)), (2.05, (0, 22, 0)), (2.3, (0, 17, 0)),
                   (2.55, (0, 18, 0)), (2.85, (0, 1, 0)), (3.0, ease["hips_r"])],
           chest_r=[(0, LIE["chest_r"]), (0.24, (-4, 28, 0)), (0.6, (-10, 30, 8)), (0.93, (-14, 24, 17)), (1.15, (-8, 36, 9)),
                    (1.35, (-3, 32, 2)), (1.6, (0, 24, 0)), (1.85, (0, 22, 0)), (2.15, (-4, 22, 3)), (2.45, (-7, 25, 5)),
                    (2.62, (-3, 18, 2)), (2.82, (0, 3, 0)), (3.0, ease["chest_r"])],
           head_r=[(0, LIE["head_r"]), (0.24, face(4, 48)), (0.6, (-16, -10, 4)), (0.95, (-34, 16, 8)), (1.3, (-18, 30, 4)), (1.65, (0, 20, 0)),
                   (1.95, (4, 16, 0)), (2.2, (-6, 44, 2)), (2.45, (-10, 50, 2)), (2.65, (-2, 26, 0)), (2.85, (6, 4, 0)), (3.0, ease["head_r"])],
           shrugL=[(0, LIE["shrugL"]), (0.6, (4, 18)), (0.9, (2, 26)), (1.2, (6, 8)), (1.6, (12, 4)), (2.1, (2, 0)), (3.0, (0, 0))],
           shrugR=[(0, LIE["shrugR"]), (0.6, (22, -6)), (1.0, (22, 0)), (1.4, (4, 4)), (2.1, (0, 0)), (3.0, (0, 0))],
           curlL=[(0, 0.4), (0.5, 0.2), (0.9, 0.45), (1.9, 0.4), (2.3, 0.15), (3.0, 0.35)],
           curlR=[(0, LIE["curlR"]), (0.4, 0.05), (1.2, 0.05), (1.6, 0.35), (2.2, 0.15), (3.0, 0.35)],
           kneeL=[(0, LIE["kneeL"]), (0.9, 8), (1.9, 0), (3, 0)],
           kneeR=[(0, LIE["kneeR"]), (0.4, 24), (0.75, 62), (1.05, 58), (1.24, 50), (1.44, 8), (1.9, 0), (3, 0)],
           tipL=[(0, 88), (0.6, 44), (1.1, 6), (1.5, 0), (3, 0)],
           tipR=[(0, 88), (0.4, 70), (0.75, 26), (1.02, -4), (1.22, -34), (1.44, -42), (1.65, 0), (3, 0)])
    lain(clip, 0)
    x, y, yaw = FLAT_FOOT.values()
    step_home(clip, "L", 2.5, 2.78, arc=0.03)
    stand_feet(clip, 3.0, "L")
    # The right leg folds under the body, passes beneath it and kneels.
    clip.foot("R", 0.12, **LONG_FOOT).foot("R", 0.7, 0.05, 0.16, yaw=20, heel=-20, lift=0.05, arc=0.02)
    clip.foot("R", 1.04, 0.07, 0.1, yaw=20, heel=-10, lift=0.04, arc=0.0).foot("R", 1.24, -0.08, -0.25, yaw=-28, heel=20, lift=0.02, arc=0.0)
    clip.foot("R", 1.43, 0.14, -0.6, yaw=-6, heel=58, arc=0.02).foot("R", 1.66, 0.14, -0.6, yaw=-6, heel=58)
    clip.foot("R", 2.02, 0.1, -0.056, yaw=-9, arc=0.07).foot("R", 3.0, 0.1, -0.056, yaw=-9)
    clip.kneel("R", 0.14, -0.06, (0, 0), (1.24, 0), (1.43, 1), (1.56, 1), (1.75, 0), (3.0, 0))
    on_floor(clip, 0.1)
    on_floor(clip, 0.42, **PROP, arc=(0, 0, 0.05))
    on_floor(clip, 0.97, **PROP)
    loose(clip, "R", 1.13, 0.08, -0.2, 0.45, fingers=(0.3, -0.4, -1))
    loose(clip, "R", 1.32, 0.13, -0.14, 0.43, fingers=(0.1, -0.2, -1))
    loose(clip, "R", 1.55, 0.14, 0.12, 0.46, fingers=(0.1, 0.3, -1))
    loose(clip, "R", 1.95, 0.12, 0.1, 0.48)
    on_ribs(clip, 0.2, touch=True)
    on_left_knee(clip, 0.66, 1.58)
    loose(clip, "L", 1.86, 0.13, 0.08, 0.47, fingers=(0.1, 0.2, -1))
    # Still bent, the right hand brushes the thigh and the left one the seat.
    for t, down, off in ((2.14, 0.0, 0.1), (2.26, -0.12, 0.1), (2.36, 0.0, 0.14), (2.48, -0.13, 0.1)):
        clip.hand("R", t, "thighR", (0.05, off, down), (-0.1, 0.1, -1), (-0.25, -1, 0), (0.8, -0.8, 0))
    for t, down, off in ((2.12, 0.1, -0.13), (2.25, 0.0, -0.11), (2.35, 0.09, -0.15), (2.46, -0.01, -0.12)):
        clip.hand("L", t, "hips", (-0.15, off, down), (0.25, -0.1, -1), (0.2, 1, 0), (-0.9, -0.8, 0.1))
    hang(clip, "L", 2.82)
    hang(clip, "R", 2.8)
    at_ease(clip, 3.0, "L")
    hang(clip, "R", 3.0)
    yield alive(clip, 0.5)


# ---- after it -------------------------------------------------------------------

def glare():
    clip = once(
        "glare", 2.6, 64,
        hips=[(0.3, (-0.01, 0, 0.921)), (0.62, (0.03, 0.055, 0.914)), (0.85, (0.055, 0.09, 0.914)), (1.7, (0.06, 0.095, 0.914)),
              (2.2, (0.01, 0.015, 0.922))],
        hips_r=[(0.25, (-4, 0, 0)), (0.65, (-20, 2, 0)), (0.95, (-24, 3, 0)), (1.75, (-24, 3, 0)), (2.25, (-4, 0, 0))],
        chest_r=[(0.18, (-6, 0, 0)), (0.5, (-18, 5, 0)), (0.85, (-14, 9, -2)), (1.2, (-14, 6, -3)), (1.4, (-14, 10, -3)),
                 (1.8, (-14, 7, -2)), (2.25, (-4, 2, 0))],
        head_r=[(0.1, (-24, 4, 0)), (0.32, (-46, 3, -2)), (0.85, (-45, 1, -5)), (1.14, (-45, 2, -6)), (1.3, (-46, -8, -7)), (1.5, (-45, 1, -6)),
                (1.95, (-44, 2, -5)), (2.15, (-34, 3, -2)), (2.4, (-6, 2, 0))],
        shrugL=[(0.6, (-3, -8)), (1.3, (-2, -12)), (1.9, (-3, -8)), (2.4, (0, 0))],
        shrugR=[(0.6, (-3, -8)), (1.3, (-2, -14)), (1.9, (-3, -8)), (2.4, (0, 0))],
        curlL=[(0.7, 0.55), (1.1, 0.75), (1.8, 0.7), (2.3, 0.4)], curlR=[(0.6, 0.5), (0.95, 0.8), (1.25, 0.95), (1.9, 0.8), (2.3, 0.4)])
    loose(clip, "R", 0.6, 0.15, -0.06, 0.5, palm=(-0.7, -1, 0))
    loose(clip, "R", 1.0, 0.17, 0.0, 0.49, fingers=(0.05, 0.3, -1), palm=(-0.6, -1, 0))
    loose(clip, "R", 1.9, 0.17, 0.0, 0.49, fingers=(0.05, 0.3, -1), palm=(-0.6, -1, 0))
    loose(clip, "L", 0.65, 0.14, 0.12, 0.48, fingers=(0, 0.4, -1), palm=(-0.7, -1, 0))
    loose(clip, "L", 1.05, 0.17, 0.05, 0.49, fingers=(0.05, 0.3, -1), palm=(-0.7, -1, 0))
    loose(clip, "L", 1.85, 0.17, 0.05, 0.49, fingers=(0.05, 0.3, -1), palm=(-0.7, -1, 0))
    step(clip, "R", 0.4, 0.74, 0.21, 0.17, yaw=-36, roll=14, arc=0.04)
    step_home(clip, "R", 1.92, 2.28, arc=0.04)
    yield settled(clip, look=0.4, L=2.35, R=2.4)


def dust_off():
    clip = once(
        "dust_off", 2.1, 65,
        hips=[(0.3, (0.015, -0.005, 0.92)), (1.2, (0.02, -0.005, 0.919)), (1.7, (0.005, 0, 0.922))],
        hips_r=[(0.35, (4, 0, 1)), (1.2, (4, 0, 1)), (1.7, (0, 0, 0))],
        chest_r=[(0.28, (8, 6, -4)), (0.7, (7, 8, -5)), (1.1, (5, 7, -3)), (1.45, (-3, 5, 0)), (1.8, (0, 2, 0))],
        head_r=[(0.16, (16, 14, 0)), (0.36, (44, 24, -4)), (0.8, (42, 28, -5)), (1.12, (36, 24, -3)), (1.32, (12, 10, 0)),
                (1.44, (-15, 8, 0)), (1.58, (15, 9, 0)), (1.72, (-10, 8, 0)), (1.88, (3, 4, 0))],
        shrugL=[(0.3, (8, 14)), (1.0, (6, 12)), (1.4, (3, 2)), (1.8, (0, 0))], shrugR=[(0.36, (6, 18)), (1.1, (5, 14)), (1.5, (1, 0))],
        curlR=[(0.3, 0.12), (1.1, 0.15), (1.4, 0.35)], curlL=[(0.4, 0.45), (1.2, 0.45)])
    # Two strokes down the arm and one off the shoulder, each let go outward.
    strokes = ((0.38, (-0.115, 0.12, 0.13)), (0.55, (-0.2, 0.165, -0.04)), (0.68, (-0.13, 0.175, 0.09)), (0.84, (-0.21, 0.18, -0.09)),
               (0.98, (-0.09, 0.14, 0.17)), (1.1, (-0.2, 0.19, 0.15)))
    for n, (t, place) in enumerate(strokes):
        back = n % 2 == 0
        clip.hand("R", t, "chest", place, (-1, -0.35, 0.15 if back else -0.15), (-0.3, -1, -0.1), (0.7, 0.55, -0.75),
                  arc=(0.03, 0.05, 0) if back else (0, 0, 0))
    loose(clip, "L", 0.36, 0.17, 0.12, 0.46, fingers=(0.1, 0.5, -1), palm=(-1, 0, -0.3))
    loose(clip, "L", 1.1, 0.17, 0.1, 0.47, fingers=(0.1, 0.5, -1), palm=(-1, 0, -0.3))
    yield settled(clip, L=1.55, R=1.5)


CLIPS = (brushed_both, stumble_fwd, stumble_back, stumble_sides, square_up, back_off, startled, cower, flee, hands_up, point_call, knocked_down,
         lying_hurt, goes_limp, get_up, glare, dust_off)
