"""Paths, the base bodies and mesh helpers that the fitting scripts share.

All shapes are in metres in the bind pose of our bodies: Y up, +Z to the front, +X to the character's left.
"""
from __future__ import annotations

import os
import sys
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path

# Many threads slow small matrix products down, most of all on a busy computer.
os.environ.setdefault("OPENBLAS_NUM_THREADS", "2")

import numpy as np  # noqa: E402
import scipy.sparse as sp  # noqa: E402

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
# Our own folder comes first, so that a file with the same name elsewhere never takes its place.
for _p in (REPO / "tools/mpfb_mannequin/body_shape", HERE):
    if str(_p) in sys.path:
        sys.path.remove(str(_p))
    sys.path.insert(0, str(_p))

import base as B  # noqa: E402  (tools/mpfb_mannequin/body_shape/base.py)

WORK = B.WORK
HERO = WORK / "hero"
OUTFITS = HERO / "outfits"
GENDERS = B.GENDERS
PREFIX = B.PREFIX
BODY_MODEL = {"female": "p_bastilaba", "male": "p_carthba"}
unit, normals, smoothstep = B.unit, B.normals, B.smoothstep


@dataclass
class Material:
    """One surface of a garment. A map is a path, a PIL picture or None."""

    name: str
    color: object = None
    normal: object = None
    rough: object = None
    ao: object = None
    tint: tuple = (1.0, 1.0, 1.0)
    roughness: float = 0.8
    metal: float = 0.0
    see_through: bool = False
    # A normal map from OpenGL programs has its green channel up. The game wants it down.
    normal_up: bool = True


@dataclass
class Garment:
    """A garment with welded points. Texture places have their own numbering, as in an .obj file."""

    name: str
    v: np.ndarray
    f: np.ndarray
    uv: np.ndarray
    fuv: np.ndarray
    mat: np.ndarray
    materials: list
    w: np.ndarray | None = None        # weights of the file's own skeleton, points x bones
    bones: list = field(default_factory=list)
    joints: np.ndarray | None = None   # places of those bones
    quads: np.ndarray | None = None    # the faces before they were cut into triangles; -1 fills up a triangle
    quad_uv: np.ndarray | None = None
    quad_mat: np.ndarray | None = None
    mesh: np.ndarray | None = None     # the number of the file's mesh that each triangle comes from
    meshes: list = field(default_factory=list)

    def copy(self, **changes) -> "Garment":
        d = dict(self.__dict__)
        d.update(changes)
        return Garment(**d)


@lru_cache(maxsize=2)
def body(gender: str) -> dict:
    return B.body(gender)


@lru_cache(maxsize=2)
def moves(gender: str) -> dict:
    """Every slider channel of the body: how each of the body's points moves at full weight."""
    with np.load(HERO / f"body_ring_{gender}.npz") as z:
        if np.abs(z["base"] - body(gender)["v"]).max() > 1e-4:
            raise ValueError("The body sliders were made for another body. Run body_shape/sliders.py again.")
        return {str(n): m.astype(np.float64) for n, m in zip(z["channels"], z["move"])}


@lru_cache(maxsize=2)
def joint_moves(gender: str) -> dict:
    """For each channel, how far each bone moves."""
    import json

    with np.load(B.OUT / f"body_channels_{gender}.npz") as z:
        return json.loads(str(z["bones"]))


@lru_cache(maxsize=2)
def chest_moves(gender: str) -> dict:
    """The chest of the woman as a garment holds it. The man's chest does not change."""
    v = body(gender)["v"]
    out = {"natural": np.zeros_like(v), "supported": np.zeros_like(v), "compressed": np.zeros_like(v)}
    if gender == "female":
        with np.load(B.V2 / "female_chest_morphs_bind.npz") as z:
            for k in ("supported", "compressed"):
                out[k] = z[f"delta_chest_{k}_lod1"].astype(np.float64)
    return out


def with_corrections(parts, names) -> list:
    import bank

    return bank.with_corrections(parts, names)


def weld(v: np.ndarray, step: float = 1e-5):
    """Points at the same place become one. Returns the places and, for each old point, its new number."""
    _, first, new = np.unique(np.round(v / step).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    return v[first], new.ravel(), first


def adjacency(f: np.ndarray, n: int) -> sp.csr_matrix:
    e = B.edges(f)
    e = e[e[:, 0] != e[:, 1]]
    return sp.coo_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()


def edge_laplacian(v: np.ndarray, f: np.ndarray) -> sp.csr_matrix:
    """A smoothing matrix whose rows sum to zero. Short edges count more, and flat triangles do no harm."""
    e = B.edges(f)
    e = e[e[:, 0] != e[:, 1]]
    d = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1)
    m = max(float(np.median(d)), 1e-6)
    w = m / np.maximum(d, 0.2 * m)
    n = len(v)
    a = sp.coo_matrix((np.r_[w, w], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
    return (sp.diags(np.asarray(a.sum(1)).ravel()) - a).tocsr()


def open_edges(f: np.ndarray) -> np.ndarray:
    """The edges that only one triangle has."""
    e = np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1)
    k, times = np.unique(e[e[:, 0] != e[:, 1]], axis=0, return_counts=True)
    return k[times == 1]


def pieces(f: np.ndarray, n: int) -> np.ndarray:
    """The number of the connected piece that each point belongs to."""
    from scipy.sparse.csgraph import connected_components

    return connected_components(adjacency(f, n), directed=False)[1]


def similarity(src: np.ndarray, dst: np.ndarray, w=None):
    """The scale, turn and move that bring `src` closest to `dst`."""
    w = np.ones(len(src)) if w is None else np.asarray(w, np.float64)
    w = w / w.sum()
    ms, md = w @ src, w @ dst
    a, b = src - ms, dst - md
    u, s, vt = np.linalg.svd((b * w[:, None]).T @ a)
    d = np.diag([1, 1, np.sign(np.linalg.det(u @ vt)) or 1])
    r = u @ d @ vt
    k = (s * np.diag(d)).sum() / max((w * (a * a).sum(1)).sum(), 1e-20)
    return k, r, md - k * r @ ms


def sample_far(v: np.ndarray, count: int, start: int = 0) -> np.ndarray:
    """`count` points spread evenly: each new one lies farthest from those already chosen."""
    count = min(count, len(v))
    out = np.empty(count, int)
    d = np.full(len(v), np.inf)
    i = start
    for k in range(count):
        out[k] = i
        d = np.minimum(d, ((v - v[i]) ** 2).sum(1))
        i = int(d.argmax())
    return out


def has_shoes(settings: dict) -> bool:
    """Shoes need their own rules. A whole outfit with boots says so with "boots": true."""
    return settings.get("slot") == "feet" or bool(settings.get("boots"))


def say(*a) -> None:
    print(*a, flush=True)
