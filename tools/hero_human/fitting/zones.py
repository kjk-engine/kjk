"""Names the regions of the body, so that an outfit file can say which skin has to stay or go below the clothes."""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import core as c
import motion as mo
import register

# For each region, the beginnings of the names of its bones.
BONES = {
    "head": ("head", "hturn", "headhook"), "neck": ("neck", "necklwr"), "chest": ("torsoupr", "lcollar", "rcollar"), "belly": ("torso", "abdomen"),
    "hips": ("pelvis",), "upper arms": ("lbicep", "rbicep"), "forearms": ("lforearm", "rforearm"), "hands": ("lhand", "rhand", "lfing", "rfing", "lthumb", "rthumb"),
    "thighs": ("lthigh", "rthigh"), "shins": ("lshin", "rshin"), "feet": ("lfoot", "rfoot", "ltoe", "rtoe"),
}
NAMES = tuple(BONES)
JAW = 0.03   # The skin of the head begins this far above the joint of the head.


@lru_cache(maxsize=2)
def of(gender: str) -> np.ndarray:
    """The number of the region of every triangle of the body, in the order of `NAMES`."""
    m, b = mo.motion(gender), c.body(gender)
    start = {k: i for i, ks in enumerate(BONES.values()) for k in ks}
    zone = np.full(len(m.names), -1)
    for i, n in enumerate(m.names):
        hit = max((k for k in start if n.lower().startswith(k)), key=len, default=None)
        j = i
        # A bone without a region of its own belongs to that of its parent.
        while hit is None and m.parent[j] >= 0:
            j = int(m.parent[j])
            hit = max((k for k in start if m.names[j].lower().startswith(k)), key=len, default=None)
        zone[i] = start[hit] if hit else NAMES.index("hips")
    share = np.zeros((len(m.w), len(NAMES)))
    np.add.at(share.T, zone, m.w.T)
    out = share[b["f"]].sum(1).argmax(1)
    # The skeleton has one bone for the whole upper trunk and one for neck and head, so height divides these.
    y, j = b["v"][b["f"]].mean(1)[:, 1], register.our_joints(gender)
    waist, hip = j["hips"][1] + 0.45 * (j["neck"][1] - j["hips"][1]), j["hips"][1] + 0.05
    trunk = np.isin(out, [NAMES.index(n) for n in ("chest", "belly", "hips")])
    out[trunk] = np.select([y[trunk] > waist, y[trunk] > hip], [NAMES.index("chest"), NAMES.index("belly")], NAMES.index("hips"))
    # The jaw hangs lower than the back of the head, so the border between neck and head leans.
    z = b["v"][b["f"]].mean(1)[:, 2] - j["head"][2]
    top = np.isin(out, [NAMES.index("head"), NAMES.index("neck")])
    out[top] = np.where(y[top] + 0.35 * z[top] > j["head"][1] + JAW, NAMES.index("head"), NAMES.index("neck"))
    return out


def apply(gender: str, hidden: np.ndarray, settings: dict) -> np.ndarray:
    """Adds the regions of "hide" to the skin that is left out, and takes away those of "show"."""
    z, out = of(gender), hidden.copy()
    for key, value in (("hide", True), ("show", False)):
        for n in settings.get(key, []):
            out[z == NAMES.index(n)] = value
    return out


def shares(gender: str, hidden: np.ndarray) -> dict:
    """For each region with hidden skin, how much of it is left out, from 0 to 1."""
    z = of(gender)
    got = {n: float(hidden[z == i].mean()) for i, n in enumerate(NAMES) if (z == i).any()}
    return {n: round(x, 3) for n, x in got.items() if x > 0}
