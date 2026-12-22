"""Gives a garment more room where the skin would come through in the poses of the game."""
from __future__ import annotations

import numpy as np

import core as c
import motion as mo

# The largest lift in all rounds together. An opening stays close to the body and gets only a part of it.
MOST = 0.008
OPENING = 0.4
FOLD = 0.010
# A skirt has no folds to get lost in, and it can give way much more.
SKIRT = 0.030


def limit(fit) -> np.ndarray:
    """The largest lift that the poses may ask for at each point."""
    skirt = getattr(fit, "skirt", np.zeros(len(fit.x), bool))
    # A skirt lies close at the hips and has more room the further down it goes.
    low = c.smoothstep(0.0, 0.18, fit.skin.crotch - fit.x[:, 1]) * skirt
    rim = np.unique(c.open_edges(fit.f))
    edge = c.smoothstep(0.02, 0.08, c.B.cKDTree(fit.x[rim]).query(fit.x)[0]) if len(rim) else 1.0
    most = MOST * (OPENING + (1 - OPENING) * edge)
    return most + (SKIRT - most) * low


def need_in_pose(fit, w, motion, m, x, b, keep, low=None):
    """The lift that each point needs in one pose, and the least distance to the skin outside of folds.

    `m` holds the bones, `x` the garment, `b` the skin and `low` the lower outfits, all three before the pose.
    """
    skirt = getattr(fit, "skirt", np.zeros(len(x), bool))
    fold = np.where(np.concatenate([skirt, skirt[fit.f].all(1)]), SKIRT, FOLD)
    b = mo.skin(b, motion.w, m[None])[0]
    y = mo.skin(x, w, m[None])[0].cpu().numpy().astype(float)
    way = c.unit(mo.skin(x + 1e-3 * fit.out, w, m[None])[0].cpu().numpy().astype(float) - y)
    if fit.below:
        fit.layers.put_low(*fit.below.posed(fit.below.v if low is None else low, m))
    gap, n = fit.contact.measure(fit.watched(y), b, True)[:2]
    slope = (n * np.concatenate([way, way[fit.f].mean(1)])).sum(1)
    # Deep inside means a fold, such as the bend of the knee or the arm at the trunk. No push helps there.
    real = (slope > 0.35) & (gap > -fold)
    need = fit.to_points(np.where(real, (np.minimum(keep, fit.gap) - gap) / np.maximum(slope, 0.35), -1))
    need = np.maximum(need, np.minimum(fit.layers.need(y, way), 0.004) - 0.5 * fit.layers.want.min())
    if fit.below:
        fit.layers.put_low(fit.below.v, fit.below.out)
    return need, gap[gap > -fold].min()


def lift_for_poses(fit, w: np.ndarray, motion, rounds: int = 3, log=True) -> None:
    """Tries the base body in every pose, and lifts the garment on the base body so that it stays outside in all of them."""
    first = None
    most = limit(fit)
    start = fit.x.copy()
    for r in range(rounds):
        need = np.full(len(fit.x), -1.0)
        least = []
        for pose in range(len(motion.poses)):
            more, gap = need_in_pose(fit, w, motion, motion.bones(pose), fit.x, fit.skin.v, fit.close)
            need = np.maximum(need, more)
            least.append(gap)
        first = first or min(least)
        need = np.minimum(need, most - ((fit.x - start) * fit.out).sum(1))
        if need.max() < 3e-4:
            break
        fit.x = fit.x + fit.lift.solve(need)[:, None] * fit.out
        # An upper layer has to give way when the one below it was lifted.
        fit.x = fit.settle(fit.x, fit.skin.v, want=np.minimum(fit.want, 0))
    fit.gap = fit.contact.measure(fit.watched(fit.x), fit.skin.v)
    if log:
        worst = motion.poses[int(np.argmin(least))]
        c.say(f"  in {len(motion.poses)} poses: least distance to the skin outside of folds {1000 * min(least):.1f} mm in {worst} (before {1000 * first:.1f} mm)")
