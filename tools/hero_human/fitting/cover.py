"""Finds the skin that a garment always covers. That skin is left out of the model, so it can never come through the cloth.

Lines of sight leave every triangle of the skin in 18 directions. Where enough of them get past the cloth on any test body
or in any test pose, the skin can be seen there and it stays. A margin of 1.5 cm around all visible skin stays as well.

Skin that is covered at rest and comes through the cloth in a hard pose, for example at the armpit, is left out too. Whoever
looks into the sleeve in such a pose sees the lining there.
"""
from __future__ import annotations

import numpy as np

import core as c
import motion as mo
import rays
from underwear import underwear

MARGIN = 0.015
# A look into a sleeve or below a skirt goes about four times as deep as the opening is wide.
DEEP, LEAST, MOST = 4.0, 0.05, 0.16
POKE = 0.03
# Skin counts as visible when more than this part of its view is open.
SMALL = 0.04
# Movement can uncover this much more skin at an opening.
GROW = 0.06
# Heavy bodies in hard poses: the number of the stack and the number of the pose.
HARD = ((3, 0), (0, 4), (1, 7), (2, 9), (0, 7), (0, 9), (0, 11), (1, 10), (1, 12), (2, 7), (2, 10))
SLANTS = ((40.0, 6), (65.0, 6), (80.0, 6))


def ways(n: np.ndarray, slant: float, count: int, turn: float = 0.0):
    """`count` directions that lean away from the normal by `slant` degrees."""
    side = np.where(np.abs(n[:, 1:2]) < 0.9, [[0.0, 1.0, 0.0]], [[1.0, 0.0, 0.0]])
    a = c.unit(np.cross(n, side))
    b = np.cross(n, a)
    s, k = np.sin(np.radians(slant)), np.cos(np.radians(slant))
    for i in range(count):
        t = turn + 2 * np.pi * i / count
        yield k * n + s * (np.cos(t) * a + np.sin(t) * b)


def seen(p, n, v, f, group=None, ordered=False):
    """How open the view on each of the places `p` is, from 0 to 1, past the triangles `f`. Bare skin has 1.

    Also returns the places that have come through the cloth. Layers of cloth are `ordered` at rest, so nothing comes through there.
    Without this rule an outer layer would count as come through, because it is bare and has the inner layer just behind it.
    """
    own = lambda i: None if group is None else (group[0][i], group[1])  # noqa: E731
    room = rays.first_hit(p, n, v, f, 0.6, 1e-4, own(slice(None)))[0]
    bare = ~np.isfinite(room)
    # Skin that has come through the cloth lies just in front of it. It is covered skin, and leaving it out is the cure.
    i = np.nonzero(bare)[0]
    through = i[:0] if ordered else i[np.isfinite(rays.first_hit(p[i], -n[i], v, f, POKE, 1e-5, own(i))[0])]
    bare[through] = False
    deep = np.clip(DEEP * np.where(np.isfinite(room), room, 0), LEAST, MOST)
    i = np.nonzero(~bare)[0]
    i = i[~np.isin(i, through)]
    view, total = np.zeros(len(i)), 0.0
    for slant, count in SLANTS:
        weight = np.cos(np.radians(slant))
        for d in ways(n[i], slant, count, np.radians(slant)):
            total += weight
            free = np.nonzero(rays.first_hit(p[i], d, v, f, MOST, 1e-4, own(i))[0] > deep[i])[0]
            if len(free):
                # The line did not meet cloth so far, but it may still be under the cloth.
                k = i[free]
                end = p[k] + deep[k, None] * d[free]
                free = free[~np.isfinite(rays.first_hit(end, n[k], v, f, 0.12, 1e-4, own(k))[0])]
            view[free] += weight
    out = bare.astype(float)
    out[i] = view / total
    return out, through


class Cover:
    """Collects over many bodies and poses what can be seen of some triangles below a garment."""

    def __init__(self, v, f, near: np.ndarray, reach: float = 0.30, cloth: bool = False) -> None:
        self.f, self.v, self.cloth = f, v, cloth
        far = c.B.cKDTree(near).query(v[f].mean(1), distance_upper_bound=reach)[0]
        # Skin far away from the garment is always visible.
        self.visible = ~np.isfinite(far)
        self.near = np.nonzero(~self.visible)[0]
        # Where the near skin ends, sight can come in as well.
        rim = np.zeros(len(v), bool)
        rim[f[self.visible]] = True
        self.edge = rim[f].any(1)
        self.open = self.first = None
        self.poked = np.zeros(len(f), bool)

    def look(self, v, over_v, over_f, group=None) -> None:
        t = v[self.f[self.near]]
        n = c.unit(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]))
        own = None if group is None else (group[0][self.near], group[1])
        view, through = seen(t.mean(1), n, over_v, over_f, own, ordered=self.cloth and self.open is None)
        self.poked[self.near[through]] = True
        if self.cloth:
            # Cloth that lies bare in a pose stays, for example a shoe below a trouser leg that slides up in a crouch.
            self.visible[self.near[view >= 1]] = True
        on = view > SMALL
        ids = self.near[on]
        if self.open is None:
            # Sight comes in through an opening, which is a larger place that is bare on the first body.
            bare = self.edge.copy()
            bare[self.near[view >= 1]] = True
            part = c.pieces(self.f[bare], len(self.v))
            size = np.bincount(part[self.f[bare][:, 0]], minlength=part.max() + 1)
            self.open = bare & (size[part[self.f[:, 0]]] >= 40)
        # Skin in the middle of the cloth that shows up in a hard pose has only come through the cloth.
        part = c.pieces(self.f[ids], len(self.v))[self.f[ids][:, 0]]
        full = np.zeros(part.max(initial=0) + 1, bool)
        full[part[self.open[ids]]] = True
        ids = ids[full[part]]
        if self.first is None:
            self.visible[ids] = True
            self.at_rest = self.visible.copy()
            self.first = c.B.cKDTree(self.v[np.unique(self.f[self.visible])])
        else:
            ids = ids[np.isfinite(self.first.query(self.v[self.f[ids]].mean(1), distance_upper_bound=GROW)[0])]
            self.visible[ids] = True

    def hidden(self, margin: float = MARGIN, least: int = 60) -> np.ndarray:
        """The triangles that may be left out."""
        used = np.unique(self.f[self.visible])
        if not len(used):
            return np.ones(len(self.f), bool)
        d = c.B.cKDTree(self.v[used]).query(self.v, distance_upper_bound=2 * margin)[0]
        hide = (d > margin)[self.f].all(1)
        # Very small gaps in the skin are not worth an edge.
        if hide.any():
            part = c.pieces(self.f[hide], len(self.v))[self.f[hide][:, 0]]
            ids, size = np.unique(part, return_counts=True)
            on = np.nonzero(hide)[0]
            hide[on[~np.isin(part, ids[size >= least])]] = False
        # The skin that comes through takes the triangles around it along.
        ring = np.zeros(len(self.v), bool)
        ring[self.f[self.poked & ~self.at_rest]] = True
        inside = ~np.isfinite(self.first.query(self.v[self.f].mean(1), distance_upper_bound=margin)[0])
        return hide | (ring[self.f].any(1) & inside & ~(self.visible if self.cloth else self.at_rest))


def test_views(fit, follow, motion):
    """The bodies and poses for the search: the base body, the stacks, all poses, and some stacks in hard poses.

    Each one is the garment, the skin, the (channel, weight) list, the lower outfits and the bones.
    """
    b0 = fit.below.v if fit.below else None
    from follow import shapes

    stacks = shapes(fit.skin, 0)
    yield fit.x, fit.skin.v, [], b0, None
    for p in stacks:
        x, b = follow.state(p)
        yield x, b.cpu().numpy().astype(float), p, fit.below.on(p) if fit.below else None, None
    for pose in range(len(motion.poses)):
        yield fit.x, fit.skin.v, [], b0, motion.bones(pose)
    for stack, pose in HARD:
        p = stacks[stack]
        x, b = follow.state(p)
        yield x, b.cpu().numpy().astype(float), p, fit.below.on(p) if fit.below else None, motion.bones(pose, mo.joints_of(fit.skin.gender, p))


def find(fit, follow, w, motion, log=True) -> dict:
    """The hidden triangles of the body, of the underwear, and of the garment's own lower layers."""
    under = underwear(fit.skin.gender)
    f = fit.g.f
    part = fit.part[f[:, 0]]
    body = Cover(fit.skin.v, fit.skin.f, fit.x)
    own = Cover(fit.x, f, fit.x, cloth=True)
    own.visible[:] = len(np.unique(part)) < 2
    # Hard parts lie on top and are always kept.
    own.visible |= fit.hard[f[:, 0]] >= 0
    below = Cover(under.v, under.f, fit.x)
    lower = Cover(fit.below.v, fit.below.f, fit.x, cloth=True) if fit.below else None
    for x, b, parts, low, m in test_views(fit, follow, motion):
        u = under.on(parts)
        if m is not None:
            x = mo.skin(x, w, m[None])[0].cpu().numpy().astype(float)
            u = mo.skin(u, under.w, m[None])[0].cpu().numpy().astype(float)
            b = mo.skin(b, motion.w, m[None])[0].cpu().numpy().astype(float)
        body.look(b, x, f)
        own.look(x, x, f, (part, part))
        below.look(u, x, f)
        if lower:
            lower.look(low if m is None else fit.below.posed(low, m)[0], x, f)
    out = {"body": body.hidden(), "garment": own.hidden(), "underwear": below.hidden(),
           "lower": fit.below.split(lower.hidden()) if lower else {}}
    if log:
        c.say(f"  always covered: {out['body'].sum()} of {len(body.f)} body triangles, {out['garment'].sum()} of {len(f)} of its own, "
              f"{out['underwear'].sum()} of {len(under.f)} of the underwear")
    return out
