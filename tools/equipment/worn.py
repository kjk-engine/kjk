"""Cloth, leather and metal as they look from one metre: small creases, sewn edges and the traces of use.

A material chooses them with `like`. All other materials stay as they are.

    "robe": {"like": "woven", "colour": [...], "weave": "coarse", "creases": 1, "soft": 0.5}
    "belt": {"like": "worn_leather", "colour": [...], "rough": 0.45}
    "iron": {"like": "worn_steel", "tone": 0.5, "rough": 0.45}

The game draws the threads of the cloth and the grain of the leather (`fine` in a look). They are finer than a dot of the texture, so no
threads are painted here. No shade is painted into the colours either. The creases stand in the normal map, and their valleys in the map
of the hollows.

`woven`       `creases` says how high the creases are, and the usual value is 1. They are 10 to 17 mm wide. `thin` does the same for creases of
              about 5 mm, and without it there are none. A garment whose shape has folds of its own takes `thin` alone, with "creases": 0.
              `soft` says how strong the shallow unevenness between them is.
              `belted` from 0 to 1 says how high the short creases are that a belt gathers above it. The usual value is 1. An open coat hangs over
              the belt, so it has 0. Its other creases stay where they are.
`worn_leather` thick leather: thin creases across a strap, scratches, dark edges, and pale places where it is rubbed. `cross` says how strong the
              creases are. The usual value is 1, and a small stiff piece has less.
`worn_steel`  metal that is carried every day: fine scratches, small dents, a dull film and dirt in the corners. With "share": 0 it is no metal but
              a hard plate of horn or enamel with the same wear.

Any other cloth can have "thin" too, such as the suit below an armor. The creases are then pressed into the finished material.

A look says with `use` how much it has been worn. Without it nothing is worn. Every number goes from 0 to about 1, and a missing one is 0.5:

    "use": {"seed": 3, "hem": 0.7, "knees": 0.4, "stains": 0.5, "elbows": 0.6, "shoulders": 0.4, "edges": 0.6, "cuffs": 0.5, "pills": 0.5, "metal": 0.5}

`seed` moves all stains, creases and scratches to other places. The creases of the left and the right side have random numbers of their
own, and so do their traces of use.
"""
from __future__ import annotations

import numpy as np
import torch

from canvas import T, ramp, raw_noise
from common import GENDER, core
from materials import DUST, F0, GRIME, SOIL, grime, lin, pale_of


def used(p: dict, what: str) -> float:
    return float(p["use"].get(what, 0.5)) if "use" in p else 0.0


def seed_of(p: dict) -> int:
    return 1000 + int(40 * p.get("use", {}).get("seed", 0))


# ------------------------------------------------------------------ creases


def joints(c) -> dict:
    from register import our_joints

    j = our_joints(GENDER[c.side])
    return {f"{k}{e}": j[f"{k}_l"] * [s, 1, 1] for k in ("upperarm", "forearm", "hand", "thigh", "shin", "foot") for e, s in (("_l", 1), ("_r", -1))}


class Lines:
    """The courses of the creases on one layer of cloth. Each one starts at a place, goes along the surface in a direction, and runs out."""

    def __init__(self, v, n) -> None:
        self.v, self.n = v, n
        self.tree = core.B.cKDTree(v)
        self.start, self.way, self.long, self.wide, self.high, self.turn = [], [], [], [], [], []

    def add(self, at, way, long: float, wide: float, high: float, turn: float = 0.0) -> None:
        """`long` and `wide` are in metres, `high` in metres too, and `turn` bends the course by this many radians for each metre."""
        far, k = self.tree.query(at)
        if far < 0.045:
            self.start.append(self.v[k]), self.way.append(way), self.long.append(long), self.wide.append(wide), self.high.append(high), self.turn.append(turn)

    def courses(self, seed: int, step: float = 0.0025):
        """The points of all courses, the directions of the course and of the cloth there, and how much of the crease is left."""
        if not self.start:
            return
        rng = np.random.default_rng(seed)
        x, d = np.array(self.start), core.unit(np.array(self.way))
        long, turn = np.array(self.long), np.array(self.turn)
        count, sway = int(np.ceil(long.max() / step)) + 1, rng.normal(0, 1, (len(x), 2))
        phase = rng.uniform(0, 6.28, (len(x), 2))
        pts, ways, nors = [], [], []
        for s in range(count):
            _, k = self.tree.query(x, k=4)
            n = core.unit(self.n[k].mean(1))
            on = self.v[k].mean(1)
            x = x - ((x - on) * n).sum(1, keepdims=True) * n
            d = core.unit(d - (d * n).sum(1, keepdims=True) * n)
            pts.append(x), ways.append(d), nors.append(n)
            bend = turn + 6 * sway[:, 0] * np.sin(s * step / 0.021 + phase[:, 0]) + 9 * sway[:, 1] * np.sin(s * step / 0.009 + phase[:, 1])
            d = core.unit(d + np.cross(n, d) * (bend * step)[:, None])
            x = x + d * step
        pts, ways, nors = (np.stack(a, 1) for a in (pts, ways, nors))
        for _ in range(8):          # a course that crosses a fold of the cloth would have small kinks
            pts[:, 1:-1] = 0.5 * pts[:, 1:-1] + 0.25 * (pts[:, :-2] + pts[:, 2:])
        t = np.arange(count)[None] * step / long[:, None]
        left = core.smoothstep(0, 0.16, t) * (1 - core.smoothstep(0.45, 1.0, t)) * (t <= 1)
        yield from zip(pts, ways, nors, left, self.wide, self.high, np.minimum((long / step).astype(int) + 1, count))


def around(axis, n):
    return core.unit(np.cross(axis, n))


def plan(c, k: int, p: dict) -> list:
    """The creases of the layer or part `k`, for all places where cloth of this kind creases."""
    m, name, j = c.mesh, "suit" if k < 0 else c.names[k], joints(c)
    f = m["f"][(m["part"] == k) & (m["face"] == 0)]
    k = k if k >= 0 else 999          # the suit has the number -1, and random numbers need a positive one
    at = np.unique(f)
    if len(at) < 200:
        return []
    v = m["v"][at].astype(float)
    n = core.normals(m["v"], m["f"])[at]
    lines, base = Lines(v, n), seed_of(p)
    layer = name in ("tunic", "shirt", "trousers", "robe", "coat", "suit") or name.startswith("skirt")
    up = np.array([0.0, 1.0, 0.0])
    if not layer:
        # A strip, such as a lapel or a wound band, creases across its length.
        q = v - v.mean(0)
        w = np.linalg.eigh(q.T @ q)[1][:, 2]
        rng = np.random.default_rng([base, 90, k])
        for _ in range(int(np.ptp(q @ w) / 0.035)):
            i = rng.integers(len(v))
            lines.add(v[i], np.cross(w, n[i]) + rng.normal(0, 0.45) * w, rng.uniform(0.025, 0.06), rng.uniform(0.004, 0.007), rng.uniform(0.0004, 0.0010))
        return list(lines.courses(base + k))
    for q, (e, s) in enumerate((("_l", 1.0), ("_r", -1.0))):
        rng = np.random.default_rng([base, q, k])
        u = lambda a, b, rng=rng: float(rng.uniform(a, b))  # noqa: E731
        out = np.array([s, 0.0, 0.0])
        if name in ("tunic", "shirt", "robe", "coat", "suit"):
            a, el, h = j["upperarm" + e], j["forearm" + e], j["hand" + e]
            arm, low = core.unit(el - a), core.unit(h - el)
            # The armpits. On the chest and the back the creases fan out from there, and on the sleeve they go down along the arm.
            for front, many in ((1, 8), (-1, 6)):
                focus = a + np.array([-0.012 * s, -0.085, 0.045 * front])
                angles = np.linspace(75, 262, many) + rng.normal(0, 7, many)          # 90 is up, 180 goes to the middle of the chest
                for g in np.radians(angles):
                    way = np.cos(g) * out + np.sin(g) * up
                    lines.add(focus + way * u(0.018, 0.045), way, u(0.05, 0.135), u(0.0055, 0.0085), u(0.0011, 0.0021), -s * front * u(0, 5))
                for _ in range(4):
                    way = core.unit(arm + u(-0.5, 0.35) * up)
                    lines.add(focus + 0.035 * arm + np.array([0, u(-0.02, 0.03), 0]), way, u(0.05, 0.11), u(0.0055, 0.008), u(0.0010, 0.0019), u(-4, 4))
            # The inside of the elbow is pressed together. The creases go around the arm and meet each other at sharp angles.
            inner = core.unit(core.unit(a - el) + core.unit(h - el) + 1e-6)
            axis = core.unit(arm + low)
            for x in np.linspace(-0.055, 0.060, 9) + rng.normal(0, 0.005, 9):
                for side in (1, -1) if rng.random() < 0.55 else (rng.choice((1, -1)),):
                    m0 = el + axis * x + inner * 0.05
                    way = side * around(axis, inner) + axis * u(-0.55, 0.55)
                    lines.add(m0, way, u(0.035, 0.085), u(0.0050, 0.0078), u(0.0012, 0.0023), u(-6, 6))
            # Long weak creases wind around the upper arm, because the sleeve turns with the hand.
            for x in (0.35, 0.52, 0.70, 0.85):
                g = u(0, 6.28)
                e1 = around(arm, up)
                r = np.cos(g) * e1 + np.sin(g) * np.cross(arm, e1)
                lines.add(a + (el - a) * x + 0.055 * r, around(arm, r) + arm * u(0.5, 1.1), u(0.06, 0.12), u(0.0065, 0.0095), u(0.0008, 0.0014), u(-3, 3))
            # Above the wrapped forearm the sleeve is pushed together.
            sleeve = v[((v - el) @ low > 0.03) & (v[:, 0] * s > 0.1)]
            if len(sleeve) > 50:
                end = np.quantile((sleeve - el) @ low, 0.97)
                for _ in range(10):
                    g, e1 = u(0, 6.28), around(low, up)
                    r = np.cos(g) * e1 + np.sin(g) * np.cross(low, e1)
                    lines.add(el + low * (end - u(0.010, 0.055)) + 0.045 * r, around(low, r) + low * u(-0.35, 0.35), u(0.03, 0.08), u(0.0045, 0.0070), u(0.0010, 0.0019), u(-5, 5))
        if name in ("trousers", "suit"):
            a, el, h = j["thigh" + e], j["shin" + e], j["foot" + e]
            axis = core.unit(h - a)
            for back, many in ((-1, 9), (1, 5)):
                for x in np.linspace(-0.07, 0.10, many) + rng.normal(0, 0.007, many):
                    m0 = el + axis * x + np.array([u(-0.02, 0.02), 0, 0.075 * back])
                    side = rng.choice((1, -1))
                    lines.add(m0, side * out + axis * u(-0.5, 0.5), u(0.04, 0.10), u(0.0055, 0.0085), u(0.0011, 0.0021) * (1 if back < 0 else 0.7), u(-5, 5))
            for g in np.radians(np.linspace(200, 330, 6) + rng.normal(0, 8, 6)):          # they fan out from the crotch
                way = -np.cos(g) * out * -1 + np.sin(g) * up
                lines.add(a * [0.25, 1, 1] + np.array([0, -0.05, 0.10]) + way * 0.02, way, u(0.05, 0.12), u(0.006, 0.009), u(0.0009, 0.0016), u(-3, 3))
    # The belt gathers the cloth above it, and the cloth below hangs from it.
    belt = m["v"][m["f"][m["part"] == c.names.index("belt")]].reshape(-1, 3) if "belt" in c.names else None
    if belt is not None and (name in ("tunic", "robe", "coat") or name.startswith("skirt")):
        rng = np.random.default_rng([base, 7, k])
        high, low = belt[:, 1].max(), belt[:, 1].min()
        mid, r = np.array([0, 0, belt[:, 2].mean()]), 0.5 * (np.ptp(belt[:, 0]) + np.ptp(belt[:, 2])) / 2
        g, below, held = 0.0, name.startswith("skirt"), p.get("belted", 1.0)
        while g < 6.28:
            g += rng.exponential(0.020) / r + 0.013 / r
            d = np.array([np.cos(g) * np.ptp(belt[:, 0]) / 2, 0, np.sin(g) * np.ptp(belt[:, 2]) / 2])
            spot = mid + d + np.array([0, low - 0.006 if below else high + 0.006, 0])
            way = (-up if below else up) + rng.normal(0, 0.16 if below else 0.38) * around(up, core.unit(d))
            long = rng.uniform(0.035, 0.13) if below else rng.uniform(0.022, 0.075)
            lines.add(spot, way, long, rng.uniform(0.0050, 0.0085), held * rng.uniform(0.0008, 0.0018), rng.normal(0, 3))
        if below:
            # Somebody has sat on the skirt, and it has creased across the lap.
            for _ in range(7):
                i = rng.integers(len(v))
                if low - 0.24 < v[i, 1] < low - 0.05:
                    lines.add(v[i], around(up, n[i]) * rng.choice((1, -1)) + up * rng.uniform(-0.6, 0.6), rng.uniform(0.05, 0.12), rng.uniform(0.006, 0.009), rng.uniform(0.0005, 0.0011), rng.normal(0, 4))
    return list(lines.courses(base + k))


def courses(c, k: int, p: dict):
    """All creases of a layer with their heights: the wide ones and the thin ones."""
    if p.get("creases", 1.0):
        for *line, wide, tall, count in plan(c, k, p):
            yield *line, wide, tall * p.get("creases", 1.0), count
    if p.get("thin"):
        for again in (1, 2):
            for *line, wide, tall, count in plan(c, k, {**p, "use": {**p.get("use", {}), "seed": p.get("use", {}).get("seed", 0) + 0.25 * again}}):
                yield *line, 0.52 * wide, min(0.30 * tall, 0.0006) * p["thin"], count


def creases(c, i, p: dict):
    """Lays the creases into the height. Each one is a crest with a valley along one side, so light from any side shows it. The answer tells
    where the crests and the valleys lie, from -1 to 1."""
    out = torch.zeros(len(i), device=i.device)
    if not p.get("creases", 1.0) and not p.get("thin"):
        return out
    high = torch.zeros(len(i), device=i.device)
    for k in torch.unique(c.part[i]).tolist():
        if k >= len(c.names):
            continue
        on = torch.nonzero(c.part[i] == k)[:, 0]
        x, nor = c.pos[i[on]], c.fine[i[on]]
        for pts, ways, nors, left, wide, tall, count in courses(c, k, p):
            pts, ways, nors, left = pts[:count], ways[:count], nors[:count], left[:count]
            reach = 3.6 * wide
            a, b = T(pts.min(0) - reach), T(pts.max(0) + reach)
            near = torch.nonzero(((x > a) & (x < b)).all(1))[:, 0]
            if not len(near):
                continue
            q, w, r, s = T(pts), T(ways), T(nors), T(left)
            best = torch.cdist(x[near], q).min(1).indices
            gap = x[near] - q[best]
            along, side = (gap * w[best]).sum(1), (gap * torch.linalg.cross(r, w)[best]).sum(1)
            same = (nor[near] * r[best]).sum(1) > 0.35
            d = torch.sign(side) * torch.hypot(side, along * ((best == 0) | (best == len(q) - 1)))
            t = d / wide
            crest = torch.exp(-2.0 * t.abs() ** 1.35)                                   # a crest that is a little sharper than round
            valley = torch.exp(-((t - 1.30) ** 2) / 0.50)
            form = (crest - 0.70 * valley) * s[best] * same
            j = on[near]
            high[j] += tall * form
            # The wider creases say more about shade and wear.
            out[j] = torch.where(form.abs() * tall > out[j].abs() * 0.0018, form * min(1.0, tall / 0.0018), out[j])
    c.height[i] += high
    return out.clamp(-1, 1)


# ------------------------------------------------------------------ cloth


def near_to(c, i, places, reach: float):
    """How close dots lie to one of some places in space, from 0 to 1."""
    x = c.pos[i]
    return torch.stack([ramp((x - T(q)).norm(dim=1), reach, 0.25 * reach) for q in places]).amax(0)


def uneven(c, i, p, what: str):
    """The two sides of the body are not used alike. Each trace of use gets a strength of its own on the left and on the right."""
    a, b = np.random.default_rng([seed_of(p), sum(map(ord, what))]).uniform(0.55, 1.35, 2)
    side = ramp(c.pos[i, 0], -0.05, 0.05)
    return used(p, what) * (a * (1 - side) + b * side)


def pressed(c, i, p):
    """Thin creases in a material of another kind."""
    form = creases(c, i, {**p, "creases": 0})
    c.shade[i] = torch.minimum(c.shade[i], 1 - 0.45 * (-form).clamp_min(0))


def woven(c, i, p):
    s, x, n = seed_of(p), c.pos[i], c.fine[i]
    dye = lin(p["colour"])
    c.fill(i, dye, p.get("rough", 0.94), 0.0)
    broad, big, mid, small = c.noise(i, 0.16, s + 1, 2), c.noise(i, 0.055, s + 2, 3), c.noise(i, 0.013, s + 3, 3), c.noise(i, 0.0035, s + 4, 2, 2.0)
    fine_cloth = p.get("weave") == "fine"
    # Yarn is never equally thick, and a dye never takes evenly. Both are weak.
    slub = torch.maximum(c.streaks(i, 0.0014, 0.028, 90, s + 5), c.streaks(i, 0.0014, 0.034, 0, s + 6))
    c.tint(i, 1 + 0.09 * (broad - 0.5) + 0.07 * (big - 0.5) + 0.05 * (small - 0.5) + (0.05 if fine_cloth else 0.09) * ramp(slub, 0.80, 0.98))
    form = creases(c, i, p)
    # Between the creases the cloth is never quite flat.
    soft = p.get("soft", 0.5)
    if soft:
        ridge = lambda size, k: 1 - (2 * c.noise(i, size, s + k, 2, 1.4) - 1).abs()  # noqa: E731
        where = 0.35 + 0.65 * ramp(c.noise(i, 0.09, s + 9, 2), 0.35, 0.70)
        c.height[i] += soft * where * (0.0016 * ridge(0.034, 7) + 0.00065 * ridge(0.015, 8))
    deep = (-form).clamp_min(0)
    c.shade[i] = torch.minimum(c.shade[i], 1 - 0.45 * deep)
    if p.get("valleys"):
        # The valleys between large folds get less light from around. This belongs into the map of the hollows. The dye itself changes only a little.
        rise = (c.rise(i) / 0.0028).clamp(-1, 0.4)
        c.shade[i] = torch.minimum(c.shade[i], 1 - p["valleys"] * (-rise).clamp_min(0))
        c.tint(i, 1 + 0.30 * p["valleys"] * rise)
    crest = form.clamp_min(0)
    pale, j = pale_of(p), joints(c)
    y, edge = x[:, 1], c.inward[i]
    # Wear: crests, edges, shoulders and elbows are rubbed, and the surface there gets paler and a little smoother.
    rub = 0.30 * used(p, "edges") * ramp(edge, 0.0065, 0.0005) * ramp(0.6 * mid + 0.5 * small, 0.30, 0.75)
    rub = rub + 0.16 * crest * ramp(big, 0.3, 0.8)
    top = ramp(n[:, 1], 0.35, 0.90) * ramp(y, 1.22, 1.34)
    rub = rub + 0.26 * uneven(c, i, p, "shoulders") * top * (0.4 + 0.6 * ramp(0.6 * big + 0.4 * mid, 0.35, 0.70))
    out = [j["forearm" + e] - 0.05 * core.unit(core.unit(j["upperarm" + e] - j["forearm" + e]) + core.unit(j["hand" + e] - j["forearm" + e])) for e in ("_l", "_r")]
    elbow = near_to(c, i, out, 0.075) * ramp(0.6 * mid + 0.4 * small, 0.25, 0.70)
    rub = rub + 0.42 * uneven(c, i, p, "elbows") * elbow
    c.mix(i, rub.clamp(0, 0.7), pale, None, None)
    c.roughen(i, -0.10 * elbow * used(p, "elbows") + 0.05 * (mid - 0.5) - 0.05 * crest)
    # Small knots of loose fibre form where the arm rubs against the ribs.
    pits = [j["upperarm" + e] + [0.0, -0.15, 0.0] for e in ("_l", "_r")]
    knots = ramp(c.noise(i, 0.0030, s + 10, 1, 1.0), 0.70, 0.82) * near_to(c, i, pits, 0.12) * ramp(mid, 0.35, 0.6) * uneven(c, i, p, "pills")
    c.mix(i, (0.45 * knots).clamp(0, 1), dye * 1.6 + 0.01, None, None)
    c.height[i] += 0.0004 * knots
    # Skin and sweat darken the cloth at the cuffs, at the neck and below the arms.
    c.tint(i, 1 - 0.16 * uneven(c, i, p, "cuffs") * near_to(c, i, pits, 0.09) * ramp(big, 0.25, 0.7))
    neck = ramp(edge, 0.030, 0.002) * ramp(y, 1.36, 1.44)
    hands = near_to(c, i, [j["hand" + e] for e in ("_l", "_r")], 0.13) * ramp(edge, 0.035, 0.002)
    c.mix(i, (0.45 * uneven(c, i, p, "cuffs") * torch.maximum(neck, hands) * (0.4 + 0.6 * ramp(mid, 0.3, 0.7))).clamp(0, 1), SOIL, None, None)
    # Dust rises from the ground. It is thick at the hem and torn at its upper end. Knees touch the ground too.
    low = float(y.min())
    dust = ramp(y - low, 0.26, 0.0) * ramp(y, 0.95, 0.70)
    dust = ramp(dust + 0.55 * (big - 0.5) + 0.35 * (mid - 0.5), 0.35, 1.05) * (0.5 + 0.5 * small)
    c.mix(i, (0.62 * uneven(c, i, p, "hem") * dust).clamp(0, 1), DUST, 0.92, None)
    knees = near_to(c, i, [j["shin" + e] + [0, 0.01, 0.06] for e in ("_l", "_r")], 0.11) * ramp(n[:, 2], -0.1, 0.6)
    c.mix(i, (0.60 * uneven(c, i, p, "knees") * ramp(knees + 0.6 * (mid - 0.5) + 0.3 * (big - 0.5), 0.25, 0.95)).clamp(0, 1), np.array(SOIL) * 0.9, 0.90, None)
    spots(c, i, p)
    grime(c, i, {"dirt": 0.45 * p.get("dirt", 1.0)}, 0.5)


def spots(c, i, p):
    """A few old stains with a darker border, and small splashes near the ground."""
    much = used(p, "stains")
    if not much:
        return
    s, x = seed_of(p), c.pos[i]
    rng = np.random.default_rng([s, 5])
    some = x[torch.tensor(rng.integers(0, len(x), 60), device=x.device)].cpu().numpy()
    torn = 0.5 * c.noise(i, 0.012, s + 21, 3) + 0.5 * c.noise(i, 0.004, s + 22, 2)
    for q in some[: int(4 + 6 * much)]:
        r = float(rng.uniform(0.006, 0.026))
        d = (x - T(q)).norm(dim=1) / r + 1.1 * (torn - 0.5)
        near = torch.nonzero(d < 1.3)[:, 0]
        if len(near):
            ring = ramp(d[near], 0.55, 0.92) * ramp(d[near], 1.12, 0.98)
            c.tint(i[near], 1 - much * float(rng.uniform(0.10, 0.26)) * (0.55 * ramp(d[near], 1.1, 0.9) + 0.45 * ring))
    low = float(x[:, 1].min())
    # Wet earth darkens cloth. In its own colour it would lie on a dark dye as a pale round spot.
    earth, light = np.array(SOIL), np.array([0.21, 0.72, 0.07])
    earth = earth * min(1.0, 0.60 * float(lin(p["colour"]) @ light) / float(earth @ light))
    drops = [q for q in some if q[1] < low + 0.22 and q[1] < 0.8][: int(14 * used(p, "hem"))]
    for q in drops:
        r = float(rng.uniform(0.0025, 0.0075))
        d = (x - T(q)).norm(dim=1) / r + 0.8 * (torn - 0.5)
        near = torch.nonzero(d < 1.2)[:, 0]
        if len(near):
            c.mix(i[near], 0.6 * ramp(d[near], 1.1, 0.8), earth, 0.92, None)


def hem(c, i, e, run, d) -> dict:
    """The relief of a hem on the dots `i`, which lie `e` metres inside the edge and at the place `run` along it."""
    mm = lambda k, x: d.get(k, x) / 1000  # noqa: E731
    wide, pitch, sewn = mm("width", 15), mm("pitch", 3.6), mm("width", 15) - mm("sewn", 2.4)
    near = ramp(e, wide + 0.012, wide + 0.004)
    wave = c.noise(i, 0.013, 401, 2)
    # The thread pulls the cloth together, so small puckers run across the hem.
    pucker = 0.5 + 0.5 * torch.cos(2 * np.pi * run / 0.0105 + 9 * (wave - 0.5))
    pull = ramp((e - sewn).abs(), 0.0085, 0.0008)
    line = ramp((e - sewn).abs(), 0.0013, 0.0005)
    c.height[i] += mm("height", 0.9) * ramp(e, wide + 0.0004, wide - 0.0004) - 0.0010 * ramp(e, 0.0016, 0.0) - 0.0005 * line - 0.00075 * pucker * pull * near
    there = ramp(((run / pitch) % 1 - 0.5).abs(), 0.36, 0.28) * ramp((e - sewn).abs(), 0.0010, 0.0005)
    c.height[i] += 0.0005 * there
    return {"e": e, "stitch": there, "pucker": pucker * pull, "wide": wide, "sewn": sewn}


def hem_colour(c, i, m: dict, d: dict, look: dict) -> None:
    """The worn colour of a hem. The fold itself and the crests of its puckers are the palest, and the band ends at the cut edge of the cloth."""
    s = seed_of(look) + 500
    e, much = m["e"], d.get("worn", 0.8)
    mid, small, thread = c.noise(i, 0.011, s, 3), c.noise(i, 0.0032, s + 1, 2), c.noise(i, 0.0013, s + 2, 1)
    band = ramp(e, m["wide"] + 0.0005, m["wide"] - 0.0005)
    fold = ramp(e, 0.0050, 0.0008)
    worn_ = 0.50 + 0.50 * fold + 0.14 * (mid - 0.5) + 0.12 * (small - 0.5) + 0.26 * (thread - 0.5) - 0.18 * (m["pucker"] - 0.5) * (m["pucker"] > 0)
    c.mix(i, much * band * ramp(worn_, -0.05, 1.05), lin(d.get("colour", (0.7, 0.55, 0.42))), None, None)
    # The cut edge of the turned cloth and the line of the stitches gather a little dirt.
    c.tint(i, 1 - 0.30 * ramp((e - m["wide"] - 0.0006).abs(), 0.0013, 0.0002) - 0.18 * ramp((e - m["sewn"]).abs(), 0.0016, 0.0006) * (1 - m["stitch"]))
    c.mix(i, 0.85 * m["stitch"], lin(d.get("thread", (0.45, 0.33, 0.25))), 0.8, None)


# ------------------------------------------------------------------ leather


def scratched(c, i, seed: int, many=((12, 0.90), (-9, 0.92), (38, 0.94), (-52, 0.945), (81, 0.95)), wide=0.0007, long=0.022):
    """Single fine scratches in several directions. They lie in patches, and most of the surface has none."""
    out = torch.zeros(len(i), device=i.device)
    for k, (angle, high) in enumerate(many):
        n = c.streaks(i, wide, long, angle, seed + k)
        out = torch.maximum(out, ramp(n + 0.22 * (c.noise(i, 0.030, seed + 10 + k, 2) - 0.5), high, high + 0.05))
    return out


def beside(c, i):
    """The places right beside something that lies on top, from 0 to 1."""
    return ramp(1 - c.near[i], 0.12, 0.60)


def worn_leather(c, i, p):
    s, dye = seed_of(p) + 300, lin(p["colour"])
    big, mid, small = c.noise(i, 0.045, s, 3), c.noise(i, 0.010, s + 1, 3), c.noise(i, 0.0028, s + 2, 2)
    edge, wear, hard = c.inward[i], used(p, "edges"), beside(c, i)
    c.fill(i, dye, p.get("rough", 0.5), 0.0)
    c.tint(i, 1.04 + 0.20 * (big - 0.5) + 0.12 * (mid - 0.5) + 0.10 * (small - 0.5))
    # Bent leather gets thin creases across the strap. They lie in groups, where the strap bends most.
    lines = torch.zeros(len(i), device=i.device)
    for k, (angle, wide, long) in enumerate(((84, 0.0032, 0.016), (97, 0.0024, 0.011), (68, 0.0030, 0.009))):
        n = c.streaks(i, wide, long, angle, s + 3 + k)
        lines = torch.maximum(lines, ramp((2 * n - 1).abs(), 0.20, 0.0) * ramp(c.noise(i, 0.020, s + 7 + k, 2), 0.42, 0.68))
    lines = p.get("cross", 1.0) * lines
    c.tint(i, 1 - 0.34 * lines)
    c.height[i] -= 0.00028 * lines
    c.roughen(i, 0.08 * lines + 0.24 * (mid - 0.5) + 0.10 * (big - 0.5))
    # Hands and sleeves have polished the middle of the strap, and the pale core of the leather shows where the dye is rubbed away.
    pale = lin(p["dry"]) if "dry" in p else (dye * 1.9 + 0.020).clip(0, 0.62)
    rub = ramp(edge, 0.0034, 0.0010) * ramp(0.50 * mid + 0.60 * small, 0.38, 0.80)
    grain = c.noise(i, 0.0012, s + 11, 1, 1.0)
    scuff = ramp(big, 0.52, 0.80) * ramp(0.45 * mid + 0.35 * small + 0.35 * grain, 0.50, 0.74)
    marks = scratched(c, i, s + 20)
    c.mix(i, (wear * (0.55 * rub + 0.20 * scuff + 0.45 * marks)).clamp(0, 0.7), pale, None, None)
    c.roughen(i, wear * (0.16 * rub + 0.14 * scuff + 0.12 * marks) - 0.10 * ramp(edge, 0.004, 0.012) * ramp(big, 0.45, 0.70))
    c.height[i] -= 0.00010 * marks + 0.00006 * scuff * small
    # The cut edge is burnished dark.
    c.tint(i, 1 - 0.45 * ramp(edge, 0.0011, 0.0003))
    # Dirt and old polish stay beside the metal pieces, and right around them the leather is pressed and smooth.
    c.mix(i, (0.36 * hard * (0.55 + 0.65 * (mid - 0.5))).clamp(0, 1), np.array(GRIME) * 0.45, 0.72, None)
    grime(c, i, p, 0.26)


# ------------------------------------------------------------------ metal


def worn_steel(c, i, p):
    s, much = seed_of(p) + 400, used(p, "metal")
    big, mid, small = c.noise(i, 0.022, s, 3), c.noise(i, 0.0065, s + 1, 3), c.noise(i, 0.0020, s + 2, 2)
    base = lin(p["colour"]) if "colour" in p else np.array(F0[p.get("metal", "steel")]) * p.get("tone", 0.8)
    c.fill(i, base, p.get("rough", 0.42), p.get("share", 1.0))
    edge, hard = c.inward[i], beside(c, i)
    marks = scratched(c, i, s + 20, ((7, 0.80), (-14, 0.84), (33, 0.87), (-48, 0.88), (78, 0.88), (-83, 0.90)), 0.0006, 0.012)
    pits = ramp(c.noise(i, 0.0021, s + 3, 1, 1.0), 0.74, 0.84) * ramp(mid, 0.40, 0.65) * (1.0 if p.get("share", 1.0) else 0.3)
    # A dull film covers the metal. It is thinnest at the edges, which rub against cloth and hands.
    film = ramp(0.55 * big + 0.45 * mid + 0.25 * (small - 0.5), 0.28, 0.72)
    shine = ramp(edge, 0.0024, 0.0005) * ramp(mid + 0.4 * (small - 0.5), 0.25, 0.60)
    c.tint(i, 1.03 - much * (0.32 * film * (1 - shine) + 0.45 * pits) + 0.18 * shine)
    c.roughen(i, much * (0.22 * film * (1 - shine) + 0.10 * (small - 0.5) + 0.12 * marks + 0.16 * pits) - 0.06 * shine)
    c.tint(i, 1 + 0.30 * much * marks * (small - 0.35))
    c.height[i] -= 0.00006 * marks + 0.00012 * pits
    # Dirt fills the corners and the foot of every piece.
    foot = (0.9 * hard + 0.6 * c.hollow[i]).clamp(0, 1)
    m = ramp(foot + 0.45 * (mid - 0.5) + 0.25 * (small - 0.5), 0.20, 0.75) * (0.55 + 0.6 * much)
    c.mix(i, (0.85 * m).clamp(0, 1), GRIME, 0.80, 0.0)
