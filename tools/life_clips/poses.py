"""Poses that several clips start from, end in or pass through."""
from rig import SIDES, sign

ANKLE_Y = -0.036


def stand_feet(clip, t, sides=SIDES, **how):
    """The feet of a person who stands at ease."""
    for s in sides:
        x = sign(s)
        clip.foot(s, t, 0.1 * x, ANKLE_Y - (0.02 if s == "R" else 0), yaw=-9 * x, **how)


def hang(clip, side, t, forward=0.05, out=0.07, tips=0.16, **how):
    """An arm that hangs loose. `tips` is how far forward the fingers point:
    less than 0 lets a long thing in the hand point at the ground ahead."""
    x = sign(side)
    clip.hand(side, t, "free", (out * x, forward, -0.525), (0.05 * x, tips, -1), (-x, -0.25, 0),
              (0.5 * x, -1, 0), **how)


def on_wall(clip, side, t, wall, x, height, **how):
    """The sole of a foot against the wall behind."""
    clip.foot(side, t, x, wall + 0.015 - 0.149, heel=80, lift=height - 0.015, wall=True, **how)


def crossed(clip, t, **how):
    """Arms crossed, the right over the left."""
    clip.hand("L", t, "chest", (0.085, 0.155, -0.135), (1, 0.12, 0.12), (-0.1, -1, 0.1),
              (-0.55, 0.05, -1), **how)
    clip.hand("R", t, "chest", (-0.1, 0.2, -0.095), (-1, 0.0, 0.3), (0.1, -1, -0.1),
              (0.55, 0.1, -1), **how)
