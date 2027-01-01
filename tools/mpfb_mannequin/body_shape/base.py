"""Paths, base bodies and mesh helpers shared by the body slider scripts.

All shapes are in metres in the MHR bind pose: Y up, +Z to the front, +X to the character's left.
"""
from __future__ import annotations

import os
from functools import lru_cache
from pathlib import Path

import numpy as np
import scipy.sparse as sp
from scipy.spatial import cKDTree

HERE = Path(__file__).resolve().parent
WORK = Path(os.environ.get("MPFB_WORK_DIR", HERE.parent / "work_mpfb")).resolve()
V2 = WORK / "mhr_body_killtest/v2"
OUT = Path(os.environ.get("BODY_SHAPE_OUT", WORK / "h4_body")).resolve()
HERO = WORK / "hero"
# Threads for one search of closest points. Scripts that already use several processes set it to 1.
THREADS = int(os.environ.get("BODY_SHAPE_THREADS", "4"))
GENDERS = ("female", "male")
PREFIX = {"female": "mpfbf", "male": "mpfbm"}


def smoothstep(a: float, b: float, x) -> np.ndarray:
    t = np.clip((np.asarray(x, np.float64) - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def unit(v: np.ndarray) -> np.ndarray:
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-20)


def normals(v: np.ndarray, f: np.ndarray) -> np.ndarray:
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    out = np.stack([sum(np.bincount(f[:, k], n[:, c], len(v)) for k in range(3)) for c in range(3)], 1)
    return unit(out)


def edges(f: np.ndarray) -> np.ndarray:
    return edges_and_times(f)[0]


def edges_and_times(f: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Each edge once, and how many triangles have it."""
    e = np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]).astype(np.int64), 1)
    n = int(e.max()) + 1 if len(e) else 1
    k, times = np.unique(e[:, 0] * n + e[:, 1], return_counts=True)          # one number for each edge sorts much faster than two
    return np.stack([k // n, k % n], 1).astype(f.dtype), times


def closest_bary(p, a, b, c) -> np.ndarray:
    ab, ac, ap = b - a, c - a, p - a
    d1, d2 = (ab * ap).sum(-1), (ac * ap).sum(-1)
    bp, cp = p - b, p - c
    d3, d4, d5, d6 = (ab * bp).sum(-1), (ac * bp).sum(-1), (ab * cp).sum(-1), (ac * cp).sum(-1)
    va, vb, vc = d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2

    def ratio(x, y):
        return np.clip(x / np.where(np.abs(y) < 1e-30, 1.0, y), 0, 1)

    den = va + vb + vc
    v, w = ratio(vb, den), ratio(vc, den)
    z, o = np.zeros_like(v), np.ones_like(v)
    t1, t2, t3 = ratio(d4 - d3, (d4 - d3) + (d5 - d6)), ratio(d2, d2 - d6), ratio(d1, d1 - d3)
    out = np.stack([1 - v - w, v, w], -1)
    for m, x in (
        ((va <= 0) & (d4 - d3 >= 0) & (d5 - d6 >= 0), (z, 1 - t1, t1)),
        ((vb <= 0) & (d2 >= 0) & (d6 <= 0), (1 - t2, z, t2)),
        ((vc <= 0) & (d1 >= 0) & (d3 <= 0), (1 - t3, t3, z)),
        ((d6 >= 0) & (d5 <= d6), (z, z, o)),
        ((d3 >= 0) & (d4 <= d3), (z, o, z)),
        ((d1 <= 0) & (d2 <= 0), (o, z, z)),
    ):
        out = np.where(m[..., None], np.stack(x, -1), out)
    return out


class Surface:
    """Closest points on a triangle mesh. A point only matches triangles that face about the same way."""

    def __init__(self, v: np.ndarray, f: np.ndarray, near: int = 24) -> None:
        self.v, self.f, self.near = v, f, min(near, len(f))
        self.tree = cKDTree(v[f].mean(1))
        self.fn = unit(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]))

    def closest(self, p: np.ndarray, n: np.ndarray | None = None, cos: float = 0.3):
        """Returns the closest points, their triangles, their barycentric weights and the signed distances."""
        _, cand = self.tree.query(p, k=self.near, workers=THREADS)
        a, b, c = (self.v[self.f[cand][..., k]] for k in range(3))
        bary = closest_bary(p[:, None, :], a, b, c)
        q = bary[..., :1] * a + bary[..., 1:2] * b + bary[..., 2:] * c
        d = ((q - p[:, None, :]) ** 2).sum(-1)
        if n is not None:
            d = d + 1e3 * ((self.fn[cand] * n[:, None, :]).sum(-1) < cos)
        i = d.argmin(1)
        r = np.arange(len(p))
        q, t = q[r, i], cand[r, i]
        side = ((p - q) * self.fn[t]).sum(1)
        return q, t, bary[r, i], np.sign(side) * np.linalg.norm(p - q, axis=1)


@lru_cache(maxsize=1)
def rig():
    return np.load(V2 / "phase4_rig_zones.npz")


@lru_cache(maxsize=2)
def body(gender: str) -> dict:
    """The approved base body with its underwear, bones and skinning, at the default slider values."""
    b = np.load(V2 / ("female_low_back_bind.npz" if gender == "female" else "male_torso_v3_bind.npz"))
    u = np.load(V2 / "underwear" / ("female_mhr_underwear_low_back.npz" if gender == "female" else "male_mhr_underwear.npz"))
    r = rig()
    bones = [str(s).lower() for s in r["glb_bones"]]
    pos = r[f"{gender}_kotor_pos"].astype(np.float64).copy()
    if "skull_shift_z_m" in b:
        dz = float(b["skull_shift_z_m"][0])
        for i, n in enumerate(bones):
            pos[i, 2] += {"head_g": dz, "hturn_g": dz, "neck_tw1_g": 0.45 * dz}.get(n, 0.0)
    v = b["bind1_v"].astype(np.float64)
    f = b["faces1"].astype(np.int32)
    own = "glb_w1" in b
    idx, w = (b["glb_idx1"] if own else r[f"{gender}_glb_idx1"]).astype(int), (b["glb_w1"] if own else r[f"{gender}_glb_w1"]).astype(np.float64)
    skin = sp.csr_matrix((w.ravel(), (np.repeat(np.arange(len(v)), 4), idx.ravel())), (len(v), len(bones)))
    # The woman's underwear was made on the chest as a sports bra holds it.
    held = np.load(V2 / "female_chest_morphs_bind.npz")["delta_chest_supported_lod1"].astype(np.float64) if gender == "female" else np.zeros_like(v)
    return {
        "gender": gender, "held": held, "v": v, "f": f, "n": normals(v, f), "mirror": mirror(),
        "bones": bones, "parent": r["kotor_parent"].astype(int), "pos": pos,
        "at": {n: pos[i] for i, n in enumerate(bones)}, "skin": skin,
        "loop": r["neck_loop1"].astype(int), "head_faces": r["neck_head_face_mask1"].astype(bool),
        "uv": np.load(WORK / "mhr_v122/lod1.npz")["texcoords"], "uvf": np.load(WORK / "mhr_v122/lod1.npz")["texcoord_faces"],
        "undw": {k: u[f"lod1_{k}"] for k in ("V", "T", "prov_a", "prov_b", "prov_t", "piece_id", "keep_body_faces")},
        "Q_bind": b["Q_bind"].astype(np.float64),
    }


@lru_cache(maxsize=1)
def mirror() -> np.ndarray:
    """For each vertex, the vertex on the other side of the body."""
    b = np.load(WORK / "mhr_v122/lod1.npz")["base_shape"]
    return cKDTree(b).query(b * [-1, 1, 1])[1]


def symmetric(d: np.ndarray) -> np.ndarray:
    """The left-right symmetric part of a movement of the body's vertices."""
    return 0.5 * (d + d[..., mirror(), :] * np.array([-1.0, 1.0, 1.0]))


def share(b: dict, *parts: str) -> np.ndarray:
    """How much each vertex follows the bones whose names contain one of `parts`."""
    c = [i for i, n in enumerate(b["bones"]) if any(p in n for p in parts)]
    return np.asarray(b["skin"][:, c].sum(1)).ravel()


def laplacian(v: np.ndarray, f: np.ndarray) -> sp.csr_matrix:
    """Rows sum to zero. Each neighbour counts by the cotangents of the angles opposite the shared edge."""
    n = len(v)
    out = sp.csr_matrix((n, n))
    for k in range(3):
        i, j, o = f[:, k], f[:, (k + 1) % 3], f[:, (k + 2) % 3]
        a, b = v[i] - v[o], v[j] - v[o]
        cot = (a * b).sum(1) / np.maximum(np.linalg.norm(np.cross(a, b), axis=1), 1e-12)
        w = np.clip(0.5 * cot, 1e-3, 5.0)
        out = out + sp.coo_matrix((np.r_[w, w], (np.r_[i, j], np.r_[j, i])), (n, n)).tocsr()
    return sp.diags(np.asarray(out.sum(1)).ravel()) - out


def areas(v: np.ndarray, f: np.ndarray) -> np.ndarray:
    a = 0.5 * np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1)
    return sum(np.bincount(f[:, k], a, len(v)) for k in range(3)) / 3.0
