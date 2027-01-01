"""Checks of the body sliders in the bind pose: single ends, stacked ends and 200 random bodies.

  python checks.py [female|male] [random bodies]
"""
from __future__ import annotations

import sys
import time
from concurrent.futures import ProcessPoolExecutor

import numpy as np

import bank
import base as B
from cloth import Cloth

STACKS = {
    "heavy, everything up": ["macro:weight:max", "bipolar:waist_size:pos", "bipolar:stomach_tone:neg", "bipolar:flanks:pos", "bipolar:hip_width:pos", "bipolar:glute_volume:pos", "bipolar:thigh_muscle:pos", "macro:cupsize:max"],
    "strong, everything up": ["macro:muscle:max", "bipolar:shoulder_width:pos", "bipolar:shoulder_muscle:pos", "bipolar:upperarm_muscle:pos", "bipolar:forearm_muscle:pos", "bipolar:torso_vshape:pos", "bipolar:trapezius:pos", "bipolar:pectorals:pos", "bipolar:thigh_muscle:pos", "bipolar:calf_muscle:pos", "bipolar:neck_width:pos"],
    "heavy and strong": ["macro:weight:max", "macro:muscle:max", "macro:proportions:max"],
    "thin, everything down": ["macro:weight:min", "macro:muscle:min", "macro:proportions:min", "bipolar:waist_size:neg", "bipolar:upperarm_muscle:neg", "bipolar:thigh_muscle:neg", "bipolar:calf_muscle:neg", "bipolar:hip_width:neg", "bipolar:glute_volume:neg", "bipolar:shoulder_width:neg"],
    "narrow top, wide hips": ["bipolar:shoulder_width:neg", "bipolar:torso_width:neg", "bipolar:waist_size:neg", "bipolar:hip_width:pos", "bipolar:glute_volume:pos", "bipolar:thigh_muscle:pos", "macro:cupsize:min"],
}


class Bodies:
    def __init__(self, gender: str) -> None:
        self.b = b = B.body(gender)
        z = np.load(B.OUT / f"body_channels_{gender}.npz")
        self.d = {k: z[k].astype(np.float64) for k in z.files if ":" in k}
        self.names = list(self.d)
        self.sliders = sorted({k.rsplit(":", 1)[0] for k in self.names if not k.startswith("corr:")})
        v, f, u = b["v"], b["f"], b["undw"]
        self.e = B.edges(f)
        self.fn = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
        self.el = np.linalg.norm(v[self.e[:, 0]] - v[self.e[:, 1]], axis=1)
        # The largest stretch of the skin in any direction, per triangle, needs each triangle laid flat.
        a, c = v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]
        x = B.unit(a)
        y = B.unit(c - (c * x).sum(1, keepdims=True) * x)
        m = np.stack([np.stack([(a * x).sum(1), (c * x).sum(1)], 1), np.stack([np.zeros(len(f)), (c * y).sum(1)], 1)], 1)
        self.flat = np.linalg.inv(m)
        # Edges of a few micrometres and slivers say nothing about the skin.
        self.good = np.abs(np.linalg.det(m)) > 1e-7
        head = b["head_faces"]
        self.body_face = ~head
        arm = B.share(b, "lbicep_tw1", "lbicep_tw2", "lbicep_tw3", "rbicep_tw1", "rbicep_tw2", "rbicep_tw3", "forearm", "hand")
        self.arm_v = np.nonzero(arm > 0.9)[0]
        trunk = B.share(b, "torso", "pelvis") > 0.5
        self.trunk_f = f[trunk[f].all(1)]
        self.inner = np.nonzero((v[:, 0] > 0.004) & (v[:, 1] < 0.90) & (v[:, 1] > 0.3))[0]
        # Only the skin that is drawn under the underwear can show through it.
        self.keep = f[u["keep_body_faces"].astype(bool) & ~head]
        self.cloth = Cloth(v + b["held"], f, u)
        self.uf = u["T"]
        z = np.load(B.OUT / f"body_cloth_{gender}.npz")
        self.du = {k: z[k].astype(np.float64) for k in z.files}
        self.poke0 = self.poke(np.zeros_like(v), np.zeros_like(self.cloth.u))

    def poke(self, d, du):
        """The deepest that drawn skin comes through the cloth: skin points in front of a cloth triangle, in millimetres."""
        c = self.cloth
        x, u = c.v + d, c.u + du
        near = self.near if hasattr(self, "near") else None
        if near is None:
            used = np.unique(self.keep)
            dist = B.cKDTree(c.u).query(c.v[used])[0]
            near = self.near = used[dist < 0.03]
        n = B.normals(x, c.f)[near]
        s = B.Surface(u, self.uf, 12)
        q, t, bary, side = s.closest(x[near], n, 0.5)
        inside = (bary.min(1) > 0.02) & (np.abs(side) < 0.01)
        return 1000 * np.where(inside, side, -1.0)

    def look(self, d, du) -> dict:
        v, f = self.b["v"] + d, self.b["f"]
        n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
        flips = int((((n * self.fn).sum(1) < 0) & self.good).sum())
        m = np.stack([v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]], 2) @ self.flat
        s = np.linalg.svd(m[self.good & self.body_face], compute_uv=False)
        l = np.linalg.norm(v[self.e[:, 0]] - v[self.e[:, 1]], axis=1) / np.maximum(self.el, 1e-9)
        l = l[self.el > 1e-3]
        out = dict(flips=flips, edge=float(l.max()), stretch=float(s[:, 0].max()), stretch99=float(np.percentile(s[:, 0], 99.5)), squash=float(s[:, 1].min()),
                   cross=int((v[self.inner, 0] < 0).sum()), mirror=float(1000 * np.linalg.norm(d - B.symmetric(d), axis=1).max()))
        t = B.Surface(v, self.trunk_f, 8)
        _, i, _, q = t.closest(v[self.arm_v])
        out["arm_in"] = int(((q < -0.0005) & (np.abs(q) < 0.05)).sum())
        g = self.cloth.gap(d, du) - np.minimum(self.cloth.gap0, 0)
        out["cloth"] = float(1000 * g.min())
        p = self.poke(d, du) - np.maximum(self.poke0, 0)
        out["poke"] = float(max(p.max(), 0))
        u0 = self.cloth.u
        uv = u0 + du
        un = np.cross(uv[self.uf[:, 1]] - uv[self.uf[:, 0]], uv[self.uf[:, 2]] - uv[self.uf[:, 0]])
        n0 = np.cross(u0[self.uf[:, 1]] - u0[self.uf[:, 0]], u0[self.uf[:, 2]] - u0[self.uf[:, 0]])
        out["cloth_flips"] = int(((un * n0).sum(1) < 0).sum())
        return out

    def add(self, parts):
        """The body and the cloth for a list of (channel, weight)."""
        parts = bank.with_corrections([(n, w) for n, w in parts if n in self.d], self.d)
        if not parts:
            return np.zeros_like(self.b["v"]), np.zeros_like(self.cloth.u)
        return sum(w * self.d[n] for n, w in parts), sum(w * self.du[n] for n, w in parts)



def random_body(sliders, rng) -> list:
    """A random character: every slider somewhere on its range, most of them near the middle."""
    out = []
    for s in sliders:
        x = float(np.clip(rng.normal(0, 0.45), -1, 1))
        out += [(f"{s}:{e}", abs(x)) for e in (("pos", "max") if x > 0 else ("neg", "min"))]
    return out


def line(n, r):
    return f"  {n:28s} " + " ".join(f"{k} {v:.2f}" if isinstance(v, float) else f"{k} {v}" for k, v in r.items())


def task(a):
    """One list of bodies. Every worker process loads the body once."""
    g, bodies = a
    if g not in _loaded:
        _loaded[g] = Bodies(g)
    w = _loaded[g]
    return [w.look(*w.add(b)) for b in bodies]


_loaded: dict = {}


def main():
    g = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 200
    t = time.time()
    z = np.load(B.OUT / f"body_channels_{g}.npz").files
    names = [k for k in z if ":" in k and not k.startswith("corr:")]
    sliders = sorted({k.rsplit(":", 1)[0] for k in names if not k.startswith("corr:")})
    rng = np.random.default_rng(7)
    bodies = [("base body", [])] + [(n, [(n, 1.0)]) for n in names] + [(n, [(x, 1.0) for x in c]) for n, c in STACKS.items()]
    bodies += [("", random_body(sliders, rng)) for _ in range(count)]
    with ProcessPoolExecutor(4) as pool:
        rows = list(pool.map(task, [(g, [b for _, b in bodies[i::16]]) for i in range(16)]))
    got = [None] * len(bodies)
    for i, r in enumerate(rows):
        got[i::16] = r
    for (n, _), r in zip(bodies, got):
        if n:
            print(line(n, r))
    rows = got[-count:]
    for k in rows[0]:
        x = np.array([r[k] for r in rows])
        print(f"  {count} random bodies: {k}: worst {x.min() if k in ('squash', 'cloth') else x.max():.2f}, middle {np.median(x):.2f}, bodies above zero {(x > 0).sum()}")
    print(f"done in {time.time()-t:.0f} s")


if __name__ == "__main__":
    main()
