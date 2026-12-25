"""The face's movement: 68 named controls, and how a combination of them moves every point of the head.

The controls are the OpenXR face tracking set that comes with GNM. The muscles in `muscles.py` replace three of them with movements
that were measured on real faces. Most controls move points along straight lines.
The eyelids travel over the eyeball, and the jaw turns around its joint, so both are treated as turns.
"""
from __future__ import annotations

import copy
from functools import lru_cache

import numpy as np

import common as c
import muscles

LIDS = {
    "l": ("eyes_closed_l", "eyes_look_down_l", "eyes_look_up_l", "upper_lid_raiser_l", "lid_tightener_l", "cheek_raiser_l", "eyes_look_left_l", "eyes_look_right_l", "lip_corner_puller_l", "nose_wrinkler_l"),
    "r": ("eyes_closed_r", "eyes_look_down_r", "eyes_look_up_r", "upper_lid_raiser_r", "lid_tightener_r", "cheek_raiser_r", "eyes_look_left_r", "eyes_look_right_r", "lip_corner_puller_r", "nose_wrinkler_r"),
}


# The two mixes of muscles that narrow the eyes most in the engine's emotions, a grin and a shy smile that looks down.
NARROWEST = (
    {"lip_corner_puller": 0.96, "cheek_raiser": 0.8, "nose_wrinkler": 0.12, "lid_tightener": 0.2},
    {"lip_corner_puller": 0.75, "cheek_raiser": 0.4, "nose_wrinkler": 0.12, "lid_tightener": 0.06, "eyes_look_down": 0.5},
)
# How far (metres) the lids stay apart in them.
LEAST_OPEN = 0.0003


def rotation(w: np.ndarray) -> np.ndarray:
    """Rotation matrices from rotation vectors `(..., 3)`."""
    a = np.linalg.norm(w, axis=-1, keepdims=True)
    k = w / np.maximum(a, 1e-12)
    a = a[..., None]
    z = np.zeros_like(k[..., 0])
    s = np.stack([z, -k[..., 2], k[..., 1], k[..., 2], z, -k[..., 0], -k[..., 1], k[..., 0], z], -1).reshape(*k.shape[:-1], 3, 3)
    return np.eye(3) + np.sin(a) * s + (1 - np.cos(a)) * (s @ s)


def turn_vector(r: np.ndarray) -> np.ndarray:
    """Rotation vectors from rotation matrices (turns below 180 degrees)."""
    v = np.stack([r[..., 2, 1] - r[..., 1, 2], r[..., 0, 2] - r[..., 2, 0], r[..., 1, 0] - r[..., 0, 1]], -1)
    s = 0.5 * np.linalg.norm(v, axis=-1)
    a = np.arctan2(s, 0.5 * (np.trace(r, axis1=-2, axis2=-1) - 1))
    return v * (np.where(s > 1e-9, a / np.maximum(2 * s, 1e-12), 0.5))[..., None]


# The 16 mouth shapes of KOTOR's lip sync files, as control weights. Left and right get the same weight.
VISEMES = [
    ("neutral", {}),
    ("EE", {"jaw_drop": 0.10, "lip_stretcher": 0.35, "lip_corner_puller": 0.22, "upper_lip_raiser": 0.15, "lower_lip_depressor": 0.35}),
    ("EH", {"jaw_drop": 0.26, "lip_stretcher": 0.22, "upper_lip_raiser": 0.12, "lower_lip_depressor": 0.25}),
    ("AH", {"jaw_drop": 0.48, "lip_stretcher": 0.08, "upper_lip_raiser": 0.10, "lower_lip_depressor": 0.15}),
    ("OH", {"jaw_drop": 0.36, "lip_funneler_t": 0.38, "lip_funneler_b": 0.38, "lip_pucker": 0.25}),
    ("OOH", {"jaw_drop": 0.12, "lip_pucker": 0.62, "lip_funneler_t": 0.28, "lip_funneler_b": 0.28}),
    ("Y", {"jaw_drop": 0.12, "lip_stretcher": 0.25, "lip_corner_puller": 0.12, "lower_lip_depressor": 0.25}),
    ("STS", {"jaw_drop": 0.03, "lip_stretcher": 0.25, "upper_lip_raiser": 0.18, "lower_lip_depressor": 0.42}),
    ("FV", {"jaw_drop": 0.10, "lip_suck_b": 0.55, "upper_lip_raiser": 0.28}),
    ("NG", {"jaw_drop": 0.18, "lip_stretcher": 0.12, "lower_lip_depressor": 0.18, "tongue_up": 0.20}),
    ("TH", {"jaw_drop": 0.16, "lower_lip_depressor": 0.22, "upper_lip_raiser": 0.10, "tongue_out": 0.22}),
    ("MPB", {"lip_pressor": 0.45, "lip_tightener": 0.15}),
    ("TD", {"jaw_drop": 0.11, "lip_stretcher": 0.12, "lower_lip_depressor": 0.30, "upper_lip_raiser": 0.10, "tongue_up": 0.18}),
    ("SH", {"jaw_drop": 0.05, "lip_funneler_t": 0.45, "lip_funneler_b": 0.45, "lip_pucker": 0.15, "lower_lip_depressor": 0.12}),
    ("L", {"jaw_drop": 0.24, "lip_stretcher": 0.10, "lower_lip_depressor": 0.18, "tongue_up": 0.32}),
    ("KG", {"jaw_drop": 0.20, "lip_stretcher": 0.14, "upper_lip_raiser": 0.08, "lower_lip_depressor": 0.18}),
]


def other_side(name: str) -> str:
    """The name of the mirrored control."""
    swap = {"left": "right", "right": "left", "l": "r", "r": "l", "lb": "rb", "rb": "lb", "lt": "rt", "rt": "lt"}
    return "_".join(swap.get(p, p) if i or name.startswith(("left", "right")) else p for i, p in enumerate(name.split("_")))


def both_sides(weights: dict, names: list[str]) -> np.ndarray:
    """Turns weights such as `lip_pucker` or `lip_suck_b` into weights for both sides."""
    w = np.zeros(len(names))
    for n, x in weights.items():
        hit = [k for k in (n, f"{n}_l", f"{n}_r") if k in names]
        if not hit:
            stem, part = n.rsplit("_", 1)
            hit = [k for k in (f"{stem}_l{part}", f"{stem}_r{part}") if k in names]
        if not hit:
            raise KeyError(n)
        w[[names.index(k) for k in hit]] = x
    return w


# The eyeball: its radius and the height of the cornea above it, by the angle from the direction of view.
EYE_RADIUS = 0.0146
_BULGE_AT = np.radians([0, 8, 15.5, 19.8, 22.7, 27.2, 33, 180])
_BULGE = np.array([1.58, 1.40, 0.90, 0.50, 0.28, 0.05, 0.0, 0.0]) * 1e-3
# GNM's cornea stands out more than a real one. The built eye uses this share of it.
BULGE_SHARE = 0.72
# How much of the closing movement belongs to looking down.
LID_FOLLOWS = 0.33


def eye_bulge(angle: np.ndarray) -> np.ndarray:
    return BULGE_SHARE * np.interp(angle, _BULGE_AT, _BULGE)


def lid_room(q: np.ndarray, sweep: float = np.radians(16)) -> np.ndarray:
    """How far the lids must stay from the eyeball's centre in the direction of `q`.

    The cornea may look up to `sweep` to either side while the lid passes over it.
    """
    r = np.maximum(np.linalg.norm(q, axis=1), 1e-9)
    x, y = np.arctan2(q[:, 0], q[:, 2]), np.arcsin(np.clip(q[:, 1] / r, -1, 1))
    x = np.sign(x) * np.maximum(np.abs(x) - sweep, 0)
    return EYE_RADIUS + eye_bulge(np.hypot(x, y))


@lru_cache(maxsize=2)
def lid_ring(side: str) -> np.ndarray:
    """The 40 points of the lid edge that touch the eyeball, in order around the opening."""
    g = c.gnm()
    m = g.group("skin_exterior")
    f = g.quads[np.all(m[g.quads], axis=1)]
    e = {(a[k], a[(k + 1) % 4]) for a in f.tolist() for k in range(4)}
    step = {a: b for a, b in e if (b, a) not in e}
    eye = g.joints[2 if side == "l" else 3]
    ring = [min(step, key=lambda i: np.linalg.norm(g.template[i] - eye))]
    while step[ring[-1]] != ring[0]:
        ring.append(step[ring[-1]])
    return np.asarray(ring)


@lru_cache(maxsize=1)
def lid_levels() -> np.ndarray:
    """For each point of the head, how many steps it is away from the lid edge that touches the eyeball. 9 means 9 or more.

    Steps 0 to 2.5 are the wet rim of the lid, about 2 mm wide. The lashes grow at step 2.5.
    """
    g = c.gnm()
    m = g.group("skin_exterior")
    near = {}
    for a in g.quads[np.all(m[g.quads], axis=1)].tolist():
        for k in range(4):
            near.setdefault(a[k], set()).add(a[(k + 1) % 4])
            near.setdefault(a[(k + 1) % 4], set()).add(a[k])
    out = np.full(len(g.template), 9)
    now = set(np.r_[lid_ring("l"), lid_ring("r")].tolist())
    for step in range(9):
        out[list(now)] = step
        now = {j for i in now for j in near[i] if out[j] == 9}
    return out


@lru_cache(maxsize=2)
def lid_frame(side: str) -> tuple[np.ndarray, np.ndarray]:
    """For each point of the head, its place along the lids of one eye: 0 at the inner corner to 1 at the outer, and 1 above or 0 below."""
    t = c.gnm().template
    r = t[lid_ring(side)]
    x = r[:, 0] * (1 if side == "l" else -1)
    inner, outer = r[x.argmin()], r[x.argmax()]
    along = (outer - inner)[:2]
    s = ((t[:, :2] - inner[:2]) @ along) / (along @ along)
    return s, (t[:, 1] > inner[1] + np.clip(s, 0, 1) * (outer - inner)[1]).astype(np.float64)


@lru_cache(maxsize=4)
def lid_line(side: str, step: int) -> tuple[np.ndarray, np.ndarray]:
    """The line `step` steps out from the lid edge, beside each point of `lid_ring`: two points of the head and their shares."""
    g = c.gnm()
    ring = lid_ring(side)
    middle = 0.5 * (g.template[ring].min(0) + g.template[ring].max(0))[:2]
    turn = lambda ids: np.arctan2(*(g.template[ids][:, :2] - middle).T[::-1])  # noqa: E731
    ids = np.nonzero((lid_levels() == step) & (np.sign(g.template[:, 0]) == np.sign(middle[0])))[0]
    ids = ids[np.argsort(turn(ids))]
    at = turn(ids)
    k = np.searchsorted(at, turn(ring)) % len(ids)
    a, b = ids[k - 1], ids[k]
    gap = lambda p, q: (p - q) % (2 * np.pi)  # noqa: E731
    w = np.clip(gap(turn(ring), turn(a)) / np.maximum(gap(turn(b), turn(a)), 1e-9), 0, 1)
    return np.stack([a, b], 1), np.stack([1 - w, w], 1)


@lru_cache(maxsize=2)
def lid_halves(side: str) -> tuple[np.ndarray, np.ndarray]:
    """The places in `lid_ring` that belong to the lower and to the upper lid. Both hold the two corners."""
    p = c.gnm().template[lid_ring(side)]
    lo, hi = sorted(np.argsort(p[:, 0])[[0, -1]])
    n = np.arange(len(p))
    parts = [n[lo : hi + 1], np.r_[n[hi:], n[: lo + 1]]]
    parts.sort(key=lambda k: p[k][:, 1].mean())
    return parts[0], parts[1]


def rim_lines(side: str) -> list[tuple[np.ndarray, np.ndarray]]:
    """Three lines along the wet rim of the lids, as `lid_line` gives them. The first one is the edge that touches the eyeball."""
    ring = lid_ring(side)
    return [(ring[:, None], np.ones((len(ring), 1))), lid_line(side, 1), lid_line(side, 2)]


def _between(at: np.ndarray, x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """`np.interp` for many lines at once: the height at `at` of each line through the points `x`, `y`."""
    o = np.argsort(x, -1)
    x, y = np.take_along_axis(x, o, -1), np.take_along_axis(y, o, -1)
    k = np.clip((x[..., None, :] <= at[..., None]).sum(-1), 1, x.shape[-1] - 1)
    x0, x1, y0, y1 = (np.take_along_axis(v, i, -1) for v in (x, y) for i in (k - 1, k))
    return y0 + (y1 - y0) * np.clip((at - x0) / np.maximum(x1 - x0, 1e-12), 0, 1)


def rim_gap(points: np.ndarray, centre: np.ndarray, side: str, lines=None) -> np.ndarray:
    """The angle between the lids, seen from the eye's centre, at each point of the upper lid's edge. Negative values overlap.

    A lid is about 2 mm thick, and its rim bulges. So the lids touch first somewhere on their rims, not where they lie on the eyeball.
    `points` may hold many heads: `(..., points, 3)`. `lines` are `rim_lines` for a head that holds only some of the points.
    """
    lower, upper = lid_halves(side)
    gaps = []
    for a, w in lines or rim_lines(side):
        q = (points[..., a, :] * w[..., None]).sum(-2) - centre
        x, y = np.arctan2(q[..., 0], q[..., 2]), np.arcsin(np.clip(q[..., 1] / np.linalg.norm(q, axis=-1), -1, 1))
        gaps.append(y[..., upper] - _between(x[..., upper], x[..., lower], y[..., lower]))
    # Near the corners the lines around the opening run together, so only the edge itself counts there.
    share = c.smoothstep(0.0, 4.0, np.minimum(np.arange(len(upper)), np.arange(len(upper))[::-1]).astype(float))
    return gaps[0] + (np.min(gaps, 0) - gaps[0]) * share


def lid_gap(points: np.ndarray, centre: np.ndarray, side: str, lines=None) -> np.ndarray:
    """The distance between the upper and the lower lid edge along the opening, in the unit of `points`. Negative values overlap."""
    edge = (lines or rim_lines(side))[0][0][lid_halves(side)[1], 0]
    r = np.linalg.norm(points[..., edge, :] - centre, axis=-1)
    return (rim_gap(points, centre, side, lines) * r)[..., 1:-1]


@lru_cache(maxsize=1)
def _controls() -> tuple[list[str], np.ndarray]:
    """The names of the face controls and how each of them moves the points. Left and right are exact mirror images of each other."""
    g = c.gnm()
    d = np.load(c.SOURCES / "cache/v4_0/gnm_openxr_head.npz", allow_pickle=True)
    names = [str(n) for n in d["expression_names"]]
    basis = d["expression_basis"].astype(np.float64)
    share = muscles.side_share(g.template[:, 0])[:, None]
    for n, v in muscles.fields().items():
        basis[names.index(f"{n}_l")], basis[names.index(f"{n}_r")] = v * share, v * (1 - share)
    twin = [names.index(other_side(n)) for n in names]
    return names, 0.5 * (basis + basis[twin][:, g.mirror] * [-1, 1, 1])


class Face:
    """The moving face on one resting shape."""

    def __init__(self, rest: np.ndarray, eye_centres: np.ndarray, overlap: float = 0.00012) -> None:
        g = c.gnm()
        self.names, basis = _controls()
        self.basis = basis.copy()
        self.rest = rest
        self.eyes = eye_centres
        self.at = {n: i for i, n in enumerate(self.names)}
        self._close_lids(overlap)
        # In life, the upper lid follows the eye almost fully when it looks down, so no white shows above the iris.
        # The scans' own movement is only half of that. The rest is a part of the movement that closes the eye.
        for side in "lr":
            self.basis[self.at[f"eyes_look_down_{side}"]] += LID_FOLLOWS * self.basis[self.at[f"eyes_closed_{side}"]]
        self._keep_open()
        # The jaw's turn at full opening, from the lower teeth.
        t = np.nonzero(g.group("lower_teeth_and_gums") & g.group("teeth"))[0]
        self.jaw = {}
        for n in ("jaw_drop", "jaw_sideways_left", "jaw_sideways_right", "jaw_thrust"):
            _, r, m = c.similarity(rest[t], rest[t] + self.basis[self.at[n]][t])
            self.jaw[n] = (turn_vector(r), m)
        w, m = self.jaw["jaw_drop"]
        # The point on the middle plane that the opening turn moves least is the jaw's joint.
        a = rotation(w) - np.eye(3)
        self.hinge = np.linalg.lstsq(np.vstack([a, [1e3, 0, 0]]), np.r_[-m, 0], rcond=None)[0]

    def _close_lids(self, overlap: float):
        """Makes the upper lid meet the lower lid exactly when an eye is closed."""
        g = c.gnm()
        skin = np.nonzero(g.group("skin"))[0]
        for side, centre in zip(("l", "r"), self.eyes):
            i = self.at[f"eyes_closed_{side}"]
            ring = lid_ring(side)
            for _ in range(3):
                e = self.basis[i]
                p = self.rest - centre
                q = p + e
                r = np.linalg.norm(q, axis=1)
                # Places on the eyeball as degrees to the side and up.
                x, y = np.arctan2(q[:, 0], q[:, 2]), np.arcsin(np.clip(q[:, 1] / np.maximum(r, 1e-9), -1, 1))
                upper = ring[lid_halves(side)[1]]
                gap = rim_gap(self.rest + e, centre, side) + overlap / 0.015
                # Both ends of the opening stay closed as they are.
                gap[[0, -1]] = 0
                u = np.argsort(x[upper])
                size = np.linalg.norm(e[upper], axis=1)
                near = skin[(r[skin] < 0.026) & (np.linalg.norm(e[skin], axis=1) > 1e-4)]
                # Only the upper lid moves further, each point by its share of the lid's movement.
                share = np.linalg.norm(e[near], axis=1) / np.maximum(np.interp(x[near], x[upper][u], size[u]), 2e-3)
                share = np.clip(share, 0, 1) * (e[near][:, 1] < 0)
                turn = -np.interp(x[near], x[upper][u], gap[u]) * share
                up = np.stack([-np.sin(y[near]) * np.sin(x[near]), np.cos(y[near]), -np.sin(y[near]) * np.cos(x[near])], 1)
                self.basis[i][near] += up * (turn * r[near])[:, None]

    def _keep_open(self):
        """Lets the muscles that narrow the eyes move the lids of a narrow eye less, so the lids do not go through each other.

        A strong smile brings the lids of any eye about 4 mm closer. That is more than a very narrow eye is open.
        """
        skin = np.nonzero(c.gnm().group("skin"))[0]
        for side, centre in zip("lr", self.eyes):
            lines = rim_lines(side)
            ids = np.unique(np.concatenate([a.ravel() for a, _ in lines]))
            at = np.full(len(self.rest), -1)
            at[ids] = np.arange(len(ids))
            lines = [(at[a], k) for a, k in lines]
            upper = self.rest[lid_ring(side)[lid_halves(side)[1]][1:-1]] - centre
            to_side = np.arctan2(upper[:, 0], upper[:, 2])
            order = np.argsort(to_side)
            near = skin[np.linalg.norm(self.rest[skin] - centre, axis=1) < 0.05]
            far = np.linalg.norm(self.rest[near][:, None] - self.rest[lid_ring(side)][None], axis=2).min(1)
            fade = 1.0 - c.smoothstep(0.003, 0.03, far)
            p = self.rest[near] - centre
            across = np.arctan2(p[:, 0], p[:, 2])
            opening = lid_gap(self.rest[ids], centre, side, lines)
            for _ in range(4):
                part = self.only(ids)
                left = np.min([lid_gap(part.pose({f"{n}_{side}": x for n, x in w.items()}), centre, side, lines) for w in NARROWEST], 0)
                share = np.clip((opening - np.minimum(LEAST_OPEN, 0.5 * opening)) / np.maximum(opening - left, 1e-6), 0.2, 1.0)[order]
                if share.min() == 1:
                    break
                # Beside a place that needs less, the lids move a little less as well.
                share = np.min([share, np.r_[share[1:], 1], np.r_[1, share[:-1]]], 0)
                share = np.convolve(np.pad(share, 1, mode="edge"), [0.25, 0.5, 0.25], "valid")
                less = 1 - fade * (1 - np.interp(across, to_side[order], share))
                for n in {n for w in NARROWEST for n in w}:
                    self.basis[self.at[f"{n}_{side}"]][near] *= less[:, None]

    def only(self, ids: np.ndarray) -> "Face":
        """The same face with only these points. `pose` is much faster on it."""
        out = copy.copy(self)
        out.rest, out.basis = self.rest[ids], self.basis[:, ids]
        return out

    def lid_gap(self, points: np.ndarray, side: str) -> np.ndarray:
        """Millimetres between the upper and the lower lid edge along the opening. Negative values overlap."""
        return lid_gap(points, self.eyes[0 if side == "l" else 1], side) * 1000

    def pose(self, weights: dict | np.ndarray) -> np.ndarray:
        """The head's points for one set of control weights."""
        w = np.zeros(len(self.names))
        if isinstance(weights, dict):
            for n, x in weights.items():
                w[self.at[n]] = x
        else:
            w[:] = weights
        lids = {s: [self.at[n] for n in LIDS[s]] for s in LIDS}
        every = set(lids["l"]) | set(lids["r"])
        jaw = self.at["jaw_drop"]
        rest = self.rest
        plain = [i for i in np.nonzero(w)[0] if i not in every and i != jaw]
        move = np.tensordot(w[plain], self.basis[plain], 1)
        # Lids: every point keeps its distance from the eyeball's centre while it turns to its new direction.
        for side, centre in zip(("l", "r"), self.eyes):
            ids = [i for i in lids[side] if w[i]]
            if not ids:
                continue
            d = np.tensordot(w[ids], self.basis[ids], 1)
            near = np.nonzero(np.abs(d).max(1) > 1e-7)[0]
            # Beyond the lids the way is straight.
            a = rest[near] - centre
            b = a + d[near]
            ra = np.linalg.norm(a, axis=1)
            k = 1.0 - c.smoothstep(0.018, 0.026, ra)
            want = ra + sum(w[i] * (np.linalg.norm(a + self.basis[i][near], axis=1) - ra) for i in ids)
            rb = np.linalg.norm(b, axis=1)
            # The lid keeps its own thickness above the eyeball and the cornea on its way.
            thick = np.clip(ra - lid_room(a), 0.0001, 0.004)
            low = lid_room(b) + thick
            shut = np.clip(np.linalg.norm(d[near], axis=1) / 0.0025, 0, 1)
            inner = c.smoothstep(0.0125, 0.0142, ra)
            want = want + np.maximum(low - want, 0) * shut * inner
            arc = b * (want / np.maximum(rb, 1e-9))[:, None]
            move[near] += (arc - a) * k[:, None] + d[near] * (1 - k)[:, None]
        if w[jaw]:
            # The skin turns with the jaw by its share of the jaw's movement.
            v, m = self.jaw["jaw_drop"]
            full = self.basis[jaw]
            solid = (rest - self.hinge) @ (rotation(v) - np.eye(3)).T
            share = np.clip((full * solid).sum(1) / np.maximum((solid * solid).sum(1), 1e-8), 0, 1)[:, None]
            part = (rest - self.hinge) @ (rotation(v * w[jaw]) - np.eye(3)).T
            slide = m + rotation(v) @ self.hinge - self.hinge
            _ = slide
            move += share * part + (full - share * solid) * w[jaw]
        return rest + move


@lru_cache(maxsize=1)
def mean_face() -> Face:
    """The face halfway between the average woman and the average man, in GNM's own space. Bones and weights are found on it."""
    g = c.gnm()
    z = 0.5 * sum(np.load(c.HERO / f"average_{x}.npz")["identity"] for x in c.GENDERS)
    v = g.shape(z)
    j = g.joint_places(z)
    return Face(v, j[2:4])


if __name__ == "__main__":
    f = mean_face()
    g = c.gnm()
    np.set_printoptions(suppress=True, precision=4)
    print("hinge", f.hinge * 1000, "eyes", f.eyes * 1000)
    for n, (w, m) in f.jaw.items():
        print(n, "turn", np.degrees(w).round(1), "move", (m * 1000).round(1))
    for t in (0, 0.25, 0.5, 0.75, 1.0):
        q = f.pose({"eyes_closed_l": t, "eyes_closed_r": t})
        print("closed", t, "gap left", f.lid_gap(q, "l").round(2)[::3], "right", f.lid_gap(q, "r").round(2)[::3])
    for t in (0, 0.5, 1.0):
        q = f.pose({"eyes_closed_l": t})
        d = np.linalg.norm(q[lid_ring("l")] - f.eyes[0], axis=1) * 1000
        k = np.nonzero(g.group("skin_exterior"))[0]
        k = k[np.linalg.norm(q[k] - f.eyes[0], axis=1) < 0.024]
        e = q[k] - f.eyes[0]
        clear = np.linalg.norm(e, axis=1) - EYE_RADIUS - eye_bulge(np.arccos(np.clip(e[:, 2] / np.linalg.norm(e, axis=1), -1, 1)))
        print("lid edge to the eye's centre", t, d.min().round(2), d.max().round(2), "lowest skin above the eyeball mm", (clear.min() * 1000).round(2))
