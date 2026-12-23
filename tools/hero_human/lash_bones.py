"""Bones that keep the upper lashes in front of the skin.

The lashes grow at the edge of the lid. When the brow comes down while the lid is raised, the fold above the lid covers
that edge. On a real face the fold pushes the lashes forward, and they come out below it. Lashes that only follow the edge
go into the skin instead. So the outer part of the upper lashes hangs on three bones of its own at each eye. They follow the
lid as the edge does, and they move forward as far as the skin in front of them asks for.

The lashes of a closed eye point forward and down over the cheek. The lid alone does not turn them that far. Their tips would
stand as high as their roots, and from the front the bend would look like a hard edge. So the bones also turn them down as the
eye closes.
"""
from __future__ import annotations

import copy

import numpy as np

import common as c
import expressions as ex
import lids_meet

# Where the bones of one eye sit along the lid, from the nose outward.
SPOTS = (0.15, 0.5, 0.85)
# Along a lash (0 at the lid, 1 at the tip), the lid's bones give way to the lashes' own between these two.
OWN_FROM, OWN_ALL = 0.02, 0.34
# The part of a lash that must be seen, and how far (metres) it stays in front of the skin.
SEEN_FROM, CLEAR = 0.3, 0.0004
# How far (metres) below the middle of the eye the skin still counts. It holds the lower lid and the top of the cheek.
BELOW = 0.018
# How far (radians) the tips of the lashes turn down on a closed eye, and between which places along a lash that turn comes in.
DROOP, DROOP_FROM, DROOP_ALL = 0.8, 0.0, 0.5
COLUMNS, ROWS = 34, 7
ROUNDS = 6


def examples(names: list[str]) -> np.ndarray:
    """The faces that matter: every control near the eyes alone, and the mixes in which a brow meets a lid."""
    both = lambda **d: ex.both_sides(d, names)  # noqa: E731
    out = []
    near = ("eyes_closed", "upper_lid_raiser", "lid_tightener", "eyes_look_up", "eyes_look_down", "eyes_look_left", "eyes_look_right",
            "brow_lowerer", "inner_brow_raiser", "outer_brow_raiser", "cheek_raiser", "nose_wrinkler", "lip_corner_puller", "upper_lip_raiser")
    for n in near:
        out += [ex.both_sides({n: t}, names) for t in (0.5, 1.0)]
    for t in (0.25, 0.75):
        out.append(both(eyes_closed=t))
    # A wide eye below a low brow, as in anger, and below raised and knitted brows, as in fear.
    for low in (0.5, 1.0):
        for wide in (0.3, 0.6, 1.0):
            out.append(both(brow_lowerer=low, upper_lid_raiser=wide))
            out.append(both(brow_lowerer=low, upper_lid_raiser=wide, lid_tightener=0.5, cheek_raiser=0.3))
            out.append(both(brow_lowerer=low, upper_lid_raiser=wide, inner_brow_raiser=0.8, cheek_raiser=0.6))
    out += [both(brow_lowerer=0.8, nose_wrinkler=0.7), both(brow_lowerer=0.8, lid_tightener=0.8), both(brow_lowerer=1, eyes_look_up=0.6),
            both(inner_brow_raiser=1, outer_brow_raiser=1, upper_lid_raiser=1), both(inner_brow_raiser=1, brow_lowerer=0.6),
            both(cheek_raiser=0.8, lip_corner_puller=1, eyes_closed=0.25), both(brow_lowerer=1, eyes_closed=1), both(brow_lowerer=0.6, eyes_closed=0.5),
            both(cheek_raiser=1, eyes_closed=1), both(brow_lowerer=0.6, eyes_look_down=0.6)]
    # Blinks and closed eyes in a smile, in pain and in sadness.
    out += [both(cheek_raiser=0.3, lip_corner_puller=0.7, eyes_closed=1), both(cheek_raiser=0.6, lip_corner_puller=0.95, eyes_closed=1),
            both(cheek_raiser=0.6, lip_corner_puller=0.95, eyes_closed=0.5), both(cheek_raiser=0.7, nose_wrinkler=0.4, brow_lowerer=0.6, eyes_closed=1),
            both(inner_brow_raiser=0.5, brow_lowerer=0.4, eyes_closed=1)]
    return np.array(out)


def _behind(points: np.ndarray, way: np.ndarray, tri: np.ndarray) -> np.ndarray:
    """How far each point must go along its way to come out of the skin. 0 for a point that is not inside."""
    a, e1, e2 = tri[:, 0], tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0]
    p = np.cross(way[:, None], e2[None])
    det = (p * e1).sum(2)
    det = np.where(np.abs(det) < 1e-12, 1e-12, det)
    s = points[:, None] - a[None]
    u = (s * p).sum(2) / det
    q = np.cross(s, e1[None])
    v = (way[:, None] * q).sum(2) / det
    t = (e2 * q).sum(2) / det
    t = np.where((u >= 0) & (v >= 0) & (u + v <= 1) & (t > 0) & (t < 0.012), t, np.inf)
    first = t.argmin(1)
    k = np.arange(len(t))
    # A point is inside when the first piece of skin on its way is seen from behind.
    leaves = (np.cross(e1, e2)[first] * way).sum(1) > 0
    return np.where(np.isfinite(t[k, first]) & leaves, t[k, first], 0)


class Lashes:
    """The lashes of one head in the head model's own space, and the bones that they get."""

    def __init__(self, h, part) -> None:
        self.rig, self.rest, self.eyes, self.plain = h.rig, h.unplace(h.placed), h.unplace(h.eyes), h.matrices
        self.names, self.m = h.rig.names + lids_meet.NAMES, np.concatenate([h.matrices, h.meet], 2)
        rows = part.uv[:, 1]
        # The tips of the lower lashes and the roots of the upper ones share a line of the picture, so whole sheets are told apart.
        self.upper = np.repeat(rows.reshape(-1, COLUMNS * ROWS).min(1) >= 0.5, COLUMNS * ROWS)
        self.t = np.where(self.upper, 2 * rows - 1, 2 * rows)
        self.v = h.unplace(part.v)
        self.source = part.source
        self.left = self.v[:, 0] > 0
        k = np.zeros(len(self.v))
        block = np.repeat(np.linspace(0, 1, COLUMNS), ROWS)
        for at in range(0, len(k), len(block)):
            k[at : at + len(block)] = block
        # Every second lash is enough for the fit.
        self.half = np.round(k * (COLUMNS - 1)).astype(int) % 2 == 0
        own = np.where(self.upper, c.smoothstep(OWN_FROM, OWN_ALL, self.t), 0.0)
        share = np.stack([np.interp(k, SPOTS, row) for row in np.eye(len(SPOTS))], 1)
        self.w = np.concatenate([own[:, None] * share * self.left[:, None], own[:, None] * share * ~self.left[:, None]], 1)
        self.edge = self.rig.w[self.source] * (1 - own)[:, None]
        self.count = 2 * len(SPOTS)
        g = c.gnm()
        q = g.quads[np.all(g.group("skin_exterior")[g.quads], axis=1)]
        self.skin = []
        for e in self.eyes:
            near = q[(np.linalg.norm(self.rest[q].mean(1) - e, axis=1) < 0.028) & (self.rest[q].mean(1)[:, 1] > e[1] - BELOW)]
            self.skin.append(np.concatenate([near[:, [0, 1, 2]], near[:, [0, 2, 3]]]))
        pivots = self.rig.pivots(self.rest, self.eyes)
        # Each bone turns about the lashes' own roots, so it can bend them down on a closed eye.
        root = self.upper & (np.abs(self.t - 1 / (ROWS - 1)) < 1e-3)
        near = np.concatenate([share * self.left[:, None], share * ~self.left[:, None]], 1) * root[:, None]
        self.pivot = (near.T @ self.v) / near.sum(0)[:, None]
        self.all_pivots = np.concatenate([pivots, self.pivot])

    def engine(self, w: np.ndarray) -> np.ndarray:
        """The weights that the engine makes of the weights `w` of the controls."""
        return np.concatenate(lids_meet.closing(self.rig.names, self.plain, w, 0.0))

    def start(self) -> np.ndarray:
        """Each new bone begins as the mean of the lid's bones that carry the edge there now."""
        out = np.zeros((self.count, *self.m.shape[1:]))
        for b in range(self.count):
            mass = (self.w[:, b][:, None] * self.rig.w[self.source]).sum(0)
            for a in np.nonzero(mass > 0)[0][1:] if mass[0] > 0 else np.nonzero(mass > 0)[0]:
                m = self.m[a].copy()
                # A bone with another pivot slides by the difference.
                off = self.all_pivots[a] - self.pivot[b]
                m[:3] += -np.cross(self.m[a][3:].T, off).T
                out[b] += mass[a] / mass.sum() * m
        return out

    def posed(self, w: np.ndarray, own: np.ndarray | None) -> np.ndarray:
        """The lashes with their own bones, or as they were without them."""
        m = np.concatenate([self.m, own]) if own is not None else self.m
        weights = np.concatenate([self.edge, self.w], 1) if own is not None else self.rig.w[self.source]
        x = m @ w
        r = ex.rotation(x[:, 3:])
        out = np.zeros_like(self.v)
        for b in np.nonzero(weights.any(0))[0]:
            p = self.all_pivots[b]
            out += weights[:, b][:, None] * ((self.v - p) @ r[b].T + p + x[b, :3])
        return out

    def drooped(self, at: np.ndarray, closed: float) -> np.ndarray:
        """The lashes at `at` with their tips turned down as far as the eye is closed."""
        out = at.copy()
        rows = np.nonzero(self.upper)[0].reshape(-1, ROWS)
        p = at[rows]
        along = p[:, -1] - p[:, 0]
        axis = np.stack([along[:, 2], np.zeros(len(p)), -along[:, 0]], 1)
        axis /= np.linalg.norm(axis, axis=1, keepdims=True)
        middle = 0.5 * (self.t[rows[0]][1:] + self.t[rows[0]][:-1])
        for i, q in enumerate(DROOP * closed * c.smoothstep(DROOP_FROM, DROOP_ALL, middle)):
            step = (p[:, i + 1] - p[:, i])[:, :, None]
            out[rows[:, i + 1]] = out[rows[:, i]] + (ex.rotation(axis * q) @ step)[:, :, 0]
        return out

    def hidden(self, w: np.ndarray, at: np.ndarray, every: bool = True) -> tuple[np.ndarray, np.ndarray]:
        """How far (metres) each lash point lies behind the skin, and the way out."""
        skin = self.rig.pose(self.rest, self.eyes, self.m, w)
        deep, way = np.zeros(len(at)), np.zeros_like(at)
        for left, tri, e in zip((True, False), self.skin, self.eyes):
            k = np.nonzero(self.upper & (self.left == left) & (every | self.half))[0]
            d = at[k] - e
            out = np.stack([0.5 * d[:, 0], -0.25 * np.abs(d[:, 2]), d[:, 2]], 1)
            out /= np.linalg.norm(out, axis=1, keepdims=True)
            way[k] = out
            deep[k] = _behind(at[k], out, skin[tri])
        return deep, way

    def fit(self) -> np.ndarray:
        """How the controls move the lash bones: `(bones, 6, controls)`."""
        names = self.names
        asked = examples(self.rig.names)
        ways = np.array([self.engine(w) for w in asked])
        first = self.start()
        now = first.copy()
        b = copy.copy(self.rig._bones())
        b.names = names
        k = np.nonzero(self.upper & (self.t > 0.05) & self.half)[0]
        n = self.rig.w.shape[1]
        b.count = n + self.count
        b.rest, b.examples, b.pivot = self.v[k], ways, self.all_pivots
        b.w = np.concatenate([self.edge, self.w], 1)[k]
        half = len(SPOTS)
        own_twin = np.r_[np.arange(half) + half, np.arange(half)] + n
        b.twin = np.r_[np.arange(n), own_twin]
        # The edge itself gives the place of every lash, and the skin in front of it pushes it out.
        home = np.stack([self.drooped(self.posed(w, None), shut) for w, shut in zip(ways, asked[:, names.index("eyes_closed_l")])])
        push = np.zeros_like(home)
        seen = self.upper & (self.t >= SEEN_FROM)
        size = np.ones((len(ways), len(self.v)))
        for _ in range(ROUNDS):
            for i, w in enumerate(ways):
                deep, way = self.hidden(w, self.posed(w, now), every=False)
                more = np.where(seen & (deep > 0), deep + CLEAR, 0)
                push[i] += more[:, None] * way
                size[i] = np.where(more > 0, 3.0, size[i])
            b.size = np.ones(len(k))
            b.move = (home + push)[:, k] - self.v[k]
            b.m = np.concatenate([self.m, now])
            _solve(b, first, range(n, n + self.count))
            now = 0.5 * (b.m[n:] + _mirrored(b.m[n:], names, half))
        return now


def _mirrored(m: np.ndarray, names: list[str], half: int) -> np.ndarray:
    swap = [names.index(ex.other_side(x)) for x in names]
    return m[np.r_[np.arange(half) + half, np.arange(half)]][:, :, swap] * np.array([-1, 1, 1, 1, -1, -1.0])[None, :, None]


def _solve(b, first: np.ndarray, only) -> None:
    keep = b.m.copy()
    n = len(b.m) - len(first)
    b.fit_bones(sweeps=3, ridge=3e-3, toward=np.concatenate([keep[:n], first]), only=list(only))
    b.m[:n] = keep[:n]


def add(h, part) -> dict:
    """The bones for the lashes `part` of the head `h`: their pivots (placed), their matrices, and the share of each bone for each point."""
    from rig_fit import RIG

    x = Lashes(h, part)
    m = c.kept("lashes", (*c.code("lash_bones", "lids_meet", "expressions", "face_bones", "rig_fit"), RIG, x.rig.w, x.rest, x.eyes, x.m, x.v), x.fit)
    return {"pivots": h.place(x.pivot), "m": m, "w": x.w, "edge": 1 - x.w.sum(1), "fit": x}


if __name__ == "__main__":
    import json
    import sys

    from build_head import Head

    if len(sys.argv) > 1 and sys.argv[1].endswith(".json"):
        import character

        from pathlib import Path

        path = Path(sys.argv[1])
        h = character.head(json.loads(path.read_text(encoding="utf-8")), path.parent)
    else:
        h = Head(sys.argv[1] if len(sys.argv) > 1 else "female")
    part = next(p for p in h.parts.build(h.full, h.eyes, h.scale, h.ring, h.ring_n, "x") if p.name == "hd_lash")
    got = add(h, part)
    x, names = got["fit"], h.rig.names
    seen = x.upper & (x.t >= 0.3)
    for label, d in (("rest", {}), ("low brow", dict(brow_lowerer=1)), ("wide", dict(upper_lid_raiser=1)), ("low and wide .4", dict(brow_lowerer=1, upper_lid_raiser=0.4)),
                     ("low and wide", dict(brow_lowerer=1, upper_lid_raiser=1)), ("crying", dict(brow_lowerer=1, upper_lid_raiser=0.97, inner_brow_raiser=0.87, cheek_raiser=1, lid_tightener=0.25)),
                     ("closed", dict(eyes_closed=1)), ("half closed", dict(eyes_closed=0.5)), ("smile", dict(cheek_raiser=0.8, lip_corner_puller=1)),
                     ("closed in smile", dict(cheek_raiser=0.6, lip_corner_puller=0.95, eyes_closed=1)), ("closed in anger", dict(brow_lowerer=0.75, eyes_closed=1))):
        w = x.engine(ex.both_sides(d, names))
        a, b = x.posed(w, None), x.posed(w, got["m"])
        da, db = x.hidden(w, a)[0][seen], x.hidden(w, b)[0][seen]
        off = np.linalg.norm(b - a, axis=1)[x.upper] * 1000
        print(f"{label:16s} hidden before {np.mean(da > 0):4.0%} (deepest {da.max()*1000:.1f} mm), now {np.mean(db > 0):4.0%} ({db.max()*1000:.1f} mm), moved by {off.mean():.1f} mm on average, {off.max():.1f} at most")
