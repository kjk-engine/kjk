"""Checks a fitted outfit: base body, every slider end, the heavy stacks, 200 random bodies and all poses.

For each body it measures the skin and the underwear that come out above the garment, the distance between skin and cloth, the order of the
layers, and how much the cloth is stretched or turned over. It also looks for holes, which are triangles that were left out although they can be seen.
"""
from __future__ import annotations

import time

import numpy as np

import core as c
import layers as ly
import motion as mo
import rays
from below import Below
from contact import Contact, tensor, torch
from cover import POKE, ways
from outfit import Result
from place import Skin
from underwear import underwear

ROOM = 0.10


class Proof:
    def __init__(self, r) -> None:
        self.r = r
        self.skin = Skin(r.gender, r.settings["chest_fit"])
        self.motion = mo.motion(r.gender)
        self.moves = self.skin.moves()
        self.names = [n for n in self.moves]
        self.body = tensor(np.stack([self.moves[n] for n in r.channels]))
        self.f = r.f
        self.under = underwear(r.gender)
        self.under_skin = c.B.cKDTree(self.skin.v).query(self.under.v[self.under.f].mean(1))[1]
        # The skin and the underwear below it as one mesh.
        self.first = len(self.skin.v)
        self.all_f = np.concatenate([self.skin.f, self.under.f + self.first])
        # All places on the drawn skin and underwear, points and middles of triangles, that the garment covers on the base body.
        kept = self.all_f[~np.concatenate([r.hide_body, r.hide_under])]
        used = np.unique(kept)
        self.corner = np.concatenate([np.stack([used] * 3, 1), kept])
        p, n = self.places(np.concatenate([self.skin.v, self.under.v]))
        room, tri = rays.first_hit(p, n, r.v, r.f, ROOM, 1e-4)
        over = np.isfinite(room)
        clear = ~np.isfinite(rays.first_hit(p, -n, r.v, r.f, POKE, 1e-5)[0])
        self.corner = self.corner[over & clear]
        self.is_skin = self.corner[:, 0] < self.first
        # The place of the cloth that covers each place of the skin at rest.
        self.mate = r.v[r.f[tri[over & clear]]].mean(1)
        self.rest = r.v[r.f].mean(1)
        shown = ~r.hide_own
        self.drawn, self.shown = r.f[shown], np.nonzero(shown)[0]
        self.contact = Contact(r.v, self.skin.v, self.skin.f)
        part = r.part
        over = r.settings.get("over", [])
        self.below = Below([Result(n) for n in over]) if over else None
        self.layers = ly.Layers(r.v, r.f, r.out, part, self.below)
        number = part if self.below is None else np.concatenate([part, self.below.part + part.max() + 1])
        # A collar that is folded over a jacket lies below it in one place and above it in another. Such a pair has no order.
        first = ly.Layers(r.first, r.f, r.out, part, reach=0.03)
        for a, b in {(min(p), max(p)) for p in zip(part[first.up[:, 0]].tolist(), part[first.lo[:, 0]].tolist()) if p[0] != p[1]}:
            on = np.isin(part[first.up[:, 0]], (a, b)) & np.isin(part[first.lo[:, 0]], (a, b)) & first.apart
            if (first.start[on] < 0).mean() > 0.03:
                self.layers.apart &= ~(np.isin(number[self.layers.up[:, 0]], (a, b)) & np.isin(number[self.layers.lo[:, 0]], (a, b)))
        e = c.B.edges(r.f)
        self.e = e[np.linalg.norm(r.v[e[:, 0]] - r.v[e[:, 1]], axis=1) > 3e-3]

    def places(self, v):
        t = v[self.corner]
        # A single point takes the normal of the smooth skin.
        n = c.normals(v, self.all_f)[self.corner].sum(1)
        return t.mean(1), c.unit(n)

    def shape(self, parts):
        """The garment and the skin for a list of (channel, weight), and how far the joints move."""
        parts = c.with_corrections([(n, w) for n, w in parts if n in self.r.at and not n.startswith("corr:")], self.names)
        i = [self.r.at[n] for n, _ in parts]
        b = self.skin.v + (torch.tensordot(tensor([w for _, w in parts]), self.body[i], 1).cpu().numpy() if i else 0)
        return self.r.on(parts), b, parts

    def in_view(self, p, n, x, b) -> np.ndarray:
        """Whether at least one of 25 lines of sight reaches each place past the cloth and the body."""
        out = np.zeros(len(p), bool)
        for d in [n, *ways(n, 30, 8), *ways(n, 50, 8, 0.4), *ways(n, 68, 8)]:
            i = np.nonzero(~out)[0]
            if not len(i):
                break
            free = ~np.isfinite(rays.first_hit(p[i], d[i], x, self.drawn, 1.0, 1e-4)[0])
            i = i[free]
            out[i[~np.isfinite(rays.first_hit(p[i], d[i], b, self.skin.f, 1.0, 1e-3)[0])]] = True
        return out

    def holes(self, x, b, u, low, standing: bool) -> tuple[int, int]:
        """How many of the triangles that were left out are missed by someone who looks straight at them: first cloth, then skin and underwear."""
        cloth = skin = 0
        face = lambda t: c.unit(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]))  # noqa: E731
        # The rims of the underwear face along the skin, so the skin below them tells the way outward.
        rim = c.normals(b, self.skin.f)[self.under_skin]
        jobs = [(b, self.skin.f, self.r.hide_body, None, False), (u, self.under.f, self.r.hide_under, rim, False), (x, self.r.f, self.r.hide_own, None, standing)]
        if low is not None:
            jobs.append((low, self.below.f, np.concatenate([self.r.hide_lower[o.name] for o in self.below.outfits]), None, standing))
        for v, f, hide, way, strict in jobs:
            t = v[f[hide]]
            if not len(t):
                continue
            n = face(t) if way is None else way[hide]
            free = ~np.isfinite(rays.first_hit(t.mean(1), n, x, self.drawn, 0.6, 1e-5)[0])
            if not strict:
                # Skin that has come through the cloth is not missed, because the cloth lies right behind it. The sole of the foot is such a place.
                free &= ~np.isfinite(rays.first_hit(t.mean(1), -n, x, self.drawn, POKE, 1e-5)[0])
            if v is b or v is u:
                skin += int(free.sum())
            else:
                cloth += int(free.sum())
        return cloth, skin

    def look(self, parts, pose=None) -> dict:
        x, b, parts = self.shape(parts)
        u = self.under.on(parts)
        base, out = self.r.v, self.r.out
        if pose is not None:
            m = self.motion.bones(pose, mo.joints_of(self.r.gender, parts))[None]
            go = lambda p, w: mo.skin(p, w, m)[0].cpu().numpy().astype(float)  # noqa: E731
            y = go(x, self.r.w)
            out = c.unit(go(x + 1e-3 * out, self.r.w) - y)
            front = c.unit(go(x + 1e-3 * c.normals(x, self.f), self.r.w) - y)
            x, b, u = y, go(b, self.motion.w), go(u, self.under.w)
        low = None
        if self.below:
            low = self.below.on(parts)
            low, low_out = (low, self.below.out) if pose is None else self.below.posed(low, m[0])
            self.layers.put_low(low, low_out)
        p, n = self.places(np.concatenate([b, u]))
        deep, tri = rays.first_hit(p, -n, x, self.drawn, POKE, 1e-5)
        i = np.nonzero(np.isfinite(deep))[0]
        # The edge of a strap faces sideways, so its ray can miss the cloth above it. The nearest cloth tells on which side it is.
        t = x[self.drawn]
        way = c.unit(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]))
        mid = t.mean(1)
        near = c.B.cKDTree(mid).query(p[i], k=3)[1]
        i = i[(((p[i, None] - mid[near]) * way[near]).sum(2) > 0).any(1)]
        # The depth is measured square to the cloth.
        deep[i] *= np.abs((way[tri[i]] * n[i]).sum(1))
        # An arm that rests on the hip is above the skirt, but not above its own sleeve.
        own = np.linalg.norm(self.rest[self.shown[tri[i]]] - self.mate[i], axis=1) < 0.08
        i = i[own]
        # Skin with cloth in front of it is covered.
        i = i[~np.isfinite(rays.first_hit(p[i], n[i], x, self.drawn, ROOM, 1e-5)[0])]
        # In a deep crouch the thigh lies on the belly. Skin in such a fold cannot be seen from any side.
        i = i[self.in_view(p[i], n[i], x, b)]
        gap = self.contact.measure(x, b)
        a = self.layers.apart_by(x, out)[self.layers.apart]
        ratio = np.linalg.norm(x[self.e[:, 0]] - x[self.e[:, 1]], axis=1) / np.linalg.norm(base[self.e[:, 0]] - base[self.e[:, 1]], axis=1)
        s, t = i[self.is_skin[i]], i[~self.is_skin[i]]
        r = {"above": 100 * len(s) / max(self.is_skin.sum(), 1), "depth": 1000 * float(deep[s].max()) if len(s) else 0.0,
             "under": 100 * len(t) / max((~self.is_skin).sum(), 1), "under_depth": 1000 * float(deep[t].max()) if len(t) else 0.0,
             "gap": 1000 * float(gap.min()), "layers": 100 * float((a < -2e-4).mean()) if len(a) else 0.0,
             "layer_depth": 1000 * float(max(-a.min(), 0)) if len(a) else 0.0,
             "stretch": float(np.percentile(ratio, 99.5)), "squash": float(np.percentile(ratio, 0.5))}
        r["holes"], r["missed"] = self.holes(x, b, u, low, pose is None)
        n1 = np.cross(x[self.f[:, 1]] - x[self.f[:, 0]], x[self.f[:, 2]] - x[self.f[:, 0]])
        # In a pose, the front of the cloth turns with the bones. A triangle against it is a sharp fold, or a flap that has twisted.
        n0 = np.cross(base[self.f[:, 1]] - base[self.f[:, 0]], base[self.f[:, 2]] - base[self.f[:, 0]]) if pose is None else front[self.f].sum(1)
        r["turned"] = 100 * float(((n0 * n1).sum(1) < 0).mean())
        self.where, self.idx = (p[i], deep[i]), i
        return r


def run(r, count: int = 200, log=True) -> dict:
    from checks import STACKS, random_body

    import follow

    t = time.time()
    p = Proof(r)
    have = p.moves
    ends = [n for n in p.names if not n.startswith("corr:")]
    sliders = sorted({k.rsplit(":", 1)[0] for k in ends})
    rng = np.random.default_rng(7)
    stacks = {n: [(x, 1.0) for x in s if x in have] for n, s in STACKS.items()}
    stacks.update({f"more {i}": s for i, s in enumerate(follow.shapes(p.skin, 0)[len(STACKS):])})
    groups = {
        "base body": [([], None)],
        f"{len(ends)} slider ends": [([(n, 1.0)], None) for n in ends],
        f"{len(stacks)} stacks": [(s, None) for s in stacks.values()],
        f"{count} random bodies": [(random_body(sliders, rng), None) for _ in range(count)],
        f"base body in {len(p.motion.poses)} poses": [([], i) for i in range(len(p.motion.poses))],
        f"5 stacks in {len(p.motion.poses)} poses": [(s, i) for s in list(stacks.values())[:5] for i in range(len(p.motion.poses))],
    }
    out = {}
    for name, jobs in groups.items():
        got = [p.look(*j) for j in jobs]
        worst = lambda k, f=max: f(g[k] for g in got if k in g)  # noqa: E731
        i = int(np.argmax([g["above"] for g in got]))
        row = {"skin above, worst body %": worst("above"), "skin above, middle %": float(np.median([g["above"] for g in got])), "deepest mm": worst("depth"),
               "underwear above %": worst("under"), "deepest underwear mm": worst("under_depth"),
               "least gap mm": worst("gap", min), "layers crossed %": worst("layers"), "deepest layer mm": worst("layer_depth"),
               "holes in the cloth": worst("holes"), "skin missed": worst("missed"), "stretch": worst("stretch"), "squash": worst("squash", min)}
        row["turned triangles %"] = worst("turned")
        if jobs[0][1] is not None:
            # In a pose, a point between the legs may be far from the skin that it was measured from at rest.
            del row["least gap mm"]
            row["worst pose"] = p.motion.poses[jobs[i][1]]
        out[name] = row
        if log:
            c.say(f"  {name:28s} " + ", ".join(f"{k} {v:.2f}" if isinstance(v, float) else f"{k} {v}" for k, v in row.items()))
    if log:
        c.say(f"  {p.is_skin.sum()} places on the drawn skin and {(~p.is_skin).sum()} on the underwear below the cloth, checked in {time.time() - t:.0f} s")
    return out
