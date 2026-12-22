"""Makes the body sliders from the space of real body shapes.

A slider is a list of changes in tape measures. The solver looks for the most ordinary real body, compared with
the base body, that has those changes while the measures that belong to other sliders stay. Local sliders are then
faded out smoothly outside their own part of the body, and scaled so that the main measure lands on its goal.

  python sliders.py [female|male]        writes work_mpfb/h4_body/body_channels_<gender>.npz (skin and bones)
                                         and body_cloth_<gender>.npz (underwear)
"""
from __future__ import annotations

import json
import os
import sys
import time
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import bank
import base as B
from cloth import Cloth
from measures import Measures

S = B.smoothstep


class Shaper:
    """The base body with its shape space, its regions and the solver."""

    def __init__(self, gender: str) -> None:
        self.gender, self.female = gender, gender == "female"
        self.m = Measures(gender)
        self.b = b = self.m.b
        s = np.load(B.OUT / f"shape_space_{gender}.npz")
        # Both models describe the same kind of people, so each gets half of the variation.
        self.k = np.concatenate([s["gnm"], s["mhr"]]).astype(np.float64) / np.sqrt(2)
        self.slope = self.m.slope(self.k)
        self.std = np.sqrt((self.slope ** 2).sum(0))
        self.index = {n: i for i, n in enumerate(self.m.names)}
        self.grow = {n: s["grow"][i].astype(np.float64) for i, n in enumerate(("arm", "leg", "neck", "head"))}
        jn = [str(x) for x in s["joint_names"]]
        self.jgrow = {n: {j: s["joints"][i][jn.index(j)] for j in ("left_arm", "left_leg", "head")} for i, n in enumerate(("arm", "leg", "neck", "head"))}
        self.start = self.m.value(b["v"])
        self._factor = {}
        self.edges = B.edges(b["f"])
        self._regions()

    def soften(self, x: np.ndarray, reach_m: float) -> np.ndarray:
        """Smooths a field over the skin."""
        if reach_m not in self._factor:
            lap, a = B.laplacian(self.b["v"], self.b["f"]), B.areas(self.b["v"], self.b["f"])
            k = (reach_m / (2 * np.pi)) ** 2
            self._factor[reach_m] = (sla.splu((sp.diags(a) + k * lap + 0.5 * k * k * (lap.T @ sp.diags(1 / a) @ lap)).tocsc()), a)
        lu, a = self._factor[reach_m]
        return lu.solve(x * (a if x.ndim == 1 else a[:, None]))

    def _regions(self) -> None:
        b, v, at = self.b, self.b["v"], self.b["at"]
        self.y, self.z, self.ax = v[:, 1], v[:, 2], np.abs(v[:, 0])

        def along(j0, j1):
            p, q = at[j0], at[j1]
            u = v * [1, 1, 1]
            u = np.stack([np.abs(v[:, 0]), v[:, 1], v[:, 2]], 1)
            return (u - p) @ (q - p) / ((q - p) @ (q - p))

        up, low = along("lbicep_g", "lforearm_g"), along("lforearm_g", "lhand_g")
        th, sh = along("lthigh_g", "lshin_g"), along("lshin_g", "lfoot_g")
        self.on_arm = self.soften(self.m.arm, 0.05).clip(0, 1)
        self.on_leg = B.share(b, "thigh", "shin", "foot", "toe")
        w = B.share(b, "lforearm", "rforearm", "hand", "index", "middle", "ring", "pinky", "thumb")
        self.arm_at = np.where(w > 0.5, 1 + np.maximum(low, 0), np.minimum(up, 1.0))   # 0 shoulder, 1 elbow, 2 wrist
        w = B.share(b, "shin", "foot", "toe")
        self.leg_at = np.where(w > 0.5, 1 + np.maximum(sh, 0), np.minimum(th, 1.0))    # 0 hip, 1 knee, 2 ankle
        hand = self.m.arm * S(1.90, 2.02, self.arm_at)
        foot = self.on_leg * S(1.80, 1.97, self.leg_at)
        # Hands and feet keep their shape in every slider.
        self.free = 1.0 - np.maximum(hand, foot)
        self.neck_y = at["necklwr_g"][1]
        self.face = S(self.neck_y + 0.015, self.neck_y + 0.075, self.y - 0.35 * (self.z - 0.0)) * (self.m.arm < 0.2)
        self.trunk = (1 - self.on_arm)

    def solve(self, goals: dict, tight: float = 1.0, free: tuple = (), hold: float = 0.6) -> np.ndarray:
        """The most ordinary change of shape that reaches `goals` (measure -> centimetres)."""
        w, t = np.zeros(len(self.std)), np.zeros(len(self.std))
        for n, i in self.index.items():
            if n in goals:
                w[i], t[i] = 1.0 / max(0.06 * abs(goals[n]), 0.15), goals[n]
            elif n not in free:
                w[i] = 1.0 / (hold * max(0.35 * self.std[i], 0.25)) * tight
        a = self.slope * w
        z = np.linalg.solve(a @ a.T + np.eye(len(a)), a @ (t * w))
        self.mix = z
        return np.tensordot(z, self.k, 1)

    def by(self, what: np.ndarray, amount: float) -> np.ndarray:
        """The average real change of the whole body that goes with a change of `what` (one number per control)."""
        return np.tensordot(what * amount / (what @ what), self.k, 1)

    def fit(self, d: np.ndarray, measure: str, cm: float) -> np.ndarray:
        """Scales a movement so that one measure changes by exactly `cm`."""
        i = self.index[measure]
        for _ in range(4):
            d = d * cm / (self.m.value(self.b["v"] + d)[i] - self.start[i])
        return d

    def tell(self, name: str, d: np.ndarray) -> str:
        c = self.m.value(self.b["v"] + d) - self.start
        o = np.argsort(-np.abs(c / np.maximum(self.std, 0.8)))[:7]
        return f"  {name:26s} {1000*np.linalg.norm(d, axis=1).max():5.1f} mm  " + " ".join(f"{self.m.names[i]} {c[i]:+.1f}" for i in o)


def ball_at(p, c, near, far) -> np.ndarray:
    return 1 - S(near, far, np.linalg.norm(p - c, axis=1))


def window(x, a, b, c, d) -> np.ndarray:
    """0 below `a`, 1 from `b` to `c`, 0 above `d`, with smooth ends."""
    return S(a, b, x) * (1 - S(c, d, x))


def definition(gender: str) -> np.ndarray:
    """How far the sculpted muscles of a base body stand out from, or sink into, a smoothed copy, in metres."""
    s = _shaper(gender)
    v = s.b["v"]
    x = v - s.soften(v, 0.11)
    x = x - s.soften(x, 0.11)
    h = (s.soften(x, 0.022) * s.b["n"]).sum(1)
    return 0.5 * (h + h[s.b["mirror"]])


_made: dict = {}


def _shaper(gender: str) -> Shaper:
    if gender not in _made:
        _made[gender] = Shaper(gender)
    return _made[gender]


# The change of each tape measure at both ends of each slider, in centimetres, for the female and the male body.
# "main" is the measure that has to land exactly on its goal.
def local_sliders(s: Shaper) -> dict:
    f, y, ax, z, arm, leg = s.female, s.y, s.ax, s.z, s.arm_at, s.leg_at
    trunk = s.trunk
    neck = s.neck_y
    pt = {n: t.points(s.b["v"])[0] for n, t in s.m.point.items()}
    side = np.stack([ax, y, z], 1)

    def ball(c, near, far):
        return 1 - S(near, far, np.linalg.norm(side - c, axis=1))

    front = S(-0.02, 0.06, z)
    back = S(0.03, -0.05, z)
    limb = s.on_arm
    d = {}

    def add(name, region, pos, neg, main, free=(), **k):
        out = []
        for goals in (pos, neg):
            x = s.solve(goals, free=free, **k) * (s.soften(region, 0.03).clip(0, 1) * s.free)[:, None]
            out.append(s.fit(x, main, goals[main]))
        d[f"bipolar:{name}:pos"], d[f"bipolar:{name}:neg"] = out

    # Both neck sliders end in the same slanting line, from under the chin to the back of the skull.
    under_head = 1 - S(neck + 0.050, neck + 0.110, y - 0.35 * z)
    column = S(neck - 0.075, neck + 0.005, y) * under_head * (1 - S(0.085, 0.130, ax)) * trunk
    add("neck_width", column, {"neck": 3.0 if f else 3.6, "trapezius_up": 0.4}, {"neck": -2.0 if f else -3.4, "trapezius_up": -0.3}, "neck")
    # Most of it is the whole neck getting wider around its own axis. A quarter is the average change of real necks.
    p, q = s.b["at"]["necklwr_g"], s.b["at"]["head_g"]
    middle = p[2] + (y - p[1]) * (q[2] - p[2]) / (q[1] - p[1])
    wider = np.stack([s.b["v"][:, 0], 0 * y, z - middle], 1) * s.soften(column, 0.03).clip(0, 1)[:, None]
    for end, cm in (("pos", 3.0 if f else 3.6), ("neg", -2.0 if f else -3.4)):
        d[f"bipolar:neck_width:{end}"] = s.fit(0.25 * d[f"bipolar:neck_width:{end}"] + 0.75 * s.fit(wider, "neck", cm), "neck", cm)
    slope = S(1.30, 1.40, y) * under_head * (1 - S(0.09, 0.19, ax)) * S(0.05, -0.02, z) * trunk
    add("trapezius", slope, {"trapezius_up": 1.0 if f else 1.2, "upper_back_out": 0.5}, {"trapezius_up": -0.7 if f else -0.9, "upper_back_out": -0.3},
        "trapezius_up", free=("neck", "shoulder_width"))
    # The muscle runs from the shoulder up the side of the neck, so it is thickest in the corner between them.
    v, n = s.b["v"], s.b["n"]
    corner = s.soften(((s.soften(v, 0.20) - v) * n).sum(1).clip(0) * slope, 0.03)
    for end, much in (("pos", 1.0), ("neg", -0.45)):
        d[f"bipolar:trapezius:{end}"] = s.fit(d[f"bipolar:trapezius:{end}"] + (much * corner)[:, None] * n, "trapezius_up", {"pos": 1.0 if f else 1.3, "neg": -0.7 if f else -0.9}[end])
    rib = window(y, 1.04, 1.15, 1.34, 1.41) * trunk
    add("torso_width", rib, {"chest_width": 3.0, "lat_width": 3.0, "underbust": 7.0, "waist_width": 1.0},
        {"chest_width": -1.4 if f else -2.2, "lat_width": -1.4 if f else -2.2, "underbust": -2.4 if f else -4.8, "waist_width": -0.4}, "chest_width", free=("chest", "waist", "bust_out"))
    add("chest_depth", rib, {"sternum_out": 1.9, "bust_out": 1.9, "upper_chest_out": 1.3, "chest_back": 1.0, "upper_back_out": 0.9, "underbust": 4.4},
        {"sternum_out": -1.0, "bust_out": -1.0, "upper_chest_out": -0.7, "chest_back": -0.6, "upper_back_out": -0.5, "underbust": -2.0 if f else -3.0}, "sternum_out", free=("chest", "waist", "waist_front"))
    add("torso_vshape", window(y, 1.00, 1.07, 1.37, 1.43) * trunk,
        {"lat_width": 2.0 if f else 2.6, "chest_width": 1.4, "upper_back_out": 0.6, "waist_width": -0.5 if f else -1.2, "waist": -1.2 if f else -3.0},
        {"lat_width": -1.4 if f else -2.6, "chest_width": -0.9 if f else -1.6, "upper_back_out": -0.4, "waist_width": 1.0, "waist": 3.0}, "lat_width", free=("chest", "underbust", "shoulder_width"))
    chest = ball(pt["bust"] + [0, 0.035, 0], 0.075, 0.150) * front * trunk
    add("pectorals", chest, {"bust_out": 0.7, "upper_chest_out": 1.0} if f else {"bust_out": 1.3, "upper_chest_out": 1.1, "sternum_out": 0.3},
        {"bust_out": -0.4, "upper_chest_out": -0.7} if f else {"bust_out": -1.3, "upper_chest_out": -1.1, "sternum_out": -0.3}, "upper_chest_out", free=("chest",))
    add("waist_size", window(y, 0.95, 1.05, 1.13, 1.23) * trunk,
        {"waist": 9.0, "waist_width": 2.6, "waist_front": 1.0, "waist_back": 0.8}, {"waist": -3.0 if f else -6.0, "waist_width": -1.0 if f else -1.9}, "waist", free=("belly", "underbust", "belly_width", "belly_out", "small_of_back"))
    add("stomach_tone", window(y, 0.90, 0.99, 1.09, 1.20) * S(-0.03, 0.05, z) * trunk,
        {"belly_out": -0.9 if f else -1.3, "waist_front": -0.6}, {"belly_out": 4.2, "waist_front": 2.4, "groin_out": 0.9}, "belly_out", free=("belly", "waist"))
    add("flanks", window(y, 0.92, 0.99, 1.07, 1.16) * trunk * S(0.02, 0.10, ax),
        {"belly_width": 3.0, "waist_width": 1.6, "belly": 6.0}, {"belly_width": -1.0 if f else -1.4, "waist_width": -0.5}, "belly_width", free=("waist", "hip_width"))
    hips = window(y, 0.62, 0.84, 0.95, 1.06) * trunk
    add("hip_width", hips, {"hip_width": 2.6, "belly_width": 0.8, "hip": 5.0}, {"hip_width": -1.8 if f else -2.0, "belly_width": -0.5, "hip": -3.5}, "hip_width", free=("thigh_top",))
    add("hip_depth", hips, {"butt_out": 1.0, "groin_out": 1.0, "small_of_back": 0.6, "belly_out": 0.4}, {"butt_out": -0.8, "groin_out": -0.7, "small_of_back": -0.4, "belly_out": -0.2}, "groin_out", free=("hip", "thigh_top"))
    butt = window(y, 0.76, 0.85, 0.95, 1.04) * back * trunk
    add("glute_volume", butt, {"butt_out": 2.4, "hip": 3.5}, {"butt_out": -1.6, "hip": -2.4}, "butt_out", free=("thigh_top",))
    add("glute_lift", butt, {"butt_up": 1.6, "butt_out": 0.2}, {"butt_up": -1.6, "butt_out": -0.2}, "butt_up", free=("thigh_top", "hip"))
    add("shoulder_muscle", limb * window(arm, -0.30, -0.05, 0.25, 0.55) + (1 - limb) * ball(s.b["at"]["lbicep_g"], 0.03, 0.11),
        {"deltoid": 3.2 if f else 3.8, "shoulder_width": 1.6}, {"deltoid": -1.6 if f else -3.8, "shoulder_width": -0.8 if f else -1.6}, "deltoid", free=("upperarm",))
    add("upperarm_muscle", limb * window(arm, 0.05, 0.35, 0.70, 1.02), {"upperarm": 4.0 if f else 4.8}, {"upperarm": -2.2 if f else -5.0}, "upperarm", free=("deltoid", "elbow"))
    add("forearm_muscle", limb * window(arm, 0.80, 1.10, 1.45, 1.85), {"forearm": 2.6 if f else 3.2}, {"forearm": -1.8 if f else -3.2}, "forearm", free=("elbow",))
    legs = 1 - s.on_arm
    add("thigh_muscle", legs * window(leg, -0.05, 0.25, 0.65, 0.98) * S(0.98, 0.86, y),
        {"thigh": 6.0, "thigh_top": 6.0, "thigh_low": 2.2}, {"thigh": -3.6 if f else -5.0, "thigh_top": -3.4 if f else -4.6, "thigh_low": -1.2}, "thigh", free=("hip", "knee"))
    d["bipolar:thigh_muscle:pos"] = s.fit(apart(s, d["bipolar:thigh_muscle:pos"]), "thigh", 6.0)
    add("calf_muscle", legs * window(leg, 0.92, 1.15, 1.45, 1.85), {"calf": 3.8}, {"calf": -2.6 if f else -3.8}, "calf", free=("knee", "ankle"))
    if f:
        cup = ball(pt["bust"], 0.075, 0.125) * front * trunk
        d2 = {}
        add("cupsize", ball(pt["bust"], 0.075, 0.135) * front * trunk, {"bust_out": 3.4, "chest": 7.6}, {"bust_out": -2.2, "chest": -4.5}, "bust_out", hold=0.5)
        add("firmness", cup, {"bust_up": 1.5, "bust_out": 0.2}, {"bust_up": -2.0, "bust_out": -0.2}, "bust_up", hold=0.5)
        for a, c in (("pos", "max"), ("neg", "min")):
            for n in ("cupsize", "firmness"):
                d2[f"macro:{n}:{c}"] = d.pop(f"bipolar:{n}:{a}")
        d.update(d2)
    return d


def skeletal(s: Shaper, bone: str, joint: str, metres: float) -> tuple[np.ndarray, np.ndarray]:
    """The skin and the joint movement when a bone grows until `joint` has moved sideways (or up) by `metres`."""
    axis = 1 if bone == "head" else 0
    j = s.jgrow[bone][joint].copy()
    k = metres / j[axis]
    x = s.grow[bone] * k
    if bone == "leg":
        # GNM also lifts the pelvis. The character's hips stay where the animation puts them.
        x, j = x * [1, 0, 0], j * [1, 0, 0]
    return x, j * k


def body_type(s: Shaper) -> tuple[np.ndarray, dict]:
    """The other approved body, seen on this body's skeleton: same limb lengths, same feet, moved shoulders."""
    b, o = s.b, B.body("male" if s.female else "female")
    d = o["v"] - b["v"]
    shoulder = o["at"]["lbicep_g"] - b["at"]["lbicep_g"]
    v = np.stack([s.ax, s.y, s.z], 1)
    fix = np.zeros_like(v)

    def pull(parts, joints, moves):
        # Along a limb, the other body's joints are brought to this body's joints.
        w = B.share(b, *parts)
        for (j0, j1), (m0, m1) in zip(zip(joints, joints[1:]), zip(moves, moves[1:])):
            p, q = o["at"][j0], o["at"][j1]
            t = ((np.stack([np.abs(o["v"][:, 0]), o["v"][:, 1], o["v"][:, 2]], 1) - p) @ (q - p) / ((q - p) @ (q - p))).clip(0, 1)[:, None]
            seg = B.share(b, j0[:-2]) if j0 != joints[-1] else w
            if j1 == joints[-1]:
                seg = seg + B.share(b, *parts[-1:])
            nonlocal fix
            fix += seg[:, None] * ((1 - t) * m0 + t * m1)

    at, ot = b["at"], o["at"]
    zero = np.zeros(3)
    pull(("lbicep", "rbicep", "lforearm", "rforearm", "hand"), ("lbicep_g", "lforearm_g", "lhand_g"),
         (zero, at["lforearm_g"] + shoulder - ot["lforearm_g"], at["lhand_g"] + shoulder - ot["lhand_g"]))
    fingers = B.share(b, "index", "middle", "ring", "pinky", "thumb", "hand")
    fix = fix * (1 - fingers)[:, None] + fingers[:, None] * (at["lhand_g"] + shoulder - ot["lhand_g"])
    pull(("thigh", "shin", "foot"), ("lthigh_g", "lshin_g", "lfoot_g"), (zero, at["lshin_g"] - ot["lshin_g"], at["lfoot_g"] - ot["lfoot_g"]))
    d = d + fix * np.stack([np.sign(b["v"][:, 0]), np.ones(len(d)), np.ones(len(d))], 1)
    # Hands and feet keep this body's own shape.
    own = s.soften(1 - s.free, 0.02).clip(0, 1)[:, None]
    arm = np.stack([np.sign(b["v"][:, 0]) * shoulder[0], np.full(len(d), shoulder[1]), np.full(len(d), shoulder[2])], 1) * s.m.arm[:, None]
    d = B.symmetric(d * (1 - own) + arm * own)
    return d, shoulder


def apart(s: Shaper, x: np.ndarray) -> np.ndarray:
    """Lets the thighs grow outward, to the front and to the back, but only a little toward each other."""
    side = np.sign(s.b["v"][:, 0])
    leg = s.on_leg * window(s.leg_at, -0.10, 0.10, 0.75, 1.0)
    inward = np.maximum(-side * x[:, 0], 0)
    x = x.copy()
    x[:, 0] += side * s.soften(inward * 0.65 * leg, 0.02)
    return x


def limbs(move: np.ndarray, side: str) -> dict:
    """The arm or leg bones of both sides, all moved by the same amount. `move` is for the left side."""
    chain = {"arm": ("bicep_g", "bicepl_g", "forearm_g", "hand_g"), "leg": ("thigh_g", "shin_g", "foot_g", "toe_g")}[side]
    return {f"{k}{n}": [float(x) for x in np.asarray(move) * ([1, 1, 1] if k == "l" else [-1, 1, 1])] for k in "lr" for n in chain}


def add_bones(a: dict, b: dict) -> dict:
    return {k: (np.asarray(a.get(k, [0, 0, 0])) + np.asarray(b.get(k, [0, 0, 0]))).tolist() for k in {**a, **b}}


TYPE = 0.65


def body_sliders(gender: str) -> tuple[dict, dict]:
    """All channels of one body: name -> movement of the skin, and name -> movement of the bones."""
    s = _shaper(gender)
    f, b = s.female, s.b
    d, bones = local_sliders(s), {}
    n = b["n"]
    keep = s.free[:, None]
    carried = {}

    def carry(name, bone, joint, metres, forward=0.0):
        """Moves the shoulders or the hips of a channel sideways, together with their bones."""
        x, j = skeletal(s, bone, joint, metres)
        if forward:
            x, j = x + (x[:, 0] / (metres * np.sign(b["v"][:, 0] + 1e-9)))[:, None] * [0, 0, forward], j + [0, 0, forward]
        d[name] = d.get(name, 0) + x
        carried[name] = carried.get(name, 0) + x
        bones[name] = add_bones(bones.get(name, {}), limbs(j, "leg" if bone == "leg" else "arm"))
    # Muscle shape: what this body's sculpt has, and for the woman a part of what the male sculpt has.
    own, male = definition(gender), definition("male")
    pt = {k: t.points(b["v"])[0] for k, t in s.m.point.items()}
    side = np.stack([s.ax, s.y, s.z], 1)
    skin = s.free * (1 - s.face)
    if f:
        skin = skin * S(0.075, 0.13, np.linalg.norm(side - pt["bust"], axis=1))
        skin = skin * (1 - 0.8 * window(s.y, 0.76, 0.85, 0.95, 1.04) * S(0.02, -0.04, s.z) * s.trunk)
    skin = s.soften(skin, 0.05).clip(0, 1)

    vol = np.array([(s.m.volume(b["v"] + 0.5 * k) - s.m.volume(b["v"] - 0.5 * k)) for k in s.k])
    fat = s.by(vol, 0.010)
    if f:
        up = {"waist": 23.0, "belly_out": 4.6, "hip": 17.0, "thigh_top": 10.0, "thigh": 7.5, "upperarm": 6.0, "bust_out": 4.4, "sternum_out": 3.4,
              "calf": 3.6, "neck": 3.2, "forearm": 2.4, "ankle": 1.0, "butt_out": 2.4, "shoulder_width": 2.0}
        down = {"waist": -2.6, "hip": -4.0, "thigh_top": -3.0, "thigh": -2.2, "upperarm": -1.2, "bust_out": -0.7, "sternum_out": -0.4, "calf": -1.0, "neck": -0.7}
    else:
        up = {"waist": 27.0, "belly_out": 6.6, "waist_front": 6.0, "hip": 13.0, "thigh_top": 7.5, "thigh": 5.5, "upperarm": 4.5, "bust_out": 1.8, "sternum_out": 3.0, "upper_chest_out": 2.2, "bust_up": -0.3,
              "calf": 2.6, "neck": 4.0, "forearm": 2.0, "ankle": 0.8, "butt_out": 1.6, "shoulder_width": 1.8}
        down = {"waist": -5.0, "hip": -4.5, "thigh_top": -3.5, "thigh": -3.0, "upperarm": -2.5, "bust_out": -0.8, "sternum_out": -0.6, "calf": -1.6, "neck": -1.2}
    i = s.index["waist"]
    for key, goal, soft in (("max", up, 0.62), ("min", down, -0.12)):
        first = fat * goal["waist"] / (s.m.value(b["v"] + fat)[i] - s.start[i])
        got = s.m.value(b["v"] + first) - s.start
        rest = {k: g - got[s.index[k]] for k, g in goal.items()}
        x = first + s.solve({k: g for k, g in rest.items()}, free=tuple(s.index), hold=1.0)
        x = x * keep - (soft * own * skin)[:, None] * n
        if not f and key == "max":
            # Fat fills the fold under the chest muscles.
            fold = ball_at(side, pt["bust"] + [0, -0.035, -0.02], 0.05, 0.13) * skin
            y = b["v"] + x
            x = x + fold[:, None] * (s.soften(y, 0.13) - y - (s.soften(b["v"], 0.13) - b["v"]) * 0.25)
        x = s.soften(x, 0.045) * keep
        d[f"macro:weight:{key}"] = apart(s, x) if key == "max" else x
        print(s.tell(f"macro:weight:{key}", x), f"| {985*(s.m.volume(b['v']+x)-s.m.volume(b['v'])):+.0f} kg")

    if f:
        up = {"upperarm": 4.4, "deltoid": 4.0, "forearm": 2.6, "shoulder_width": 2.4, "lat_width": 2.4, "upper_back_out": 0.8, "trapezius_up": 0.8, "neck": 1.8,
              "thigh": 5.0, "thigh_top": 4.6, "calf": 2.8, "butt_out": 0.9, "waist": 1.5, "belly_out": -0.5}
        down = {"upperarm": -1.2, "deltoid": -1.0, "forearm": -0.8, "shoulder_width": -0.6, "lat_width": -0.7, "thigh": -1.6, "thigh_top": -1.4, "calf": -1.2, "butt_out": -0.5, "neck": -0.5}
        sculpt = {"max": 0.80 * male - 0.2 * own, "min": -0.60 * own}
    else:
        up = {"upperarm": 5.0, "deltoid": 4.2, "forearm": 2.8, "shoulder_width": 2.6, "lat_width": 3.0, "chest": 7.0, "bust_out": 0.8, "upper_chest_out": 1.2, "upper_back_out": 1.0,
              "trapezius_up": 1.0, "neck": 2.6, "thigh": 5.0, "thigh_top": 4.5, "calf": 2.6, "butt_out": 0.8, "waist": 1.5, "belly_out": -0.3}
        down = {"upperarm": -5.5, "deltoid": -5.0, "forearm": -2.8, "shoulder_width": -2.4, "lat_width": -2.8, "chest": -8.0, "bust_out": -1.2, "upper_chest_out": -1.1, "upper_back_out": -0.9,
                "trapezius_up": -0.9, "neck": -2.4, "thigh": -4.0, "thigh_top": -3.6, "calf": -3.0, "butt_out": -0.6, "waist": -1.0}
        sculpt = {"max": 0.40 * own, "min": -0.62 * own}
    for key, goal in (("max", up), ("min", down)):
        x = s.solve(goal, free=("thigh_low", "elbow", "knee", "chest_width", "hip")) * keep * (1 - s.face)[:, None]
        x += (sculpt[key] * skin)[:, None] * n
        d[f"macro:muscle:{key}"] = apart(s, x) if key == "max" else x

    # Age: a softer middle, a flatter seat, thinner legs, a lower bust. The young end is only a little tighter.
    old = {"waist": 5.5, "belly_out": 2.0, "belly_width": 1.4, "butt_out": -1.0, "butt_up": -0.8, "thigh": -1.2, "calf": -0.6, "neck": 0.6, "upper_back_out": 0.6, "shoulder_width": -0.5}
    old.update({"bust_up": -1.4, "bust_out": 0.4} if f else {"bust_up": -0.8, "bust_out": 0.2, "upperarm": -1.0, "deltoid": -1.0})
    x = s.solve(old) * keep * (1 - s.face)[:, None] - (0.40 * own * skin)[:, None] * n
    d["macro:age:max"], d["macro:age:min"] = x, -0.28 * x

    # Frame: the size of the bones, seen at the shoulders, the ribs, the pelvis and the joints.
    for key, k, m in (("max", 1.7, 0.009), ("min", -1.2, -0.007)):
        goal = {"chest_width": 1.5, "lat_width": 1.6, "underbust": 4.5, "sternum_out": 0.7, "chest_back": 0.5, "hip_width": 1.2, "wrist": 0.45, "ankle": 0.9, "knee": 1.2, "elbow": 0.8, "neck": 1.2, "forearm": 0.8, "calf": 0.9}
        x = s.solve({a: c * k for a, c in goal.items()}, free=("chest", "waist", "waist_width", "hip", "belly", "thigh_low")) * keep * (1 - s.face)[:, None]
        d[f"macro:proportions:{key}"] = apart(s, x) if key == "max" else x
        carry(f"macro:proportions:{key}", "arm", "left_arm", m)
        carry(f"macro:proportions:{key}", "leg", "left_leg", 0.4 * m)

    # Skeletal sliders. A heavy or strong person also stands and carries the arms a little wider.
    for key, m in (("pos", 0.012), ("neg", -0.010)):
        carry(f"bipolar:shoulder_width:{key}", "arm", "left_arm", m)
        carry(f"bipolar:hip_width:{key}", "leg", "left_leg", 0.4 * m)
    carry("macro:weight:max", "arm", "left_arm", 0.010, forward=0.006)
    carry("macro:weight:max", "leg", "left_leg", 0.007)
    carry("macro:muscle:max", "arm", "left_arm", 0.004)
    carry("macro:muscle:max", "leg", "left_leg", 0.005)
    carry("bipolar:thigh_muscle:pos", "leg", "left_leg", 0.005)
    for key, m in (("pos", 0.014), ("neg", -0.011)):
        x, j = skeletal(s, "head", "head", m)
        d[f"bipolar:neck_length:{key}"], bones[f"bipolar:neck_length:{key}"] = x, {"head_g": j.tolist()}

    x, shoulder = body_type(s)
    key = "macro:gender:max" if f else "macro:gender:min"
    if not f:
        # A man's body at the female end keeps a flat chest: the bust is filled in from the skin around it.
        r = np.linalg.norm(side - (pt["bust"] + [-0.02, 0.0, -0.01]), axis=1)
        x = fill(s, x, r < 0.135)
        x -= (0.45 * own * skin * ball_at(side, pt["bust"], 0.09, 0.15) / TYPE)[:, None] * n
    # The end of the slider goes this far toward the other body. All the way there is the other character.
    d[key] = slide(s, TYPE * x)
    head = TYPE * (B.body("male" if f else "female")["at"]["head_g"] - b["at"]["head_g"])
    bones[key] = {**limbs(TYPE * shoulder, "arm"), "head_g": head.tolist()}
    # Height is a uniform scale of the whole character. A tall person's head is a little smaller for the body.
    pivot = np.array([0.0, 1.433 if f else 1.438, 0.0])
    for key, m in (("max", -0.035), ("min", 0.035)):
        d[f"macro:height:{key}"] = m * (b["v"] - pivot) * S(pivot[1] + 0.010, pivot[1] + 0.055, s.y)[:, None]
        bones[f"macro:height:{key}"] = {"head_g": (m * (b["at"]["head_g"] - pivot)).tolist()}
    # The lips have triangles of 0.4 mm, so an uneven movement of 0.1 mm there already folds them. They move as one piece.
    mouth = np.linalg.norm(side - [0, s.neck_y + (0.108 if f else 0.127), 0.118], axis=1)
    lips = S(0.035, 0.075, mouth)[:, None]
    for key in d:
        if not key.startswith(("macro:gender", "macro:height", "bipolar:neck_length")):
            d[key] = d[key] * lips + (1 - lips) * d[key][mouth < 0.03].mean(0) * [0, 1, 1]
    d = {k: ease(s, B.symmetric(v)) for k, v in d.items()}
    d.update({k: x * lips for k, x in corrections(s, d, carried).items()})
    return d, bones


# Sliders that make the same place bigger, or thinner. The second name is a channel, or several with one first name.
OVERLAPS = {
    "macro:weight:max": "stomach_tone:neg waist_size:pos flanks:pos hip_width:pos hip_depth:pos glute_volume:pos thigh_muscle:pos cupsize:max torso_width:pos chest_depth:pos "
                        "upperarm_muscle:pos calf_muscle:pos neck_width:pos age:max muscle:max proportions:max",
    "macro:muscle:max": "shoulder_muscle:pos upperarm_muscle:pos forearm_muscle:pos thigh_muscle:pos calf_muscle:pos trapezius:pos neck_width:pos torso_vshape:pos pectorals:pos "
                        "torso_width:pos glute_volume:pos proportions:max gender:max",
    "macro:age:max": "stomach_tone:neg waist_size:pos flanks:pos",
    "bipolar:stomach_tone:neg": "waist_size:pos flanks:pos",
    "bipolar:waist_size:pos": "flanks:pos",
    "bipolar:hip_width:pos": "thigh_muscle:pos glute_volume:pos flanks:pos",
    "bipolar:torso_width:pos": "torso_vshape:pos chest_depth:pos",
    "macro:muscle:min": "weight:min proportions:min shoulder_muscle:neg upperarm_muscle:neg forearm_muscle:neg thigh_muscle:neg calf_muscle:neg neck_width:neg torso_vshape:neg",
    "macro:weight:min": "waist_size:neg thigh_muscle:neg hip_width:neg",
}


def corrections(s: Shaper, d: dict, carried: dict) -> dict:
    """Channels that take a part back when two sliders fill, or empty, the same place.

    Two growths `p` and `q` of the skin add up to `p + q`. A real body that is big for both reasons comes out nearer to
    the root of the sum of their squares, so half of the difference is taken back.
    """
    out = {}
    n = s.b["n"]
    for a, others in OVERLAPS.items():
        for o in others.split():
            b = next((x for x in (f"macro:{o}", f"bipolar:{o}") if x in d), None)
            if a not in d or b is None:
                continue
            p, q = (((d[x] - carried.get(x, 0)) * n).sum(1) for x in (a, b))
            back = np.where(p * q > 0, np.sign(p) * (np.hypot(p, q) - np.abs(p) - np.abs(q)), 0.0)
            back *= 0.8 if o == "cupsize:max" else 0.5
            x = B.symmetric(s.soften(back, 0.03)[:, None] * n) * s.free[:, None]
            x[np.linalg.norm(x, axis=1) < 1e-4] = 0
            if np.abs(x).max() > 1e-3:
                out[bank.corr_name(a, b)] = x
    return out


def slide(s: Shaper, d: np.ndarray) -> np.ndarray:
    """Reaches the same shape as `d`, but with a smooth movement along the skin, so that no texture is pulled.

    The two sculpts place their vertices differently along the skin, which has nothing to do with their shapes.
    """
    b = s.b
    v, f = b["v"], b["f"]
    goal = B.Surface(v + d, f)
    far = s.soften(1 - s.free, 0.02).clip(0, 1)[:, None]
    x = s.soften(d, 0.16)
    x = B.symmetric(x * (1 - far) + d * far)
    for reach in (0.08, 0.04, 0.025, 0.018, 0.018):
        n = B.normals(v + x, f)
        q = goal.closest(v + x, n, 0.4)[0]
        step = ((q - v - x) * n).sum(1).clip(-0.03, 0.03) * (1 - far[:, 0])
        x = B.symmetric(x + s.soften(step, reach)[:, None] * n)
    # The two faces already match point for point.
    face = s.soften(s.face, 0.03).clip(0, 1)[:, None]
    return x * (1 - face) + d * face


def ease(s: Shaper, d: np.ndarray, limit: float = 1.5) -> np.ndarray:
    """Smooths a movement in the few places where it would stretch an edge of the skin close to 1.6 times."""
    v, e = s.b["v"], s.edges
    l0 = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1)
    for i in range(12):
        x = v + d
        r = np.linalg.norm(x[e[:, 0]] - x[e[:, 1]], axis=1) / np.maximum(l0, 1e-6)
        r[l0 < 1e-3] = 0
        if r.max() < limit + 0.05:
            break
        worst = np.zeros(len(v))
        for k in (0, 1):
            np.maximum.at(worst, e[:, k], r)
        w = s.soften((worst > limit).astype(float), 0.03)
        w = np.clip(w * 3, 0, 1)[:, None]
        d = B.symmetric(d * (1 - w) + s.soften(d, 0.05) * w)
    return d


def fill(s: Shaper, x: np.ndarray, hole: np.ndarray) -> np.ndarray:
    """Replaces a movement inside `hole` by the smoothest one that continues the movement around it."""
    lap, a = B.laplacian(s.b["v"], s.b["f"]), B.areas(s.b["v"], s.b["f"])
    q = (lap.T @ sp.diags(1 / a) @ lap).tocsr()
    i, o = np.nonzero(hole)[0], np.nonzero(~hole)[0]
    out = x.copy()
    out[i] = sla.spsolve(q[i][:, i].tocsc(), -(q[i][:, o] @ x[o]))
    return out


def write_ring(gender: str, s: Shaper, d: dict, bones: dict) -> None:
    """What a new head needs to follow the body: the movement of every vertex, and of the neck and head joints."""
    b = s.b
    joints = ("necklwr_g", "neck_tw1_g", "head_g")
    B.HERO.mkdir(parents=True, exist_ok=True)
    tmp = B.HERO / f"body_ring_{gender}.tmp.npz"
    np.savez(tmp, channels=np.array(list(d)), move=np.stack(list(d.values())).astype(np.float32), base=b["v"].astype(np.float32), ring=b["loop"],
             joints=np.array(joints), joint_move=np.array([[bones.get(n, {}).get(j, [0.0, 0.0, 0.0]) for j in joints] for n in d], np.float32))
    os.replace(tmp, B.HERO / f"body_ring_{gender}.npz")


def main():
    for g in sys.argv[1:] or B.GENDERS:
        t = time.time()
        s = _shaper(g)
        d, bones = body_sliders(g)
        for n, x in d.items():
            print(s.tell(n, x))
        B.THREADS = 1  # four slider ends at a time instead
        c = Cloth(s.b["v"] + s.b["held"], s.b["f"], s.b["undw"])
        with ThreadPoolExecutor(4) as pool:
            single = [k for k in d if not k.startswith("corr:")]
            u = dict(zip(single, pool.map(c.follow, [d[k] for k in single])))
            # The cloth of a correction is what the two sliders together still miss.
            pairs = [(k, *bank.corr_parts(k)) for k in d if k.startswith("corr:")]
            both = pool.map(lambda k: c.follow(d[k[0]] + d[k[1]] + d[k[2]]) - u[k[1]] - u[k[2]], pairs)
            u.update(zip([k[0] for k in pairs], both))
        np.savez(B.OUT / f"body_cloth_{g}.npz", **{n: x.astype(np.float32) for n, x in u.items()})
        np.savez(B.OUT / f"body_channels_{g}.npz", base=s.b["v"], bones=json.dumps(bones), **{n: x.astype(np.float32) for n, x in d.items()})
        write_ring(g, s, d, bones)
        print(f"done in {time.time()-t:.0f} s")


if __name__ == "__main__":
    main()
