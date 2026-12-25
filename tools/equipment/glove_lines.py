"""Where a leather glove has its seams, its creases and its worn places.

    form = glove_lines.form(canvas, part)          # `part` is the number of "glove_l" or "glove_r" on this canvas

All places come from the joints of the hand, so they are right on the man and on the woman and on both hands. A seam is a curve in space that
lies on the glove. Each dot of the texture knows how far it lies from the nearest curve and where along it, so stitches run on around a
finger tip and across the borders of the texture pieces.

A dot of the colour is about 1.2 mm wide on a glove, and a dot of the normal map 2.4 mm. A groove that is drawn into them would be a soft band. So
the narrow grooves and creases are distances, from which the game draws sharp lines itself (`fine_gap` in odyssey_fine.wesl). The stitches
are as long as the dots allow.
"""
from __future__ import annotations

import numpy as np
import torch

from canvas import T, noise, raw_noise
from common import GENDER, core

FINGERS = "index", "middle", "ring", "pinky"


def unit(a):
    return a / np.maximum(np.linalg.norm(a, axis=-1, keepdims=True), 1e-12)


class Hand:
    """The bones of one hand and their directions. `back` points out of the back of the hand, and `across` to the thumb."""

    def __init__(self, side: str, sign: int, v: np.ndarray) -> None:
        import register

        at, s = register.c.body(GENDER[side])["at"], "l" if sign > 0 else "r"
        joint = lambda name: np.array(at[f"{s}{name}_g"], float)  # noqa: E731
        self.elbow, self.wrist = joint("forearm"), joint("hand")
        rows = {d: [joint(f"{d}_{k}") for k in "btd"] for d in ("thumb", *FINGERS)}
        for row in rows.values():
            way = unit(row[2] - row[1])
            near = v[np.linalg.norm(v - row[2], axis=1) < 0.05] - row[2]
            on = np.linalg.norm(near - (near @ way)[:, None] * way, axis=1) < 0.010
            row.append(row[2] + way * (near[on] @ way).max())          # the finger tip
        self.rows = {d: np.array(r) for d, r in rows.items()}
        self.along = unit(self.rows["middle"][0] - self.wrist)
        wide = self.rows["index"][0] - self.rows["pinky"][0]
        self.width = float(np.linalg.norm(wide))
        self.across = unit(wide - (wide @ self.along) * self.along)
        back = np.cross(self.along, self.across)
        self.back = back if back[1] > 0 else -back          # at rest the arms hang down at a slant, with the backs of the hands up
        # A thumb is turned against the other fingers. Its joints bend away from the side with the nail.
        a, b = unit(self.rows["thumb"][1] - self.rows["thumb"][0]), unit(self.rows["thumb"][2] - self.rows["thumb"][1])
        self.nail = -unit((b - a) - ((b - a) @ b) * b)
        # The bones in the palm begin side by side at the wrist.
        middle = self.rows["middle"][0]
        self.chains = {d: np.r_[[self.wrist + 0.45 * ((r[0] - middle) @ self.across) * self.across + 0.004 * self.along], r] for d, r in self.rows.items() if d != "thumb"}
        t = self.rows["thumb"]
        self.chains["thumb"] = np.r_[[t[0] + 0.45 * (self.wrist - t[0]) + 0.006 * self.across], t]


def beside(p: np.ndarray, chain: np.ndarray) -> tuple:
    """For points: the distance to a chain of bones, the place along it in metres from its second joint, and the nearest place on it."""
    best, along, where = np.full(len(p), 9.0), np.zeros(len(p)), np.zeros((len(p), 3))
    way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(chain, axis=0), axis=1))]
    for k in range(len(chain) - 1):
        a, d = chain[k], chain[k + 1] - chain[k]
        t = ((p - a) @ d) / (d @ d)
        t = np.clip(t, 0, None if k == len(chain) - 2 else 1)          # beyond the tip the place goes on
        q = a + np.minimum(t, 1)[:, None] * d
        r = np.linalg.norm(p - q, axis=1)
        on = r < best
        best[on], where[on], along[on] = r[on], q[on], way[k] - way[1] + (t * np.linalg.norm(d))[on]
    return best, along, where


def contour(v: np.ndarray, f: np.ndarray, x: np.ndarray, keep: np.ndarray | None = None) -> list:
    """The lines on a mesh where the number `x` of its points is zero, as chains of points. `keep` says at which points a line may lie."""
    x = np.where(np.abs(x) < 1e-9, 1e-9, x)
    e = np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1)
    e, back = np.unique(e, axis=0, return_inverse=True)
    back = back.reshape(3, -1).T
    cut = x[e[:, 0]] * x[e[:, 1]] < 0
    if keep is not None:
        cut &= keep[e].all(1)
    t = x[e[:, 0]] / np.where(cut, x[e[:, 0]] - x[e[:, 1]], 1)
    spot = v[e[:, 0]] + t[:, None] * (v[e[:, 1]] - v[e[:, 0]])
    two = cut[back].sum(1) == 2
    pairs = back[two][cut[back[two]]].reshape(-1, 2)
    next_to: dict = {}
    for a, b in pairs.tolist():
        next_to.setdefault(a, []).append(b)
        next_to.setdefault(b, []).append(a)
    out, done = [], set()
    for start in sorted(next_to, key=lambda k: len(next_to[k])):          # the ends of open lines come first
        if start in done:
            continue
        chain, k = [start], start
        done.add(start)
        while (step := next((q for q in next_to[k] if q not in done), None)) is not None:
            chain.append(step)
            done.add(step)
            k = step
        if len(chain) > 2 and start in next_to[k]:
            chain.append(start)
        out.append(spot[chain])
    return out


def even(line: np.ndarray, soft: float, step: float = 0.0003) -> np.ndarray:
    """The same line without its small bends, with points at even distances."""
    closed = np.linalg.norm(line[0] - line[-1]) < 1e-6
    way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))]
    on = np.r_[True, np.diff(way) > 1e-9]
    n = max(int(way[-1] / step), 2)
    line = np.stack([np.interp(np.linspace(0, way[-1], n), way[on], line[on, k]) for k in range(3)], 1)
    r = min(int(3 * soft / step), n - 1)
    if soft and r > 1:
        w = np.exp(-0.5 * (np.arange(-r, r + 1) * step / soft) ** 2)
        long = np.concatenate([line[-r - 1 : -1], line, line[1 : r + 1]]) if closed else np.pad(line, ((r, r), (0, 0)), "reflect", reflect_type="odd")
        line = np.stack([np.convolve(long[:, k], w / w.sum(), "valid") for k in range(3)], 1)
    return line


class Lines:
    """Curves on the glove. They say for each dot how far it lies beside the nearest one, and where along it.

    `lines` holds pairs of a curve and a direction, one for the whole curve or one for each of its points. A dot on the side to which the
    direction points has a distance above 0."""

    def __init__(self, v: np.ndarray, n: np.ndarray, lines: list) -> None:
        tree, at, self.start, self.long, start = core.B.cKDTree(v), [], [], [], 0.0
        for k, (q, up) in enumerate(lines):
            for _ in range(2):          # it is laid on the surface
                near = tree.query(q, k=6)[1]
                m = unit(n[near].mean(1))
                q = q - (((q[:, None] - v[near]) * m[:, None]).sum(2).mean(1))[:, None] * m
            side = np.cross(m, unit(np.gradient(q, axis=0)))
            if (side * up).sum(1).mean() < 0:
                q, m, side = q[::-1], m[::-1], -side[::-1]
            run = np.r_[0, np.cumsum(np.linalg.norm(np.diff(q, axis=0), axis=1))]
            at.append(np.c_[q, m, unit(np.gradient(q, axis=0)), side, start + run, np.full(len(q), k)])
            self.start.append(start), self.long.append(run[-1])
            start += run[-1] + 0.05
        at = np.concatenate(at)
        self.at, self.n, self.way, self.side, self.run, self.of = at[:, :3], at[:, 3:6], at[:, 6:9], at[:, 9:12], at[:, 12], at[:, 13].astype(int)

    def __call__(self, p: np.ndarray, n: np.ndarray, reach: float = 0.014) -> tuple:
        """The distance across the nearest line (9 is far away), the place along it, and its number."""
        far, k = core.B.cKDTree(np.c_[self.at, 0.008 * self.n]).query(np.c_[p, 0.008 * n], distance_upper_bound=reach, workers=2)
        on = np.isfinite(far)
        k = np.where(on, k, 0)
        gap = p - self.at[k]
        along = (gap * self.way[k]).sum(1)
        size = np.sqrt(np.maximum((gap**2).sum(1) - along**2, 0))
        end = (np.abs(along) > 0.0006) * np.abs(along)          # beyond the end of a line
        return np.where(on, np.where((gap * self.side[k]).sum(1) < 0, -1, 1) * np.hypot(size, end), 9.0), self.run[k] + along, np.where(on, self.of[k], -1)


def laid(hand: Hand, v: np.ndarray, n: np.ndarray, rows: list, up: np.ndarray) -> list:
    """Lines that are given as numbers across and along the hand, in metres from the wrist, on the side of the hand that `up` points to."""
    on = n @ up > 0.25
    q = np.c_[(v[on] - hand.wrist) @ hand.across, (v[on] - hand.wrist) @ hand.along]
    tree, high, out = core.B.cKDTree(q), v[on] @ up, []
    for row in rows:
        flat = even(np.c_[np.array(row, float), np.zeros(len(row))], 0.004)
        near = tree.query(flat[:, :2], k=8)[1]
        spot = hand.wrist + flat[:, :1] * hand.across + flat[:, 1:2] * hand.along
        out.append(spot + (high[near].mean(1) - spot @ up)[:, None] * up)
    return out


def curves(hand: Hand, v: np.ndarray, f: np.ndarray, n: np.ndarray) -> dict:
    """The seams of a glove: along the sides of the fingers and the hand, around the base of the thumb, and the three lines on the back."""
    reach = {d: beside(v, c) for d, c in hand.chains.items()}
    fingers = np.stack([reach[d][0] for d in FINGERS])
    # The thumb begins where its bones are nearer than those of the hand.
    base = reach["thumb"][0] - 1.0 * fingers.min(0)
    beyond = (v - hand.wrist) @ hand.along
    # The seam along the sides lies where the surface is neither above nor below the bones. Between two fingers it goes from one to the other.
    w = 1 / (fingers + 1e-4) ** 6
    high = sum(w[k] * ((v - reach[d][2]) @ hand.back) for k, d in enumerate(FINGERS)) / w.sum(0)
    sides = contour(v, f, high, (base > 0) & (beyond > -0.002))
    a = unit(np.diff(hand.rows["thumb"], axis=0)).mean(0)
    nail = unit(hand.nail - (hand.nail @ a) * a)
    tip = contour(v, f, (v - reach["thumb"][2]) @ nail, base < 0)
    loop = contour(v, f, base)
    long = lambda q: np.linalg.norm(np.diff(q, axis=0), axis=1).sum()  # noqa: E731
    knuckle = {d: np.array([(r[0] - hand.wrist) @ hand.across, (r[0] - hand.wrist) @ hand.along]) for d, r in hand.rows.items()}
    back = []
    for a_, b_ in zip(FINGERS, FINGERS[1:]):
        top = 0.5 * (knuckle[a_] + knuckle[b_])
        low = np.array([0.55 * top[0], 0.36 * knuckle["middle"][1]])
        back.append([top + (0, -0.004), 0.5 * (top + low) + (0.03 * top[0], 0), low])
    outside = lambda q: q - q.mean(0)  # noqa: E731
    return {
        "sides": [(even(q, 0.003), hand.back) for q in sides if long(q) > 0.03],
        "nail": [(even(q, 0.003), nail) for q in tip if long(q) > 0.03],
        "thumb": [(q, outside(q)) for q in (even(q, 0.004) for q in loop if long(q) > 0.05)],
        "back": [(q, hand.across) for q in laid(hand, v, n, back, hand.back)],
    }


WRIST = -0.003            # where the hand of the glove is sewn to its cuff, in metres from the wrist along the hand


def around(p: np.ndarray, axis: np.ndarray, zero: np.ndarray) -> tuple:
    """For points beside an axis through 0: the share of a full turn, and the mean radius."""
    a = p - (p @ axis)[:, None] * axis
    return np.arctan2(a @ np.cross(axis, zero), a @ zero) / (2 * np.pi), np.linalg.norm(a, axis=1)


def form(c, part: int) -> dict:
    """The relief and the wear of one glove, for all of its dots on this canvas. All looks of a garment share it.

    dots      the numbers of the dots, in rising order
    height    metres above the plain glove, without the narrow grooves
    gap       the distance to the edge of a narrow groove, in metres; below 0 lies the groove
    sewn      1 in the grooves of the seams and 0 in those of the creases
    stitch    1 on a thread
    hole      1 beside and between the threads, where the leather is pulled down
    worn      1 on the knuckles and the crests, where the leather is rubbed
    sleek     1 on the palm and the finger tips
    line      1 in the bottom of a crease
    low       metres below the relief around the dot
    """
    kept = c.__dict__.setdefault("glove_forms", {})
    if part in kept:
        return kept[part]
    m, dots = c.mesh, torch.nonzero(c.part == part)[:, 0]
    used, f = np.unique(m["f"][m["part"] == part], return_inverse=True)
    v, f = m["v"][used].astype(float), f.reshape(-1, 3)
    n = core.normals(v, f)
    hand = Hand(c.side, 1 if c.names[part].endswith("_l") else -1, v)
    p, q = c.pos[dots].cpu().numpy().astype(float), c.fine[dots].cpu().numpy().astype(float)
    # A dot of the picture of the colour, in metres. The canvas is painted twice as large. The dots of the glove itself count, because other
    # parts of the garment can have more or fewer dots.
    dot = 2 * float(torch.linalg.cross(c.pu[dots], c.pv[dots]).norm(dim=1).median().sqrt()) / c.size
    # The distance to a line has a sharp corner in the middle of the line, and dots cannot hold that corner, so a narrow groove would fray.
    # Its profile is therefore round at the bottom. `wide` is half of the width of the groove at the top.
    round_ = 0.6 * dot
    depth = 0.0005 + 0.3 * dot
    wide = float(np.sqrt((depth + round_) ** 2 - round_**2))
    soft = 2 * dot          # a dot of the normal map
    step = lambda x, a, b: (lambda t: t * t * (3 - 2 * t))(np.clip((x - a) / (b - a), 0, 1))  # noqa: E731
    wave = lambda size, seed, many=2: noise(c.pos[dots], size, seed, many).cpu().numpy().astype(float) - 0.5  # noqa: E731
    out = {k: np.zeros(len(p)) for k in ("height", "stitch", "hole", "worn", "sleek", "sewn", "line")}
    out["gap"] = np.full(len(p), 1.0)
    beyond = (p - hand.wrist) @ hand.along
    cut = step(beyond, WRIST + 0.0005, WRIST + 0.0015)          # the seams of the hand end at the seam of the wrist

    def groove(e, deep, sewn: bool) -> None:
        """A narrow groove along the line where `e` is zero. Its middle lies `deep` times `depth` inside, and below 0 there is none."""
        away = np.hypot(e, round_) - round_ - depth * deep
        out["sewn"] = np.where(away < out["gap"], float(sewn), out["sewn"])
        out["gap"] = np.minimum(out["gap"], away)

    def threads(e, turn, on=1.0) -> None:
        """A row of stitches along the line where `e` is zero. `turn` counts them."""
        beat = np.abs(turn % 1 - 0.5)
        half = max(0.00065, 0.56 * dot)
        there = step(np.abs(e), half + 0.45 * dot, half - 0.45 * dot) * step(beat, 0.36, 0.27) * on
        low = step(np.abs(e), 2.6 * half, half) * on * (1 - there)
        out["stitch"], out["hole"] = np.maximum(out["stitch"], there), np.maximum(out["hole"], low * step(beat, 0.24, 0.40))
        out["height"] += 0.00030 * there - 0.00025 * low

    pitch = max(0.0046, 4.3 * dot)
    lines = {k: Lines(v, n, x)(p, q) for k, x in curves(hand, v, f, n).items() if x}
    loop = np.abs(lines["thumb"][0]) if "thumb" in lines else np.full(len(p), 9.0)
    for k, (e, run, _) in lines.items():
        on = cut * (np.abs(e) < 1)
        if k == "back":
            # A narrow fold of the leather that is sewn together. It stands up, and the thread lies on top of it.
            out["height"] += 0.0017 * on * np.exp(-((e / 0.0030) ** 2))
            threads(e, run / pitch, on)
            out["line"] = np.maximum(out["line"], 0.8 * on * np.exp(-(((np.minimum(np.abs(e), 1) - 0.0008 - 1.7 * dot) / (0.9 * dot)) ** 2)))
            continue
        if k != "thumb":
            on = on * (loop > wide + 2.4 * dot)          # these seams end at the thread of the seam around the thumb
        # The edge of one piece lies on the other one, so the seam stands up on one side.
        out["height"] += on * np.where(e > 0, 0.0008, 0.0004) * np.exp(-((np.maximum(np.abs(e) - 0.0025, 0) / 0.0030) ** 2))
        groove(np.where(on > 0, e, 9.0), 1.6 * on - 0.6, True)
        threads(e - (wide + 1.15 * dot), run / pitch, on)

    # The seam between the hand and the cuff, and the hem at the open edge.
    turn, r = around(p - hand.wrist, hand.along, hand.back)
    e = -(beyond - WRIST) + 0.0012 * wave(0.03, 401)
    ring = 2 * np.pi * r[np.abs(e) < 0.004].mean()
    out["height"] += 0.0008 * step(e, -0.001, 0.001) * step(e, 0.0105, 0.0065)
    groove(e, 1.0, True)
    threads(e - (wide + 1.3 * dot), turn * round(ring / pitch))
    deep = c.inward[dots].cpu().numpy().astype(float)
    arm = unit(hand.wrist - hand.elbow)
    turn, r = around(p - hand.wrist, arm, hand.back)
    ring = 2 * np.pi * r[deep < 0.01].mean() if (deep < 0.01).any() else 0.2
    out["height"] += 0.0009 * step(deep, 0.0100, 0.0080)
    groove(deep - 0.0095, 1.0, True)
    threads(deep - (0.0095 - wide - 1.2 * dot), turn * round(ring / pitch))

    # The joints of the fingers. Leather folds up around them on the back, and it has a deep crease on the inside.
    reach = {d: beside(p, x) for d, x in hand.chains.items()}
    first_of_all = np.stack([reach[d][0] for d in reach]).min(0)
    bent = 0.0024 * wave(0.017, 402, 2)
    narrow = max(0.0050, 2.1 * soft)

    def folds(way, wide_: float, long_: float, seed: int, there):
        """Leather that is pushed together along `way`: crests with valleys between them, from 0 to 1. `there` says how strong they are."""
        on = np.nonzero(there > 0.01)[0]
        x = p[on]
        a = x @ way
        rest = (x - a[:, None] * way) / long_
        side = unit(np.cross(way, hand.back))
        z = np.c_[(a + 0.35 * wide_ * 4 * (noise(c.pos[dots[on]], 1.6 * wide_, seed, 2).cpu().numpy() - 0.5)) / wide_, rest @ side, rest @ np.cross(way, side)]
        g = raw_noise(T(z), seed + 1, turn=False).cpu().numpy().astype(float)
        full = np.zeros(len(p))
        full[on] = np.clip(1.15 - 1.5 * np.abs(2 * g - 1), 0, 1) * there[on]
        return full

    def crease(e, strong, low: float, drawn: bool, wander: float = 1.0) -> None:
        """A crease along the line where `e` is zero. `strong` goes from 0 to 1 along it, and it runs out where it is weak. It is a soft
        valley, and the game draws a sharp line into the deepest part of a `drawn` one."""
        e = np.minimum(np.abs(np.where(np.abs(e) < 0.02, e + wander * bent, 9.0)), 1)
        if drawn:
            groove(e, 1.5 * step(strong, 0.60, 0.84) - 0.6, False)
        out["line"] = np.maximum(out["line"], strong * np.exp(-((e / (0.95 * dot)) ** 2)))
        # The leather bulges on both sides of it.
        out["height"] += low * strong * (0.6 * np.exp(-(((e - 1.5 * soft) / (0.8 * soft)) ** 2)) - np.exp(-((e / (0.8 * soft)) ** 2)))

    for k, d in enumerate(reach):
        row, on = hand.rows[d], np.clip(1 - (reach[d][0] - first_of_all) / 0.004, 0, 1)
        long = np.linalg.norm(np.diff(row, axis=0), axis=1)
        up = hand.nail if d == "thumb" else hand.back
        _, s, near = reach[d]
        a = unit(row[2] - row[1]) if d != "thumb" else unit(row[3] - row[2])
        u = unit(up - (up @ a) * a)
        away = p - near
        r = np.maximum(np.linalg.norm(away, axis=1), 1e-4)
        high, side = away @ u / r, np.clip(np.abs(away @ np.cross(a, u)) / r, 0, 1)
        top, low = on * step(high, 0.05, 0.60), on * step(-high, -0.10, 0.50)
        first, last = long[0], long[0] + long[1]
        thumb = d == "thumb"
        pushed = np.zeros(len(p))
        for at, size, strong in ((first, 0.0095, 0.9), (last, 0.0070, 0.75)):
            pushed = np.maximum(pushed, strong * top * np.exp(-(((s - at) / size) ** 2)))
        for at, size, strong in ((0.62 * first, 0.009, 0.0 if thumb else 0.8), (first, 0.0085, 1.0), (last, 0.0070, 0.8)):
            pushed = np.maximum(pushed, strong * low * np.exp(-(((s - at) / size) ** 2)))
        g = folds(a, narrow, 0.022, 430 + 7 * k, pushed)
        out["height"] += 0.0020 * g - 0.0006 * pushed
        out["worn"] = np.maximum(out["worn"], 0.8 * g**2)
        if not thumb:
            crease(s - first - 0.0012 * (1 - 2 * side**2), 0.8 * top * step(wave(0.02, 440 + k), -0.35, 0.05), 0.0010, False)
            crease(s - first + 0.95 * narrow * (1 - 0.4 * side**2), 0.55 * top * step(wave(0.02, 460 + k), -0.25, 0.15), 0.0008, False)
            crease(s - last + 0.0010 * side**2, 0.55 * top * step(wave(0.02, 470 + k), -0.35, 0.05), 0.0008, False)
        inner = [(first, 0.6, False), (last, 1.0, True)] if thumb else [(0.62 * first, 0.75, False), (first, 1.0, True), (last, 0.85, False)]
        for at, strong, drawn in inner:
            crease(s - at + 0.0015 * side**2, low * strong * step(wave(0.02, 450 + k), -0.50, -0.15), 0.0012, drawn)
        # The knuckles and the middle joints stand out, so they are rubbed. The tips and the inside are smooth from work.
        for at, size, strong in ((0.0, 0.0110, 0.7 if thumb else 1.0), (first, 0.0080, 0.9), (last, 0.0065, 0.6)):
            out["worn"] = np.maximum(out["worn"], strong * on * step(high, 0.1, 0.8) * np.exp(-(((s - at) / size) ** 2)))
        if not thumb:
            out["height"] += 0.0010 * on * step(high, 0.2, 0.9) * np.exp(-((s / 0.008) ** 2))
        out["sleek"] = np.maximum(out["sleek"], on * np.maximum(step(-high, 0.0, 0.6) * step(s, -0.02, 0.0), step(s, last + 0.35 * long[2], last + 0.8 * long[2])))

    # The palm.
    x, y = {d: (r[0] - hand.wrist) @ hand.across for d, r in hand.rows.items()}, hand.rows["middle"][0] - hand.wrist
    y = y @ hand.along
    rows = [
        [(1.20 * x["pinky"], 0.68 * y), (0.68 * x["pinky"], 0.72 * y), (0.11 * x["pinky"], 0.80 * y), (0.45 * x["index"], 0.92 * y)],
        [(1.30 * x["index"], 0.90 * y), (0.20 * x["index"], 0.77 * y), (0.90 * x["ring"], 0.56 * y), (0.75 * x["pinky"], 0.36 * y)],
    ]
    palm = Lines(v, n, [(line, hand.along) for line in laid(hand, v, n, rows, -hand.back)])
    e, run, k = palm(p, q, 0.02)
    t = np.where(k >= 0, (run - np.array(palm.start)[k]) / np.array(palm.long)[k], 0)
    crease(e + 0.005 * wave(0.040, 403, 2), step(t, -0.02, 0.25) * step(t, 1.02, 0.65), 0.0018, True, 0.5)
    inside = step(q @ -hand.back, 0.2, 0.7) * cut
    out["sleek"] = np.maximum(out["sleek"], 0.85 * inside)

    # Soft folds: around the wrist, between thumb and forefinger, and in the hollow of the palm.
    ring = np.exp(-(((beyond - 0.006) / 0.014) ** 2)) * step(beyond, WRIST, WRIST + 0.003) + 0.9 * np.exp(-(((beyond + 0.028) / 0.020) ** 2)) * step(-beyond, 0.012, 0.016)
    middle = 0.5 * (hand.rows["thumb"][1] + hand.rows["index"][0])
    near = np.exp(-((np.linalg.norm(p - middle, axis=1) / 0.024) ** 2))
    hollow = hand.wrist + 0.55 * y * hand.along + 0.3 * x["ring"] * hand.across
    grip = inside * np.exp(-((np.linalg.norm(p - hollow - ((p - hollow) @ hand.back)[:, None] * hand.back, axis=1) / 0.026) ** 2))
    for way, wide_, long_, seed, there, tall in (
        (hand.along, 0.0085, 0.040, 410, ring, 0.0036),
        (unit(hand.rows["index"][0] - hand.rows["thumb"][1]), 0.0085, 0.036, 420, near, 0.0032),
        (unit(hand.along + 0.5 * hand.across), 0.0080, 0.030, 460, 0.7 * grip, 0.0022),
    ):
        g = folds(way, max(wide_, 2.4 * soft), long_, seed, there)
        out["height"] += tall * g
        out["worn"] = np.maximum(out["worn"], 0.6 * g**2)
    # How far a dot lies below the relief around it. It is worked out in space, because a blurred picture would have a step at the border
    # between two pieces of the texture.
    some = np.random.default_rng(7).permutation(len(p))[: int(4e5 * len(p) * dot**2 / 4) + 200]          # one dot for each 2.5 square millimetres
    far, k = core.B.cKDTree(np.c_[p[some], 0.004 * q[some]]).query(np.c_[p, 0.004 * q], k=40, workers=2)
    w = np.exp(-0.5 * (far / 0.0040) ** 2)
    out["low"] = (out["height"][some][k] * w).sum(1) / w.sum(1) - out["height"]
    for k, x in out.items():
        out[k] = T(x)
    kept[part] = {"dots": dots, "dot": dot, **out}
    return kept[part]
