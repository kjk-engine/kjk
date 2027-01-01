"""Gives a coarse garment four times as many faces, so that it bends and shines like cloth and not like cut paper.

It is the Catmull-Clark rule: points move a little toward the middle of their neighbours. Texture places are only halved,
so textures and seams stay where they are. Open edges keep their line.
"""
from __future__ import annotations

import numpy as np

import core as c
from core import Garment
from read_files import from_polygons


def refine(g: Garment, most: int = 40000, edge: float = 0.013) -> Garment:
    """Refines a garment whose edges are long, as long as the result stays under `most` triangles."""
    e = c.B.edges(g.f)
    long = float(np.median(np.linalg.norm(g.v[e[:, 0]] - g.v[e[:, 1]], axis=1)))
    if long < edge or 4 * len(g.f) > most:
        return g
    return catmull_clark(g)


def catmull_clark(g: Garment) -> Garment:
    q, qu, qm = g.quads, g.quad_uv, g.quad_mat
    if q is None:
        q, qu, qm = np.c_[g.f, np.full(len(g.f), -1)], np.c_[g.fuv, np.full(len(g.f), -1)], g.mat
    corners = np.where(q[:, 3] < 0, 3, 4)
    keep = q >= 0
    n = len(g.v)
    face_mid = np.einsum("fk,fkc->fc", keep.astype(float), g.v[np.maximum(q, 0)]) / corners[:, None]
    uv_mid = np.einsum("fk,fkc->fc", keep.astype(float), g.uv[np.maximum(qu, 0)]) / corners[:, None]
    # All sides: corner k to the next corner of the same face.
    face, k = np.nonzero(keep)
    nxt = (k + 1) % corners[face]
    prev = (k - 1) % corners[face]
    a, b = q[face, k], q[face, nxt]
    lo, hi = np.minimum(a, b), np.maximum(a, b)
    code, first, side, times = np.unique(lo.astype(np.int64) * n + hi, return_index=True, return_inverse=True, return_counts=True)
    side = side.ravel()
    ea, eb = lo[first], hi[first]
    mid = 0.5 * (g.v[ea] + g.v[eb])
    beside = np.stack([np.bincount(side, face_mid[face, x], len(code)) for x in range(3)], 1) / times[:, None]
    inner = times == 2
    edge_new = np.where(inner[:, None], 0.5 * (mid + beside), mid)
    # Old points.
    valence = np.bincount(np.r_[ea, eb], minlength=n)
    around = np.stack([np.bincount(np.r_[ea, eb], np.r_[mid[:, x], mid[:, x]], n) for x in range(3)], 1) / np.maximum(valence, 1)[:, None]
    faces_at = np.bincount(a, minlength=n)
    faces_mean = np.stack([np.bincount(a, face_mid[face, x], n) for x in range(3)], 1) / np.maximum(faces_at, 1)[:, None]
    m = np.maximum(valence, 3)[:, None]
    moved = (faces_mean + 2 * around + (m - 3) * g.v) / m
    rim = np.zeros(n, bool)
    open_ = times == 1
    rim[ea[open_]] = rim[eb[open_]] = True
    # A side with three or more faces is a place where cloth layers meet. Those points stay.
    crowd = np.zeros(n, bool)
    crowd[ea[times > 2]] = crowd[eb[times > 2]] = True
    rim_n = np.bincount(np.r_[ea[open_], eb[open_]], minlength=n)
    rim_mid = np.stack([np.bincount(np.r_[ea[open_], eb[open_]], np.r_[mid[open_, x], mid[open_, x]], n) for x in range(3)], 1) / np.maximum(rim_n, 1)[:, None]
    moved = np.where((rim & (rim_n == 2))[:, None], 0.5 * (g.v + rim_mid), moved)
    moved = np.where((crowd | (rim & (rim_n != 2)) | (valence == 0))[:, None], g.v, moved)
    v = np.concatenate([moved, edge_new, face_mid])
    # Texture places have their own sides.
    ua, ub = qu[face, k], qu[face, nxt]
    ulo, uhi = np.minimum(ua, ub), np.maximum(ua, ub)
    ucode, ufirst, uside = np.unique(ulo.astype(np.int64) * len(g.uv) + uhi, return_index=True, return_inverse=True)
    uside = uside.ravel()
    uv = np.concatenate([g.uv, 0.5 * (g.uv[ulo[ufirst]] + g.uv[uhi[ufirst]]), uv_mid])
    # One new face for each corner: the corner, the side after it, the middle, the side before it.
    of = np.full(q.shape, -1)
    of[face, k] = side
    uof = np.full(q.shape, -1)
    uof[face, k] = uside
    nq = np.stack([a, n + side, n + len(code) + face, n + of[face, prev]], 1)
    nu = np.stack([ua, len(g.uv) + uside, len(g.uv) + len(ucode) + face, len(g.uv) + uof[face, prev]], 1)
    w = None
    if g.w is not None:
        wm = np.einsum("fk,fkc->fc", keep.astype(float), g.w[np.maximum(q, 0)]) / corners[:, None]
        w = np.concatenate([g.w, 0.5 * (g.w[ea] + g.w[eb]), wm])
    return from_polygons(g.name, v, uv, nq, nu, qm[face], g.materials, w=w, bones=g.bones, joints=g.joints)
