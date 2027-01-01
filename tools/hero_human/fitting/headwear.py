"""Fits hats, helmets and other things that are worn on the head.

A hat is one stiff piece. It sits on the skull with a little room for hair, and it changes its place and its size with every
slider of the head. Each slider channel moves the hat by seven numbers: three for the place, one for the tilt, three for
the width, height and depth. The numbers are chosen so that no channel brings the hat closer to the
skin. The channels are added up, so a mixture of sliders cannot do so either.

Hair below a hat is pressed against the scalp, and hair that nobody can see is left out. See `hair_under.py`.
"""
from __future__ import annotations

import json
import sys
from functools import lru_cache

import numpy as np
from scipy.optimize import linprog

import core as c
import rays

if str(c.HERE.parent) not in sys.path:
    sys.path.append(str(c.HERE.parent))

WAYS = ("x", "y", "z", "tilt", "width", "height", "depth")
ROOM = 0.006      # Pressed hair needs this much room between the scalp and the hat.
LEAST = 0.0015    # Even a place that touched its maker's head keeps this distance, so that no mixture of sliders brings the scalp through.
TOUCH = 0.012     # Places of the hat that are this close to its room lie on the head.
FAR = 0.060       # Farther away, the hat has nothing to do with the skin.


class Head:
    """The skin of the base head in the axes of our bodies, and how each channel moves it."""

    def __init__(self, gender: str) -> None:
        self.gender = gender
        with np.load(c.HERO / f"neck_{gender}.npz") as z:
            self.v, q = z["full"].astype(np.float64), z["quads"].astype(int)
        f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
        self.f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]
        with np.load(c.HERO / f"face_sliders_{gender}.npz") as z:
            self.face = {str(n): m.astype(np.float64) for n, m in zip(z["names"], z["moves"])}
        self.used = np.unique(self.f)

    @lru_cache(maxsize=4)
    def shapes(self) -> dict:
        """The complete faces of the bank, such as those of the KOTOR characters."""
        path = c.HERO / f"shapes_{self.gender}.npz"
        if not path.is_file():
            return {}
        with np.load(path) as z:
            return {f"shape:{i}": m.astype(np.float64) for i, m in zip(z["ids"], z["moves"])}

    def body(self) -> dict:
        """How the body's channels move the whole head: a factor for its size and a move. `head_bank.py` uses the same rule."""
        b, moves = c.body(self.gender), c.moves(self.gender)
        import common

        old = np.unique(b["f"][common.body(self.gender)["head_faces"]])
        eyes = np.load(c.HERO / f"base_{self.gender}.npz")
        top = b["v"][old][:, 1].max()
        old = old[b["v"][old][:, 1] > top - 0.10]
        del eyes
        out = {}
        for name, d in moves.items():
            if name.startswith("corr:") or np.abs(d[old]).max() < 2e-5:
                continue
            k = c.similarity(b["v"][old], b["v"][old] + d[old])[0]
            t = (b["v"][old] + d[old]).mean(0) - k * b["v"][old].mean(0)
            out[name] = (k - 1) * self.v + t * [0, 1, 1]
        return out

    def channels(self) -> dict:
        return {**self.face, **self.shapes()}


def ways(p: np.ndarray, middle: np.ndarray) -> np.ndarray:
    """How a point moves for each of the numbers in `WAYS`: points x 3 x 7."""
    q = p - middle
    a = np.zeros((len(p), 3, 7))
    a[:, range(3), range(3)] = 1
    a[:, 1, 3], a[:, 2, 3] = -q[:, 2], q[:, 1]
    for k in range(3):
        a[:, k, 4 + k] = q[:, k]
    return a


def least(a: np.ndarray, need: np.ndarray, pull: np.ndarray, cost: np.ndarray, stiff: bool, now=None) -> np.ndarray:
    """The best seven numbers with which every place moves away from the head by at least `need`.

    `a` holds how far each place moves away from the head for each of the seven ways. `pull` is the price of each number, which
    is negative for a number that should grow. `cost` is a price for its size in both directions. A stiff hat has one size for
    all directions. `now` holds the numbers that `need` was measured with.
    """
    n = a.shape[1]
    now = np.zeros(n) if now is None else now
    # The unknowns are the seven numbers split into their positive and negative parts, how much the sizes differ, and what is
    # missing where the head leaves no way out. That last one is so dear that it stays zero whenever it can.
    c0 = np.r_[pull + cost, -pull + cost, 0.05, 100.0]
    rows = [np.c_[-a, a, np.zeros(len(a)), -np.ones(len(a))]]
    lim = [-need - a @ now]
    for i, j in ((4, 5), (4, 6), (5, 6)):
        for s in (1, -1):
            r = np.zeros(2 * n + 2)
            r[i], r[j], r[n + i], r[n + j], r[-2] = s, -s, -s, s, -1
            rows.append(r[None])
            lim.append([0.0])
    hi = np.r_[np.tile([0.06, 0.06, 0.06, 0.12, 0.5, 0.5, 0.5], 2), 0.0 if stiff else 0.10, 1.0]
    got = linprog(c0, np.concatenate(rows), np.concatenate(lim), bounds=np.c_[np.zeros(2 * n + 2), hi], method="highs")
    if got.x is None:
        raise ValueError(f"The hat does not fit on this head: {got.message}")
    return got.x[:n] - got.x[n : 2 * n]


def dense(v: np.ndarray, f: np.ndarray, edge: float = 0.009):
    """Points spread over the triangles, as shares of their corners, so that no gap is larger than `edge`."""
    tri, share = [np.zeros(0, int)], [np.zeros((0, 3))]
    long = np.linalg.norm(v[f] - v[np.roll(f, 1, 1)], axis=2).max(1)
    k = np.clip(np.ceil(long / edge).astype(int), 1, 12)
    for n in np.unique(k):
        i, j = np.meshgrid(np.arange(n + 1), np.arange(n + 1))
        on = i + j <= n
        s = np.stack([i[on], j[on], n - i[on] - j[on]], 1) / n
        t = np.nonzero(k == n)[0]
        tri.append(np.repeat(t, len(s)))
        share.append(np.tile(s, (len(t), 1)))
    return np.concatenate(tri), np.concatenate(share)


def signed(p, v, f):
    """For places near a head: the skin below them, its outward way and the distance. Inside the head it is negative."""
    foot, t, w, _ = c.B.Surface(v, f, 16).closest(p)
    n = c.normals(v, f)
    n = c.unit((w[..., None] * n[f[t]]).sum(1))
    o = p - foot
    d = np.linalg.norm(o, axis=1)
    # Next to an ear the nearest skin may face away. Nothing that is worn lies 15 mm deep in a head, so that is a place outside.
    side = np.where(((o * n).sum(1) < 0) & (d < 0.015), -1.0, 1.0)
    way = np.where((d > 0.004)[:, None], o * (side / np.maximum(d, 1e-9))[:, None], n)
    return foot, t, w, c.unit(way), side * d


def skull(v: np.ndarray):
    """The box of a skull from the bridge of the nose upward: its middle and its size in metres."""
    top = v[:, 1].max()
    size = 0.22 * (top - v[:, 1].min()) / 1.73 if np.ptp(v[:, 1]) > 1 else 0.24
    line = v[(np.abs(v[:, 0]) < 0.05 * size) & (v[:, 1] > top - size)]
    line = line[line[:, 2] > np.median(v[v[:, 1] > top - size][:, 2])]
    nose = line[line[:, 2].argmax()]
    # Going up from the tip of the nose, the bridge is where the profile lies farthest back before the brow.
    up = line[(line[:, 1] > nose[1] + 0.08 * size) & (line[:, 1] < nose[1] + 0.30 * size)]
    bridge = up[up[:, 2].argmin(), 1]
    cap = v[v[:, 1] > bridge + 0.10 * size]
    lo, hi = cap.min(0), cap.max(0)
    lo[1], hi[1] = bridge, top
    return 0.5 * (lo + hi), hi - lo


def first_place(g, x, src, head: Head, stiff: bool) -> np.ndarray:
    """The hat as one piece on our head, placed by the box of its maker's skull and the box of ours.

    The warp of `place.py` is only right close to the skin, and a high crown would lose its form in it.
    """
    if src.v is None:
        k, r, t = c.similarity(g.v, x)
        return k * g.v @ r.T + t
    (m0, s0), (m1, s1) = skull(src.v), skull(head.v[head.used])
    k = s1 / s0
    c.say(f"  our skull is {k[0]:.2f} times as wide, {k[1]:.2f} times as high and {k[2]:.2f} times as deep as the one that the hat was made on")
    return m1 + (g.v - m0) * (np.full(3, k.mean()) if stiff else k)


class Hat:
    """A hat on the base head, and its seven numbers for each channel."""

    def __init__(self, g: c.Garment, x: np.ndarray, head: Head, settings: dict, made_on=None) -> None:
        """`x` are the first places of the hat's points. `made_on` holds the points and triangles of the head it was made on."""
        self.g, self.head, self.settings = g, head, settings
        self.stiff = bool(settings.get("stiff", False))
        self.v = x
        self.tri, self.share = dense(self.v, g.f)
        room = float(settings.get("room", ROOM))
        self.room = np.full(len(self.tri), room)
        if made_on is not None:
            # A sweatband that touched its maker's head may lie closer than the rest.
            was = np.einsum("nk,nkc->nc", self.share, g.v[g.f[self.tri]])
            self.room = np.clip(signed(was, *made_on)[4], min(LEAST, room), room)
        self.middle = self._middle()
        self.seat()

    SHARE = 0.15

    def _middle(self) -> np.ndarray:
        top = self.head.v[self.head.used]
        top = top[top[:, 1] > top[:, 1].max() - 0.13]
        return np.array([0.0, *(0.5 * (top.min(0) + top.max(0)))[1:]])

    def places(self, v=None) -> np.ndarray:
        v = self.v if v is None else v
        return np.einsum("nk,nkc->nc", self.share, v[self.g.f[self.tri]])

    def near(self, p, head_v):
        return signed(p, head_v, self.head.f)

    def seat(self) -> None:
        """Moves, tilts and scales the hat until it lies on the head with its room for hair."""
        start, now = self.v.copy(), np.zeros(7)
        # The hat becomes as small as it can and stays close to the place that its maker gave it.
        pull, cost = np.r_[0, 0, 0, 0, 0.1, 0.1, 0.1], np.r_[2.0, 2.0, 2.0, 0.3, 0, 0, 0]
        for _ in range(40):
            p = self.places()
            _, _, _, way, d = self.near(p, self.head.v)
            on = d < FAR
            # The nearest skin changes while the hat moves, so it goes in steps of at most 6 mm.
            a = np.einsum("nc,nck->nk", way[on], ways(self.places(start)[on], self.middle))
            new = least(a, np.minimum(self.room[on] - d[on], 0.006), pull, cost, self.stiff, now)
            step = np.abs(ways(start, self.middle) @ (new - now)).max()
            now = now + (new - now) * min(1.0, 0.008 / max(step, 1e-9))
            self.v = start + ways(start, self.middle) @ now
            if step < 3e-4:
                break
        self.seated = now
        p = self.places()
        self.foot, self.t, self.w, self.way, self.d = self.near(p, self.head.v)
        on = self.d < self.room + TOUCH
        c.say(f"  the hat sits {1000 * self.d.min():.1f} mm or more from the skin (middle of the touching places {1000 * np.median(self.d[on]):.1f} mm). "
              f"Its size changed by {100 * now[4]:+.1f}, {100 * now[5]:+.1f} and {100 * now[6]:+.1f} % in width, height and depth, and it moved by {1000 * np.linalg.norm(now[:3]):.1f} mm and tilted by {np.degrees(now[3]):.1f} degrees")

    def numbers(self, move: np.ndarray) -> np.ndarray:
        """The seven numbers for a change of the head's skin."""
        on = self.d < FAR
        p = self.places()[on]
        skin = np.einsum("nk,nkc->nc", self.w[on], move[self.head.f[self.t[on]]])
        a = np.einsum("nc,nck->nk", self.way[on], ways(p, self.middle))
        need = (skin * self.way[on]).sum(1)
        if np.abs(need).max() < 5e-5:
            return np.zeros(7)
        # Each channel may use up a small share of the room that a place has to spare. Otherwise the hat would become loose when many are added.
        need = need - self.SHARE * np.clip(self.d[on] - self.room[on] - 0.001, 0, None)
        pull = a[self.d[on] < self.room[on] + TOUCH].mean(0) + np.r_[0, 0, 0, 0, 0.01, 0.01, 0.01]
        return least(a, need, pull, np.r_[0.02, 0.02, 0.02, 0.004, 0.002, 0.002, 0.002], self.stiff)

    def fit_channels(self) -> dict:
        self.channels = {n: x for n, m in self.head.channels().items() if np.abs(x := self.numbers(m)).max() > 1e-5}
        for n, m in self.head.body().items():
            a = np.concatenate(ways(self.head.v[self.head.used], self.middle))
            self.channels[n] = np.linalg.lstsq(a, m[self.head.used].ravel(), rcond=None)[0]
        return self.channels

    def on(self, parts) -> np.ndarray:
        """The hat for a list of (channel, weight)."""
        m = sum((w * self.channels[n] for n, w in parts if n in self.channels), np.zeros(7))
        return self.v + ways(self.v, self.middle) @ m

    def matrix(self, parts=()) -> np.ndarray:
        """The same as a 3 x 4 matrix for places in the axes of our bodies."""
        m = sum((w * self.channels[n] for n, w in parts if n in self.channels), np.zeros(7))
        a = ways(np.eye(3) + self.middle, self.middle) @ m - ways(self.middle[None], self.middle) @ m
        r = np.eye(3) + a.T
        return np.c_[r, self.middle + m[:3] - r @ self.middle]

    # ------------------------------------------------ the check

    def check(self, count: int = 200, seed: int = 11) -> dict:
        """The least distance between hat and skin on the base head, all channel ends and `count` random heads."""
        moves = self.head.channels()
        names = sorted({n.rsplit(":", 1)[0] for n in self.head.face})
        shapes = list(self.head.shapes())
        r = np.random.default_rng(seed)
        groups = {"base head": [[]], "all slider ends": [[(n, 1.0)] for n in moves]}
        some = []
        for k in range(count):
            x = r.uniform(-1, 1, len(names)) if k % 2 else np.clip(r.normal(0, 0.35, len(names)), -0.9, 0.9)
            parts = [(f"{n}:{'pos' if q > 0 else 'neg'}", abs(q)) for n, q in zip(names, x)]
            if shapes and k % 4 == 0:
                parts.append((shapes[r.integers(len(shapes))], r.uniform(0, 1)))
            some.append([p for p in parts if p[0] in moves])
        groups[f"{count} random heads"] = some
        out = {}
        f, near = self.g.f, self.d < 0.04
        # The scalp below the hat, as a line from the skin outward finds it.
        ids = self.head.used
        n = c.normals(self.head.v, self.head.f)[ids]
        skin = ids[np.isfinite(rays.first_hit(self.head.v[ids], n, self.v, f, 0.06)[0])]
        for label, bodies in groups.items():
            low, above, loose = [], [], []
            for parts in bodies:
                head = self.head.v + sum((w * moves[n] for n, w in parts), np.zeros_like(self.head.v))
                hat = self.on(parts)
                d = self.near(self.places(hat)[near], head)[4]
                low.append(d.min())
                loose.append(np.median(d[(self.d < self.room + TOUCH)[near]]))
                n = c.normals(head, self.head.f)[skin]
                free = ~np.isfinite(rays.first_hit(head[skin], n, hat, f, 0.10)[0])
                above.append(float((free & np.isfinite(rays.first_hit(head[skin], -n, hat, f, 0.02)[0])).mean()))
            out[label] = {"least gap mm": 1000 * min(low), "gap at the band, middle mm": 1000 * float(np.median(loose)),
                          "gap at the band, loosest mm": 1000 * max(loose), "skin through the hat, worst head %": 100 * max(above)}
            c.say(f"  {label:18s} " + ", ".join(f"{k} {v:.2f}" for k, v in out[label].items()))
        return out


def fit(name: str) -> Hat:
    """Reads the outfit file of a hat, puts the hat on the base head and works out its channels."""
    import outfit
    from place import Skin, bring_in

    o = outfit.load(name)
    if o["slot"] != "head":
        raise SystemExit(f'{name}: "slot" has to be "head" for a hat')
    c.say(f"{o['name']}: {o['label']}, for the {o['gender']} head")
    skin = Skin(o["gender"], o["chest_fit"])
    g, x, src = bring_in(outfit.source_path(o), skin, o)
    g = outfit.outward(g, x, skin)
    head = Head(o["gender"])
    x = first_place(g, x, src, head, bool(o.get("stiff", False)))
    hat = Hat(g, x, head, o, None if src.v is None else (src.v, src.f))
    hat.fit_channels()
    folder = c.OUTFITS / o["name"]
    folder.mkdir(parents=True, exist_ok=True)
    table = {"version": 1, "name": o["name"], "label": o["label"], "gender": o["gender"], "hook": "head_g", "middle": rounded(hat.middle),
             "ways": list(WAYS), "stiff": hat.stiff, "channels": {n: rounded(m) for n, m in hat.channels.items()}}
    (folder / "gear.json").write_text(json.dumps(table, indent=1), encoding="utf-8")
    c.say(f"  {len(hat.channels)} channels move the hat, by up to {1000 * max(np.abs(ways(hat.v, hat.middle) @ m).max() for m in hat.channels.values()):.1f} mm")
    return hat


def rounded(a) -> list:
    return [round(float(x), 6) for x in a]


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        fit(arg).check()
