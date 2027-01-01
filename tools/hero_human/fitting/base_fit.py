"""Puts the clearance under a garment on the base body: the wanted distance to the skin, and the order of its layers."""
from __future__ import annotations

import numpy as np

import core as c
import layers as ly
import rigid as rg
from below import Below
from contact import Contact
from push import Lift
from underwear import underwear

# The least distance between the skin and a garment of each layer, in metres.
CLEAR = {"skin": 0.0015, "under": 0.003, "middle": 0.005, "outer": 0.008, "belt": 0.012}
# The largest lift of one round.
MOST = 0.04
# The foot inside a shoe is never seen, so shoes may sit close.
SHOE = 0.002


class Fitted:
    """A garment on the base body, with all that is needed to keep it outside of any other body.

    `x` holds its points, `out` the way outward at each point, `contact` the skin below it, `layers` the order of its own
    layers, and `rigid` its hard parts.
    """

    def __init__(self, g: c.Garment, warped: np.ndarray, skin, settings: dict, lower=(), log=True) -> None:
        self.g, self.skin, self.settings, self.f = g, skin, settings, g.f
        self.part = c.pieces(g.f, len(g.v))
        feet = settings.get("slot") == "feet"
        self.clear = settings.get("clearance", SHOE if feet else CLEAR[settings.get("layer", "middle")])
        hard = rg.find(g, warped, self.part, settings)
        self.rigid = rg.Rigid(warped, g.f, hard)
        x = self.rigid.place(g.v, warped)
        self.hard = hard
        # The middles of the triangles are watched too, because a flat triangle can cut through round skin.
        self.contact = Contact(self.watched(x), skin.v, skin.f)
        gap, n, tri, share = self.contact.measure(self.watched(x), skin.v, True)
        k = len(x)
        reach = settings.get("reach", 0.03)
        out = c.unit(Lift(x, g.f, reach).smooth(n[:k]))
        # A buckle lies on one side and is lifted as a whole. A sole goes around the foot, so it has no single way out.
        flat = np.full(k, -1)
        for h in np.unique(hard[hard >= 0]):
            i = hard == h
            if np.linalg.norm(out[i].mean(0)) > 0.8:
                flat[i] = h
        self.around = bool((flat != hard).any())
        self.lift = Lift(x, g.f, reach, flat)
        self.out = c.unit(rg.mean_of(flat, out))
        self.below = Below(list(lower)) if lower else None
        self.layers = ly.Layers(x, g.f, self.out, self.part, self.below)
        self.level = self.layers.levels(self.part)
        # The sole lies below the foot and may reach into it, because the foot is never seen inside the shoe.
        self.want = np.full(k, self.clear)
        if c.has_shoes(settings):
            if not feet:
                self.want -= (self.clear - SHOE) * (1 - c.smoothstep(0.08, 0.16, x[:, 1]))
            self.want[(hard >= 0) & (flat < 0)] = -1.0
            self.want[x[:, 1] < 0.03] = -1.0
        self.want = np.concatenate([self.want, self.want[g.f].min(1)])
        # The underwear lies between the skin and the cloth, and it needs its own room.
        below = (share * underwear(skin.gender).thick[skin.f[tri]]).sum(1)
        self.want = np.where(self.want > 0, np.maximum(self.want, below + 0.4 * self.clear), self.want)
        # In a pose the garment may come closer, but never closer than the underwear is thick.
        self.close = np.where(self.want > 0, np.maximum(0.4 * self.want, below + 5e-4), 0.4 * self.want)
        self.before = gap[:k].copy()
        self.first = x.copy()
        self.x = self.settle(x, skin.v)
        # The lift brings other places on top of each other, for example a hem and the edge of a shoe.
        for _ in range(2):
            found = ly.Layers(self.x, g.f, self.out, self.part, self.below)
            if (found.start >= 0).all():
                break
            self.layers.add(found)
            self.x = self.settle(self.x, skin.v)
        self.gap = self.contact.measure(self.watched(self.x), skin.v)
        if log:
            c.say(f"  {len(np.unique(self.part))} pieces, {len(self.rigid.parts)} hard parts, {len(self.layers.want)} places with two layers")
            moved = np.linalg.norm(self.x - x, axis=1)
            c.say(f"  on the base body: least distance to the skin {1000 * self.gap.min():.1f} mm (before {1000 * gap.min():.1f}), "
                  f"largest lift {1000 * moved.max():.1f} mm, layers apart by at least {1000 * self.layers.apart_by(self.x, self.out).min():.1f} mm "
                  f"(before {1000 * self.layers.start.min():.1f})")

    def watched(self, x):
        """The points of the garment and the middles of its triangles."""
        return np.concatenate([x, x[..., self.f, :].mean(-2)], axis=-2)

    def to_points(self, need: np.ndarray) -> np.ndarray:
        """The lift that the watched places need, given to the points of the garment."""
        n = len(self.f)
        k = need.shape[-1] - n
        out = need[..., :k].copy()
        for j in range(3):
            np.maximum.at(out.T, self.f[:, j], need[..., k:].T)
        return out

    def settle(self, x, skin_v, want=None, rounds: int = 6, way=None):
        """Lifts the garment until it lies above the skin and its layers are in order."""
        want = self.want if want is None else want
        way = self.out if way is None else way
        for i in range(rounds):
            gap, n = self.contact.measure(self.watched(x), skin_v, True)[:2]
            slope = (n * np.concatenate([way, way[self.f].mean(1)])).sum(1)
            # Where the way outward is not clear, a push would only make it worse.
            need = self.to_points(np.where(slope > 0.2, np.minimum((want - gap) / np.clip(slope, 0.4, 1), MOST), -1))
            need = np.maximum(need, self.layers.need(x, way))
            if need.max() < 1e-4:
                break
            step = self.lift.solve(need)[:, None] * way
            x = x + (self.rigid.hold(step) if self.around else step)
        return x
