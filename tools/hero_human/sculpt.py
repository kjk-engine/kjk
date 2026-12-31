"""Small changes of a face by hand, for what the sliders cannot reach: `"sculpt"` in a character file.

The sliders only move a face the way real people differ, and a trait such as a slim tip of the nose comes with other traits. These changes are
soft and local instead. Each entry of the list is one of these:

    {"at": "l33", "move": [0, -1.2, 0.4], "near": 4, "far": 14}
        moves the skin around a place of `face_measures.py`, or around a point such as [11.5, 260, 133]. A place on the left moves its mirror image as well, and x points outward.
    {"narrow": 0.94, "y": [186, 200, 232, 262], "z": [20, 45]}
        scales the width between two heights: nothing below the first and above the last number, all of it between the two in the middle. The skin
        behind the first number of `z` stays, and the skin in front of the second one gets all of it. `x` limits it to the middle of the face.

    {"under_eye": 0.5, "to": 13, "fill": 0.4}
        flattens the small bag under the eye and the furrow below it, which light from above turns into a dark stripe. 1 leaves a straight surface from
        the lashes to `to` millimetres below them, and 0 changes nothing. `fill` lifts the furrow by so many millimetres more.

All numbers are millimetres on the average head (`Gnm.template`), so a change means the same place on every face. The lids stay on the eyeballs, and
the teeth move in one piece.
"""
from __future__ import annotations

import numpy as np

import common as c
import face_measures as ms


def _around(spec: dict, rest: np.ndarray, places: dict) -> np.ndarray:
    d = np.zeros_like(rest)
    at = places[spec["at"]] if isinstance(spec["at"], str) else np.asarray(spec["at"], np.float64)
    move = np.asarray(spec["move"], np.float64)
    middle = abs(at[0]) < 1.0
    for side in (1, -1) if not middle else (0,):
        p = at if middle else np.array([side * abs(at[0]), at[1], at[2]])
        near = 1 - c.smoothstep(spec.get("near", 2.0), spec["far"], np.linalg.norm((rest - p) / np.asarray(spec.get("shape", (1, 1, 1))), axis=1))
        d += near[:, None] * move * (1 if middle else np.array([side, 1, 1]))
    return d


def _narrow(spec: dict, rest: np.ndarray, v: np.ndarray) -> np.ndarray:
    a, b, e, f = spec["y"]
    y = rest[:, 1]
    w = c.smoothstep(a, b, y) * (1 - c.smoothstep(e, f, y))
    if "z" in spec:
        w = w * c.smoothstep(*spec["z"], rest[:, 2])
    if "x" in spec:
        w = w * (1 - c.smoothstep(*spec["x"], np.abs(rest[:, 0])))
    out = np.zeros_like(rest)
    out[:, 0] = v[:, 0] * (spec["narrow"] - 1) * w
    return out


def _under_eye(spec: dict, v: np.ndarray) -> np.ndarray:
    """What flattens the skin below the left eye, for the points `v` in millimetres."""
    from scipy.sparse import csr_matrix
    from scipy.sparse.linalg import spsolve

    import expressions as ex

    g = c.gnm()
    rim = v[ex.lid_ring("l")]
    a, b = np.argsort(rim[:, 0])[[0, -1]]
    lo, hi = sorted((a, b))
    lower = min((rim[lo : hi + 1], np.concatenate([rim[hi:], rim[: lo + 1]])), key=lambda r: r[:, 1].mean())
    lower = lower[np.argsort(lower[:, 0])]
    down = np.interp(v[:, 0], lower[:, 0], lower[:, 1]) - v[:, 1]
    along = (v[:, 0] - lower[0, 0]) / (lower[-1, 0] - lower[0, 0])
    to = spec.get("to", 13.0)
    inside = g.group("skin_exterior") & (down > 1.6) & (down < to) & (along > -0.12) & (along < 1.35) & (v[:, 2] > lower[:, 2].min() - 6)
    k = np.nonzero(inside)[0]
    normal = c.smooth_normals(v, np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]]))
    q = g.quads[np.any(inside[g.quads], axis=1)]
    e = np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)])
    e = np.unique(np.concatenate([e, e[:, ::-1]]), axis=0)
    # The furrow would tilt the directions, so the whole patch moves along its middle direction, blended with the round shape of the face.
    n = 0.6 * normal[k].mean(0) + 0.4 * normal
    n /= np.linalg.norm(n, axis=1, keepdims=True)
    at = np.full(len(v), -1)
    at[k] = np.arange(len(k))
    e = e[at[e[:, 0]] >= 0]
    i, j = e.T
    w = 1 / np.linalg.norm(v[i] - v[j], axis=1)
    # Every point goes to the middle of its neighbours. The points around the patch stay.
    into = at[j] >= 0
    m = csr_matrix((np.r_[w, -(w * (n[i] * n[j]).sum(1))[into]], (np.r_[at[i], at[i][into]], np.r_[at[i], at[j][into]])), shape=(len(k), len(k)))
    h = np.zeros(len(v))
    h[k] = spsolve(m.tocsc(), np.bincount(at[i], w * ((v[j] - v[i]) * n[i]).sum(1), len(k)))
    edge = c.smoothstep(1.6, 3.2, down) * (1 - c.smoothstep(to - 3, to, down)) * c.smoothstep(-0.12, 0.12, along) * (1 - c.smoothstep(1.0, 1.35, along)) * inside
    more = np.exp(-(((down - 0.45 * to) / (0.24 * to)) ** 2)) * spec.get("fill", 0.0)
    return n * ((spec["under_eye"] * h + more) * edge)[:, None]


def moves(sculpt: list[dict], v: np.ndarray, eyes: np.ndarray):
    """What the list adds to the points `v` and the centres of the eyes, all in the space of the head model and in metres."""
    g = c.gnm()
    rest, mm = g.template * 1000.0, v * 1000.0
    names, _, _ = ms.places()
    places = dict(zip(names, ms.place_matrix(rest)))
    bags = [s for s in sculpt if "under_eye" in s]
    d = sum((_narrow(s, rest, mm) if "narrow" in s else _around(s, rest, places) for s in sculpt if s not in bags), np.zeros_like(rest)) / 1000.0
    d = 0.5 * (d + d[g.mirror] * [-1, 1, 1])
    from face_sliders import LidLay
    from neck import tube_rows

    # The rows at the bottom of the neck belong to the body.
    for r, row in enumerate(tube_rows()):
        d[row] *= c.smoothstep(4, 22, np.array(float(r)))
    lids = LidLay(v, eyes)
    eye_moves = lids.eye_moves(d)
    d = lids.lay(d, eye_moves)
    for s in bags:
        # After the lids are in place, because these points keep more than the thickness of the lid between them and the eyeball.
        m = _under_eye(s, (v + d) * 1000.0) / 1000.0
        d += m + m[g.mirror] * [-1, 1, 1]
    for k, side in enumerate(("left_eye", "right_eye")):
        d[g.group(side) & g.group("eyes")] = eye_moves[k]
    inside = g.group("upper_teeth_and_gums") | g.group("lower_teeth_and_gums") | g.group("tongue")
    d[inside] = 0.5 * (d[g.group("upper_lip")].mean(0) + d[g.group("lower_lip")].mean(0)) * [0, 1, 1]
    return d, eye_moves
