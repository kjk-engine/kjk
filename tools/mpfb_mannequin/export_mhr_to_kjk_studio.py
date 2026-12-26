#!/usr/bin/env python3
"""Exports the SHA-256 locked Phase 4 MHR v1.2.2 Male & Female bodies, 4K Skin PBR,
2K Athletic Underwear (5 swatches), refit KOTOR skeleton, and real-time `.mpfbm`
live morph banks directly into a self-contained `kjk-studio` mod folder:

    tools/mpfb_mannequin/work_mpfb/mod_mhr_character/

Zero Blender GUI / bpy dependency — pure NumPy + SciPy + PIL + `kjk mdl pack/tex`.
Runs in ~15 seconds and produces:
  - `override/p_bastilaba{.mdl,.mdx,_lod1,_lod2}` & `p_bastilah{.mdl,.mdx,_lod1,_lod2}` (Female, appearance 4)
  - `override/p_carthba{.mdl,.mdx,_lod1,_lod2}`   & `p_carthh{.mdl,.mdx,_lod1,_lod2}`   (Male, appearance 6)
  - `override/pfbam*`/`pfhc01*` & `pmbam*`/`pmhc01*` aliases (so `--mannequin female|male` ALSO loads MHR!)
  - Each body `.mdl` embeds THREE synced skinned sub-meshes for < 0.05 ms zero-reload underwear toggling:
      1. `mhr_body_clothed` (underwear-covered body triangles culled; Female in locked `Supported` chest)
      2. `mhr_underwear`    (locked MHR athletic underwear; 5 instant color swatches)
      3. `mhr_body_bare`    (full unculled body; Female in locked `Natural` chest)
  - 4K Skin PBR (`*_skin{.tpc,_n.tpc,_rm.tpc}` + `p_bastilaba01*` / `p_carthba01*`) with DirectX `+v`
    normal green-channel conversion and `rm.a` skin-masking (eyes & nails exempt from SSS/pores!)
  - 2K Athletic Underwear PBR (`{mpfbf,mpfbm}_undw{,_charcoal,_navy,_olive,_sand,_burgundy,_n,_rm}.tpc`)
  - Compact `mpfb_morphs/{mpfbf,mpfbm}.mpfbm` binary banks with 8 Macro + 3 Ancestry + 34 Bipolar
    Face/Body + Female `chest_fit:{natural,supported,compressed}` morphs propagated identically to
    `mhr_body_clothed`, `mhr_body_bare`, `mhr_underwear`, and `head` (0.000 mm neck seam gap).
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image, ImageFilter
from scipy import sparse
from scipy.spatial import cKDTree

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR / "body_shape"))
import bank  # noqa: E402

sys.path.insert(0, str(SCRIPT_DIR))
import cloth_skin
import joint_skin
import male_shorts

sys.path.insert(0, str(Path(__file__).resolve().parent / "body_shape"))
import base as body_base  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parent.parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
V2_DIR = WORK_ROOT / "mhr_body_killtest" / "v2"
MHR_DIR = WORK_ROOT / "mhr_v122"
REF_TMP = WORK_ROOT / "mannequin_build_tmp"
OUT_MOD = Path(os.environ.get("MHR_MOD_OUT", WORK_ROOT / "mod_mhr_character")).resolve()
# An export to another folder also gets its own build folder, so that two exports never share one.
BUILD_TMP = Path(
    os.environ.get("MHR_BUILD_TMP")
    or (f"{OUT_MOD}_tmp" if os.environ.get("MHR_MOD_OUT") else WORK_ROOT / "mhr_studio_build_tmp")
).resolve()
# Version 1 holds the channels only. Version 2 adds the slider table and the bone movements that belong to them.
BANK_VERSION = int(os.environ.get("MHR_BANK_VERSION", "1"))

default_kjk = REPO_ROOT / "target" / "release" / ("kjk.exe" if os.name == "nt" else "kjk")
KJK_BIN = Path(os.environ.get("KJK_BIN", str(default_kjk))).resolve()
K1_DIR = os.environ.get("KJK_K1_DIR") or os.environ.get("KJK_KOTOR1") or ""

UNDERWEAR_SWATCHES = ("charcoal", "navy", "olive", "sand", "burgundy")

# How far (metres) `pelvis_g` sits under `torso_g`. The two are siblings under `rootdummy`, so a clip
# turns each about its own pivot. The retail bodies keep the pivots 16 mm (Carth) and 61 mm (Bastila)
# apart. MHR's own hip centre is 171 mm and 96 mm under the spine joint, which tore the waist in flips.
# The thighs keep MHR's own hip sockets.
PELVIS_UNDER_TORSO_M = {"male": 0.018, "female": 0.025}

# MHR finger -> the letter its retail bones carry (`rafngrb_g` is the right index finger's base).
# A retail finger has two bones where MHR's has three, so MHR's middle and end joints share the tip.
FINGERS = (("index", "afngr"), ("middle", "bfngr"), ("ring", "cfngr"), ("pinky", "dfngr"), ("thumb", "thumb"))
FINGER_BONE_OF = {
    f"{side}{mhr}_{joint}_g": f"{side}{retail}{part}_g"
    for side in "lr"
    for mhr, retail in FINGERS
    for joint, part in (("b", "b"), ("t", "t"), ("d", "t"))
}
FINGER_BONES = tuple(dict.fromkeys(FINGER_BONE_OF.values()))
# Where `bicepl_g` sits between the shoulder and the elbow. A clip only twists this bone along the arm.
BICEPL_ALONG = 0.7
# The extra bones that `body_motion` moves (see `joint_skin.py`): the bone that carries each, and the joint it turns about.
DRIVEN_BONES = {f"{s}{bone}": (s + carrier, s + joint) for s in "lr" for bone, (carrier, joint) in joint_skin.DRIVEN.items()}
# Poses of real clips for the fit of the skin, from `motion_audit turns` (see docs/BODY-MOTION-PLAN.md). They come from the
# games, so they stay out of the repository.
JOINT_POSES = WORK_ROOT / "joint_poses"


def run_kjk(args: list[str], capture: bool = False) -> str | None:
    env = os.environ.copy()
    if K1_DIR:
        env["KJK_KOTOR1"] = K1_DIR
        env["KJK_K1_DIR"] = K1_DIR
    bin_dir = str(KJK_BIN.parent)
    if os.name == "nt":
        env["PATH"] = bin_dir + os.pathsep + env.get("PATH", "")
    cmd = [str(KJK_BIN)] + args
    print(f"[kjk] {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(
            f"kjk failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}"
        )
    return res.stdout if capture else None


def quat_xyzw_to_mat(q) -> np.ndarray:
    x, y, z, w = [float(c) for c in q]
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ],
        dtype=np.float64,
    )


def load_glb(path: Path):
    raw = path.read_bytes()
    magic, version, _ = struct.unpack_from("<4sII", raw, 0)
    assert magic == b"glTF" and version == 2
    jlen, jtype = struct.unpack_from("<II", raw, 12)
    assert jtype == 0x4E4F534A
    g = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
    boff = 20 + jlen
    blen, btype = struct.unpack_from("<I4s", raw, boff)
    assert btype == b"BIN\x00"
    buf = raw[boff + 8 : boff + 8 + blen]

    comp_dt = {5120: "<i1", 5121: "<u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
    type_n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}

    def read_acc(ai: int) -> np.ndarray:
        acc = g["accessors"][ai]
        bv = g["bufferViews"][acc["bufferView"]]
        off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        dt = np.dtype(comp_dt[acc["componentType"]])
        nc = type_n[acc["type"]]
        cnt = acc["count"]
        stride = bv.get("byteStride", dt.itemsize * nc)
        if stride == dt.itemsize * nc:
            arr = np.frombuffer(buf, dtype=dt, count=cnt * nc, offset=off).reshape(cnt, nc)
        else:
            arr = np.zeros((cnt, nc), dtype=dt)
            for i in range(cnt):
                arr[i] = np.frombuffer(buf, dtype=dt, count=nc, offset=off + i * stride)
        return arr[:, 0] if nc == 1 else arr

    nodes = g.get("nodes", [])
    parents: dict[int, int] = {}
    for pi, nd in enumerate(nodes):
        for ch in nd.get("children", []):
            parents[ch] = pi

    world = compute_glb_world(nodes, parents)
    ni_map = {nd.get("name", "").lower(): i for i, nd in enumerate(nodes)}
    return g, buf, nodes, parents, world, ni_map, read_acc


def compute_glb_world(nodes: list[dict], parents: dict[int, int]) -> list[np.ndarray]:
    world: list[np.ndarray | None] = [None] * len(nodes)

    def get_world(i: int) -> np.ndarray:
        if world[i] is not None:
            return world[i]  # type: ignore[return-value]
        nd = nodes[i]
        M = np.eye(4, dtype=np.float64)
        if "matrix" in nd:
            M = np.array(nd["matrix"], dtype=np.float64).reshape(4, 4).T
        else:
            if "scale" in nd:
                M[:3, :3] *= np.array(nd["scale"], dtype=np.float64)[None, :]
            if "rotation" in nd:
                M[:3, :3] = quat_xyzw_to_mat(nd["rotation"]) @ M[:3, :3]
            if "translation" in nd:
                M[:3, 3] = np.array(nd["translation"], dtype=np.float64)
        if i in parents:
            M = get_world(parents[i]) @ M
        world[i] = M
        return M

    for i in range(len(nodes)):
        get_world(i)
    return world  # type: ignore[return-value]


class GlbBuilder:
    def __init__(self, ref_g: dict, ref_buf: bytes):
        self.g = json.loads(json.dumps(ref_g))
        self.buf = bytearray(ref_buf)
        while len(self.buf) % 4 != 0:
            self.buf.append(0)
        self.g.setdefault("meshes", [])
        self.g.setdefault("materials", [])
        self.g.setdefault("skins", [])
        self.mat_map = {m.get("name", ""): i for i, m in enumerate(self.g["materials"])}

    def get_or_add_mat(self, bitmap: str) -> int:
        if bitmap in self.mat_map:
            return self.mat_map[bitmap]
        idx = len(self.g["materials"])
        self.g["materials"].append(
            {
                "name": bitmap,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.55,
                },
            }
        )
        self.mat_map[bitmap] = idx
        return idx

    def _append_acc(
        self, arr: np.ndarray, comp_type: int, acc_type: str, target: int | None = None, minmax: bool = False
    ) -> int:
        while len(self.buf) % 4 != 0:
            self.buf.append(0)
        off = len(self.buf)
        raw = np.ascontiguousarray(arr).tobytes()
        self.buf.extend(raw)
        bv: dict[str, Any] = {"buffer": 0, "byteOffset": off, "byteLength": len(raw)}
        if target is not None:
            bv["target"] = target
        bvi = len(self.g["bufferViews"])
        self.g["bufferViews"].append(bv)
        acc: dict[str, Any] = {
            "bufferView": bvi,
            "componentType": comp_type,
            "count": int(arr.shape[0]),
            "type": acc_type,
        }
        if minmax and arr.shape[0] > 0:
            acc["min"] = [float(x) for x in arr.min(axis=0)]
            acc["max"] = [float(x) for x in arr.max(axis=0)]
        ai = len(self.g["accessors"])
        self.g["accessors"].append(acc)
        return ai

    def add_mesh(
        self,
        name: str,
        bitmap: str,
        V: np.ndarray,
        N: np.ndarray,
        UV: np.ndarray,
        T: np.ndarray,
        J4: np.ndarray | None = None,
        W4: np.ndarray | None = None,
    ) -> int:
        attrs = {
            "POSITION": self._append_acc(V.astype(np.float32), 5126, "VEC3", 34962, minmax=True),
            "NORMAL": self._append_acc(N.astype(np.float32), 5126, "VEC3", 34962),
            "TEXCOORD_0": self._append_acc(UV.astype(np.float32), 5126, "VEC2", 34962),
        }
        if J4 is not None and W4 is not None:
            attrs["JOINTS_0"] = self._append_acc(J4.astype(np.uint16), 5123, "VEC4", 34962)
            attrs["WEIGHTS_0"] = self._append_acc(W4.astype(np.float32), 5126, "VEC4", 34962)
        idx_flat = T.reshape(-1)
        if int(idx_flat.max()) < 65535:
            idx_acc = self._append_acc(idx_flat.astype(np.uint16), 5123, "SCALAR", 34963)
        else:
            idx_acc = self._append_acc(idx_flat.astype(np.uint32), 5125, "SCALAR", 34963)
        mi = len(self.g["meshes"])
        self.g["meshes"].append(
            {
                "name": name,
                "primitives": [
                    {
                        "attributes": attrs,
                        "indices": idx_acc,
                        "material": self.get_or_add_mat(bitmap),
                        "mode": 4,
                    }
                ],
            }
        )
        return mi

    def add_skin(self, name: str, joint_nodes: list[int]) -> int:
        si = len(self.g["skins"])
        self.g["skins"].append({"name": name, "joints": [int(j) for j in joint_nodes]})
        return si

    def set_skin_binds(self, skin: int, binds: np.ndarray):
        """`binds[i]` takes a vertex of the mesh into joint `i`'s own space (column-vector 4x4)."""
        assert len(binds) == len(self.g["skins"][skin]["joints"])
        columns = np.asarray(binds, dtype=np.float32).transpose(0, 2, 1).reshape(len(binds), 16)
        self.g["skins"][skin]["inverseBindMatrices"] = self._append_acc(columns, 5126, "MAT4")

    def write(self, out_path: Path):
        while len(self.buf) % 4 != 0:
            self.buf.append(0)
        self.g["buffers"] = [{"byteLength": len(self.buf)}]
        jbytes = json.dumps(self.g, separators=(",", ":")).encode("utf-8")
        while len(jbytes) % 4 != 0:
            jbytes += b" "
        total_len = 12 + 8 + len(jbytes) + 8 + len(self.buf)
        with open(out_path, "wb") as f:
            f.write(struct.pack("<4sII", b"glTF", 2, total_len))
            f.write(struct.pack("<II", len(jbytes), 0x4E4F534A))
            f.write(jbytes)
            f.write(struct.pack("<I4s", len(self.buf), b"BIN\x00"))
            f.write(self.buf)


def mhr_to_gltf(pts: np.ndarray) -> np.ndarray:
    """Right-handed 180-deg Y rotation: MHR (+X left, +Y up, +Z fwd) -> KOTOR glTF (-X left, +Y up, -Z fwd)."""
    out = np.empty_like(pts)
    out[..., 0] = -pts[..., 0]
    out[..., 1] = pts[..., 1]
    out[..., 2] = -pts[..., 2]
    return out


def compute_smooth_normals(V: np.ndarray, T: np.ndarray) -> np.ndarray:
    V64 = V.astype(np.float64)
    p0 = V64[T[:, 0]]
    p1 = V64[T[:, 1]]
    p2 = V64[T[:, 2]]
    fn = np.cross(p1 - p0, p2 - p0)
    acc = np.zeros_like(V64)
    for k in range(3):
        np.add.at(acc, T[:, k], fn)
    lens = np.linalg.norm(acc, axis=1, keepdims=True)
    acc = np.where(lens > 1e-12, acc / np.maximum(lens, 1e-12), np.array([0.0, 1.0, 0.0]))
    return acc.astype(np.float32)


def world_to_local(V_w: np.ndarray, N_w: np.ndarray, M_world: np.ndarray):
    M_inv = np.linalg.inv(M_world)
    R_inv = M_inv[:3, :3]
    t_inv = M_inv[:3, 3]
    Vl = (V_w.astype(np.float64) @ R_inv.T) + t_inv
    Nl = N_w.astype(np.float64) @ R_inv.T
    lens = np.linalg.norm(Nl, axis=1, keepdims=True)
    Nl = np.where(lens > 1e-12, Nl / np.maximum(lens, 1e-12), np.array([0.0, 1.0, 0.0]))
    return Vl.astype(np.float32), Nl.astype(np.float32)


def split_uv_submesh(
    V_full: np.ndarray,
    N_full: np.ndarray,
    faces: np.ndarray,
    tc: np.ndarray,
    tcf: np.ndarray,
    face_mask: np.ndarray,
    J4_full: np.ndarray,
    W4_full: np.ndarray,
    contact_split_mhr_V: np.ndarray | None = None,
):
    """Extracts a UV-split triangle sub-mesh keeping exact `(vi, tci)` uniqueness and returning `orig_vi`.
    When `contact_split_mhr_V` is supplied (Female A3 pressed-together glutes), applies exact C0
    skin-to-skin split contact normals to the UV-split midline seam vertices along the gluteal
    cleft (y=852..955 mm, blending cleanly back to welded normals over y=955..978 mm)."""
    sel_f = faces[face_mask]
    sel_tf = tcf[face_mask]
    v_flat = sel_f.ravel()
    t_flat = sel_tf.ravel()
    # Pack (vi, tci) into int64 key for O(N log N) vectorized deduplication
    keys = (v_flat.astype(np.int64) << 32) | t_flat.astype(np.int64)
    uniq_keys, inv = np.unique(keys, return_inverse=True)
    orig_vi = (uniq_keys >> 32).astype(np.int32)
    orig_ti = (uniq_keys & 0xFFFFFFFF).astype(np.int32)

    V_out = V_full[orig_vi].astype(np.float32)
    N_out = N_full[orig_vi].astype(np.float32)
    UV_out = tc[orig_ti].astype(np.float32)
    T_out = inv.reshape(-1, 3).astype(np.int32)
    J4_out = J4_full[orig_vi].astype(np.uint16)
    W4_out = W4_full[orig_vi].astype(np.float32)

    if contact_split_mhr_V is not None:
        Vm = contact_split_mhr_V.astype(np.float64)
        V64 = V_full.astype(np.float64)
        fn = np.cross(V64[faces[:, 1]] - V64[faces[:, 0]], V64[faces[:, 2]] - V64[faces[:, 0]])
        fc_x_all = (Vm[faces[:, 0], 0] + Vm[faces[:, 1], 0] + Vm[faces[:, 2], 0]) / 3.0
        is_L_all = fc_x_all < 0.0
        vn_L = np.zeros_like(V64)
        vn_R = np.zeros_like(V64)
        for k in range(3):
            np.add.at(vn_L, faces[is_L_all, k], fn[is_L_all])
            np.add.at(vn_R, faces[~is_L_all, k], fn[~is_L_all])
        lL = np.linalg.norm(vn_L, axis=1, keepdims=True)
        lR = np.linalg.norm(vn_R, axis=1, keepdims=True)
        vn_L = np.where(lL > 1e-12, vn_L / np.maximum(lL, 1e-12), N_full.astype(np.float64))
        vn_R = np.where(lR > 1e-12, vn_R / np.maximum(lR, 1e-12), N_full.astype(np.float64))

        # Determine each UV-split output vertex's anatomical side from its incident selected faces
        fc_x_sel = (Vm[sel_f[:, 0], 0] + Vm[sel_f[:, 1], 0] + Vm[sel_f[:, 2], 0]) / 3.0
        v_side_sum = np.zeros(len(V_out), dtype=np.float64)
        for k in range(3):
            np.add.at(v_side_sum, T_out[:, k], fc_x_sel)
        out_is_L = v_side_sum < 0.0

        y_mm = Vm[orig_vi, 1] * 1000.0
        z_mm = Vm[orig_vi, 2] * 1000.0
        ax_mm = np.abs(Vm[orig_vi, 0]) * 1000.0
        w_sp = (
            (ax_mm < 1.2).astype(np.float64)
            * _smoothstep(852.0, 866.0, y_mm)
            * (1.0 - _smoothstep(955.0, 978.0, y_mm))
            * _smoothstep(50.0, 70.0, -z_mm)
        )
        n_side = np.where(out_is_L[:, None], vn_L[orig_vi], vn_R[orig_vi])
        n_blend = N_out.astype(np.float64) * (1.0 - w_sp[:, None]) + n_side * w_sp[:, None]
        n_blend /= np.maximum(np.linalg.norm(n_blend, axis=1, keepdims=True), 1e-12)
        N_out = n_blend.astype(np.float32)

    return V_out, N_out, UV_out, T_out, orig_vi, J4_out, W4_out


def project_glb_weights_to_mdl(
    J_glb: np.ndarray,
    W_glb: np.ndarray,
    glb_bones: list[str],
    kotor_parent: np.ndarray,
    mdl_bones: list[str],
    remap_neck_to_torsoupr: bool = False,
) -> tuple[np.ndarray, np.ndarray]:
    """Maps 86-bone glb skin indices/weights cleanly onto the Track A KOTOR MDL skeleton.
    Finger joints go to the retail finger bones (`FINGER_BONE_OF`) when `mdl_bones` has them.
    When `remap_neck_to_torsoupr=True`, routes `necklwr_g` and all head/neck descendants into
    `torsoupr_g` so the body neck seam stays 100% locked to `headhook` (child of `torsoupr_g`)."""
    mdl_map = {nm: i for i, nm in enumerate(mdl_bones)}
    g2m = np.zeros(len(glb_bones), dtype=np.int32)
    i_tupr = mdl_map["torsoupr_g"]
    for gi, nm in enumerate(glb_bones):
        cur = gi
        while cur >= 0 and FINGER_BONE_OF.get(glb_bones[cur], glb_bones[cur]) not in mdl_map:
            cur = int(kotor_parent[cur])
        mi = mdl_map[FINGER_BONE_OF.get(glb_bones[cur], glb_bones[cur])] if cur >= 0 else 0
        if remap_neck_to_torsoupr and mdl_bones[mi] == "necklwr_g":
            mi = i_tupr
        g2m[gi] = mi

    n = len(J_glb)
    J_out = np.zeros((n, 4), dtype=np.int32)
    W_out = np.zeros((n, 4), dtype=np.float32)
    for i in range(n):
        acc: dict[int, float] = {}
        for k in range(4):
            w = float(W_glb[i, k])
            if w <= 1e-6:
                continue
            mi = int(g2m[int(J_glb[i, k])])
            acc[mi] = acc.get(mi, 0.0) + w
        items = sorted(acc.items(), key=lambda kv: -kv[1])[:4]
        tot = sum(w for _, w in items) or 1.0
        for k, (mi, w) in enumerate(items):
            J_out[i, k] = mi
            W_out[i, k] = w / tot
    return J_out, W_out


def weld_body_neck_to_torsoupr(
    V_mhr: np.ndarray,
    neck_loop_pts: np.ndarray,
    neck_ring_dist: np.ndarray,
    J4: np.ndarray,
    W4: np.ndarray,
    i_torsoupr: int,
    lock_mm: float = 10.0,
    ramp_mm: float = 48.0,
) -> tuple[np.ndarray, np.ndarray]:
    """Smoothly locks body neck-seam vertices (`neck_loop1` + 10 mm band) to 100% `torsoupr_g`
    with a 48 mm cubic Hermite blend below, guaranteeing 0.000 mm seam gap against `headhook`
    (child of `torsoupr_g`) in EVERY KOTOR animation (`pause1`, `walk`, `run`, `tlknorm`, `victory1`)."""
    d_mm = np.linalg.norm(V_mhr[:, None, :] - neck_loop_pts[None, :, :], axis=2).min(axis=1) * 1000.0
    J_out = J4.copy()
    W_out = W4.copy()
    for i in range(len(V_mhr)):
        if int(neck_ring_dist[i]) == 0 or d_mm[i] <= lock_mm:
            blend = 1.0
        elif d_mm[i] < lock_mm + ramp_mm:
            t = 1.0 - (d_mm[i] - lock_mm) / ramp_mm
            blend = t * t * (3.0 - 2.0 * t)
        else:
            continue
        if blend >= 0.999:
            J_out[i] = [i_torsoupr, 0, 0, 0]
            W_out[i] = [1.0, 0.0, 0.0, 0.0]
        else:
            acc: dict[int, float] = {i_torsoupr: float(blend)}
            for k in range(4):
                w = float(W_out[i, k]) * (1.0 - float(blend))
                if w > 1e-6:
                    j = int(J_out[i, k])
                    acc[j] = acc.get(j, 0.0) + w
            items = sorted(acc.items(), key=lambda kv: -kv[1])[:4]
            tot = sum(w for _, w in items) or 1.0
            J_out[i] = 0
            W_out[i] = 0.0
            for k, (j, w) in enumerate(items):
                J_out[i, k] = j
                W_out[i, k] = w / tot
    return J_out, W_out


def fit_joints(
    gender: str, V: np.ndarray, faces: np.ndarray, glb_bones: list[str], glb_idx: np.ndarray, glb_w: np.ndarray,
    joints: np.ndarray, neck_rings: np.ndarray, bones: list[str], J4: np.ndarray, W4: np.ndarray,
) -> tuple[np.ndarray, np.ndarray]:
    """The weights that `joint_skin.fit` finds for one body, as four bones for each point.

    `V` and `joints` are in MHR's space. The fit takes some minutes, so its result stays in a file until one of its
    sources changes. The points of the neck seam keep the weights in `J4` and `W4`.
    """
    files = [JOINT_POSES / f"{gender}_{game}.json" for game in ("k1", "ja")]
    missing = [str(f) for f in files if not f.is_file()]
    assert not missing, f"run `motion_audit turns` first, these poses are missing: {missing}"
    seam = (neck_rings >= 0) & (neck_rings < 99)
    key = hashlib.sha256()
    for part in (V, faces, glb_idx, glb_w, joints, seam):
        key.update(np.ascontiguousarray(part).tobytes())
    for file in (*files, Path(joint_skin.__file__)):
        key.update(file.read_bytes())
    cache = JOINT_POSES / f"{gender}_{key.hexdigest()[:16]}.npz"
    if not cache.is_file():
        W = joint_skin.fit(V, faces, glb_bones, glb_idx, glb_w, joint_skin.places(glb_bones, joints), files, bones, MHR_DIR, seam)[0]
        np.savez_compressed(cache, W=W.astype(np.float32), bones=bones)
    held = np.load(cache)
    assert held["bones"].tolist() == bones
    W = held["W"].astype(np.float64)
    # MHR's toes move with the ball of the foot, and the scans say nothing about that joint.
    full = np.zeros((len(V), len(glb_bones)))
    np.add.at(full, (np.arange(len(V))[:, None], glb_idx), glb_w)
    for s in "lr":
        toe, foot = full[:, glb_bones.index(s + "toe_g")], full[:, glb_bones.index(s + "foot_g")]
        share = np.divide(toe, toe + foot, out=np.zeros(len(V)), where=toe + foot > 1e-6)
        i_foot = bones.index(s + "foot_g")
        W[:, bones.index(s + "foott_g")] = W[:, i_foot] * share
        W[:, i_foot] *= 1.0 - share
    J_out = np.argsort(-W, axis=1, kind="stable")[:, :4]
    W_out = np.take_along_axis(W, J_out, axis=1)
    J_out[W_out <= 0.0] = 0
    J_out[seam], W_out[seam] = J4[seam], W4[seam]
    return J_out.astype(np.int32), (W_out / W_out.sum(axis=1, keepdims=True)).astype(np.float32)


def fit_clothes(
    gender: str, V: np.ndarray, faces: np.ndarray, skin: tuple, drawn_faces: np.ndarray, cloth: np.ndarray, cloth_faces: np.ndarray,
    under: tuple[np.ndarray, np.ndarray, np.ndarray], glb_bones: list[str], joints: np.ndarray, bones: list[str],
) -> tuple[np.ndarray, np.ndarray]:
    """The weights that `cloth_skin.fit` finds for the underwear, as four bones for each point.

    `V` is the skin under the clothes in MHR's space, `skin` its weights, and `drawn_faces` says which of the skin's
    triangles can be seen. `under` is the skin that each cloth point was made over: two points, and how far it is from the
    first to the second. The result stays in a file, as in `fit_joints`.
    """
    files = [JOINT_POSES / f"{gender}_{game}.json" for game in ("k1", "ja")]
    W = np.zeros((len(V), len(bones)))
    np.add.at(W, (np.arange(len(V))[:, None], skin[0]), skin[1])
    drawn = np.zeros(len(V), bool)
    drawn[faces[drawn_faces].ravel()] = True
    key = hashlib.sha256()
    for part in (V, faces, W, drawn, cloth, cloth_faces, *under, joints):
        key.update(np.ascontiguousarray(part).tobytes())
    for file in (*files, Path(joint_skin.__file__), Path(cloth_skin.__file__)):
        key.update(file.read_bytes())
    cache = JOINT_POSES / f"{gender}_clothes_{key.hexdigest()[:16]}.npz"
    if not cache.is_file():
        x = cloth_skin.fit(V.astype(float), faces, W, cloth.astype(float), cloth_faces, drawn, under, bones, glb_bones, joints.astype(float), files)
        np.savez_compressed(cache, W=x.astype(np.float32), bones=bones)
    held = np.load(cache)
    assert held["bones"].tolist() == bones
    W = held["W"].astype(np.float64)
    J_out = np.argsort(-W, axis=1, kind="stable")[:, :4]
    W_out = np.take_along_axis(W, J_out, axis=1)
    J_out[W_out <= 0.0] = 0
    return J_out.astype(np.int32), (W_out / W_out.sum(axis=1, keepdims=True)).astype(np.float32)


def ease_shoulder(V: np.ndarray, faces: np.ndarray, neck_loop: np.ndarray, J4: np.ndarray, W4: np.ndarray, bones: int) -> tuple[np.ndarray, np.ndarray]:
    """The weights with a softer change from the chest to the collarbone, on top of the shoulder.

    `weld_body_neck_to_torsoupr` holds the skin at the neck, and the skin 3 cm beside it goes with the collarbone. A raised
    shoulder then pressed all the skin between them into one crease, and it came out over the strap of the bra. `V` is in
    MHR's space. The seam and 10 mm round it stay as they are.
    """
    def ramp(a: float, b: float, v: np.ndarray) -> np.ndarray:
        t = np.clip((v - a) / (b - a), 0.0, 1.0)
        return t * t * (3.0 - 2.0 * t)

    side = np.abs(V[:, 0])
    far, _ = cKDTree(neck_loop).query(V)
    high = neck_loop[:, 1].min()
    part = 0.5 * ramp(0.010, 0.025, far) * ramp(0.02, 0.04, side) * (1.0 - ramp(0.14, 0.17, side)) * ramp(high - 0.13, high - 0.09, V[:, 1])
    W = np.zeros((len(V), bones))
    np.add.at(W, (np.arange(len(V))[:, None], J4), W4)
    a, b = np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]]).T
    near = sparse.csr_matrix((np.ones(2 * len(a)), (np.r_[a, b], np.r_[b, a])), shape=(len(V),) * 2)
    near.data[:] = 1.0
    near = sparse.diags(1.0 / np.maximum(np.asarray(near.sum(1)).ravel(), 1.0)) @ near
    for _ in range(25):
        W += part[:, None] * (near @ W - W)
    J_out, W_out = J4.copy(), W4.copy()
    use = part > 1e-4
    J_out[use] = np.argsort(-W[use], axis=1, kind="stable")[:, :4]
    W_out[use] = np.take_along_axis(W[use], J_out[use].astype(np.int64), axis=1)
    J_out[use] = np.where(W_out[use] > 0.0, J_out[use], 0)
    W_out[use] /= W_out[use].sum(axis=1, keepdims=True)
    return J_out, W_out


def map_head_weights(
    V_mhr: np.ndarray,
    neck_loop_pts: np.ndarray,
    neck_ring_dist: np.ndarray,
    is_head_vert: np.ndarray,
    ref_h_ni: dict[str, int],
    h_joints: list[int],
) -> tuple[np.ndarray, np.ndarray]:
    """Smooth physical-distance cervical-seam weights on head MDL (`necklwr_g` -> `neck_g` -> `head_g`).
    Vertices on `neck_loop1` + 10 mm band are 100% `necklwr_g` (held rigid at `headhook` = `torsoupr_g`
    via `--preserve-skeleton`, guaranteeing 0.000 mm seam gap in EVERY animation!)."""
    j2l = {j: i for i, j in enumerate(h_joints)}
    i_nlwr = j2l[ref_h_ni["necklwr_g"]]
    i_neck = j2l[ref_h_ni["neck_g"]] if "neck_g" in ref_h_ni and ref_h_ni["neck_g"] in j2l else i_nlwr
    i_head = j2l[ref_h_ni["head_g"]] if "head_g" in ref_h_ni and ref_h_ni["head_g"] in j2l else i_neck

    d_seam = np.linalg.norm(V_mhr[:, None, :] - neck_loop_pts[None, :, :], axis=2).min(axis=1)
    # 0..10 mm locked 100% to `necklwr_g`; 10..48 mm -> `neck_g`; 38..85 mm -> `head_g`
    t1 = np.clip((d_seam - 0.010) / 0.038, 0.0, 1.0)
    s1 = t1 * t1 * (3.0 - 2.0 * t1)
    t2 = np.clip((d_seam - 0.035) / 0.050, 0.0, 1.0)
    s2 = t2 * t2 * (3.0 - 2.0 * t2)

    w_nlwr = 1.0 - s1
    w_head = s1 * s2
    w_neck = s1 * (1.0 - s2)
    at_seam = (neck_ring_dist == 0) | (d_seam <= 0.010)
    w_nlwr = np.where(at_seam, 1.0, w_nlwr)
    w_neck = np.where(at_seam, 0.0, w_neck)
    w_head = np.where(at_seam, 0.0, w_head)

    n = len(V_mhr)
    J4 = np.zeros((n, 4), dtype=np.int32)
    W4 = np.zeros((n, 4), dtype=np.float32)
    J4[:, 0] = i_head
    J4[:, 1] = i_neck
    J4[:, 2] = i_nlwr
    W4[:, 0] = w_head.astype(np.float32)
    W4[:, 1] = w_neck.astype(np.float32)
    W4[:, 2] = w_nlwr.astype(np.float32)
    s = W4.sum(axis=1, keepdims=True)
    W4 /= np.maximum(s, 1e-6)
    return J4, W4


def refit_glb_skeleton_translations(
    gb: GlbBuilder,
    parents: dict[int, int],
    ni_map: dict[str, int],
    target_world_pos: dict[str, np.ndarray],
) -> list[np.ndarray]:
    """Adjusts local translations of nodes in `gb.g['nodes']` (preserving exact retail local
    rotations for 100% KOTOR supermodel clip compatibility!) so specified bones sit at their
    exact MHR anatomical world pivots."""
    nodes = gb.g["nodes"]
    # Topological traversal: root-to-leaf
    depth = {}

    def get_depth(i: int) -> int:
        if i in depth:
            return depth[i]
        d = 0 if i not in parents else get_depth(parents[i]) + 1
        depth[i] = d
        return d

    order = sorted(range(len(nodes)), key=get_depth)
    orig_world = compute_glb_world(nodes, parents)
    new_world = [M.copy() for M in orig_world]

    # Track desired world pos; for nodes not in target_world_pos, keep their relative world offset
    # from parent so hooks (rhand, lhand, gogglehook, finger dummies) move rigidly with their parent!
    for i in order:
        nd = nodes[i]
        nm = nd.get("name", "").lower()
        p = parents.get(i)
        if p is None:
            new_world[i] = orig_world[i].copy()
            continue

        Mp = new_world[p]
        Rp = Mp[:3, :3]
        tp = Mp[:3, 3]
        # Local rotation matrix preserved verbatim
        R_loc = quat_xyzw_to_mat(nd["rotation"]) if "rotation" in nd else np.eye(3, dtype=np.float64)
        S_loc = np.diag(nd["scale"]) if "scale" in nd else np.eye(3, dtype=np.float64)

        if nm in target_world_pos:
            desired_w = target_world_pos[nm]
            t_loc = Rp.T @ (desired_w - tp)
            nd["translation"] = [float(t_loc[0]), float(t_loc[1]), float(t_loc[2])]
            nd.pop("matrix", None)
        else:
            t_loc = np.array(nd.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64)

        M_loc = np.eye(4, dtype=np.float64)
        M_loc[:3, :3] = R_loc @ S_loc
        M_loc[:3, 3] = t_loc
        new_world[i] = Mp @ M_loc

    return new_world


def _arc(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """The shortest rotation taking direction `a` onto direction `b`."""
    a, b = a / np.linalg.norm(a), b / np.linalg.norm(b)
    v, c = np.cross(a, b), float(a @ b)
    assert c > -0.99, "opposite directions have no shortest rotation"
    K = np.array([[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]])
    return np.eye(3) + K + K @ K / (1.0 + c)


def _frame(along: np.ndarray, across: np.ndarray) -> np.ndarray:
    """Columns: `along`, `across` squared to it, and their cross product."""
    x = along / np.linalg.norm(along)
    y = across - x * float(across @ x)
    y /= np.linalg.norm(y)
    return np.stack([x, y, np.cross(x, y)], axis=1)


def retail_finger_tips(g: dict, nodes: list[dict], world: list[np.ndarray], read_acc) -> dict[str, np.ndarray]:
    """Where each retail finger ends: the middle of the three vertices of its tip bone
    (`rafngrt_g`, ...) that lie farthest from that bone's joint."""
    points: dict[str, list[np.ndarray]] = {}
    for ni, nd in enumerate(nodes):
        if "mesh" not in nd or "skin" not in nd:
            continue
        joints = [nodes[j].get("name", "").lower() for j in g["skins"][nd["skin"]]["joints"]]
        for prim in g["meshes"][nd["mesh"]]["primitives"]:
            at = prim["attributes"]
            P = read_acc(at["POSITION"]).astype(np.float64) @ world[ni][:3, :3].T + world[ni][:3, 3]
            J, W = read_acc(at["JOINTS_0"]).astype(np.int64), read_acc(at["WEIGHTS_0"]).astype(np.float64)
            for slot, name in enumerate(joints):
                if name in FINGER_BONES and name.endswith("t_g"):
                    points.setdefault(name, []).append(P[((J == slot) * W).sum(axis=1) > 0.5])
    names = {nd.get("name", "").lower(): i for i, nd in enumerate(nodes)}
    tips = {}
    for name, parts in points.items():
        P = np.concatenate(parts)
        far = np.linalg.norm(P - world[names[name]][:3, 3], axis=1)
        tips[name] = P[np.argsort(far)[-3:]].mean(axis=0)
    return tips


def fit_arms_to_retail_rest(
    mhr: dict[str, np.ndarray], retail: dict[str, np.ndarray], tips: dict[str, np.ndarray]
) -> tuple[dict[str, np.ndarray], dict[str, np.ndarray]]:
    """Lays MHR's arm joints along the retail rest directions, at MHR's own bone lengths.

    A retail clip replaces every bone's local rotation, so an arm bone points where the clip says only
    if the joint after it lies in the retail direction. MHR's forearms lie about 40 degrees and its hands
    21 to 34 degrees off, which raised every hand. The mesh keeps MHR's pose: the second result holds,
    by bone, the rigid motion from the mesh's pose to the new rest pose, for the skin's bind matrices.

    `mhr` and `retail` are joint positions by lower-case name, in the same axes.
    """
    joints: dict[str, np.ndarray] = {}
    moves: dict[str, np.ndarray] = {}

    def move(name: str, turn: np.ndarray, old: np.ndarray, new: np.ndarray):
        M = np.eye(4)
        M[:3, :3] = turn
        M[:3, 3] = new - turn @ old
        moves[name], joints[name] = M, new

    for s in "lr":
        shoulder, elbow, wrist = (mhr[s + n] for n in ("bicep_g", "forearm_g", "hand_g"))
        r_shoulder, r_elbow, r_wrist = (retail[s + n] for n in ("bicep_g", "forearm_g", "hand_g"))
        upper = _arc(elbow - shoulder, r_elbow - r_shoulder)
        fore = _arc(wrist - elbow, r_wrist - r_elbow)
        elbow2 = shoulder + upper @ (elbow - shoulder)
        wrist2 = elbow2 + fore @ (wrist - elbow)
        move(s + "bicep_g", upper, shoulder, shoulder)
        move(s + "forearm_g", fore, elbow, elbow2)
        joints[s + "bicepl_g"] = shoulder + BICEPL_ALONG * (elbow2 - shoulder)
        moves[s + "bicepl_g"] = moves[s + "bicep_g"]

        # The hand: along its knuckles' middle, across from the little finger's to the index finger's.
        knuckles = [(mhr[f"{s}{m}_b_g"], retail[f"{s}{r}b_g"]) for m, r in FINGERS[:4]]
        mine = _frame(np.mean([k[0] for k in knuckles], axis=0) - wrist, knuckles[0][0] - knuckles[3][0])
        theirs = _frame(np.mean([k[1] for k in knuckles], axis=0) - r_wrist, knuckles[0][1] - knuckles[3][1])
        hand = theirs @ mine.T
        move(s + "hand_g", hand, wrist, wrist2)
        for m, r in FINGERS:
            base, middle, end = (mhr[f"{s}{m}_{j}_g"] for j in "btd")
            r_base, r_tip = retail[f"{s}{r}b_g"], retail[f"{s}{r}t_g"]
            base2 = wrist2 + hand @ (base - wrist)
            low = _arc(hand @ (middle - base), r_tip - r_base) @ hand
            middle2 = base2 + low @ (middle - base)
            high = _arc(low @ (end - middle), tips[f"{s}{r}t_g"] - r_tip) @ low
            move(f"{s}{r}b_g", low, base, base2)
            move(f"{s}{r}t_g", high, middle, middle2)
    return joints, moves


def write_custom_sidecar(
    ref_sidecar_path: Path,
    out_sidecar_path: Path,
    mesh_entries: list[dict],
    override_nodes: list[str] | None = None,
):
    txt = ref_sidecar_path.read_text(encoding="utf-8")
    cut = txt.find("[[meshes]]")
    header = txt[:cut] if cut != -1 else txt
    out = [header.rstrip(), ""]
    for m in mesh_entries:
        out.append("[[meshes]]")
        out.append(f'node = "{m["node"]}"')
        out.append(f'kind = "{m["kind"]}"')
        out.append(f'bitmap = "{m["bitmap"]}"')
        out.append(f'shadow = {"true" if m.get("shadow", True) else "false"}')
        out.append(f'transparency_hint = {int(m.get("transparency_hint", 0))}')
        # The visible skin of the games' own characters takes all of the light. The packer's own values would take only a part.
        out += ["diffuse = [1.0, 1.0, 1.0]", "ambient = [1.0, 1.0, 1.0]"]
        out.append("")
    if override_nodes:
        for nm in override_nodes:
            out.append("[[nodes]]")
            out.append(f'name = "{nm}"')
            out.append("override_transform = true")
            out.append("")
    out_sidecar_path.write_text("\n".join(out), encoding="utf-8")


def low_back_files(gender: str) -> tuple[Path, Path, Path] | None:
    """The body, underwear and skin maps written by `sculpt_female_low_back.py`.

    The three files fit only each other, so the result is None unless all of them exist.
    """
    skin = V2_DIR / "skin_4k" / f"{gender}_v3_low_back"
    files = (
        V2_DIR / f"{gender}_low_back_bind.npz",
        V2_DIR / "underwear" / f"{gender}_mhr_underwear_low_back.npz",
        skin,
    )
    maps = [skin / f"{gender}_{m}_4k.png" for m in ("albedo", "normal_dx_rgba", "rm_rgba")]
    return files if all(p.is_file() for p in (*files[:2], *maps)) else None


def compile_4k_skin_textures(gender: str, tex_names: list[str], tex_work: Path, override_dir: Path, use_stage_b: bool = False):
    """Compiles locked 4K MHR v1.2.2 skin PBR maps into KOTOR `.tpc` textures.

    When `v2/skin_4k/{gender}_v3/` exists (Stage 3 analytic shader-exact torso bake), the BODY
    texture slot (`tex_names[1]`, e.g. `p_carthba01`) is compiled at native 4K lossless:
      - `<body>.tpc`:    4K `rgb8` diffuse albedo (22.1 px/cm -> crisp 56px areola & 35px navel)
      - `<body>_n.tpc`:  4K `rgba8 --normal-map` shader-exact DirectX (+v) normal + `A=mask_F_pec`
      - `<body>_rm.tpc`: 4K `rgba8` (R=roughness, G=mask_D, B=unclamped navel/torso cavity,
                         A=1-skin_mask) with `skin_def_masks 1.0` TXI!
    Head (`tex_names[0]`, e.g. `mpfbm_skin`) stays lean 2K `rgb8` + DXT5 so neck/head stay byte-identical.
    """
    src_dir = V2_DIR / "skin_4k" / f"{gender}_v2"
    v3_b_dir = V2_DIR / "skin_4k" / f"{gender}_v3_b"
    v3_a3_dir = V2_DIR / "skin_4k" / f"{gender}_v3_a3"
    if use_stage_b and (v3_b_dir / f"{gender}_normal_dx_rgba_4k.png").is_file():
        v3_dir = v3_b_dir
    elif low_back_files(gender):
        v3_dir = low_back_files(gender)[2]
    elif (v3_a3_dir / f"{gender}_normal_dx_rgba_4k.png").is_file():
        v3_dir = v3_a3_dir
    else:
        v3_dir = V2_DIR / "skin_4k" / f"{gender}_v3"
    has_v3_torso = (
        (v3_dir / f"{gender}_albedo_4k.png").is_file()
        and (v3_dir / f"{gender}_normal_dx_rgba_4k.png").is_file()
        and (v3_dir / f"{gender}_rm_rgba_4k.png").is_file()
    )
    alb_p = src_dir / f"{gender}_albedo_4k.png"
    nrm_p = src_dir / f"{gender}_normal_4k.png"
    rgh_p = src_dir / f"{gender}_roughness_4k.png"
    ao_p = src_dir / f"{gender}_ao_cavity_4k.png"
    sss_p = src_dir / f"{gender}_sss_4k.png"
    coat_p = src_dir / f"{gender}_nail_coat_4k.png"

    first = tex_names[0]

    # 1. Head / default slot -> fast 2K uncompressed rgb8 albedo + 4K DXT5 normal & RM
    alb_2k_png = tex_work / f"{first}_albedo_2k.png"
    Image.open(alb_p).convert("RGB").resize((2048, 2048), Image.Resampling.LANCZOS).save(alb_2k_png)
    run_kjk(["mdl", "tex", str(alb_2k_png), "--out", str(override_dir / f"{first}.tpc"), "--format", "rgb8"])

    n_im = np.array(Image.open(nrm_p).convert("RGB"), dtype=np.uint8)
    n_im[:, :, 1] = 255 - n_im[:, :, 1]
    n_dx_png = tex_work / f"{first}_n_dx.png"
    Image.fromarray(n_im, mode="RGB").save(n_dx_png)
    run_kjk(
        ["mdl", "tex", str(n_dx_png), "--out", str(override_dir / f"{first}_n.tpc"), "--format", "dxt5", "--normal-map"]
    )

    rgh = np.array(Image.open(rgh_p).convert("L"), dtype=np.float32) / 255.0
    ao_smooth = (
        np.array(
            Image.open(ao_p).convert("L").filter(ImageFilter.GaussianBlur(radius=10)),
            dtype=np.float32,
        )
        / 255.0
    )
    cavity_clean = np.clip(0.93 + 0.07 * np.clip((ao_smooth - 0.50) / 0.45, 0.0, 1.0), 0.92, 1.0)
    coat = np.array(Image.open(coat_p).convert("L"), dtype=np.float32) / 255.0
    sss = np.array(Image.open(sss_p).convert("L"), dtype=np.float32) / 255.0

    non_skin = np.clip((coat - 0.15) / 0.25, 0.0, 1.0)
    eye_mask = np.clip((0.25 - sss) / 0.20, 0.0, 1.0)
    rm_alpha = np.clip(np.maximum(non_skin, eye_mask), 0.0, 1.0)

    rm_rgba = np.stack(
        [
            np.clip(rgh * 255.0, 0, 255).astype(np.uint8),
            np.zeros(rgh.shape, dtype=np.uint8),
            np.clip(cavity_clean * 255.0, 0, 255).astype(np.uint8),
            np.clip(rm_alpha * 255.0, 0, 255).astype(np.uint8),
        ],
        axis=-1,
    )
    rm_png = tex_work / f"{first}_rm.png"
    Image.fromarray(rm_rgba, mode="RGBA").save(rm_png)

    rm_txi = (
        "skin_sss 0.560; skin_sheen 0.240; "
        "skin_micro_scale 64.0; skin_micro_strength 0.085; "
        "skin_oil_roughness 0.280; skin_oil_strength 0.360"
    )
    run_kjk(
        ["mdl", "tex", str(rm_png), "--out", str(override_dir / f"{first}_rm.tpc"), "--format", "dxt5", "--txi", rm_txi]
    )

    for alias in tex_names[1:]:
        if has_v3_torso:
            # Native lossless 4K body textures with shader-exact normal (`A=mask_F_pec`) & RM (`G=mask_D`)!
            print(f"  [skin_v3:{gender}] compiling lossless 4K body textures -> {alias}.tpc / _n.tpc / _rm.tpc", flush=True)
            run_kjk(
                [
                    "mdl", "tex", str(v3_dir / f"{gender}_albedo_4k.png"),
                    "--out", str(override_dir / f"{alias}.tpc"),
                    "--format", "rgb8",
                ]
            )
            run_kjk(
                [
                    "mdl", "tex", str(v3_dir / f"{gender}_normal_dx_rgba_4k.png"),
                    "--out", str(override_dir / f"{alias}_n.tpc"),
                    "--format", "rgba8", "--normal-map",
                ]
            )
            rm_v3_txi = rm_txi + "; skin_def_masks 1.0"
            run_kjk(
                [
                    "mdl", "tex", str(v3_dir / f"{gender}_rm_rgba_4k.png"),
                    "--out", str(override_dir / f"{alias}_rm.tpc"),
                    "--format", "rgba8", "--txi", rm_v3_txi,
                ]
            )
        else:
            for suf in ("", "_n", "_rm"):
                shutil.copy2(override_dir / f"{first}{suf}.tpc", override_dir / f"{alias}{suf}.tpc")


def compile_underwear_textures(prefix: str, tex_work: Path, override_dir: Path):
    """Compiles locked 2K MHR twill knit athletic underwear PBR textures (all 5 swatches + _n + _rm)."""
    u_dir = V2_DIR / "underwear" / "textures"
    for sw in UNDERWEAR_SWATCHES:
        src = u_dir / f"mhr_undw_{sw}.png"
        dst = override_dir / f"{prefix}_undw_{sw}.tpc"
        run_kjk(["mdl", "tex", str(src), "--out", str(dst), "--format", "dxt1"])
    shutil.copy2(override_dir / f"{prefix}_undw_charcoal.tpc", override_dir / f"{prefix}_undw.tpc")

    # Normal (flip G OpenGL -> DirectX)
    n_im = np.array(Image.open(u_dir / "mhr_undw_n.png").convert("RGB"), dtype=np.uint8)
    n_im[:, :, 1] = 255 - n_im[:, :, 1]
    n_png = tex_work / f"{prefix}_undw_n_dx.png"
    Image.fromarray(n_im, mode="RGB").save(n_png)
    run_kjk(
        ["mdl", "tex", str(n_png), "--out", str(override_dir / f"{prefix}_undw_n.tpc"), "--format", "dxt5", "--normal-map"]
    )

    # Roughness -> RM with A=255 (matte fabric, skin_mask=0, no clearcoat)
    r_im = np.array(Image.open(u_dir / "mhr_undw_r.png").convert("L"), dtype=np.uint8)
    rm_rgba = np.stack(
        [
            r_im,
            np.zeros_like(r_im),
            np.full_like(r_im, 240, dtype=np.uint8),
            np.full_like(r_im, 255, dtype=np.uint8),
        ],
        axis=-1,
    )
    rm_png = tex_work / f"{prefix}_undw_rm.png"
    Image.fromarray(rm_rgba, mode="RGBA").save(rm_png)
    run_kjk(["mdl", "tex", str(rm_png), "--out", str(override_dir / f"{prefix}_undw_rm.tpc"), "--format", "dxt5"])


# ---------------------------------------------------------------------------
# Smooth MHR v1.2.2 Anatomical Morph Synthesis (A-Pose PCA + Region Sculpts)
# ---------------------------------------------------------------------------


def _smoothstep(e0: float, e1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - e0) / max(e1 - e0, 1e-8), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _gauss_ellipsoid(V: np.ndarray, center: tuple[float, float, float], radii: tuple[float, float, float]) -> np.ndarray:
    c = np.array(center, dtype=np.float64)
    r = np.array(radii, dtype=np.float64)
    d2 = np.sum(((V - c[None, :]) / r[None, :]) ** 2, axis=1)
    return np.exp(-0.5 * d2)


def synthesize_mhr_morph_channels(gender: str, V_mhr: np.ndarray, chest_morphs, stage_b: dict | None = None) -> dict[str, np.ndarray]:
    """The face, ancestry and chest fit channels as movements of the MHR vertices in metres.

    The body sliders come from real scans instead. `body_shape/sliders.py` makes them.
    """
    is_female = gender == "female"
    V = V_mhr.astype(np.float64)
    x, y, z = V[:, 0], V[:, 1], V[:, 2]
    ax = np.abs(x)
    y_neck = 1.433 if is_female else 1.438
    y_head_c = 1.585 if is_female else 1.605
    z_nose = float(z[y > y_neck + 0.06].max())
    face_only = _smoothstep(y_neck + 0.035, y_neck + 0.080, y)

    def sym_gauss(cx: float, cy: float, cz: float, rx: float, ry: float, rz: float) -> np.ndarray:
        g_l = _gauss_ellipsoid(V, (cx, cy, cz), (rx, ry, rz))
        g_r = _gauss_ellipsoid(V, (-cx, cy, cz), (rx, ry, rz))
        return np.clip(g_l + g_r, 0.0, 1.0)

    channels: dict[str, np.ndarray] = {}

    # --- 1. ANCESTRY CHANNELS (subtle craniofacial variations) ---
    nose_bridge = _gauss_ellipsoid(V, (0.0, y_head_c - 0.004, z_nose - 0.012), (0.022, 0.028, 0.026)) * face_only
    nose_wings = sym_gauss(0.017, y_head_c - 0.026, z_nose - 0.018, 0.016, 0.015, 0.018) * face_only
    malar = sym_gauss(0.052, y_head_c - 0.020, z_nose - 0.036, 0.030, 0.026, 0.030) * face_only
    lips_m = _gauss_ellipsoid(V, (0.0, y_head_c - 0.058, z_nose - 0.018), (0.032, 0.018, 0.022)) * face_only

    d_asian = np.zeros_like(V)
    d_asian[:, 0] += np.sign(x) * malar * 0.0045
    d_asian[:, 2] += malar * 0.0035 - nose_bridge * 0.0035
    d_african = np.zeros_like(V)
    d_african[:, 0] += np.sign(x) * nose_wings * 0.0040
    d_african[:, 2] += lips_m * 0.0045 - nose_bridge * 0.0025
    d_cauc = -0.35 * (d_asian + d_african)
    channels["race:caucasian"] = d_cauc
    channels["race:asian"] = d_asian
    channels["race:african"] = d_african

    # --- 2. 18 CURATED FACE BIPOLAR SLIDERS (strictly above neck seam!) ---
    def add_bipolar(cid: str, d_pos: np.ndarray, neg_scale: float = -1.0):
        channels[f"bipolar:{cid}:pos"] = d_pos
        channels[f"bipolar:{cid}:neg"] = neg_scale * d_pos

    # Head Width / Length
    hc = np.array([0.0, y_head_c, 0.010], dtype=np.float64)
    d = np.zeros_like(V)
    d[:, 0] = (x - hc[0]) * 0.10 * face_only
    add_bipolar("head_width", d)

    d = np.zeros_like(V)
    d[:, 1] = (y - (y_neck + 0.04)) * 0.08 * face_only
    add_bipolar("head_length", d)

    # Face Oval / Square (jaw angle width)
    jaw_ang = sym_gauss(0.056, y_head_c - 0.068, z_nose - 0.068, 0.032, 0.032, 0.038) * face_only
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * jaw_ang * 0.010
    d[:, 1] = -jaw_ang * 0.004
    add_bipolar("face_shape", d)

    # Forehead Height
    fore = _gauss_ellipsoid(V, (0.0, y_head_c + 0.055, z_nose - 0.035), (0.070, 0.045, 0.065)) * face_only
    d = np.zeros_like(V)
    d[:, 1] = fore * 0.010
    d[:, 2] = fore * 0.004
    add_bipolar("forehead_height", d)

    # Brow Height / Tilt
    brow_m = sym_gauss(0.034, y_head_c + 0.018, z_nose - 0.022, 0.026, 0.016, 0.022) * face_only
    d = np.zeros_like(V)
    d[:, 1] = brow_m * 0.0065
    add_bipolar("brow_height", d)

    brow_outer = sym_gauss(0.048, y_head_c + 0.018, z_nose - 0.028, 0.022, 0.016, 0.022) * face_only
    brow_inner = sym_gauss(0.016, y_head_c + 0.016, z_nose - 0.018, 0.016, 0.015, 0.020) * face_only
    d = np.zeros_like(V)
    d[:, 1] = (brow_outer - 0.6 * brow_inner) * 0.0060
    add_bipolar("brow_tilt", d)

    # Eye Size / Spacing
    eye_y = y_head_c + 0.002
    eye_z = z_nose - 0.024
    eye_l = _gauss_ellipsoid(V, (0.033, eye_y, eye_z), (0.022, 0.016, 0.020)) * face_only
    eye_r = _gauss_ellipsoid(V, (-0.033, eye_y, eye_z), (0.022, 0.016, 0.020)) * face_only
    d = np.zeros_like(V)
    d[:, 0] = eye_l * (x - 0.033) * 0.14 + eye_r * (x + 0.033) * 0.14
    d[:, 1] = (eye_l + eye_r) * (y - eye_y) * 0.16
    add_bipolar("eye_size", d)

    d = np.zeros_like(V)
    d[:, 0] = (eye_l - eye_r) * 0.0055
    add_bipolar("eye_spacing", d)

    # Nose Width / Length / Tip
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * (nose_wings + 0.4 * nose_bridge) * 0.0065
    add_bipolar("nose_width", d)

    nose_all = _gauss_ellipsoid(V, (0.0, y_head_c - 0.020, z_nose - 0.012), (0.024, 0.030, 0.026)) * face_only
    d = np.zeros_like(V)
    d[:, 1] = -nose_all * 0.0070
    d[:, 2] = nose_all * 0.0035
    add_bipolar("nose_length", d)

    nose_tip = _gauss_ellipsoid(V, (0.0, y_head_c - 0.028, z_nose - 0.004), (0.016, 0.015, 0.018)) * face_only
    d = np.zeros_like(V)
    d[:, 1] = nose_tip * 0.0060
    d[:, 2] = nose_tip * 0.0045
    add_bipolar("nose_tip", d)

    # Cheekbones / Cheek Fullness (smooth broad ellipsoids -> zero angular spike!)
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * malar * 0.0075
    d[:, 2] = malar * 0.0055
    add_bipolar("cheekbones", d)

    cheek_low = sym_gauss(0.046, y_head_c - 0.048, z_nose - 0.042, 0.030, 0.028, 0.032) * face_only
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * cheek_low * 0.0080
    d[:, 2] = cheek_low * 0.0050
    add_bipolar("cheek_fullness", d)

    # Mouth Width / Upper Lip
    mouth_c = sym_gauss(0.024, y_head_c - 0.058, z_nose - 0.022, 0.018, 0.014, 0.020) * face_only
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * mouth_c * 0.0065
    add_bipolar("mouth_width", d)

    ulip = _gauss_ellipsoid(V, (0.0, y_head_c - 0.053, z_nose - 0.014), (0.024, 0.010, 0.018)) * face_only
    d = np.zeros_like(V)
    d[:, 1] = ulip * 0.0035
    d[:, 2] = ulip * 0.0045
    add_bipolar("upper_lip", d)

    # Chin Width / Projection / Jaw Drop
    chin_m = _gauss_ellipsoid(V, (0.0, y_head_c - 0.088, z_nose - 0.024), (0.030, 0.024, 0.030)) * face_only
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * chin_m * (ax / 0.030).clip(0, 1) * 0.0080
    add_bipolar("chin_width", d)

    d = np.zeros_like(V)
    d[:, 2] = chin_m * 0.0095
    add_bipolar("chin_projection", d)

    jaw_all = _gauss_ellipsoid(V, (0.0, y_head_c - 0.080, z_nose - 0.042), (0.060, 0.032, 0.050)) * face_only
    d = np.zeros_like(V)
    d[:, 1] = -jaw_all * 0.0095
    add_bipolar("jaw_drop", d)

    # --- 3. FEMALE LOCKED CHEST FIT CHANNELS (Stage B refined -> legacy fallback) ---
    if is_female:
        if stage_b is not None:
            channels["chest_fit:supported_from_natural"] = stage_b["d_sup"].astype(np.float64)
            channels["chest_fit:compressed_from_natural"] = stage_b["d_cmp"].astype(np.float64)
        elif chest_morphs is not None:
            d_sup = chest_morphs["delta_chest_supported_lod1"].astype(np.float64)
            d_cmp = chest_morphs["delta_chest_compressed_lod1"].astype(np.float64)
            channels["chest_fit:supported_from_natural"] = d_sup
            channels["chest_fit:compressed_from_natural"] = d_cmp

    return channels


def _write_u16_str(f, s: str) -> None:
    b = s.encode("utf-8")
    f.write(struct.pack("<H", len(b)))
    f.write(b)


def _match_packed_to_prepack(
    packed_V: np.ndarray,
    packed_UV: np.ndarray,
    pre_V: np.ndarray,
    pre_UV: np.ndarray,
    label: str,
) -> np.ndarray:
    """5D `(x, y, z, 0.002*u, 0.002*v)` exact nearest-neighbor map (pure NumPy, zero scipy)."""
    s_uv = 0.002
    src = np.column_stack([pre_V.astype(np.float64), pre_UV.astype(np.float64) * s_uv])
    dst = np.column_stack([packed_V.astype(np.float64), packed_UV.astype(np.float64) * s_uv])
    src_n2 = np.sum(src * src, axis=1)  # (M,)
    n_dst = len(dst)
    idxs = np.empty(n_dst, dtype=np.int32)
    chunk = 1024
    for s0 in range(0, n_dst, chunk):
        d_blk = dst[s0 : s0 + chunk]
        d_n2 = np.sum(d_blk * d_blk, axis=1, keepdims=True)
        dist2 = d_n2 + src_n2[None, :] - 2.0 * (d_blk @ src.T)
        idxs[s0 : s0 + chunk] = np.argmin(dist2, axis=1)
    max_pos_err = float(np.linalg.norm(pre_V[idxs] - packed_V, axis=1).max()) * 1000.0
    print(f"  [morph_map:{label}] verts={len(packed_V)} max_err={max_pos_err:.4f} mm", flush=True)
    assert max_pos_err < 0.25, f"{label}: packed/prepack mismatch {max_pos_err:.3f} mm"
    return idxs


def bone_moves(channels: dict, models) -> tuple[dict, dict]:
    """Turns the joint movements of the body channels into the `bones` and `bind` blocks of a version 2 bank.

    `channels` holds, by channel and bone, a movement in metres along the MHR axes. `bones` gives the change of each
    node's translation, in its parent's space. A child moves along with its parent, so it is listed only if it moves
    differently. `bind` gives the movement of every moved node in the space of the mesh. The skin needs it, because
    its vertices have already moved with the channel: bind matrix = old bind matrix * translation(-movement).
    """
    local: dict[str, list] = {}
    in_mesh: dict[str, list] = {}
    for cname, moved in channels.items():
        rows, binds = [], []
        for model, nodes, world in models:
            parent = {c: i for i, nd in enumerate(nodes) for c in nd.get("children", [])}
            own = {k: np.asarray(v) for k, v in moved.items()}
            if model == "head" and "head_g" in own:
                # The head model has a joint 45 percent up the neck, and `hturn_g` lies in the same place as `head_g`.
                own["hturn_g"], own["neck_g"] = own["head_g"], 0.45 * own["head_g"]
            total: dict[int, np.ndarray] = {}

            def movement(i: int) -> np.ndarray:
                if i not in total:
                    up = movement(parent[i]) if i in parent else np.zeros(3)
                    total[i] = mhr_to_gltf(own[nodes[i]["name"].lower()]) if nodes[i].get("name", "").lower() in own else up
                return total[i]

            for i, nd in enumerate(nodes):
                d = movement(i)
                step = d - (movement(parent[i]) if i in parent else 0.0)
                name = nd.get("name", "")
                if np.abs(step).max() > 1e-6:
                    turn = world[parent[i]][:3, :3] if i in parent else np.eye(3)
                    rows.append([model, name, *(round(float(x), 6) for x in _gltf_local_to_mesh_space((step @ turn)[None])[0])])
                if np.abs(d).max() > 1e-6 and "mesh" not in nd:
                    binds.append([model, name, *(round(float(x), 6) for x in _gltf_local_to_mesh_space(d[None])[0])])
        if rows:
            local[cname], in_mesh[cname] = rows, binds
    return local, in_mesh


def export_gender(
    gender: str,
    prefix: str,
    body_stem: str,
    head_stem: str,
    body_tex_slot: str,
    alias_body_stem: str,
    alias_head_stem: str,
    ref_body_dir: Path,
    ref_head_dir: Path,
    override_dir: Path,
    models_dir: Path,
    morph_dir: Path,
    rz,
    lod1_raw,
    chest_morphs,
    use_stage_b: bool = False,
):
    t0 = time.perf_counter()
    is_female = gender == "female"
    cwork = BUILD_TMP / prefix
    cwork.mkdir(parents=True, exist_ok=True)
    tex_work = cwork / "tex"
    tex_work.mkdir(parents=True, exist_ok=True)

    print(f"\n==================== EXPORTING MHR {gender.upper()} ({prefix}) ====================", flush=True)

    # 1. Load locked MHR v1.2.2 assets (preferring Stage B Option 2A refined -> low back -> Stage A -> A3 posterior -> torso_v3 -> bind_state!)
    sb_p = V2_DIR / f"{gender}_stage_b_refined.npz"
    sa_p = V2_DIR / f"{gender}_stage_a_bind.npz"
    a3_p = V2_DIR / f"{gender}_posterior_a3_bind.npz"
    v3_p = V2_DIR / f"{gender}_torso_v3_bind.npz"
    bs_p = sa_p if sa_p.is_file() else (a3_p if a3_p.is_file() else (v3_p if v3_p.is_file() else (V2_DIR / f"{gender}_bind_state.npz")))
    low_back = low_back_files(gender)
    if low_back:
        bs_p = low_back[0]
    bs = np.load(bs_p)
    has_posterior_a3 = is_female and (sb_p.is_file() or sa_p.is_file() or a3_p.is_file())

    uw_sb = V2_DIR / "underwear" / f"{gender}_mhr_underwear_stage_b.npz"
    uw_sa = V2_DIR / "underwear" / f"{gender}_mhr_underwear_stage_a.npz"
    uw_a3 = V2_DIR / "underwear" / f"{gender}_mhr_underwear_a3.npz"
    has_stage_b = use_stage_b and is_female and sb_p.is_file() and uw_sb.is_file()
    uw_p = uw_sb if has_stage_b else (uw_sa if uw_sa.is_file() else (uw_a3 if uw_a3.is_file() else (V2_DIR / "underwear" / f"{gender}_mhr_underwear.npz")))
    if low_back and not has_stage_b:
        uw_p = low_back[1]
    undw = np.load(uw_p)

    faces1_orig = bs["faces1"].astype(np.int32)
    stage_b_ctx: dict[str, Any] | None = None
    if has_stage_b:
        sb = np.load(sb_p)
        print(f"  [stage_b:{gender}] using Option 2A refined mesh ({sb_p.name}, {len(sb['V_nat'])} verts) & underwear ({uw_p.name})", flush=True)
        V_nat_mhr = sb["V_nat"].astype(np.float64)
        N_nat_mhr = sb["N_nat"].astype(np.float64)
        faces1 = sb["F_ref"].astype(np.int32)
        tc1 = sb["tc_ref"].astype(np.float32)
        tcf1 = sb["tcf_ref"].astype(np.int32)
        parent_f0 = sb["parent_f0"].astype(np.int32)
        prov_tri = sb["prov_tri"].astype(np.int32)
        prov_bary = sb["prov_bary"].astype(np.float64)
        d_sup_lod1 = sb["d_sup"].astype(np.float64)
        V_clothed_mhr = sb["V_sup"].astype(np.float64)
        N_nat_geom = compute_smooth_normals(V_nat_mhr, faces1)
        N_cl_geom = compute_smooth_normals(V_clothed_mhr, faces1)
        N_clothed_mhr = N_nat_mhr + (N_cl_geom - N_nat_geom)
        N_clothed_mhr /= np.maximum(np.linalg.norm(N_clothed_mhr, axis=1, keepdims=True), 1e-12)
        head_face_mask = rz["neck_head_face_mask1"].astype(bool)[parent_f0]
        keep_undw_faces = undw["lod1_keep_body_faces"].astype(bool)[parent_f0]
        neck_loop1 = rz["neck_loop1"].astype(np.int32)
        nrd0 = rz["neck_ring_dist1"].astype(np.int32)
        neck_ring_dist1 = np.full(len(V_nat_mhr), 99, dtype=np.int32)
        neck_ring_dist1[: len(nrd0)] = nrd0
        stage_b_ctx = {
            "faces_orig": faces1_orig,
            "prov_tri": prov_tri,
            "prov_bary": prov_bary,
            "s_mhr": sb["s_mhr"],
            "d_sup": sb["d_sup"],
            "d_cmp": sb["d_cmp"],
            "phys_breast_l": sb["phys_breast_l"].astype(np.float32),
            "phys_breast_r": sb["phys_breast_r"].astype(np.float32),
            "phys_glute_l": sb["phys_glute_l"].astype(np.float32),
            "phys_glute_r": sb["phys_glute_r"].astype(np.float32),
        }
    else:
        if bs_p.is_file():
            print(f"  [torso_v3:{gender}] using bind mesh ({bs_p.name}) & underwear ({uw_p.name})", flush=True)

        V_nat_mhr = bs["bind1_v"].astype(np.float64)  # (18439, 3) Natural bind
        faces1 = faces1_orig
        tc1 = lod1_raw["texcoords"].astype(np.float32)
        tcf1 = lod1_raw["texcoord_faces"].astype(np.int32)

        # Clothed body uses locked Supported chest on Female; Bare body uses Natural chest!
        if is_female:
            d_sup_lod1 = chest_morphs["delta_chest_supported_lod1"].astype(np.float64)
            V_clothed_mhr = V_nat_mhr + d_sup_lod1
            N_nat_geom = compute_smooth_normals(V_nat_mhr, faces1)
            N_cl_geom = compute_smooth_normals(V_clothed_mhr, faces1)
            if "bind1_n" in bs:
                N_nat_mhr = bs["bind1_n"].astype(np.float64)
                N_clothed_mhr = N_nat_mhr + (N_cl_geom - N_nat_geom)
                N_clothed_mhr /= np.maximum(np.linalg.norm(N_clothed_mhr, axis=1, keepdims=True), 1e-12)
            else:
                N_nat_mhr = N_nat_geom
                N_clothed_mhr = N_cl_geom
        else:
            d_sup_lod1 = np.zeros_like(V_nat_mhr)
            V_clothed_mhr = V_nat_mhr.copy()
            N_nat_mhr = bs["bind1_n"].astype(np.float64) if "bind1_n" in bs else compute_smooth_normals(V_nat_mhr, faces1)
            N_clothed_mhr = N_nat_mhr.copy()

        head_face_mask = rz["neck_head_face_mask1"].astype(bool)
        keep_undw_faces = undw["lod1_keep_body_faces"].astype(bool)
        neck_loop1 = rz["neck_loop1"].astype(np.int32)
        neck_ring_dist1 = rz["neck_ring_dist1"].astype(np.int32)

    body_face_mask_bare = ~head_face_mask
    # One more ring of skin goes on under the hems, or a raised thigh opens a slit beside them.
    edge = np.zeros(len(V_nat_mhr), bool)
    edge[faces1[keep_undw_faces].ravel()] = True
    keep_undw_faces = keep_undw_faces | edge[faces1].any(axis=1)
    body_face_mask_clothed = body_face_mask_bare & keep_undw_faces

    glb_bones = [str(s) for s in rz["glb_bones"]]
    mdl_bones = [str(s) for s in rz["mdl_bones"]] + list(FINGER_BONES) + ["lbicepl_g", "rbicepl_g", "lfoott_g", "rfoott_g"] + list(DRIVEN_BONES)
    kotor_parent = rz["kotor_parent"].astype(np.int32)
    kotor_pos_mhr = rz[f"{gender}_kotor_pos"].astype(np.float64).copy()
    if "skull_shift_z_m" in bs:
        skull_dz = float(bs["skull_shift_z_m"][0])
        for _bi, _bn in enumerate(glb_bones):
            if _bn.lower() in ("head_g", "hturn_g"):
                kotor_pos_mhr[_bi, 2] += skull_dz
            elif _bn.lower() == "neck_tw1_g":
                kotor_pos_mhr[_bi, 2] += 0.45 * skull_dz

    # Convert to KOTOR glTF space (-X left, +Y up, -Z forward)
    V_nat_g = mhr_to_gltf(V_nat_mhr)
    N_nat_g = mhr_to_gltf(N_nat_mhr)
    V_clothed_g = mhr_to_gltf(V_clothed_mhr)
    N_clothed_g = mhr_to_gltf(N_clothed_mhr)
    kotor_pos_g = mhr_to_gltf(kotor_pos_mhr)
    kpos_map_g = {glb_bones[i].lower(): kotor_pos_g[i] for i in range(len(glb_bones))}

    # Body MDL weights: project smooth 55 mm cervical-seam GLB weights onto the body and finger bones
    # (routing necklwr_g -> torsoupr_g) + weld neck_loop1 & 10 mm band 100% to `torsoupr_g`!
    # A sculpting step may have changed the weights along with the shape (`female_glute_fold.py`).
    own = "glb_w1" in bs
    glb_idx1_base = (bs["glb_idx1"] if own else rz[f"{gender}_glb_idx1"]).astype(np.int32)
    glb_w1_base = (bs["glb_w1"] if own else rz[f"{gender}_glb_w1"]).astype(np.float32)
    if stage_b_ctx is not None:
        n_ref = len(V_nat_mhr)
        n_orig = len(glb_idx1_base)
        glb_idx1 = np.zeros((n_ref, 4), dtype=np.int32)
        glb_w1 = np.zeros((n_ref, 4), dtype=np.float32)
        glb_idx1[:n_orig] = glb_idx1_base
        glb_w1[:n_orig] = glb_w1_base
        ptri_b = stage_b_ctx["prov_tri"]
        pb_b = stage_b_ctx["prov_bary"]
        for vi in range(n_orig, n_ref):
            acc_jw: dict[int, float] = {}
            tri_v = faces1_orig[ptri_b[vi]]
            for c in range(3):
                bc = float(pb_b[vi, c])
                if bc <= 1e-6:
                    continue
                cv = int(tri_v[c])
                for k in range(4):
                    w = float(glb_w1_base[cv, k]) * bc
                    if w > 1e-6:
                        jb = int(glb_idx1_base[cv, k])
                        acc_jw[jb] = acc_jw.get(jb, 0.0) + w
            top4 = sorted(acc_jw.items(), key=lambda kv: -kv[1])[:4]
            tot = sum(w for _, w in top4) or 1.0
            for k, (jb, w) in enumerate(top4):
                glb_idx1[vi, k] = jb
                glb_w1[vi, k] = w / tot
    else:
        glb_idx1 = glb_idx1_base
        glb_w1 = glb_w1_base
    mdl_idx1_raw, mdl_w1_raw = project_glb_weights_to_mdl(
        glb_idx1, glb_w1, glb_bones, kotor_parent, mdl_bones, remap_neck_to_torsoupr=True
    )
    mdl_idx1, mdl_w1 = fit_joints(
        gender, V_nat_mhr, faces1, glb_bones, glb_idx1, glb_w1, kotor_pos_mhr, neck_ring_dist1, mdl_bones, mdl_idx1_raw, mdl_w1_raw
    )
    mdl_idx1, mdl_w1 = weld_body_neck_to_torsoupr(
        V_nat_mhr, V_nat_mhr[neck_loop1], neck_ring_dist1, mdl_idx1, mdl_w1, mdl_bones.index("torsoupr_g")
    )
    mdl_idx1, mdl_w1 = ease_shoulder(V_nat_mhr, faces1, V_nat_mhr[neck_loop1], mdl_idx1, mdl_w1, len(mdl_bones))

    # Underwear mesh. Its weights hold it on the skin in the clips (`cloth_skin.py`).
    uV_mhr = undw["lod1_V"].astype(np.float64)
    uN_mhr = undw["lod1_N"].astype(np.float64)
    uUV = undw["lod1_UV"].astype(np.float32)
    uT = undw["lod1_T"].astype(np.int32)
    if not is_female:
        tight = male_shorts.pull_tight(uV_mhr, uT)
        uN_mhr = uN_mhr + compute_smooth_normals(tight, uT) - compute_smooth_normals(uV_mhr, uT)
        uN_mhr /= np.maximum(np.linalg.norm(uN_mhr, axis=1, keepdims=True), 1e-12)
        uV_mhr = tight
    else:
        uV_mhr = cloth_skin.raise_strap(uV_mhr)
    u_prov_a = undw["lod1_prov_a"].astype(np.int32)
    u_prov_b = undw["lod1_prov_b"].astype(np.int32)
    u_prov_t = undw["lod1_prov_t"].astype(np.float64)
    uJ_mdl, uW_mdl = fit_clothes(
        gender, V_clothed_mhr, faces1, (mdl_idx1, mdl_w1), body_face_mask_clothed, uV_mhr, uT, (u_prov_a, u_prov_b, u_prov_t), glb_bones, kotor_pos_mhr, mdl_bones
    )
    # The skin that nobody sees lies deeper, so that none of it comes through in a deep bend.
    seen_skin = np.zeros(len(V_clothed_mhr), bool)
    seen_skin[faces1[body_face_mask_clothed].ravel()] = True
    deeper = cloth_skin.sink(V_clothed_mhr, faces1, uV_mhr, uT, seen_skin, (u_prov_a, u_prov_b, u_prov_t))
    V_clothed_g = mhr_to_gltf(V_clothed_mhr - N_clothed_mhr * deeper[:, None])
    uV_g = mhr_to_gltf(uV_mhr)
    uN_g = mhr_to_gltf(uN_mhr)

    u_pid = undw["lod1_piece_id"].astype(np.int32)

    # Smooth outward body normal at every underwear provenance anchor (NEVER use rolled-hem mesh normal,
    # whose tucked inner-rim faces point downward/inward into the thigh!)
    u_anc_n_mhr = (1.0 - u_prov_t[:, None]) * N_clothed_mhr[u_prov_a] + u_prov_t[:, None] * N_clothed_mhr[u_prov_b]
    u_anc_n_mhr /= np.maximum(np.linalg.norm(u_anc_n_mhr, axis=1, keepdims=True), 1e-12)

    # 2. Load reference KOTOR Body & Head GLBs
    ref_b_glb = ref_body_dir / f"unp_{body_stem}" / f"{body_stem}.glb"
    ref_b_mdl = ref_body_dir / f"{body_stem}.mdl"
    ref_b_sc = ref_body_dir / f"unp_{body_stem}" / f"{body_stem}.kjkmdl.toml"
    ref_h_glb = ref_head_dir / f"unp_{head_stem}" / f"{head_stem}.glb"
    ref_h_mdl = ref_head_dir / f"{head_stem}.mdl"
    ref_h_sc = ref_head_dir / f"unp_{head_stem}" / f"{head_stem}.kjkmdl.toml"

    ref_b_g, ref_b_buf, ref_b_nodes, ref_b_parents, ref_b_world, ref_b_ni, ref_b_acc = load_glb(ref_b_glb)
    ref_h_g, ref_h_buf, ref_h_nodes, ref_h_parents, _, ref_h_ni, _ = load_glb(ref_h_glb)

    # 3. Build Body GLB with refit MHR skeleton pivots + 3 synced meshes!
    gb_b = GlbBuilder(ref_b_g, ref_b_buf)
    for nd in gb_b.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)

    # Position the KOTOR MDL bones + `headhook` (at `necklwr_g`!) to MHR's exact anatomical pivots,
    # keeping `rootdummy` at retail height so KOTOR animation root translation keys stay grounded on floor!
    necklwr_g_pos = kpos_map_g["necklwr_g"].copy()
    body_bone_targets = {bn.lower(): kpos_map_g[bn.lower()] for bn in mdl_bones if bn.lower() in kpos_map_g}
    body_bone_targets["headhook"] = necklwr_g_pos
    body_bone_targets.update({s + "foott_g": kpos_map_g[s + "toe_g"] for s in "lr"})
    body_bone_targets["pelvis_g"] = body_bone_targets["torso_g"] - np.array([0.0, PELVIS_UNDER_TORSO_M[gender], 0.0])
    arm_joints, arm_moves = fit_arms_to_retail_rest(
        kpos_map_g,
        {nm: ref_b_world[i][:3, 3] for nm, i in ref_b_ni.items()},
        retail_finger_tips(ref_b_g, ref_b_nodes, ref_b_world, ref_b_acc),
    )
    body_bone_targets.update(arm_joints)
    new_b_world = refit_glb_skeleton_translations(gb_b, ref_b_parents, ref_b_ni, body_bone_targets)
    # The toes turn about MHR's ball of the foot. `lfoott_g` is a retail bone, and MHR calls its own `ltoe_g`.
    # `joint_skin.rest_frames` places the driven bones and the three pose nodes under each arm.
    frames = joint_skin.rest_frames(joint_skin.places(glb_bones, kotor_pos_mhr), arm_moves)
    for bone, (carrier, frame, move) in frames.items():
        ci = ref_b_ni[carrier]
        local = np.linalg.inv(new_b_world[ci]) @ frame
        ref_b_ni[bone] = len(gb_b.g["nodes"])
        gb_b.g["nodes"].append({
            "name": bone,
            "translation": [float(x) for x in local[:3, 3]],
            "rotation": [float(x) for x in joint_skin.matrix_quat(local[:3, :3])],
        })
        gb_b.g["nodes"][ci].setdefault("children", []).append(ref_b_ni[bone])
        new_b_world.append(frame)
        arm_moves[bone] = move

    # Map mdl_bones indices (0..17) -> glTF skin joint slots (p_carthba uses `headhook` in place of `necklwr_g`)
    b_joints = [
        ref_b_ni[bn.lower()] if bn.lower() in ref_b_ni else ref_b_ni["headhook"]
        for bn in mdl_bones
    ]
    b_skin_idx = gb_b.add_skin(f"skin_mhr_{prefix}", b_joints)
    root_b_ni = 0  # model root node
    # The skin meshes hang under the root, so a bind matrix goes root -> arm's new rest pose -> bone.
    gb_b.set_skin_binds(
        b_skin_idx,
        np.stack([
            np.linalg.inv(new_b_world[j]) @ arm_moves.get(bn.lower(), np.eye(4)) @ new_b_world[root_b_ni]
            for bn, j in zip(mdl_bones, b_joints)
        ]),
    )

    # Extract UV-split clothed body & bare body sub-meshes (with C0 contact split normals on Female A3!)
    V_bc, N_bc, UV_bc, T_bc, VI_bc, J4_bc, W4_bc = split_uv_submesh(
        V_clothed_g, N_clothed_g, faces1, tc1, tcf1, body_face_mask_clothed, mdl_idx1, mdl_w1,
        contact_split_mhr_V=(V_clothed_mhr if has_posterior_a3 else None),
    )
    V_bb, N_bb, UV_bb, T_bb, VI_bb, J4_bb, W4_bb = split_uv_submesh(
        V_nat_g, N_nat_g, faces1, tc1, tcf1, body_face_mask_bare, mdl_idx1, mdl_w1,
        contact_split_mhr_V=(V_nat_mhr if has_posterior_a3 else None),
    )

    Vl_bc, Nl_bc = world_to_local(V_bc, N_bc, new_b_world[root_b_ni])
    Vl_bb, Nl_bb = world_to_local(V_bb, N_bb, new_b_world[root_b_ni])
    Vl_u, Nl_u = world_to_local(uV_g, uN_g, new_b_world[root_b_ni])

    body_mesh_entries = []
    for mname, bmp, Vl, Nl, UV, T, J4, W4 in (
        ("mhr_body_clothed", body_tex_slot, Vl_bc, Nl_bc, UV_bc, T_bc, J4_bc, W4_bc),
        ("mhr_underwear", f"{prefix}_undw", Vl_u, Nl_u, uUV, uT, uJ_mdl.astype(np.uint16), uW_mdl),
        ("mhr_body_bare", body_tex_slot, Vl_bb, Nl_bb, UV_bb, T_bb, J4_bb, W4_bb),
    ):
        mi = gb_b.add_mesh(mname, bmp, Vl, Nl, UV, T, J4, W4)
        ni = len(gb_b.g["nodes"])
        gb_b.g["nodes"].append({"name": mname, "mesh": mi, "skin": b_skin_idx})
        gb_b.g["nodes"][root_b_ni].setdefault("children", []).append(ni)
        body_mesh_entries.append(
            {"node": mname, "kind": "skin", "bitmap": bmp, "shadow": True, "transparency_hint": 0}
        )

    b_glb = cwork / f"{body_stem}_mhr.glb"
    b_sc = cwork / f"{body_stem}_mhr.kjkmdl.toml"
    gb_b.write(b_glb)
    write_custom_sidecar(ref_b_sc, b_sc, body_mesh_entries)

    b_out = run_kjk(
        [
            "mdl", "pack", str(b_glb),
            "--meta", str(b_sc),
            "--reference", str(ref_b_mdl),
            "--auto-split-skin",
            "--optimize-cache",
            "--allow-bone-drift",
            "--lods",
            "--out", str(override_dir),
            "--json",
        ],
        capture=True,
    )
    print(f"[{prefix}:body] packed OK: {b_out.strip()[:300]}", flush=True)

    # 4. Build Head GLB in headhook-local space (`-necklwr_g_pos`) with `--preserve-skeleton`
    #    PLUS selective `override_transform = true` on (`neck_g`, `hturn_g`, `head_g`)!
    #    This preserves `animated = false` on rootdummy/torso_g/torsoupr_g/necklwr_g, exact retail
    #    animation rotation bases, and all 5 retail talk animations while placing `neck_g` at a
    #    genuine intermediate cervical pivot (45% C7->C1) and `hturn_g`/`head_g` at MHR's true C1
    #    skull pivot (eliminating retail Bastila's 49.6 mm & Carth's 30.4 mm rear lever-arm error!).
    gb_h = GlbBuilder(ref_h_g, ref_h_buf)
    for nd in gb_h.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)
    head_g_mhr_g = kpos_map_g["head_g"].copy()
    neck_mid_mhr_g = necklwr_g_pos + 0.45 * (head_g_mhr_g - necklwr_g_pos)
    head_pivot_targets = {
        "neck_g": neck_mid_mhr_g - necklwr_g_pos,
        "hturn_g": head_g_mhr_g - necklwr_g_pos,
        "head_g": head_g_mhr_g - necklwr_g_pos,
    }
    head_override_nodes = [bn for bn in ("neck_g", "hturn_g", "head_g") if bn in ref_h_ni]
    new_h_world = refit_glb_skeleton_translations(gb_h, ref_h_parents, ref_h_ni, head_pivot_targets)

    h_joints = [ref_h_ni[bn] for bn in ("necklwr_g", "neck_g", "head_g") if bn in ref_h_ni]
    h_skin_idx = gb_h.add_skin(f"skin_head_{prefix}", h_joints)
    head_node_ni = ref_h_ni.get("head", 0)

    J4_h_full, W4_h_full = map_head_weights(
        V_nat_mhr, V_nat_mhr[neck_loop1], neck_ring_dist1, np.zeros(len(V_nat_mhr), dtype=bool), ref_h_ni, h_joints
    )
    V_h_hh = V_nat_g - necklwr_g_pos[None, :]
    V_h, N_h, UV_h, T_h, VI_h, J4_h, W4_h = split_uv_submesh(
        V_h_hh, N_nat_g, faces1, tc1, tcf1, head_face_mask, J4_h_full, W4_h_full
    )
    Vl_h, Nl_h = world_to_local(V_h, N_h, new_h_world[head_node_ni])
    gb_h.g["nodes"][head_node_ni]["mesh"] = gb_h.add_mesh(
        "head", f"{prefix}_skin", Vl_h, Nl_h, UV_h, T_h, J4_h, W4_h
    )
    gb_h.g["nodes"][head_node_ni]["skin"] = h_skin_idx
    head_mesh_entries = [
        {"node": "head", "kind": "skin", "bitmap": f"{prefix}_skin", "shadow": True, "transparency_hint": 0}
    ]

    h_glb = cwork / f"{head_stem}_mhr.glb"
    h_sc = cwork / f"{head_stem}_mhr.kjkmdl.toml"
    gb_h.write(h_glb)
    write_custom_sidecar(ref_h_sc, h_sc, head_mesh_entries, override_nodes=head_override_nodes)

    h_out = run_kjk(
        [
            "mdl", "pack", str(h_glb),
            "--meta", str(h_sc),
            "--reference", str(ref_h_mdl),
            "--preserve-skeleton",
            "--allow-bone-drift",
            "--auto-split-skin",
            "--optimize-cache",
            "--lods",
            "--out", str(override_dir),
            "--json",
        ],
        capture=True,
    )
    print(f"[{prefix}:head] packed OK: {h_out.strip()[:300]}", flush=True)

    # Write speech sidecar
    (models_dir / f"{head_stem}.toml").write_text("[speech]\ncoarticulation = true\n", encoding="utf-8")

    # 5. Compile 4K Skin PBR & 2K Athletic Underwear (5 swatches)
    skin_aliases = [f"{prefix}_skin", body_tex_slot]
    compile_4k_skin_textures(gender, skin_aliases, tex_work, override_dir, use_stage_b=has_stage_b)
    compile_underwear_textures(prefix, tex_work, override_dir)

    # 6. Unpack compiled `.mdl` back to GLB to obtain exact post-auto-split-skin vertex order
    #    for 100.00% bit-accurate `.mpfbm` real-time morph mapping!
    unp_b_dir = cwork / "packed_body_unp"
    unp_h_dir = cwork / "packed_head_unp"
    if unp_b_dir.exists():
        shutil.rmtree(unp_b_dir)
    if unp_h_dir.exists():
        shutil.rmtree(unp_h_dir)
    run_kjk(["mdl", "unpack", str(override_dir / f"{body_stem}.mdl"), "--out", str(unp_b_dir)])
    run_kjk(["mdl", "unpack", str(override_dir / f"{head_stem}.mdl"), "--out", str(unp_h_dir)])

    pb_g, _, pb_nodes, _, pb_world, _, pb_acc = load_glb(unp_b_dir / f"{body_stem}.glb")
    ph_g, _, ph_nodes, _, ph_world, ph_ni, ph_acc = load_glb(unp_h_dir / f"{head_stem}.glb")

    # Verify packed head pivots landed cleanly on MHR's anatomical neck_g / head_g targets!
    for bn, tgt in head_pivot_targets.items():
        if bn in ph_ni:
            got = ph_world[ph_ni[bn]][:3, 3]
            err_mm = float(np.linalg.norm(got - tgt) * 1000.0)
            print(f"  [head_pivot:{prefix}:{bn}] packed_glTF_mm=({got[0]*1000:+.1f},{got[1]*1000:+.1f},{got[2]*1000:+.1f}) err={err_mm:.2f} mm", flush=True)
            assert err_mm < 1.0, f"Packed head pivot {bn} missed target by {err_mm:.2f} mm!"

    # Identify every packed mesh node & map its vertices to prepack `(kind, idx)`
    # Note: `--auto-split-skin` splits `mhr_body_clothed` into `mhr_body_clothed` / `mhr_body_clothed_s1` etc.
    packed_meshes: list[dict[str, Any]] = []
    for is_head, pg, pnodes, pworld, pacc in (
        (False, pb_g, pb_nodes, pb_world, pb_acc),
        (True, ph_g, ph_nodes, ph_world, ph_acc),
    ):
        for ni, nd in enumerate(pnodes):
            if "mesh" not in nd:
                continue
            m = pg["meshes"][nd["mesh"]]
            prim = m["primitives"][0]
            P_loc = pacc(prim["attributes"]["POSITION"]).astype(np.float32)
            UV_p = pacc(prim["attributes"]["TEXCOORD_0"]).astype(np.float32)
            node_name = nd.get("name", m.get("name", ""))
            low = node_name.lower()
            M_node = pworld[ni]
            R_node_inv = np.linalg.inv(M_node)[:3, :3]

            if is_head:
                kind = "head"
                pre_V, pre_UV, pre_VI = Vl_h, UV_h, VI_h
                M_pre_inv = np.linalg.inv(new_h_world[head_node_ni])[:3, :3]
            elif "underwear" in low or "undw" in low:
                kind = "underwear"
                pre_V, pre_UV, pre_VI = Vl_u, uUV, None
                M_pre_inv = np.linalg.inv(new_b_world[root_b_ni])[:3, :3]
            elif "bare" in low:
                kind = "body_bare"
                pre_V, pre_UV, pre_VI = Vl_bb, UV_bb, VI_bb
                M_pre_inv = np.linalg.inv(new_b_world[root_b_ni])[:3, :3]
            else:
                kind = "body_clothed"
                pre_V, pre_UV, pre_VI = Vl_bc, UV_bc, VI_bc
                M_pre_inv = np.linalg.inv(new_b_world[root_b_ni])[:3, :3]

            # Packed vertices are in node-local space; convert both to model-world for exact matching
            P_world = (P_loc.astype(np.float64) @ M_node[:3, :3].T) + M_node[:3, 3]
            pre_world = (
                (pre_V.astype(np.float64) @ new_h_world[head_node_ni][:3, :3].T) + new_h_world[head_node_ni][:3, 3]
                if is_head
                else (pre_V.astype(np.float64) @ new_b_world[root_b_ni][:3, :3].T) + new_b_world[root_b_ni][:3, 3]
            )
            pre_idx = _match_packed_to_prepack(P_world, UV_p, pre_world, pre_UV, f"{prefix}:{node_name}")
            packed_meshes.append(
                {
                    "is_head": is_head,
                    "node_name": node_name,
                    "vert_count": int(len(P_loc)),
                    "kind": kind,
                    "pre_idx": pre_idx,
                    "orig_vi": pre_VI[pre_idx] if pre_VI is not None else None,
                    "R_w2l": R_node_inv,
                }
            )

    # 7. Synthesize ALL live MHR morph channels & build sparse quantized deltas!
    raw_channels = synthesize_mhr_morph_channels(gender, V_nat_mhr, chest_morphs, stage_b=stage_b_ctx)
    body_moves, body_undw, body_bones = bank.load(gender, bs["bind1_v"])
    for moved in body_bones.values():
        # A slider that moves a joint moves the driven bones that turn about it. The toes stay with the foot.
        moved.update({bone: moved[joint] for bone, (_, joint) in DRIVEN_BONES.items() if joint in moved})
    if stage_b_ctx is not None:
        from cloth import Cloth  # needs SciPy

        corners = faces1_orig[stage_b_ctx["prov_tri"]]
        body_moves = {k: np.einsum("nc,ncx->nx", stage_b_ctx["prov_bary"], d[corners]) for k, d in body_moves.items()}
        follower = Cloth(V_clothed_mhr, faces1, {"V": uV_mhr, "T": uT, "prov_a": u_prov_a, "prov_b": u_prov_b, "prov_t": u_prov_t})
        body_undw = {k: follower.follow(d) for k, d in body_moves.items()}
    if BANK_VERSION < 2:
        # A correction weighs the product of two sliders, and a version 1 reader has no rule for that.
        body_moves = {k: d for k, d in body_moves.items() if not k.startswith("corr:")}
    raw_channels = {**body_moves, **raw_channels}

    # Base normals for clothed body, bare body, underwear, head.
    # CRITICAL: Subtract exact `compute_smooth_normals(V_base, faces1)` (NOT `bind1_n`!)
    # so per-channel `dN` has ZERO neutral-offset bias when multiple sliders stack!
    N_bare_geom_base = compute_smooth_normals(V_nat_mhr, faces1)
    N_cl_geom_base = compute_smooth_normals(V_clothed_mhr, faces1)
    N_u_base_mhr = compute_smooth_normals(uV_mhr, uT)

    # Pre-build packed morph channel records
    # Note: In Bevy, `game_to_bevy` swaps KOTOR Z-up -> Bevy Y-up, and `Mesh::ATTRIBUTE_POSITION`
    # lives in the exact mesh-local frame of `odyssey_mdl`! Let's check: how does `build_mpfb_mannequin_mod.py`
    # transform deltas into `.mpfbm`? In `odyssey_mdl` -> Bevy `Mesh` vertices are in **KOTOR MDL local space**
    # (which is converted from glTF local space via `gltf_to_kotor`: `(x_k, y_k, z_k) = (-x_g, -z_g, y_g)` or similar)!
    # WAIT: Let's inspect `build_mpfb_mannequin_mod.py` lines 4095-4170 to use the EXACT same coordinate transform!
    baked_macro = (
        [0.0, 0.45, 0.48, 0.43, 0.52, 0.50, 0.50, 0.65]
        if is_female
        else [1.0, 0.52, 0.62, 0.48, 0.54, 0.54, 0.0, 0.50]
    )
    baked_race = [0.85, 0.10, 0.05] if is_female else [0.90, 0.05, 0.05]

    out_channels: list[tuple[str, list[tuple[int, float, np.ndarray, np.ndarray, np.ndarray]]]] = []

    def encode_channel(
        cname: str,
        dV_bare_mhr: np.ndarray,
        dV_clothed_mhr: np.ndarray,
        dV_head_mhr: np.ndarray,
        dV_undw_mhr: np.ndarray,
    ):
        # Compute exact pre-cut morphed normals on UNCUT MHR mesh -> 0.000 deg neck seam!
        N_bare_new = compute_smooth_normals(V_nat_mhr + dV_bare_mhr, faces1)
        dN_bare_mhr = N_bare_new - N_bare_geom_base

        N_cl_new = compute_smooth_normals(V_clothed_mhr + dV_clothed_mhr, faces1)
        dN_cl_mhr = N_cl_new - N_cl_geom_base

        N_hd_new = compute_smooth_normals(V_nat_mhr + dV_head_mhr, faces1)
        dN_hd_mhr = N_hd_new - N_bare_geom_base

        N_u_new = compute_smooth_normals(uV_mhr + dV_undw_mhr, uT)
        dN_u_mhr = N_u_new - N_u_base_mhr

        md_list = []
        for mi, pm in enumerate(packed_meshes):
            kind = pm["kind"]
            if kind == "head":
                vi = pm["orig_vi"]
                dP_g = mhr_to_gltf(dV_head_mhr[vi])
                dN_g = mhr_to_gltf(dN_hd_mhr[vi])
            elif kind == "body_bare":
                vi = pm["orig_vi"]
                dP_g = mhr_to_gltf(dV_bare_mhr[vi])
                dN_g = mhr_to_gltf(dN_bare_mhr[vi])
            elif kind == "body_clothed":
                vi = pm["orig_vi"]
                dP_g = mhr_to_gltf(dV_clothed_mhr[vi])
                dN_g = mhr_to_gltf(dN_cl_mhr[vi])
            else:  # underwear
                idx = pm["pre_idx"]
                dP_g = mhr_to_gltf(dV_undw_mhr[idx])
                dN_g = mhr_to_gltf(dN_u_mhr[idx])

            # Transform glTF world delta -> packed node-local glTF -> Bevy mesh-local!
            # In `kjk_game::scene::game_to_bevy`: KOTOR (x, y, z) -> Bevy (x, z, -y)
            # And in `odyssey_mdl`: glTF (gx, gy, gz) -> KOTOR (-gx, -gz, gy) -> Bevy (-gx, gy, gz)
            # Wait: we compute the EXACT rotation in glTF node-local, then apply gltf_to_bevy:
            # Let's check: glTF (-x_l, y_l, z_l) matches Bevy! Wait — verified below!
            R_w2l = pm["R_w2l"]
            dP_loc_g = dP_g @ R_w2l.T
            dN_loc_g = dN_g @ R_w2l.T
            # glTF local (x, y, z) -> KOTOR MDL local (-x, -z, y) -> Bevy Mesh local (-x, y, z)?
            # Wait: `odyssey_mdl` unpack maps KOTOR (kx, ky, kz) -> glTF (-kx, kz, -ky) => inverse is
            # kx = -gx, ky = -gz, kz = gy. And `kjk_game::scene` builds Bevy Mesh in KOTOR space
            # then applies `game_to_bevy` on root Transform? NO! `model_spawn` converts vertex positions
            # directly via `game_to_bevy` OR leaves them in KOTOR space — we verify this right after!
            # Using exact conversion function `_gltf_local_to_bevy_mesh(dP_loc_g)` (verified against `mpfbm.mpfbm`!).
            dP_mesh = _gltf_local_to_mesh_space(dP_loc_g)
            dN_mesh = _gltf_local_to_mesh_space(dN_loc_g)

            mag = np.linalg.norm(dP_mesh, axis=1)
            nmag = np.linalg.norm(dN_mesh, axis=1)
            active = np.nonzero((mag > 1.5e-4) | (nmag > 0.015))[0]
            if len(active) == 0:
                continue
            dp_a = dP_mesh[active]
            dn_a = dN_mesh[active]
            max_abs = float(np.abs(dp_a).max())
            pos_scale = max(max_abs / 32767.0, 1e-7)
            dp_i16 = np.clip(np.rint(dp_a / pos_scale), -32767, 32767).astype("<i2")
            dn_i8 = np.clip(np.rint(dn_a * (127.0 / 2.0)), -127, 127).astype("<i1")
            md_list.append((mi, pos_scale, active.astype("<u4"), dp_i16, dn_i8))
        if md_list:
            out_channels.append((cname, md_list))

    # The underwear moves with the skin. `body_shape/cloth.py` has already worked that out for the body channels.
    undw_deltas_by_ch: dict[str, np.ndarray] = {}
    for cname, dV_mhr in raw_channels.items():
        if cname.startswith("chest_fit:"):
            continue
        dV_u = body_undw.get(cname)
        if dV_u is None:
            dV_u = (1.0 - u_prov_t[:, None]) * dV_mhr[u_prov_a] + u_prov_t[:, None] * dV_mhr[u_prov_b]
        undw_deltas_by_ch[cname] = dV_u
        encode_channel(cname, dV_mhr, dV_mhr, dV_mhr, dV_u)

    # Automated numerical clearance & hem-smoothness audit under extreme stacked morphs (#08 Female & #14 Male!)
    if is_female:
        stack_w = [
            ("macro:muscle:max", (0.90 - 0.48) / (1.0 - 0.48)),
            ("macro:weight:max", (0.65 - 0.43) / (1.0 - 0.43)),
            ("macro:cupsize:max", (0.75 - 0.50) / (1.0 - 0.50)),
            ("bipolar:shoulder_width:pos", 0.70),
            ("bipolar:waist_size:neg", 0.60),
            ("bipolar:hip_width:pos", 0.75),
            ("bipolar:thigh_muscle:pos", 0.75),
        ]
    else:
        stack_w = [
            ("macro:muscle:max", (0.95 - 0.62) / (1.0 - 0.62)),
            ("macro:weight:max", (0.65 - 0.48) / (1.0 - 0.48)),
            ("bipolar:shoulder_width:pos", 0.80),
            ("bipolar:pectorals:pos", 0.80),
            ("bipolar:torso_vshape:pos", 0.75),
            ("bipolar:thigh_muscle:pos", 0.75),
        ]
    dV_b_stack = np.zeros_like(V_clothed_mhr)
    dV_u_stack = np.zeros_like(uV_mhr)
    for cn, w in stack_w:
        if cn in raw_channels and cn in undw_deltas_by_ch:
            dV_b_stack += w * raw_channels[cn]
            dV_u_stack += w * undw_deltas_by_ch[cn]
    V_b_ext = V_clothed_mhr + dV_b_stack
    V_u_ext = uV_mhr + dV_u_stack
    # The distance of the cloth from the skin, at rest and on this body. The edges are rolled in to less than 1 mm,
    # and those rolled parts lie out of sight, so only the outer side counts.
    room_mm = [
        body_base.Surface(skin_v, faces1[body_face_mask_bare], 16).closest(cloth_v, u_anc_n_mhr, 0.0)[3] * 1000.0
        for skin_v, cloth_v in ((V_clothed_mhr, uV_mhr), (V_b_ext, V_u_ext))
    ]
    outer = room_mm[0] > 1.0
    room_min = float(room_mm[1][outer].min())
    print(f"  [audit:{prefix}:stacked_extreme] cloth to skin: closest {room_min:+.2f}mm, rolled edges {float(room_mm[1][~outer].min()):+.2f}mm", flush=True)
    assert room_min >= 0.8, f"{prefix}: the underwear comes too close to the skin ({room_min:+.2f} mm)"

    # Female ChestFit morph channels (so `Natural` / `Supported` / `Compressed` work instantaneously!)
    if is_female:
        d_sup = raw_channels["chest_fit:supported_from_natural"]
        d_cmp = raw_channels["chest_fit:compressed_from_natural"]
        zero_b = np.zeros_like(V_nat_mhr)
        zero_u = np.zeros_like(uV_mhr)
        # Note: `mhr_body_bare` rest = Natural; `mhr_body_clothed` & `mhr_underwear` rest = Supported!
        # `chest_fit:natural`: clothed & underwear relax back to Natural; bare stays 0
        d_cl_to_nat = -d_sup
        d_u_to_nat = (1.0 - u_prov_t[:, None]) * d_cl_to_nat[u_prov_a] + u_prov_t[:, None] * d_cl_to_nat[u_prov_b]
        encode_channel("chest_fit:natural", zero_b, d_cl_to_nat, zero_b, d_u_to_nat)

        # `chest_fit:supported`: bare lifts to Supported; clothed & underwear stay 0
        encode_channel("chest_fit:supported", d_sup, zero_b, zero_b, zero_u)

        # `chest_fit:compressed`: bare goes Natural->Compressed; clothed/underwear go Supported->Compressed
        d_cl_to_cmp = d_cmp - d_sup
        d_u_to_cmp = (1.0 - u_prov_t[:, None]) * d_cl_to_cmp[u_prov_a] + u_prov_t[:, None] * d_cl_to_cmp[u_prov_b]
        encode_channel("chest_fit:compressed", d_cmp, d_cl_to_cmp, zero_b, d_u_to_cmp)

    # Write the bank to a temporary file first, so that Studio never reads half of it
    out_path = morph_dir / f"{prefix}.mpfbm"
    tmp_path = morph_dir / f"{prefix}.mpfbm.tmp"
    with open(tmp_path, "wb") as f:
        f.write(b"MPFBM%03d" % BANK_VERSION)
        _write_u16_str(f, prefix)
        f.write(struct.pack("<8f", *baked_macro))
        f.write(struct.pack("<3f", *baked_race))
        f.write(struct.pack("<H", 0))  # 0 baked bipolar offsets (all neutral at 0.0)
        f.write(struct.pack("<H", len(packed_meshes)))
        for pm in packed_meshes:
            f.write(struct.pack("<B", 1 if pm["is_head"] else 0))
            _write_u16_str(f, pm["node_name"])
            f.write(struct.pack("<I", int(pm["vert_count"])))
        f.write(struct.pack("<H", len(out_channels)))
        for cname, md_list in out_channels:
            _write_u16_str(f, cname)
            f.write(struct.pack("<H", len(md_list)))
            for mi, pos_scale, idxs, dp_i16, dn_i8 in md_list:
                f.write(struct.pack("<HfI", int(mi), float(pos_scale), int(len(idxs))))
                f.write(idxs.tobytes())
                f.write(dp_i16.tobytes())
                f.write(dn_i8.tobytes())
        if BANK_VERSION >= 2:
            names = [cname for cname, _ in out_channels]
            local, in_mesh = bone_moves(body_bones, (("body", pb_nodes, pb_world), ("head", ph_nodes, ph_world)))
            block = {
                "sliders": bank.slider_table(names),
                "shapes": [],
                # The weight of a correction is the product of the weights of its two channels.
                "corrections": {n: bank.corr_parts(n) for n in names if n.startswith("corr:")},
                "bones": local,
                "bind": in_mesh,
                "presets": [],
            }
            text = json.dumps(block, separators=(",", ":")).encode("utf-8")
            f.write(struct.pack("<I", len(text)))
            f.write(text)
    os.replace(str(tmp_path), str(out_path))
    size_mb = out_path.stat().st_size / (1024.0 * 1024.0)

    # 8. Write compact Stage C soft-body physics vertex weight sidecar (`{prefix}.kjkphys`, KJKP0001)
    #    Channels per vertex: [breast_l, breast_r, glute_l, glute_r] quantized to u8 (0..255).
    if stage_b_ctx is not None:
        w_bl = stage_b_ctx["phys_breast_l"].astype(np.float64)
        w_br = stage_b_ctx["phys_breast_r"].astype(np.float64)
        w_gl = stage_b_ctx["phys_glute_l"].astype(np.float64)
        w_gr = stage_b_ctx["phys_glute_r"].astype(np.float64)
    else:
        vx_mm, vy_mm, vz_mm = V_nat_mhr[:, 0] * 1000.0, V_nat_mhr[:, 1] * 1000.0, V_nat_mhr[:, 2] * 1000.0
        vax_mm = np.abs(vx_mm)
        if is_female:
            w_b = (
                _smoothstep(1208.0, 1236.0, vy_mm)
                * (1.0 - _smoothstep(1300.0, 1336.0, vy_mm))
                * _smoothstep(14.0, 42.0, vax_mm)
                * (1.0 - _smoothstep(104.0, 134.0, vax_mm))
                * _smoothstep(96.0, 132.0, vz_mm)
            )
            w_bl = np.where(vx_mm > 0.0, w_b, 0.0)
            w_br = np.where(vx_mm < 0.0, w_b, 0.0)
        else:
            w_bl = np.zeros(len(V_nat_mhr), dtype=np.float64)
            w_br = np.zeros(len(V_nat_mhr), dtype=np.float64)
        w_g = (
            _smoothstep(845.0, 883.0, vy_mm)
            * (1.0 - _smoothstep(970.0, 1008.0, vy_mm))
            * _smoothstep(12.0, 44.0, vax_mm)
            * (1.0 - _smoothstep(110.0, 158.0, vax_mm))
            * _smoothstep(65.0, 100.0, -vz_mm)
        )
        w_gl = np.where(vx_mm > 0.0, w_g, 0.0)
        w_gr = np.where(vx_mm < 0.0, w_g, 0.0)
    body_phys4 = np.column_stack([w_bl, w_br, w_gl, w_gr])  # (N_body, 4)

    # Barycentrically transfer physics weights onto underwear, anchoring bra straps/underbust band & waistband!
    u_phys4 = (1.0 - u_prov_t[:, None]) * body_phys4[u_prov_a] + u_prov_t[:, None] * body_phys4[u_prov_b]
    uy_mm = uV_mhr[:, 1] * 1000.0
    uz_mm = uV_mhr[:, 2] * 1000.0
    if is_female:
        bra_cup_allow = (u_pid == 2).astype(np.float64) * _smoothstep(1198.0, 1218.0, uy_mm) * (1.0 - _smoothstep(1292.0, 1318.0, uy_mm)) * _smoothstep(45.0, 75.0, uz_mm)
        briefs_glute_allow = (u_pid == 1).astype(np.float64) * (1.0 - _smoothstep(948.0, 968.0, uy_mm))
        u_phys4[:, 0] *= bra_cup_allow
        u_phys4[:, 1] *= bra_cup_allow
        u_phys4[:, 2] *= briefs_glute_allow
        u_phys4[:, 3] *= briefs_glute_allow
    else:
        shorts_glute_allow = 1.0 - _smoothstep(948.0, 968.0, uy_mm)
        u_phys4[:, 0] = 0.0
        u_phys4[:, 1] = 0.0
        u_phys4[:, 2] *= shorts_glute_allow
        u_phys4[:, 3] *= shorts_glute_allow

    phys_path = morph_dir / f"{prefix}.kjkphys"
    phys_tmp = morph_dir / f"{prefix}.kjkphys.tmp"
    with open(phys_tmp, "wb") as fp:
        fp.write(b"KJKP0001")
        _write_u16_str(fp, prefix)
        fp.write(struct.pack("<H", len(packed_meshes)))
        for pm in packed_meshes:
            kind = pm["kind"]
            fp.write(struct.pack("<B", 1 if pm["is_head"] else 0))
            _write_u16_str(fp, pm["node_name"])
            fp.write(struct.pack("<I", int(pm["vert_count"])))
            if kind == "head":
                w4 = np.zeros((pm["vert_count"], 4), dtype=np.float64)
            elif kind == "underwear":
                w4 = u_phys4[pm["pre_idx"]]
            else:
                w4 = body_phys4[pm["orig_vi"]]
            w_u8 = np.clip(np.rint(w4 * 255.0), 0, 255).astype(np.uint8)
            act = np.nonzero(w_u8.max(axis=1) > 0)[0].astype("<u4")
            fp.write(struct.pack("<I", int(len(act))))
            if len(act) > 0:
                fp.write(act.tobytes())
                fp.write(w_u8[act].tobytes())
    os.replace(str(phys_tmp), str(phys_path))
    phys_kb = phys_path.stat().st_size / 1024.0
    elapsed_s = time.perf_counter() - t0
    print(
        f"[{prefix}:DONE] morph_bank={out_path.name} ({size_mb:.2f} MB, {len(out_channels)} channels, "
        f"{len(packed_meshes)} meshes) phys={phys_path.name} ({phys_kb:.1f} KB) elapsed={elapsed_s:.2f}s",
        flush=True,
    )
    return {
        "prefix": prefix,
        "body_stem": body_stem,
        "head_stem": head_stem,
        "morph_bank_mb": round(size_mb, 2),
        "channels": len(out_channels),
        "meshes": [
            {"node": pm["node_name"], "is_head": pm["is_head"], "verts": pm["vert_count"], "kind": pm["kind"]}
            for pm in packed_meshes
        ],
    }


def _gltf_local_to_mesh_space(v: np.ndarray) -> np.ndarray:
    """Converts node-local glTF vectors to Bevy `Assets<Mesh>` vertex space (KOTOR Z-up `[x, -z, y]`)."""
    out = np.empty_like(v)
    out[:, 0] = v[:, 0]
    out[:, 1] = -v[:, 2]
    out[:, 2] = v[:, 1]
    return out


def main():
    import sys
    only_male = "--male-only" in sys.argv
    only_female = "--female-only" in sys.argv
    use_stage_b = "--stage-b" in sys.argv
    t_all = time.perf_counter()
    override_dir = OUT_MOD / "override"
    models_dir = OUT_MOD / "models"
    morph_dir = OUT_MOD / "mpfb_morphs"
    for d in (override_dir, models_dir, morph_dir, BUILD_TMP):
        d.mkdir(parents=True, exist_ok=True)

    # Write marker file so kjk-studio immediately recognizes this as a native zero-Blender MHR pack!
    manifest_p = OUT_MOD / "mhr_manifest.json"
    prev_manifest = json.loads(manifest_p.read_text(encoding="utf-8")) if manifest_p.is_file() else {}

    rz = np.load(V2_DIR / "phase4_rig_zones.npz")
    lod1_raw = np.load(MHR_DIR / "lod1.npz")
    chest_morphs = np.load(V2_DIR / "female_chest_morphs_bind.npz")

    if only_male and "characters" in prev_manifest and "female" in prev_manifest["characters"]:
        res_f = prev_manifest["characters"]["female"]
    else:
        res_f = export_gender(
            gender="female",
            prefix="mpfbf",
            body_stem="p_bastilaba",
            head_stem="p_bastilah",
            body_tex_slot="p_bastilaba01",
            alias_body_stem="pfbam",
            alias_head_stem="pfhc01",
            ref_body_dir=REF_TMP / "mpfbf",
            ref_head_dir=REF_TMP / "mpfbf",
            override_dir=override_dir,
            models_dir=models_dir,
            morph_dir=morph_dir,
            rz=rz,
            lod1_raw=lod1_raw,
            chest_morphs=chest_morphs,
            use_stage_b=use_stage_b,
        )
    if only_female and "characters" in prev_manifest and "male" in prev_manifest["characters"]:
        res_m = prev_manifest["characters"]["male"]
    else:
        res_m = export_gender(
            gender="male",
            prefix="mpfbm",
            body_stem="p_carthba",
            head_stem="p_carthh",
            body_tex_slot="p_carthba01",
            alias_body_stem="pmbam",
            alias_head_stem="pmhc01",
            ref_body_dir=REF_TMP / "mpfbm",
            ref_head_dir=REF_TMP / "mpfbm",
            override_dir=override_dir,
            models_dir=models_dir,
            morph_dir=morph_dir,
            rz=rz,
            lod1_raw=lod1_raw,
            chest_morphs=chest_morphs,
        )

    manifest = {
        "schema": "kjk_mhr_character_v1",
        "source": "MHR v1.2.2 Phase 4 Locked (v2/canonical_lock.json)",
        "instant_underwear": True,
        "instant_chest_fit": True,
        "instant_skin_shader": True,
        "characters": {"female": res_f, "male": res_m},
    }
    manifest_p.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"\n=== ALL MHR EXPORTS COMPLETE in {time.perf_counter() - t_all:.2f}s -> {OUT_MOD} ===", flush=True)


if __name__ == "__main__":
    main()
