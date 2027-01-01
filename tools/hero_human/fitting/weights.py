"""Gives a garment its skin weights from the body below it.

Points that lie close to the skin and face the same way copy the weights of that place. All other points, such as wide
sleeves, collars and skirts, get weights that go over smoothly from the known ones. No point follows more than 4 bones.
"""
from __future__ import annotations

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import core as c
import rigid as rg
from contact import Contact

MOST = 4
STRIP = 0.16       # A loose piece that is narrower than this and at least twice as long is a strip.


def garment_weights(fit, motion) -> np.ndarray:
    """The weights of all points of a fitted garment: points x bones, in the order of `motion.names`."""
    x, f = fit.x, fit.g.f
    contact = Contact(x, fit.skin.v, fit.skin.f)
    gap, n, tri, share = contact.measure(x, fit.skin.v, True)
    body = np.einsum("pk,pkj->pj", share, motion.w[fit.skin.f[tri]])
    skirt = fit.skirt = bridged(x, f, fit.skin.crotch)
    if skirt.any():
        body = drape(x, body, skirt, gap, motion)
    face = np.abs((c.normals(x, f) * n).sum(1))
    long = np.median(np.linalg.norm(x[f[:, 0]] - x[f[:, 1]], axis=1))
    sure = (np.abs(gap) < max(0.022, 1.5 * long)) & (face > 0.8) | skirt
    # Cloth that hangs further away still follows the skin below it, but only loosely.
    pull = np.exp(-((gap / 0.05) ** 2)) * c.smoothstep(0.3, 0.8, face)
    w = fill(x, f, fit.part, body, sure, 4e-3 * pull)
    w = soften(x, f, w, gap)
    w = like_below(fit, w)
    w = even_strips(x, f, fit.part, fit.hard, w)
    w = rg.mean_of(fit.hard, w)
    return strongest(w)


def fill(x, f, part, body, sure, pull=None) -> np.ndarray:
    """Keeps the sure weights, and bends the others in between as smoothly as possible. `pull` draws them toward `body`."""
    pull = np.zeros(len(x)) if pull is None else pull
    out = body.copy()
    for p in np.unique(part):
        i = np.nonzero(part == p)[0]
        ok = sure[i]
        # A piece with hardly any sure point keeps the nearest weights. They are smoothed afterwards.
        if ok.all() or ok.sum() < max(8, 0.03 * len(i)):
            continue
        used = np.zeros(len(x), int)
        used[i] = np.arange(len(i))
        g = used[f[np.isin(f[:, 0], i)]]
        lap = c.edge_laplacian(x[i], g)
        bend = (lap @ lap + 0.05 * lap).tocsr()
        free, held = np.nonzero(~ok)[0], np.nonzero(ok)[0]
        cols = np.nonzero(body[i].sum(0))[0]
        soft = pull[i[free]]
        a = (bend[free][:, free] + sp.diags(soft + 1e-9)).tocsc()
        y = sla.splu(a).solve(soft[:, None] * body[i[free]][:, cols] - bend[free][:, held] @ body[i[held]][:, cols])
        z = np.zeros((len(free), body.shape[1]))
        z[:, cols] = np.clip(y, 0, 1)
        total = z.sum(1, keepdims=True)
        out[i[free]] = np.where(total > 1e-3, z / np.maximum(total, 1e-9), body[i[free]])
    return out


def soften(x, f, w, gap) -> np.ndarray:
    """Cloth that hangs away from the skin bends in a wider curve than the skin does."""
    lap = c.edge_laplacian(x, f)
    e = c.B.edges(f)
    edge = float(np.median(np.linalg.norm(x[e[:, 0]] - x[e[:, 1]], axis=1)))
    reach = np.clip(0.4 * np.abs(gap), 0.003, 0.03) / edge
    a = sp.eye(len(x)) + sp.diags(reach) @ lap @ sp.diags(reach) / 6
    cols = np.nonzero(w.sum(0))[0]
    out = np.zeros_like(w)
    out[:, cols] = np.maximum(sla.splu(a.tocsc()).solve(w[:, cols]), 0)
    return out / out.sum(1, keepdims=True)


def like_below(fit, w, near: float = 0.045) -> np.ndarray:
    """An upper layer that lies on a lower one bends in the same way, so neither comes through the other."""
    lay = fit.layers
    if not len(lay.want):
        return w
    one = lay.apart & (lay.uw.max(1) > 0.999)
    up = lay.up[one, lay.uw[one].argmax(1)]
    gap = np.maximum(lay.apart_by(fit.x, fit.out)[one], 0)
    out = w.copy() if fit.below is None else np.concatenate([w, fit.below.w])
    # From the inside to the outside, so a third layer copies what the second one has got from the first.
    order = np.argsort(fit.level[up], kind="stable")
    for level in np.unique(fit.level[up]):
        k = order[fit.level[up][order] == level]
        below = np.einsum("mk,mkj->mj", lay.lw[one][k], out[lay.lo[one][k]])
        n = len(w)
        t = np.zeros(n)
        new = np.zeros_like(w)
        much = (1 - c.smoothstep(0.5 * near, near, gap[k])) + 1e-9
        np.add.at(t, up[k], much)
        np.add.at(new, up[k], much[:, None] * below)
        on = t > 1e-6
        # The share fades out over some centimetres where the lower layer ends.
        share = np.where(on, np.minimum(t, 1), 0)
        for _ in range(12):
            share = np.maximum(share, 0.85 * _around(fit, share))
        known = new / np.maximum(t, 1e-9)[:, None]
        w2 = np.where(on[:, None], known, out[:n])
        w2 = fill(fit.x, fit.f, fit.part, w2, on | (share < 0.02))
        out[:n] = share[:, None] * w2 + (1 - share[:, None]) * out[:n]
    out = out[: len(w)]
    return out / out.sum(1, keepdims=True)


def even_strips(x, f, part, hard, w, step: float = 0.02) -> np.ndarray:
    """A narrow strip of cloth that hangs free, such as the flap in front of the legs, bends along its length only.

    Without this, its left edge follows the left thigh and its right edge the right one, and the strip twists when the legs part.
    """
    out = w.copy()
    rim = np.zeros(len(x), bool)
    rim[np.unique(c.open_edges(f))] = True
    for p in np.unique(part):
        i = np.nonzero(part == p)[0]
        if len(i) < 8 or not rim[i].any() or (hard[i] >= 0).any():
            continue
        y = x[i] - x[i].mean(0)
        y = y @ np.linalg.svd(y, full_matrices=False)[2].T
        length, width, thick = np.ptp(y, 0)
        if width > STRIP or thick > 0.08 or length < 2 * width:
            continue
        near = np.exp(-0.5 * ((y[:, :1] - y[:, 0]) / step) ** 2)
        out[i] = near @ w[i] / near.sum(1, keepdims=True)
    return out


def _around(fit, x):
    if not hasattr(fit, "_mean"):
        a = c.adjacency(fit.f, len(fit.x))
        fit._mean = sp.diags(1 / np.maximum(np.asarray(a.sum(1)).ravel(), 1)) @ a
    return fit._mean @ x


def bridged(x, f, crotch: float) -> np.ndarray:
    """The points of a skirt or a coat: cloth that still goes around both legs well below the crotch."""
    from scipy.sparse.csgraph import connected_components

    out = np.zeros(len(x), bool)
    near = c.adjacency(f, len(x))

    def around_both(height):
        ids = np.nonzero(x[:, 1] < height)[0]
        if len(ids) < 20:
            return
        k, of = connected_components(near[ids][:, ids], directed=False)
        for j in range(k):
            i = ids[of == j]
            if len(i) > 20 and x[i, 0].min() < -0.05 and x[i, 0].max() > 0.05 and (np.abs(x[i, 0]) < 0.03).any():
                yield i

    # The seat of wide trousers can hang 10 cm below the body, so a skirt has to go on for longer than that.
    if any(True for _ in around_both(crotch - 0.15)):
        for i in around_both(crotch - 0.02):
            out[i] = True
    return out


def drape(x, body, skirt, gap, motion) -> np.ndarray:
    """Cloth around both legs follows each thigh on its own side and goes over to the other one in the middle."""
    at = motion.at
    out = body.copy()
    legs = {s: [at[f"{s}thigh_g"], at[f"{s}shin_g"], at[f"{s}foot_g"]] for s in "lr"}
    both = [i for k in legs.values() for i in k]
    # A wide middle shares the stretch of a split over more of the cloth.
    left = c.smoothstep(-0.10, 0.10, x[:, 0])
    thigh = body[:, [legs["l"][0], legs["r"][0]]].sum(1)
    low = body[:, [legs[s][k] for s in "lr" for k in (1, 2)]].sum(1)
    # Below the knee, loose cloth follows the shin only in part, so a leg that swings back does not tear it along.
    shin = 0.45 * low
    rest = body.copy()
    rest[:, both] = 0
    new = rest
    for s, share in (("l", left), ("r", 1 - left)):
        new[:, legs[s][0]] += share * (thigh + low - shin)
        new[:, legs[s][1]] += share * shin
    # Above the crotch the cloth goes over to the weights of the hips.
    blend = skirt.astype(float)
    out = (1 - blend[:, None]) * body + blend[:, None] * new
    return out


def strongest(w: np.ndarray, most: int = MOST) -> np.ndarray:
    """Keeps the four strongest bones of each point."""
    cut = -np.sort(-w, axis=1)[:, most : most + 1]
    # Less by the fifth weight, so that a bone fades out before it is dropped.
    out = np.where(w > cut, w - 0.999 * cut, 0)
    out[out < 0.004] = 0
    return out / out.sum(1, keepdims=True)
