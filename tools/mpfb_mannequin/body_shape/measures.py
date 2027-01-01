"""Tape measures on the body mesh.

Every measure is taken at the same skin points for every shape, so it can be compared between shapes and
turned into a slope for the solver.
"""
from __future__ import annotations

import numpy as np
from scipy.spatial import ConvexHull

import base as B


class Tape:
    """A closed tape around a cut through the body: points on mesh edges, in order."""

    def __init__(self, a, b, t):
        self.a, self.b, self.t = a, b, t[:, None]

    def points(self, v):
        return (1 - self.t) * v[..., self.a, :] + self.t * v[..., self.b, :]

    def length(self, v):
        p = self.points(v)
        return np.linalg.norm(np.roll(p, -1, axis=-2) - p, axis=-1).sum(-1)


def cut(b: dict, ok: np.ndarray, at: np.ndarray, along: np.ndarray, hull: bool = True) -> Tape:
    """The tape where the plane through `at` across `along` cuts the skin whose vertices are marked in `ok`."""
    v, e = b["v"], B.edges(b["f"])
    e = e[ok[e].all(1)]
    along = B.unit(np.asarray(along, float))
    s = (v - at) @ along
    e = e[(s[e[:, 0]] < 0) != (s[e[:, 1]] < 0)]
    t = s[e[:, 0]] / (s[e[:, 0]] - s[e[:, 1]])
    p = v[e[:, 0]] + t[:, None] * (v[e[:, 1]] - v[e[:, 0]])
    x = B.unit(np.cross(along, [0.0, 0.31, 0.95]))
    y = np.cross(along, x)
    q = np.stack([(p - at) @ x, (p - at) @ y], 1)
    if hull:
        o = ConvexHull(q).vertices
    else:
        c = q - q.mean(0)
        o = np.argsort(np.arctan2(c[:, 1], c[:, 0]))
    return Tape(e[o, 0], e[o, 1], t[o])


class Measures:
    """All measures of one base body, in centimetres. `value(v)` gives them for any shape of the mesh."""

    def __init__(self, gender: str) -> None:
        self.b = b = B.body(gender)
        v, at = b["v"], b["at"]
        arm = B.share(b, "lbicep", "rbicep", "forearm", "hand", "index", "middle", "ring", "pinky", "thumb")
        self.arm, self.left = arm, v[:, 0] > 0
        head = B.share(b, "head", "jaw")
        trunk = (arm < 0.35) & (head < 0.9)
        self.level = level = {
            "male": dict(shoulders=1.375, chest=1.285, underbust=1.205, waist=1.085, belly=1.035, hip=0.90),
            "female": dict(shoulders=1.365, chest=1.245, underbust=1.165, waist=1.085, belly=1.025, hip=0.90),
        }[gender]
        self.tapes, self.spans = {}, {}
        for n in ("chest", "underbust", "waist", "belly", "hip"):
            self.tapes[n] = cut(b, trunk, np.array([0, level[n], 0]), [0, 1, 0])
        self.tapes["neck"] = cut(b, (head < 0.98) & (arm < 0.05), at["necklwr_g"] + 0.5 * (at["head_g"] - at["necklwr_g"]), at["head_g"] - at["necklwr_g"])
        near = lambda j: v[:, 0] > 0

        def limb(name, parts, j0, j1, t):
            ok = near(0) & (B.share(b, *parts) > 0.5)
            p = at[j0] + t * (at[j1] - at[j0])
            self.tapes[name] = cut(b, ok, p, at[j1] - at[j0])

        limb("thigh_top", ("thigh", "pelvis"), "lthigh_g", "lshin_g", 0.30)
        limb("thigh", ("thigh",), "lthigh_g", "lshin_g", 0.55)
        limb("thigh_low", ("thigh",), "lthigh_g", "lshin_g", 0.82)
        limb("knee", ("thigh", "shin"), "lthigh_g", "lshin_g", 1.0)
        limb("calf", ("shin",), "lshin_g", "lfoot_g", 0.30)
        limb("ankle", ("shin", "foot"), "lshin_g", "lfoot_g", 0.88)
        limb("deltoid", ("lbicep", "collar"), "lbicep_g", "lforearm_g", 0.22)
        limb("upperarm", ("lbicep",), "lbicep_g", "lforearm_g", 0.55)
        limb("elbow", ("lbicep", "lforearm"), "lbicep_g", "lforearm_g", 1.0)
        limb("forearm", ("lforearm",), "lforearm_g", "lhand_g", 0.25)
        limb("wrist", ("lforearm", "lhand"), "lforearm_g", "lhand_g", 0.93)
        # Fixed skin points for widths and depths, taken where a level plane cuts the skin.
        e = B.edges(b["f"])
        e = e[trunk[e].all(1)]

        def spot(y, axis, sign, x=None, tol=0.02):
            h = v[e, 1] - y
            k = np.nonzero((h[:, 0] < 0) != (h[:, 1] < 0))[0]
            t = h[k, 0] / (h[k, 0] - h[k, 1])
            q = v[e[k, 0]] + t[:, None] * (v[e[k, 1]] - v[e[k, 0]])
            s = sign * q[:, axis] - (0 if x is None else 50.0 * np.maximum(np.abs(q[:, 0] - x) - tol, 0))
            i = int(np.argmax(np.where(q[:, 0] > -0.012, s, -9.0)))
            return Tape(e[k[i], :1], e[k[i], 1:], t[i:i + 1])

        p = self.point = {}
        for n in ("chest", "waist", "belly", "hip"):
            p[n + "_side"] = spot(level[n], 0, 1)
            p[n + "_front"] = spot(level[n], 2, 1, 0.0)
            p[n + "_back"] = spot(level[n], 2, -1, 0.0 if n != "hip" else 0.08)
        p["bust"] = max((spot(level["chest"] + h, 2, 1, 0.085, 0.045) for h in np.arange(-0.04, 0.05, 0.01)), key=lambda q: q.points(v)[0, 2])
        p["lat"] = spot(1.28, 0, 1)
        p["trapezius"] = max((spot(h, 2, -1, 0.075, 0.006) for h in np.arange(1.38, 1.50, 0.004)), key=lambda q: q.points(v)[0, 1] - 50 * abs(q.points(v)[0, 0] - 0.075))
        p["upper_chest"] = spot(1.35, 2, 1, 0.07)
        p["upper_back"] = spot(1.33, 2, -1, 0.08)
        e = B.edges(b["f"])
        e = e[(B.share(b, "lbicep", "collar", "torsoupr")[e] > 0.6).all(1)]
        p["shoulder"] = spot(level["shoulders"], 0, 1)
        # (name, point, axis, factor): a movement of one skin point, or both sides together.
        self.places = {
            "shoulder_width": ("shoulder", 0, 2.0), "chest_width": ("chest_side", 0, 2.0), "lat_width": ("lat", 0, 2.0),
            "waist_width": ("waist_side", 0, 2.0), "belly_width": ("belly_side", 0, 2.0), "hip_width": ("hip_side", 0, 2.0),
            "bust_out": ("bust", 2, 1.0), "bust_up": ("bust", 1, 1.0), "sternum_out": ("chest_front", 2, 1.0), "waist_front": ("waist_front", 2, 1.0),
            "belly_out": ("belly_front", 2, 1.0), "groin_out": ("hip_front", 2, 1.0), "chest_back": ("chest_back", 2, -1.0),
            "waist_back": ("waist_back", 2, -1.0), "small_of_back": ("belly_back", 2, -1.0), "butt_out": ("hip_back", 2, -1.0), "butt_up": ("hip_back", 1, 1.0),
            "trapezius_up": ("trapezius", 1, 1.0), "upper_chest_out": ("upper_chest", 2, 1.0), "upper_back_out": ("upper_back", 2, -1.0),
        }
        self.names = list(self.tapes) + list(self.places)

    def value(self, v: np.ndarray) -> np.ndarray:
        t = [x.length(v) for x in self.tapes.values()]
        p = [self.point[n].points(v)[..., 0, ax] * k for n, ax, k in self.places.values()]
        return 100 * np.stack(t + p, -1)

    def slope(self, d: np.ndarray, step: float = 0.5) -> np.ndarray:
        """How much each measure changes for each movement in `d` (movements, vertices, 3)."""
        v = self.b["v"]
        return np.array([(self.value(v + step * x) - self.value(v - step * x)) / (2 * step) for x in d])

    def volume(self, v: np.ndarray) -> float:
        f = self.b["f"]
        return float(np.einsum("ij,ij->i", v[f[:, 0]], np.cross(v[f[:, 1]], v[f[:, 2]])).sum() / 6)


if __name__ == "__main__":
    for g in B.GENDERS:
        m = Measures(g)
        s = np.load(B.OUT / f"shape_space_{g}.npz")
        k = np.concatenate([s["gnm"], s["mhr"]]) / np.sqrt(2)
        J = m.slope(k)
        std = np.sqrt((J ** 2).sum(0))
        base = m.value(m.b["v"])
        vol = m.volume(m.b["v"])
        print(f"\n{g}: volume {1000*vol:.1f} litres, about {985*vol:.0f} kg")
        for n, x, y in zip(m.names, base, std):
            print(f"  {n:16s} {x:7.1f} cm   varies by {y:4.1f} between people (one standard deviation)")
        t = np.arange(0.86, 1.42, 0.03)
        ok = (m.arm < 0.35)
        print("  girth by height:", " ".join(f"{h:.2f}:{100*cut(m.b, ok, np.array([0, h, 0]), [0, 1, 0]).length(m.b['v']):.0f}" for h in t))
