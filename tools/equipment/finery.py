"""Materials for fine clothes: cloth with clouds in its colour, old gold, polished stones and small beads.

A material chooses them with `like`. All other materials stay as they are.

    "panel": {"like": "clouded", "colour": [...], "weave": "fine", "clouds": 1, "rings": 0.6}
    "gold":  {"like": "old_gold", "colour": [...], "rough": 0.38, "tarnish": 0.6}
    "stone": {"like": "gem", "colour": [...]}
    "bead":  {"like": "pearls", "colour": [...], "other": [...], "every": 5}

`clouded`   the cloth `woven` of `worn.py` with soft dark clouds, 3 to 9 cm wide. `clouds` says how strong they are, and the usual value is 1.
            `rings` adds faint rings around random places, 3 to 7 cm wide and partly hidden. Without it there are none.
`old_gold`  the metal `worn_steel` of `worn.py` with a brown film, and with dark dirt in the recesses and beside everything that lies on
            top. `tarnish` from 0 to 1 says how much. Edges and raised places are rubbed bright. With "rim": 3 a raised rim, 3 mm wide, runs
            along all edges, with a dark line beside it.
`gem`       a polished stone with clouds and thin pale veins inside.
`pearls`    small beads. Each one has a shade of its own, and one of `every` beads has the colour `other`.

The clouds and the rings follow the place in space and not the texture. So nothing repeats, and the left side is no mirror picture of the right one.
"""
from __future__ import annotations

import numpy as np
import torch

import worn
from canvas import T, ramp
from materials import lin

RECESS = (0.026, 0.019, 0.011)          # old dirt and wax in the recesses of gold, in linear light


def clouds(c, i, much: float, seed: int) -> None:
    """Makes a colour darker and lighter in soft patches without a border."""
    slow, small = c.noise(i, 0.075, seed, 2, 1.7, flow=0.022), c.noise(i, 0.030, seed + 1, 2, 1.7, flow=0.012)
    n = 0.50 * slow + 0.50 * small + 0.10 * (c.noise(i, 0.008, seed + 2, 2) - 0.5)
    c.tint(i, 1 + much * (0.34 * ramp(n, 0.52, 0.18) - 0.58 * ramp(n, 0.44, 0.88)))


def rings(c, i, much: float, seed: int) -> None:
    """Faint rings around random places. Each one has a form, a size and a strength of its own, and clouds hide a part of it."""
    x, rng = c.pos[i], np.random.default_rng([seed, 11])
    some = x[torch.tensor(rng.integers(0, len(x), 700), device=x.device)].cpu().numpy().astype(float)
    size, kept = rng.uniform(0.016, 0.034, len(some)), []
    for k in range(len(some)):
        if all(np.linalg.norm(some[k] - some[j]) > 0.98 * (size[k] + size[j]) for j in kept):
            kept.append(k)
    bent, torn = c.noise(i, 0.032, seed + 12, 2, 1.8) - 0.5, c.noise(i, 0.009, seed + 14, 2) - 0.5
    hidden = ramp(c.noise(i, 0.024, seed + 13, 2, 2.0), 0.34, 0.72)
    for k in kept:
        a, long, turns, strong = rng.uniform(0, np.pi), rng.uniform(1.0, 1.35), rng.uniform(1.15, 1.75), rng.uniform(0.10, 0.34)
        d = (x - T(some[k])) / float(size[k])
        along = d @ T([np.cos(a), np.sin(a), 0.0])
        r = (d.norm(dim=1) ** 2 + (1 / long**2 - 1) * along**2).clamp_min(0).sqrt()
        near = torch.nonzero(r < 1.5)[:, 0]
        if len(near):
            t = (r[near] + 0.55 * bent[near] + 0.10 * torn[near]).clamp_min(0)
            form = torch.cos(2 * np.pi * turns * t) * ramp(t, 1.10, 0.62)
            c.tint(i[near], 1 + much * strong * form * (0.10 + 0.90 * hidden[near]))


def clouded(c, i, p):
    worn.woven(c, i, p)
    s = worn.seed_of(p) + 600
    if p.get("rings"):
        rings(c, i, p["rings"], s + 40)
    if p.get("clouds", 1.0):
        clouds(c, i, p.get("clouds", 1.0), s)


def old_gold(c, i, p):
    worn.worn_steel(c, i, p)
    s, much = worn.seed_of(p) + 640, p.get("tarnish", 0.5)
    big, mid, small = c.noise(i, 0.030, s, 3, 2.0), c.noise(i, 0.0075, s + 1, 3, 1.8), c.noise(i, 0.0022, s + 2, 2)
    bright, inside, line = c.edge(0.0016, 30, 170)[i], torch.zeros_like(big), torch.zeros_like(big)
    if p.get("rim"):
        edge, r = c.inward[i], p["rim"] / 1000
        inside, line = ramp(edge, r - 0.0004, r + 0.0005), ramp((edge - r - 0.0004).abs(), 0.0012, 0.0003)
        c.height[i] -= 0.00045 * inside
    film = ramp(0.55 * big + 0.45 * mid + 0.20 * (small - 0.5) + 0.16 * inside, 0.36, 0.78) * (1 - 0.8 * bright)
    c.mix(i, 0.62 * much * film, lin(p["colour"]) * np.array((0.42, 0.33, 0.22)), 0.60, None)
    c.tint(i, 1 - 0.30 * much * inside)
    # Fingers and cloth never reach the recesses, so old dirt and wax fill them.
    deep = (1.0 * worn.beside(c, i) + 1.0 * c.hollow[i]).clamp(0, 1.2)
    dirt = 1.15 * ramp(deep + 0.30 * (mid - 0.5) + 0.15 * (small - 0.5), 0.12, 0.70)
    dirt = torch.maximum(dirt, 1.10 * line * ramp(mid + 0.5 * (big - 0.5), 0.05, 0.50))
    c.mix(i, (much * dirt).clamp(0, 0.94), RECESS, 0.78, 0.12)
    c.tint(i, 1 + 0.30 * bright)
    c.roughen(i, -0.08 * bright)


def gem(c, i, p):
    s, dye = worn.seed_of(p) + 680, lin(p["colour"])
    slow, torn = c.noise(i, 0.016, s, 3, 2.0, flow=0.008), c.noise(i, 0.0060, s + 1, 3, 1.8, flow=0.004)
    c.fill(i, dye, p.get("rough", 0.10), 0.0)
    c.mix(i, 0.70 * ramp(0.6 * slow + 0.4 * torn, 0.48, 0.78), dye * 0.30, None, None)
    c.mix(i, 0.42 * ramp(0.6 * slow + 0.4 * torn, 0.46, 0.22), (dye * 1.7 + 0.05).clip(0, 0.8), None, None)
    vein = ramp((2 * c.noise(i, 0.013, s + 2, 3, 1.6, flow=0.006) - 1).abs(), 0.055, 0.0) * ramp(slow, 0.35, 0.65)
    c.mix(i, 0.30 * vein, (dye * 2.4 + 0.08).clip(0, 0.8), None, None)
    # Light goes into the stone at its rim and does not come back there. Some old wax stays along the setting.
    c.tint(i, 1 - 0.55 * ramp(c.inward[i], 0.0045, 0.0003))
    c.mix(i, 0.7 * worn.beside(c, i), RECESS, 0.45, None)


def pearls(c, i, p):
    s, dye = worn.seed_of(p) + 720, lin(p["colour"])
    c.fill(i, dye, p.get("rough", 0.30), 0.0)
    m = c.mesh
    for k in torch.unique(c.part[i]).tolist():
        on = i[c.part[i] == k]
        which = beads(m, k, c.pos[on].cpu().numpy())
        rng = np.random.default_rng([s, k])
        shade, warm = rng.uniform(0.74, 1.10, which.max() + 1), rng.uniform(-0.05, 0.05, which.max() + 1)
        c.base[on] *= T((shade[:, None] * np.stack([1 + warm, 1 + 0 * warm, 1 - 1.6 * warm], 1))[which])
        if "other" in p:
            # The groups of pale beads are not all equally long.
            other = np.zeros(which.max() + 1, bool)
            at = int(rng.integers(1, p.get("every", 5)))
            while at < len(other):
                other[at] = True
                at += max(2, p.get("every", 5) + int(rng.integers(-1, 2)))
            c.base[on] = torch.where(torch.tensor(other[which], device=on.device)[:, None], T(lin(p["other"])) * T(shade[which])[:, None], c.base[on])
    mid = c.noise(i, 0.0025, s + 1, 2)
    c.roughen(i, 0.16 * (mid - 0.5))
    c.mix(i, (0.8 * ramp(worn.beside(c, i) + 0.8 * c.hollow[i], 0.15, 0.9)).clamp(0, 1), RECESS, 0.75, None)


def beads(m: dict, part: int, at: np.ndarray, points: int = 40) -> np.ndarray:
    """The number of the bead that each place belongs to. A string is one form. `beads` of `costume.py` makes it from 5 rings of 8 `points` for
    each bead, in their order along the string, and closes its two ends with one point each."""
    from scipy.sparse import coo_matrix
    from scipy.sparse.csgraph import connected_components
    from scipy.spatial import cKDTree

    ids, f = np.unique(m["f"][m["part"] == part], return_inverse=True)
    f = f.reshape(-1, 3)
    e = np.r_[f[:, :2], f[:, 1:]]
    count, own = connected_components(coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), (len(ids), len(ids))), False)
    out, last = np.zeros(len(ids), int), 0
    for k in range(count):
        on = np.nonzero(own == k)[0]                # `np.unique` keeps the points in the order of the string
        out[on] = last + np.r_[np.arange(len(on) - 2) // points, 0, (len(on) - 3) // points]
        last = out[on].max() + 1
    return out[cKDTree(m["v"][ids]).query(at)[1]]
