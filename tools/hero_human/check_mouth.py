"""Finds places where the inside of the mouth or the teeth come through the skin: `python check_mouth.py [female male]`."""
from __future__ import annotations

import sys
from itertools import chain

import numpy as np
from scipy.spatial import cKDTree

import common as c
import expressions as ex


def poses(names: list[str]) -> dict[str, np.ndarray]:
    """Every control alone, the lip shapes, and mixes that faces really make."""
    at = {n: i for i, n in enumerate(names)}
    out = {}

    def put(label, **k):
        w = np.zeros(len(names))
        for n, x in k.items():
            for m in ([n] if n in at else [f"{n}_l", f"{n}_r"] if f"{n}_l" in at else [f"{n}_{s}" for s in ("lb", "lt", "rb", "rt")]):
                w[at[m]] = x
        out[label] = w

    for n in names:
        put(n, **{n: 1.0})
    for i, (_, v) in enumerate(ex.VISEMES):
        out[f"viseme {i}"] = ex.both_sides(v, names)
    mouth = ["lip_corner_puller", "lip_corner_depressor", "lip_stretcher", "lip_pucker", "lip_funneler", "dimpler", "upper_lip_raiser", "lower_lip_depressor", "lip_tightener", "cheek_raiser", "chin_raiser_b"]
    for j in (0.15, 0.35, 0.7, 1.0):
        for n in mouth:
            put(f"jaw {j} + {n}", **{"jaw_drop": j, n: 0.9})
    put("laugh", jaw_drop=0.5, lip_corner_puller=1.0, cheek_raiser=0.9, upper_lip_raiser=0.4)
    put("shout", jaw_drop=1.0, lip_stretcher=0.6, upper_lip_raiser=0.5, lower_lip_depressor=0.6)
    put("sneer", nose_wrinkler=0.9, upper_lip_raiser=0.8, lip_corner_depressor=0.4)
    # `lips_toward` closes the lips over an open jaw. The engine lets it go only half as far with a closed jaw (`face_rig.rs`),
    # so it is checked as far as it can go for each opening.
    for j in (0.15, 0.35, 0.7, 1.0):
        put(f"jaw {j} + lips_toward", jaw_drop=j, lips_toward=1.0)
    # The two muscles that push the lips forward in a W and an "oo", as strong as `PURSES` in `crates/face_act/src/lips.rs` has them.
    for j in (0.15, 0.25, 0.4):
        put(f"jaw {j} + round lips", jaw_drop=j, lip_pucker=0.5, lip_funneler=0.4, lips_toward=0.34)
    for w in out.values():
        w[at["lips_toward"]] = min(w[at["lips_toward"]], 0.5 + 0.8 * w[at["jaw_drop"]])
    return out


def tucks(names: list[str], tuck: dict) -> dict[str, np.ndarray]:
    """The mouth of an F or V, as the engine makes it from the entry `tuck` of a head."""
    at = {n: i for i, n in enumerate(names)}
    out = {}
    for jaw in sorted({0.0, tuck["jaw"] / 2, tuck["jaw"]}):
        w = np.zeros(len(names))
        w[at["jaw_drop"]] = jaw
        w[at["lips_toward"]] = max(0.0, tuck["toward"][0] + tuck["toward"][1] * jaw)
        w[[at["lip_suck_lb"], at["lip_suck_rb"]]] = tuck["suck"]
        w[[at["upper_lip_raiser_l"], at["upper_lip_raiser_r"]]] = np.clip(tuck["lift"][0] + tuck["lift"][1] * jaw, 0, 0.8)
        out[f"F or V with the jaw at {jaw:.2f}"] = w
    return out


class Check:
    """A point has come out when the first thing behind it is the outer skin of the face."""

    def __init__(self) -> None:
        g = c.gnm()
        self.sock = g.group("mouth_sock")
        skin = g.group("skin_exterior") & ~self.sock & ~g.group("eye_sockets")
        top = g.template[g.group("nose_region")][:, 1].mean()
        q = g.quads[np.any((skin | self.sock)[g.quads], axis=1) & np.all((g.template[g.quads][..., 1] < top) & (g.template[g.quads][..., 2] > 0), axis=1)]
        self.outer = np.repeat(np.all(skin[q], axis=1), 2)
        self.f = q[:, [0, 1, 2, 0, 2, 3]].reshape(-1, 3)
        teeth = np.zeros(len(skin), bool)
        for n in ("upper_teeth_and_gums", "lower_teeth_and_gums"):
            teeth |= g.group(n)
        # The rows of the lining that meet the lips belong to the lips.
        edge = np.zeros(len(skin), bool)
        for _ in range(2):
            edge[g.quads[np.any((skin | edge)[g.quads], axis=1)]] = True
        self.inner = np.nonzero(((self.sock & ~edge) | teeth) & (g.template[:, 2] > np.percentile(g.template[teeth][:, 2], 30)))[0]

    def _rays(self, v: np.ndarray):
        """For each inner point: how far the first outer skin behind it is, and the first outer skin in front of it, in mm."""
        t, p = v[self.f], v[self.inner]
        a, e1, e2 = t[:, 0], t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]
        area = e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0]
        ok = np.abs(area) > 1e-12
        # Only triangles whose circle around the middle holds the point can cover it.
        mid = t.mean(1)[:, :2]
        near = cKDTree(p[:, :2]).query_ball_point(mid[ok], np.linalg.norm(t[ok][..., :2] - mid[ok][:, None], axis=2).max(1) + 1e-7)
        i = np.fromiter(chain.from_iterable(near), np.int64)
        k = np.repeat(np.nonzero(ok)[0], np.fromiter(map(len, near), np.int64, len(near)))
        d = p[i, :2] - a[k, :2]
        s = (d[:, 0] * e2[k, 1] - d[:, 1] * e2[k, 0]) / area[k]
        u = (e1[k, 0] * d[:, 1] - e1[k, 1] * d[:, 0]) / area[k]
        depth = p[i, 2] - (a[k, 2] + s * e1[k, 2] + u * e2[k, 2])
        inside = (s >= 0) & (u >= 0) & (s + u <= 1)
        back, front = np.full(len(p), np.inf), np.full(len(p), np.inf)
        on = inside & self.outer[k] & (depth < 0)
        np.minimum.at(front, i[on], -depth[on])
        on = inside & (depth > 1e-5)
        i, k, depth = i[on], k[on], depth[on]
        np.minimum.at(back, i, depth)
        outer = np.zeros(len(p), bool)
        first = depth == back[i]
        # Skin that faces away is the far side of the jaw. A point in front of it is still inside the head.
        outer[i[first]] = self.outer[k[first]] & (area[k[first]] > 0)
        return np.where(outer, back, 0) * 1000, front * 1000

    def outside(self, v: np.ndarray) -> np.ndarray:
        """How far in mm each inner point lies in front of the outer skin. Points behind it get 0."""
        return self._rays(v)[0]

    def depth(self, v: np.ndarray) -> np.ndarray:
        """How far in mm each inner point lies behind the outer skin, below zero when it has come out."""
        out, front = self._rays(v)
        return np.where(out > 0, -out, front)


if __name__ == "__main__":
    import build_head as bh
    import lip_tuck

    k = Check()
    for gender in [a for a in sys.argv[1:] if a[0] != "-"] or c.GENDERS:
        h = bh.Head(gender)
        r, rest, eyes = h.rig, h.unplace(h.placed), h.unplace(h.eyes)
        units = None
        if "--shapes" in sys.argv:
            # Other programs add up straight moves instead of turning bones.
            units = np.stack([r.pose(rest, eyes, h.matrices, w) - rest for w in np.eye(len(r.names))]).reshape(len(r.names), -1)
        rows = {**poses(r.names), **tucks(r.names, lip_tuck.tuck(h))}
        bad = 0
        print(gender, "at rest", round(float(k.outside(rest).max()), 2), "mm", flush=True)
        for label, w in rows.items():
            o = k.outside(r.pose(rest, eyes, h.matrices, w) if units is None else rest + (w @ units).reshape(rest.shape))
            if (o > 0.05).any():
                bad += 1
                n = k.sock[k.inner[o > 0.05]]
                print(f"  {label:32s} {len(n):4d} points, up to {o.max():.1f} mm, {n.sum()} of the lining", flush=True)
        print(gender, f"{bad} of {len(rows)} faces have a point in front of the skin", flush=True)
