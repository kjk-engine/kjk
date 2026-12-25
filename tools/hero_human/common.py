"""Paths, loaders and mesh helpers that the head builder's scripts share.

All shapes are in metres, with Y up, +Z forward and +X to the character's left.
"""
from __future__ import annotations

import hashlib
import json
import os
import pickle
import sys
import threading
from functools import lru_cache
from pathlib import Path

# Many threads slow small matrix products down. On a busy computer, they wait for one another, and a product can take half a minute.
os.environ.setdefault("OPENBLAS_NUM_THREADS", "2")

import numpy as np  # noqa: E402
from scipy.spatial import cKDTree  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
WORK = Path(os.environ.get("MPFB_WORK_DIR", REPO / "tools/mpfb_mannequin/work_mpfb")).resolve()
SOURCES = WORK / "head_sources"
V2 = WORK / "mhr_body_killtest/v2"
HERO = WORK / "hero"
GENDERS = ("female", "male")
PREFIX = {"female": "mpfbf", "male": "mpfbm"}
# Moves that keep the lining of the mouth behind the cheeks. `lining.py` makes them.
LINING = HERO / "lining.npy"
# Moves that give the upper eyelids their fold. `lid_fold.py` makes them.
LID_FOLD = HERO / "lid_fold.npy"


# Off while a test works on random faces. Nobody asks for such a face again, and 500 of them took 4 GB.
KEEP = True


def kept(name: str, key: tuple, make):
    """The result of `make()`. It stays on disk, so the same work is never done twice.

    `key` holds everything that the result depends on: arrays, numbers, texts, and paths. A path stands for the content of its file.
    A tool names its own source files there as well, so that a change of the program makes the result again. `hero/kept` can be
    deleted at any time.
    """
    h = hashlib.blake2b(digest_size=16)
    for x in key:
        if isinstance(x, Path):
            h.update(_file_mark(x, x.stat().st_mtime_ns, x.stat().st_size))
        elif isinstance(x, np.ndarray):
            h.update(repr((x.shape, x.dtype.str)).encode() + np.ascontiguousarray(x).tobytes())
        else:
            h.update(repr(x).encode())
        h.update(b"|")
    path = HERO / "kept" / name / f"{h.hexdigest()}.pickle"
    if path.is_file():
        return pickle.loads(path.read_bytes())
    out = make()
    if not KEEP:
        return out
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_name(f"{path.name}.{os.getpid()}.{threading.get_ident()}.new")
    part.write_bytes(pickle.dumps(out, protocol=5))
    os.replace(part, path)
    return out


def once(key: tuple, files, make) -> None:
    """Runs `make()`, which writes `files`, unless the same files were written before with the same `key` and nobody touched them since.

    A path in the key stands for the file's time and size. `files` is a function, because some names are known only afterwards.
    """
    def mark(p: Path) -> list:
        s = p.stat()
        return [str(p), s.st_mtime_ns, s.st_size, s.st_ino]

    text = json.dumps([mark(x)[:3] if isinstance(x, Path) and x.is_file() else str(x) for x in key])
    note = HERO / "kept" / "once" / f"{hashlib.blake2b(text.encode(), digest_size=16).hexdigest()}.json"
    if note.is_file():
        old = json.loads(note.read_text(encoding="utf8"))
        if all(Path(m[0]).is_file() and mark(Path(m[0])) == m for m in old):
            return
    make()
    note.parent.mkdir(parents=True, exist_ok=True)
    note.write_text(json.dumps([mark(p) for p in files()]), encoding="utf8")


@lru_cache(maxsize=None)
def _file_mark(path: Path, when: int, size: int) -> bytes:
    return hashlib.blake2b(path.read_bytes(), digest_size=16).digest()


def save_picture(path: Path, a: np.ndarray) -> None:
    """Writes a picture of bytes as a new file, because another folder can hold a link to the old one."""
    import cv2

    a = np.squeeze(a)
    if a.ndim == 3:
        a = a[..., [2, 1, 0, 3][: a.shape[2]]]
    ok, data = cv2.imencode(".png", a, [cv2.IMWRITE_PNG_COMPRESSION, 2])
    if not ok:
        raise OSError(f"{path} could not be written")
    part = path.with_name(f"{path.name}.{threading.get_ident()}.new")
    part.write_bytes(data.tobytes())
    os.replace(part, path)


def code(*names: str) -> tuple[Path, ...]:
    """The source files of these modules and of this one, as a part of the key for `kept`."""
    more = ("muscles", "face_measures") if "expressions" in names else ()
    return tuple(Path(__file__).with_name(f"{n}.py") for n in ("common", *names, *more))


class Gnm:
    """Google's GNM Head v4 (Apache 2.0): the shape, its identity controls and its expression controls."""

    def __init__(self) -> None:
        d = np.load(SOURCES / "cache/v4_0/gnm_head.npz", allow_pickle=True)
        self.template = d["template_vertex_positions"].astype(np.float64)
        for moves in (LINING, LID_FOLD):
            if moves.is_file():
                self.template += np.load(moves)
        self.identity = d["vertex_identity_basis"]
        self.expression = d["expression_basis"]
        self.quads = d["quads"].astype(np.int32)
        self.quad_uvs = d["quad_uvs"].astype(np.float64)
        self.triangles = d["triangles"].astype(np.int32)
        self.triangle_uvs = d["triangle_uvs"].astype(np.float64)
        self.joints = d["template_joint_positions"].astype(np.float64)
        self.joint_identity = d["joint_identity_basis"]
        self.mirror = d["mirror_indices"].astype(np.int32)
        self.weights = d["skinning_weights"]
        self.expression_names = [str(n) for n in d["expression_names"]]
        self.identity_names = [str(n) for n in d["identity_names"]]
        self.groups = {str(n): g for n, g in zip(d["vertex_group_names"], d["vertex_groups"])}

    def shape(self, identity=None, expression=None) -> np.ndarray:
        v = self.template.copy()
        if identity is not None:
            v += np.tensordot(np.asarray(identity, np.float64), self.identity, 1)
        if expression is not None:
            v += np.tensordot(np.asarray(expression, np.float64), self.expression, 1)
        return v

    def joint_places(self, identity=None) -> np.ndarray:
        j = self.joints.copy()
        if identity is not None:
            j += np.tensordot(np.asarray(identity, np.float64), self.joint_identity, 1)
        return j

    def group(self, name: str) -> np.ndarray:
        return self.groups[name] > 0.5


@lru_cache(maxsize=1)
def gnm() -> Gnm:
    return Gnm()


def gnm_samplers():
    """The samplers for identities and labelled expressions that come with GNM."""
    p = str(SOURCES / "gnm")
    if p not in sys.path:
        sys.path.insert(0, p)
    from gnm.shape import semantic_sampler

    return semantic_sampler


@lru_cache(maxsize=2)
def body(gender: str) -> dict:
    """The approved body: its points in the bind pose, faces, and the ring where the head starts."""
    names = {
        "female": ("female_low_back_bind", "female_stage_a_bind", "female_torso_v3_bind"),
        "male": ("male_low_back_bind", "male_stage_a_bind", "male_torso_v3_bind"),
    }[gender]
    path = next(p for n in names if (p := V2 / f"{n}.npz").is_file())
    b = np.load(path)
    rz = np.load(V2 / "phase4_rig_zones.npz")
    bones = [str(s).lower() for s in rz["glb_bones"]]
    pos = rz[f"{gender}_kotor_pos"].astype(np.float64).copy()
    if "skull_shift_z_m" in b:
        dz = float(b["skull_shift_z_m"][0])
        for i, n in enumerate(bones):
            if n in ("head_g", "hturn_g"):
                pos[i, 2] += dz
            elif n == "neck_tw1_g":
                pos[i, 2] += 0.45 * dz
    v = b["bind1_v"].astype(np.float64)
    f = b["faces1"].astype(np.int32)
    return {
        "path": path,
        "v": v,
        "f": f,
        "n": smooth_normals(v, f),
        "loop": border_loop(f, rz["neck_head_face_mask1"].astype(bool)),
        "head_faces": rz["neck_head_face_mask1"].astype(bool),
        "bones": dict(zip(bones, pos)),
    }


def smooth_normals(v: np.ndarray, f: np.ndarray) -> np.ndarray:
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    out = np.zeros_like(v)
    for k in range(3):
        np.add.at(out, f[:, k], n)
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-20)


def border_loop(f: np.ndarray, keep: np.ndarray) -> np.ndarray:
    """The closed ring of points between the faces marked in `keep` and the rest, in face order."""
    n = int(f.max()) + 1
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]).astype(np.int64)
    k = np.concatenate([keep] * 3)
    code = e[:, 0] * n + e[:, 1]
    back = e[:, 1] * n + e[:, 0]
    other = set(code[~k].tolist())
    step = {int(a): int(b) for (a, b), r in zip(e[k], back[k]) if int(r) in other}
    start = next(iter(step))
    out = [start]
    while step[out[-1]] != start:
        out.append(step[out[-1]])
        if len(out) > len(step):
            break
    if len(out) != len(step):
        raise ValueError(f"the border is not one closed ring ({len(out)} of {len(step)} edges)")
    return np.asarray(out, np.int32)


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


class Surface:
    """Closest points on a triangle mesh."""

    def __init__(self, v: np.ndarray, f: np.ndarray, near: int = 24) -> None:
        self.v, self.f, self.near = v, f, min(near, len(f))
        self.tree = cKDTree(v[f].mean(1))

    def closest(self, p: np.ndarray):
        """Returns the closest points, their triangles and their barycentric weights."""
        _, cand = self.tree.query(p, k=self.near, workers=-1)
        a, b, c = (self.v[self.f[cand][..., k]] for k in range(3))
        bary = _closest_bary(p[:, None, :], a, b, c)
        q = bary[..., :1] * a + bary[..., 1:2] * b + bary[..., 2:] * c
        d = ((q - p[:, None, :]) ** 2).sum(-1)
        i = d.argmin(1)
        r = np.arange(len(p))
        return q[r, i], cand[r, i], bary[r, i]


def _closest_bary(p, a, b, c) -> np.ndarray:
    ab, ac, ap = b - a, c - a, p - a
    d1, d2 = (ab * ap).sum(-1), (ac * ap).sum(-1)
    bp = p - b
    d3, d4 = (ab * bp).sum(-1), (ac * bp).sum(-1)
    cp = p - c
    d5, d6 = (ab * cp).sum(-1), (ac * cp).sum(-1)
    va, vb, vc = d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2
    den = np.where(np.abs(va + vb + vc) < 1e-30, 1.0, va + vb + vc)
    v, w = vb / den, vc / den
    out = np.stack([1 - v - w, v, w], -1)

    def put(mask, x, y, z):
        m = mask[..., None]
        nonlocal out
        out = np.where(m, np.stack([x, y, z], -1), out)

    z = np.zeros_like(v)
    o = np.ones_like(v)
    e = (d4 - d3) + (d5 - d6)
    t = np.clip((d4 - d3) / np.where(np.abs(e) < 1e-30, 1.0, e), 0, 1)
    put((va <= 0) & (d4 - d3 >= 0) & (d5 - d6 >= 0), z, 1 - t, t)
    t = np.clip(d2 / np.where(np.abs(d2 - d6) < 1e-30, 1.0, d2 - d6), 0, 1)
    put((vb <= 0) & (d2 >= 0) & (d6 <= 0), 1 - t, z, t)
    t = np.clip(d1 / np.where(np.abs(d1 - d3) < 1e-30, 1.0, d1 - d3), 0, 1)
    put((vc <= 0) & (d1 >= 0) & (d3 <= 0), 1 - t, t, z)
    put((d6 >= 0) & (d5 <= d6), z, z, o)
    put((d3 >= 0) & (d4 <= d3), z, o, z)
    put((d1 <= 0) & (d2 <= 0), o, z, z)
    return out


def similarity(src: np.ndarray, dst: np.ndarray, w=None):
    """The scale, turn and move that bring `src` closest to `dst`."""
    w = np.ones(len(src)) if w is None else w
    w = w / w.sum()
    ms, md = w @ src, w @ dst
    a, b = src - ms, dst - md
    u, s, vt = np.linalg.svd((b * w[:, None]).T @ a)
    d = np.diag([1, 1, np.sign(np.linalg.det(u @ vt))])
    r = u @ d @ vt
    k = (s * np.diag(d)).sum() / (w * (a * a).sum(1)).sum()
    return k, r, md - k * r @ ms


def exporter():
    """The body exporter as a module."""
    sys.path.append(str(REPO / "tools/mpfb_mannequin"))
    import export_mhr_to_kjk_studio as mhr

    return mhr


def take_all_light(mdl: Path) -> int:
    """Makes every mesh of a packed model take all of the light, as the visible skin of the games' own characters does.

    The packer's own values are 0.8 for lamps and 0.2 for the light of the surroundings, and with them all shadows turn black.
    Returns how many meshes changed.
    """
    data = mdl.read_bytes()
    old, new = np.array([0.8] * 3 + [0.2] * 3, "<f4").tobytes(), np.ones(6, "<f4").tobytes()
    n = data.count(old)
    if n:
        part = mdl.with_name(mdl.name + ".new")
        part.write_bytes(data.replace(old, new))
        part.replace(mdl)
    return n
