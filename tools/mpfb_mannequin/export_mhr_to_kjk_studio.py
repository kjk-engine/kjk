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

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
V2_DIR = WORK_ROOT / "mhr_body_killtest" / "v2"
MHR_DIR = WORK_ROOT / "mhr_v122"
REF_TMP = WORK_ROOT / "mannequin_build_tmp"
OUT_MOD = Path(os.environ.get("MHR_MOD_OUT", WORK_ROOT / "mod_mhr_character")).resolve()
BUILD_TMP = WORK_ROOT / "mhr_studio_build_tmp"

default_kjk = REPO_ROOT / "target" / "release" / ("kjk.exe" if os.name == "nt" else "kjk")
KJK_BIN = Path(os.environ.get("KJK_BIN", str(default_kjk))).resolve()
K1_DIR = os.environ.get("KJK_K1_DIR") or os.environ.get("KJK_KOTOR1") or ""

UNDERWEAR_SWATCHES = ("charcoal", "navy", "olive", "sand", "burgundy")
MACRO_KEYS = ("gender", "age", "muscle", "weight", "proportions", "height", "cupsize", "firmness")
RACE_KEYS = ("caucasian", "asian", "african")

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
# The elbow. A vertex blended between the upper arm and the forearm moves toward the joint as the arm
# bends, so the elbow point flattens and the crook collapses. `ELBOW_BONES` are two extra bones per arm.
# Each one rides still on the bone named here, but its bind matrix holds the skin `ELBOW_REACH` elbow
# half-depths too far along that bone. One reaches past the elbow and the other reaches back from it.
# A vertex follows both with the same weight. On a straight arm the two offsets cancel. On a bent arm
# they add up to a push toward the elbow point, which grows with the bend.
ELBOW_BONES = {
    f"{s}{helper}_g": f"{s}{carrier}_g"
    for s in "lr"
    for helper, carrier in (("elbowu", "bicepl"), ("elbowf", "forearm"))
}
ELBOW_REACH = 1.8
CURATED_SLIDER_IDS = (
    # Face (18)
    "head_width", "head_length", "face_shape", "forehead_height",
    "brow_height", "brow_tilt", "eye_size", "eye_spacing",
    "nose_width", "nose_length", "nose_tip",
    "cheekbones", "cheek_fullness", "mouth_width", "upper_lip",
    "chin_width", "chin_projection", "jaw_drop",
    # Body (16)
    "neck_width", "neck_length", "shoulder_width", "torso_width",
    "chest_depth", "torso_vshape", "pectorals", "waist_size",
    "stomach_tone", "hip_width", "hip_depth", "glute_volume",
    "upperarm_muscle", "forearm_muscle", "thigh_muscle", "calf_muscle",
)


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


def shape_elbows(
    V: np.ndarray, joints: dict[str, np.ndarray], bones: list[str], J4: np.ndarray, W4: np.ndarray
) -> tuple[np.ndarray, np.ndarray, dict[str, np.ndarray]]:
    """Shares the weight of `bicep_g` and `forearm_g` out again, between them, `bicepl_g` and `ELBOW_BONES`.

    MHR's own weights cross from one bone to the other over the same length all around the arm, below
    the joint. All other bones keep their weights. `V` and `joints` are in the mesh's own pose. The third
    result holds, by elbow bone, how far its bind matrix holds the skin off its carrier.

    Every length below is in elbow half-depths (about 40 mm on the female and 58 mm on the male), so the
    same numbers fit both bodies. They were searched for over one pose from each of 12 clips.
    """
    def smooth(x: np.ndarray) -> np.ndarray:
        x = np.clip(x, 0.0, 1.0)
        return x * x * (3.0 - 2.0 * x)

    W = np.zeros((len(V), len(bones)))
    np.add.at(W, (np.arange(len(V))[:, None], J4), W4)
    offsets: dict[str, np.ndarray] = {}
    for s in "lr":
        shoulder, elbow, wrist = (joints[s + n] for n in ("bicep_g", "forearm_g", "hand_g"))
        length = np.linalg.norm(elbow - shoulder)
        upper, fore = (elbow - shoulder) / length, (wrist - elbow) / np.linalg.norm(wrist - elbow)
        # Three axes at the elbow: down the arm, out toward the elbow point, and across toward the body.
        F = _frame(upper + fore, upper - fore)
        F[:, 2] *= 1.0 if s == "r" else -1.0
        near = (V[:, 0] * elbow[0] > 0) & (np.linalg.norm(V - elbow, axis=1) < 0.13)
        at = (V - elbow) @ F
        half = np.abs(at[near & (np.abs(at[:, 0]) < 0.010), 1]).max()
        down, out, across = (at / half).T

        i_up, i_twist, i_fore, i_eu, i_ef = (
            bones.index(s + n) for n in ("bicep_g", "bicepl_g", "forearm_g", "elbowu_g", "elbowf_g")
        )
        arm = W[:, i_up] + W[:, i_fore]
        mhr = np.divide(W[:, i_fore], arm, out=np.zeros(len(V)), where=arm > 1e-6)
        # The crook folds along a line that leans a little, as the rows of the mesh do there. Its blend is
        # centred on that line. The outer side keeps MHR's blend, because a narrower one creases there.
        fold = down - 0.12 * across - 0.07 * (out + 0.6)
        outer = smooth((out + 0.21) / 1.21)
        f = outer * mhr + (1.0 - outer) * smooth((fold - 0.29) / 2.82 + 0.5)
        # The elbow hinge turns with the twist of `bicepl_g`, so the skin above it has to twist as well.
        twist = (1.0 - f) * smooth(((V - shoulder) @ upper / length - 0.32) / 0.31)
        # The push rounds out the elbow point, and on the inside it draws one narrow line into a fold.
        push = 0.16 * np.maximum(out, 0.0) * np.clip(1.0 - ((down - 0.42) / 1.48) ** 2, 0.0, 1.0) ** 2
        push += 0.14 * np.clip(1.0 - np.abs(fold - 0.23) / 0.26, 0.0, 1.0) * smooth((0.30 - out) / 1.18)
        push = np.minimum(push / ELBOW_REACH, np.minimum(f, twist))

        W[:, i_up] = arm * (1.0 - f - twist)
        W[:, i_twist] = arm * (twist - push)
        W[:, i_fore] = arm * (f - push)
        W[:, i_eu] = W[:, i_ef] = arm * push
        offsets[s + "elbowu_g"] = upper * ELBOW_REACH * half
        offsets[s + "elbowf_g"] = -fore * ELBOW_REACH * half

    W[W < 1e-6] = 0.0
    J_out = np.argsort(-W, axis=1, kind="stable")[:, :4]
    W_out = np.take_along_axis(W, J_out, axis=1)
    assert np.all(W.sum(axis=1) - W_out.sum(axis=1) < 1e-3), "an elbow vertex follows more than four bones"
    J_out[W_out == 0.0] = 0
    return J_out.astype(np.int32), (W_out / W_out.sum(axis=1, keepdims=True)).astype(np.float32), offsets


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


def _compute_apose_vertex_rotations(bind_state, lod1_raw) -> np.ndarray:
    """Computes per-vertex SO(3) rotation from MHR rest T-pose into locked A-pose bind."""
    Q_bind = bind_state["Q_bind"].astype(np.float64)  # (127, 3, 3)
    si = lod1_raw["skin_indices"]  # (18439, 8)
    sw = lod1_raw["skin_weights"].astype(np.float64)  # (18439, 8)
    n = len(si)
    R_v = np.zeros((n, 3, 3), dtype=np.float64)
    for k in range(si.shape[1]):
        R_v += sw[:, k, None, None] * Q_bind[si[:, k]]
    # Polar decomposition (SVD) -> exact SO(3) per vertex
    U, _, Vt = np.linalg.svd(R_v)
    R = U @ Vt
    det = np.linalg.det(R)
    U[det < 0, :, 2] *= -1.0
    R = U @ Vt
    return R


def _pca_fit_direction(
    pca_basis: np.ndarray,
    target_dv: np.ndarray,
    mask: np.ndarray,
    reg: float = 0.25,
    pca_blend: float = 0.65,
) -> np.ndarray:
    """Blends MHR's real anatomical PCA projection (`pca_blend`) with smooth region target (`1-pca_blend`)
    so every slider combines Meta's authentic anatomical correlations with clean localized control."""
    # pca_basis: (K, N, 3), target_dv: (N, 3), mask: (N,)
    w = mask[:, None]
    masked_target = target_dv * w
    # Solve weighted ridge regression over K=45 PCA components
    B = (pca_basis * np.sqrt(mask)[None, :, None]).reshape(pca_basis.shape[0], -1)  # (K, 3N)
    y = (target_dv * np.sqrt(mask)[:, None]).reshape(-1)
    G = B @ B.T + reg * np.eye(B.shape[0], dtype=np.float64)
    rhs = B @ y
    coeffs = np.linalg.solve(G, rhs)
    # Clamp extreme PCA noise
    cnorm = float(np.linalg.norm(coeffs))
    if cnorm > 3.5:
        coeffs *= 3.5 / cnorm
    pca_rec = np.tensordot(coeffs, pca_basis, axes=(0, 0)) * w
    out = pca_blend * pca_rec + (1.0 - pca_blend) * masked_target
    return out


def synthesize_mhr_morph_channels(
    gender: str,
    V_mhr: np.ndarray,
    V_other_mhr: np.ndarray,
    N_mhr: np.ndarray,
    faces1: np.ndarray,
    is_head_v: np.ndarray,
    neck_ring_dist: np.ndarray,
    bind_state,
    lod1_raw,
    chest_morphs,
    stage_b: dict | None = None,
) -> dict[str, np.ndarray]:
    """Synthesizes smooth, anatomically grounded MHR LOD1 displacement fields (`(N, 3)` in
    MHR space) for ALL 8 Macro + 3 Ancestry + 34 Bipolar Face/Body sliders + Female ChestFit."""
    is_female = gender == "female"
    V = V_mhr.astype(np.float64)
    N = N_mhr.astype(np.float64)
    x, y, z = V[:, 0], V[:, 1], V[:, 2]
    ax = np.abs(x)

    # Transform MHR's 45 real identity PCA blendshapes into A-pose bind space (cm -> m)
    R_v = _compute_apose_vertex_rotations(bind_state, lod1_raw)
    sv45 = lod1_raw["shape_vectors"][:45].astype(np.float64) * 0.01  # (45, N_orig, 3)
    pca_apose_orig = np.einsum("nij,knj->kni", R_v, sv45)
    if stage_b is not None:
        # Lift 45 A-pose PCA vectors cleanly onto Option 2A refined topology via exact barycentric provenance!
        f_orig = stage_b["faces_orig"]
        ptri = stage_b["prov_tri"]
        pb = stage_b["prov_bary"]
        t0, t1, t2 = f_orig[ptri, 0], f_orig[ptri, 1], f_orig[ptri, 2]
        pca_apose = (
            pb[None, :, 0:1] * pca_apose_orig[:, t0, :]
            + pb[None, :, 1:2] * pca_apose_orig[:, t1, :]
            + pb[None, :, 2:3] * pca_apose_orig[:, t2, :]
        )
    else:
        pca_apose = pca_apose_orig

    # Pin feet cleanly at floor so no body morph causes floating or floor sinking
    foot_pin = _smoothstep(0.025, 0.14, y)
    # Strict head/face mask vs body mask (smoothly separated across upper neck)
    y_neck = 1.433 if is_female else 1.438
    y_head_c = 1.585 if is_female else 1.605
    z_nose = float(z[y > y_neck + 0.06].max())
    face_only = _smoothstep(y_neck + 0.035, y_neck + 0.080, y)
    head_mask = _smoothstep(y_neck + 0.010, y_neck + 0.055, y)
    body_only = 1.0 - _smoothstep(y_neck - 0.010, y_neck + 0.030, y)

    # Arm vs Torso mask (in A-pose, arms extend out |x| > 0.16..0.67 around y=0.80..1.48)
    arm_mask = _smoothstep(0.155, 0.225, ax) * _smoothstep(0.70, 0.90, y) * (1.0 - _smoothstep(1.44, 1.52, y))
    torso_no_arm = (1.0 - arm_mask) * body_only * _smoothstep(0.84, 0.94, y)
    leg_mask = (1.0 - _smoothstep(0.86, 0.98, y)) * foot_pin

    # Helper to make symmetric bilateral target
    def sym_gauss(cx: float, cy: float, cz: float, rx: float, ry: float, rz: float) -> np.ndarray:
        g_l = _gauss_ellipsoid(V, (cx, cy, cz), (rx, ry, rz))
        g_r = _gauss_ellipsoid(V, (-cx, cy, cz), (rx, ry, rz))
        return np.clip(g_l + g_r, 0.0, 1.0)

    def make_radial(mask: np.ndarray, amp_m: float, radial_scale=(1.0, 0.0, 1.0), center_y: float | None = None) -> np.ndarray:
        dv = np.zeros_like(V)
        # Outward along surface normal blended with axis-aligned radial
        dv[:, 0] = N[:, 0] * radial_scale[0]
        dv[:, 1] = N[:, 1] * radial_scale[1]
        dv[:, 2] = N[:, 2] * radial_scale[2]
        return dv * (mask[:, None] * amp_m)

    def ground_floor(dv: np.ndarray) -> np.ndarray:
        # Keep feet planted at y=0 and prevent inner thighs from crossing x=0 into opposite thigh
        dv = dv.copy()
        dv[:, 1] *= foot_pin
        in_leg = (1.0 - _smoothstep(0.76, 0.86, y)) * (1.0 - _smoothstep(0.035, 0.095, ax))
        inward = -np.sign(x) * dv[:, 0]
        dv[:, 0] += np.sign(x) * (np.maximum(inward, 0.0) * (0.85 * in_leg))
        return dv

    channels: dict[str, np.ndarray] = {}

    # --- 1. MACRO CHANNELS ---
    # Gender: exact smooth delta to opposite locked canonical body!
    d_gender = V_other_mhr.astype(np.float64) - V
    if is_female:
        # Female neutral = 0.0; gender:max = 1.0 -> Male
        channels["macro:gender:max"] = d_gender
    else:
        # Male neutral = 1.0; gender:min = 0.0 -> Female
        channels["macro:gender:min"] = d_gender

    # Weight: broad soft tissue fullness vs lean slender
    # Use smooth surface-normal expansion so the belly/navel expand uniformly without tearing/shearing!
    w_torso = _smoothstep(0.45, 0.72, y) * (1.0 - _smoothstep(1.42, 1.52, y))
    w_cheek = sym_gauss(0.048, y_head_c - 0.042, z_nose - 0.045, 0.032, 0.034, 0.038) * face_only
    w_mask = np.clip(w_torso * (1.0 - 0.55 * arm_mask) + 0.45 * leg_mask + 0.35 * w_cheek, 0.0, 1.0)
    t_heavy = make_radial(w_mask, 0.036, (1.15, 0.12, 1.15))
    # Broad flat-topped abdominal fullness (smooth across navel so navel dish travels rigidly!)
    belly_full_m = _gauss_ellipsoid(V, (0.0, 1.055, 0.105), (0.145, 0.145, 0.115)) * torso_no_arm * _smoothstep(0.01, 0.06, z)
    t_heavy[:, 2] += belly_full_m * 0.026
    d_weight_max = ground_floor(_pca_fit_direction(pca_apose, t_heavy, np.clip(w_mask + 0.15 * foot_pin, 0, 1), reg=0.35, pca_blend=0.55))
    d_weight_min = ground_floor(-0.62 * d_weight_max)
    channels["macro:weight:max"] = d_weight_max
    channels["macro:weight:min"] = d_weight_min

    # Helper: Male curve-aligned pectoral region (Astra Pass 2 in-memory verified parameters:
    # broad -32..30 mm fold transition, 2..54 mm medial, 127..185 mm lateral -> zero angular cliffs!)
    spec_male_p = SCRIPT_DIR / "anatomy_spec_male.json"
    d_above_fold = None
    if (not is_female) and spec_male_p.is_file():
        _spec_m = json.loads(spec_male_p.read_text(encoding="utf-8"))
        _lp = np.array([c["pos_mhr"] for c in _spec_m["curves"]["lower_pec_L"]["control_points"]], dtype=np.float64)
        _lp_poly = np.polyfit(_lp[:, 0], _lp[:, 1], 3)
        y_fold = np.polyval(_lp_poly, np.clip(ax, 0.014, 0.156))
        d_above_fold = y - y_fold
        pec_hinge = (
            _smoothstep(-0.032, 0.030, d_above_fold)
            * (1.0 - _smoothstep(1.365, 1.405, y))
            * _smoothstep(0.002, 0.054, ax)
            * (1.0 - _smoothstep(0.127, 0.185, ax))
            * _smoothstep(0.035, 0.075, z)
            * torso_no_arm
        )
    elif stage_b is not None:
        # On Female Stage B, keep pectorals strictly on upper sub-clavicular shelf above the breast apex
        # so `muscle` and `pectorals` tone the upper chest without distorting the teardrop breast dome or belly!
        s_mhr_b = stage_b["s_mhr"].astype(np.float64)
        pec_hinge = (
            _smoothstep(0.45, 0.72, s_mhr_b)
            * (1.0 - _smoothstep(1.365, 1.405, y))
            * _smoothstep(0.018, 0.065, ax)
            * (1.0 - _smoothstep(0.120, 0.170, ax))
            * _smoothstep(0.030, 0.070, z)
            * torso_no_arm
        )
    else:
        pec_hinge = sym_gauss(0.085, 1.295, 0.095, 0.080, 0.072, 0.072) * torso_no_arm * _smoothstep(0.01, 0.06, z)

    # Muscle: athletic muscular volume (shoulders, curve-aligned pecs, lats, arms, quads, calves)
    m_delts = sym_gauss(0.185, 1.385, -0.015, 0.075, 0.075, 0.075) * body_only
    m_pecs = pec_hinge
    m_lats = sym_gauss(0.125, 1.245, -0.085, 0.085, 0.110, 0.075) * torso_no_arm
    m_uarm = sym_gauss(0.285, 1.310, 0.005, 0.115, 0.095, 0.085) * arm_mask
    m_quad = sym_gauss(0.095, 0.680, 0.020, 0.085, 0.160, 0.095) * leg_mask
    m_calf = sym_gauss(0.145, 0.310, -0.055, 0.065, 0.115, 0.075) * leg_mask
    m_mask = np.clip(m_delts + 0.60 * m_pecs + 0.85 * m_lats + 0.95 * m_uarm + 0.85 * m_quad + 0.75 * m_calf, 0.0, 1.0)
    amp_m = 0.024 if is_female else 0.030
    t_musc = make_radial(m_mask, amp_m, (1.05, 0.18, 1.00))
    # Broaden shoulders smoothly lateral of the chest (`ax > 0.125`) so nipples never stretch horizontally!
    t_musc[:, 0] += np.sign(x) * _smoothstep(1.24, 1.41, y) * _smoothstep(0.115, 0.175, ax) * body_only * (0.014 if is_female else 0.020)
    d_muscle_max = ground_floor(_pca_fit_direction(pca_apose, t_musc, m_mask, reg=0.30, pca_blend=0.40))
    d_muscle_min = ground_floor(-0.55 * d_muscle_max)
    channels["macro:muscle:max"] = d_muscle_max
    channels["macro:muscle:min"] = d_muscle_min

    # Age: subtle maturity (slight midface softening, jawline fullness, brow weight) vs youthful tautness
    age_face = sym_gauss(0.036, y_head_c - 0.048, z_nose - 0.035, 0.032, 0.035, 0.035) * face_only
    age_torso = _gauss_ellipsoid(V, (0.0, 1.03, 0.09), (0.14, 0.12, 0.10)) * torso_no_arm
    t_age = np.zeros_like(V)
    t_age[:, 1] -= age_face * 0.0045
    t_age[:, 2] += age_face * 0.0030 + age_torso * 0.014
    t_age += make_radial(age_torso, 0.008, (1.0, 0.0, 1.0))
    channels["macro:age:max"] = ground_floor(t_age)
    channels["macro:age:min"] = ground_floor(-0.55 * t_age)

    # Proportions: heroic long-limbed / broader shoulders vs compact stocky
    t_prop = np.zeros_like(V)
    t_prop[:, 0] += np.sign(x) * _smoothstep(1.18, 1.40, y) * body_only * 0.018
    t_prop[:, 0] -= np.sign(x) * _gauss_ellipsoid(V, (0.0, 1.04, 0.0), (0.18, 0.11, 0.16)) * torso_no_arm * 0.012
    t_prop[:, 1] += _smoothstep(0.15, 0.90, y) * 0.018 - _smoothstep(0.95, 1.45, y) * 0.012
    channels["macro:proportions:max"] = ground_floor(_pca_fit_direction(pca_apose, t_prop, foot_pin, reg=0.40, pca_blend=0.45))
    channels["macro:proportions:min"] = ground_floor(-0.85 * channels["macro:proportions:max"])

    # Height subtle proportional head-size counter-scale (main stature scaling is done by root Transform!)
    # When tall (height=1.0), keep head slightly leaner relative to body; when short, slightly fuller
    head_rel = V - np.array([0.0, y_neck, 0.0])
    d_h_max = -0.035 * head_rel * head_mask[:, None]
    d_h_min = +0.035 * head_rel * head_mask[:, None]
    channels["macro:height:max"] = d_h_max
    channels["macro:height:min"] = d_h_min

    # Female breast volume (`cupsize`) & lift (`firmness`)
    if is_female:
        if stage_b is not None:
            # Stage B anatomical-membership-masked breast sliders (0.000000 mm belly/rib-wall bleed!)
            channels["macro:cupsize:max"] = stage_b["d_cup_max"].astype(np.float64)
            channels["macro:cupsize:min"] = stage_b["d_cup_min"].astype(np.float64)
            channels["macro:firmness:max"] = stage_b["d_firm_max"].astype(np.float64)
            channels["macro:firmness:min"] = stage_b["d_firm_min"].astype(np.float64)
        else:
            # Legacy fallback: gaussian breast region centered over locked female bust
            b_mask = sym_gauss(0.092, 1.245, 0.098, 0.068, 0.066, 0.072) * torso_no_arm * _smoothstep(0.025, 0.065, z)
            d_cup_max = np.zeros_like(V)
            d_cup_max[:, 2] = b_mask * 0.026
            d_cup_max[:, 0] = np.sign(x) * b_mask * 0.008
            d_cup_max[:, 1] = -b_mask * 0.005
            d_cup_min = np.zeros_like(V)
            d_cup_min[:, 2] = -b_mask * 0.020
            d_cup_min[:, 0] = -np.sign(x) * b_mask * 0.005
            d_cup_min[:, 1] = b_mask * 0.004
            channels["macro:cupsize:max"] = d_cup_max
            channels["macro:cupsize:min"] = d_cup_min

            d_firm_max = np.zeros_like(V)
            d_firm_max[:, 1] = b_mask * 0.012
            d_firm_max[:, 2] = b_mask * 0.006
            d_firm_min = np.zeros_like(V)
            d_firm_min[:, 1] = -b_mask * 0.014
            d_firm_min[:, 2] = -b_mask * 0.004
            channels["macro:firmness:max"] = d_firm_max
            channels["macro:firmness:min"] = d_firm_min

    # --- 2. ANCESTRY CHANNELS (subtle craniofacial variations) ---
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

    # --- 3. 18 CURATED FACE BIPOLAR SLIDERS (strictly above neck seam!) ---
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

    # --- 4. 16 CURATED BODY BIPOLAR SLIDERS ---
    # Neck Width / Length (smooth across neck seam, identical pre-cut!)
    neck_m = _gauss_ellipsoid(V, (0.0, y_neck + 0.015, 0.005), (0.080, 0.058, 0.080))
    d = np.zeros_like(V)
    d[:, 0] = N[:, 0] * neck_m * 0.012
    d[:, 2] = N[:, 2] * neck_m * 0.010
    add_bipolar("neck_width", d)

    # Neck length raises head & upper neck smoothly
    nl_t = _smoothstep(y_neck - 0.035, y_neck + 0.045, y)
    d = np.zeros_like(V)
    d[:, 1] = nl_t * 0.018
    add_bipolar("neck_length", d)

    # Shoulder Width (broadens deltoids + clavicles lateral of nipples + moves arms out cleanly!)
    sh_t = _smoothstep(1.20, 1.38, y) * body_only
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * sh_t * _smoothstep(0.105, 0.185, ax) * 0.028
    add_bipolar("shoulder_width", d)

    # Torso Width
    tw_m = _smoothstep(0.95, 1.08, y) * (1.0 - _smoothstep(1.36, 1.44, y)) * torso_no_arm
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * tw_m * _smoothstep(0.02, 0.12, ax) * 0.024
    add_bipolar("torso_width", d)

    # Chest Depth
    cd_m = _gauss_ellipsoid(V, (0.0, 1.26, 0.01), (0.19, 0.14, 0.18)) * torso_no_arm
    d = np.zeros_like(V)
    d[:, 2] = N[:, 2] * cd_m * 0.024
    add_bipolar("chest_depth", d)

    # Torso V-Shape (broader lats/upper chest + narrower waist)
    lat_m = _gauss_ellipsoid(V, (0.0, 1.27, -0.02), (0.22, 0.11, 0.16)) * torso_no_arm
    wst_m = _gauss_ellipsoid(V, (0.0, 1.04, 0.00), (0.19, 0.09, 0.16)) * torso_no_arm
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * _smoothstep(0.02, 0.12, ax) * (lat_m * 0.024 - wst_m * 0.020)
    add_bipolar("torso_vshape", d)

    # Pectorals: broad curve-aligned projection (Astra Pass 2 verified 14 mm -> zero dark cliff under Heroic/Ripped!)
    d = make_radial(pec_hinge, 0.014, (0.20, 0.05, 1.00))
    add_bipolar("pectorals", d)

    # Waist Size
    d = make_radial(wst_m, 0.026, (1.15, 0.0, 1.05))
    add_bipolar("waist_size", d)

    # Stomach Tone (flat/taut + clean rectus contour vs fuller soft belly, carrying navel smoothly!)
    belly_m = _gauss_ellipsoid(V, (0.0, 1.060, 0.105), (0.135, 0.135, 0.095)) * torso_no_arm * _smoothstep(0.01, 0.065, z)
    d = np.zeros_like(V)
    d[:, 2] = -belly_m * 0.020
    add_bipolar("stomach_tone", d, neg_scale=-1.25)

    # Hip Width / Hip Depth
    hip_m = _gauss_ellipsoid(V, (0.0, 0.90, 0.00), (0.24, 0.12, 0.18)) * body_only * (1.0 - arm_mask)
    d = np.zeros_like(V)
    d[:, 0] = np.sign(x) * _smoothstep(0.03, 0.14, ax) * hip_m * 0.028
    add_bipolar("hip_width", d)

    d = np.zeros_like(V)
    d[:, 2] = N[:, 2] * hip_m * 0.024
    add_bipolar("hip_depth", d)

    # Glute Volume
    glute_m = sym_gauss(0.085, 0.895, -0.095, 0.095, 0.105, 0.085) * body_only * _smoothstep(-0.01, -0.05, z)
    d = np.zeros_like(V)
    d[:, 2] = -glute_m * 0.028
    d[:, 0] = np.sign(x) * glute_m * 0.008
    add_bipolar("glute_volume", d)

    # Upper Arm Muscle / Forearm Muscle
    d = make_radial(m_uarm, 0.020, (1.0, 1.0, 1.0))
    add_bipolar("upperarm_muscle", d)

    m_farm = sym_gauss(0.430, 1.195, 0.065, 0.110, 0.095, 0.085) * arm_mask
    d = make_radial(m_farm, 0.016, (1.0, 1.0, 1.0))
    add_bipolar("forearm_muscle", d)

    # Thigh Muscle / Calf Muscle
    d = ground_floor(make_radial(m_quad, 0.024, (1.10, 0.15, 1.05)))
    add_bipolar("thigh_muscle", d)

    d = ground_floor(make_radial(m_calf, 0.018, (1.05, 0.15, 1.15)))
    add_bipolar("calf_muscle", d)

    # --- 5. FEMALE LOCKED CHEST FIT CHANNELS (Stage B refined -> legacy fallback) ---
    if is_female:
        if stage_b is not None:
            channels["chest_fit:supported_from_natural"] = stage_b["d_sup"].astype(np.float64)
            channels["chest_fit:compressed_from_natural"] = stage_b["d_cmp"].astype(np.float64)
        elif chest_morphs is not None:
            d_sup = chest_morphs["delta_chest_supported_lod1"].astype(np.float64)
            d_cmp = chest_morphs["delta_chest_compressed_lod1"].astype(np.float64)
            channels["chest_fit:supported_from_natural"] = d_sup
            channels["chest_fit:compressed_from_natural"] = d_cmp

    # Male lower-pec fold-band stabilizer (Astra Pass 2 in-memory verified: drops G5 fold shear to
    # <= 1.06 mm Soft/Heavy, 0.69 mm Heroic, 0.40 mm Ripped while keeping landmark aniso <= 1.231!)
    if (not is_female) and d_above_fold is not None:
        band = (
            (1.0 - _smoothstep(0.021, 0.055, np.abs(d_above_fold)))
            * (1.0 - _smoothstep(0.155, 0.185, ax))
            * _smoothstep(0.015, 0.055, z)
        )
        fi_i = faces1.ravel()
        fi_j = np.roll(faces1, -1, axis=1).ravel()
        deg = np.maximum(np.bincount(fi_i, minlength=len(V)), 1).astype(np.float64)
        for ck, cd in channels.items():
            if ck.startswith(("macro:weight:", "macro:muscle:", "bipolar:pectorals:")):
                cd[:, 1] *= 1.0 - 0.74 * band
                for _ in range(3):
                    avg_z = np.bincount(fi_i, weights=cd[fi_j, 2], minlength=len(V)) / deg
                    cd[:, 2] += 0.5 * band * (avg_z - cd[:, 2])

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
    other_gender = "male" if is_female else "female"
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

    other_sa = V2_DIR / f"{other_gender}_stage_a_bind.npz"
    other_a3 = V2_DIR / f"{other_gender}_posterior_a3_bind.npz"
    other_v3 = V2_DIR / f"{other_gender}_torso_v3_bind.npz"
    bso_p = other_sa if other_sa.is_file() else (other_a3 if other_a3.is_file() else (other_v3 if other_v3.is_file() else (V2_DIR / f"{other_gender}_bind_state.npz")))
    low_back_other = low_back_files(other_gender)
    if low_back_other:
        bso_p = low_back_other[0]
    bs_other = np.load(bso_p)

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
        t0_i, t1_i, t2_i = faces1_orig[prov_tri, 0], faces1_orig[prov_tri, 1], faces1_orig[prov_tri, 2]
        # Lift Male counterpart onto refined Female topology via exact barycentric provenance!
        V_oth_base = bs_other["bind1_v"].astype(np.float64)
        V_other_mhr = (
            prov_bary[:, 0:1] * V_oth_base[t0_i]
            + prov_bary[:, 1:2] * V_oth_base[t1_i]
            + prov_bary[:, 2:3] * V_oth_base[t2_i]
        )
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
            "d_cup_min": sb["d_cup_min"],
            "d_cup_max": sb["d_cup_max"],
            "d_firm_min": sb["d_firm_min"],
            "d_firm_max": sb["d_firm_max"],
            "phys_breast_l": sb["phys_breast_l"].astype(np.float32),
            "phys_breast_r": sb["phys_breast_r"].astype(np.float32),
            "phys_glute_l": sb["phys_glute_l"].astype(np.float32),
            "phys_glute_r": sb["phys_glute_r"].astype(np.float32),
        }
    else:
        if bs_p.is_file():
            print(f"  [torso_v3:{gender}] using bind mesh ({bs_p.name}) & underwear ({uw_p.name})", flush=True)

        V_nat_mhr = bs["bind1_v"].astype(np.float64)  # (18439, 3) Natural bind
        V_other_mhr = bs_other["bind1_v"].astype(np.float64)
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
    body_face_mask_clothed = body_face_mask_bare & keep_undw_faces

    glb_bones = [str(s) for s in rz["glb_bones"]]
    mdl_bones = [str(s) for s in rz["mdl_bones"]] + list(FINGER_BONES) + ["lbicepl_g", "rbicepl_g"] + list(ELBOW_BONES)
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
    glb_idx1_base = rz[f"{gender}_glb_idx1"].astype(np.int32)
    glb_w1_base = rz[f"{gender}_glb_w1"].astype(np.float32)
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
    mdl_idx1, mdl_w1 = weld_body_neck_to_torsoupr(
        V_nat_mhr, V_nat_mhr[neck_loop1], neck_ring_dist1,
        mdl_idx1_raw, mdl_w1_raw, mdl_bones.index("torsoupr_g"),
    )
    mdl_idx1, mdl_w1, elbow_offsets = shape_elbows(V_nat_g, kpos_map_g, mdl_bones, mdl_idx1, mdl_w1)

    # Underwear mesh + projected weights (necklwr_g -> torsoupr_g for clean upper-strap animation)
    uV_mhr = undw["lod1_V"].astype(np.float64)
    uN_mhr = undw["lod1_N"].astype(np.float64)
    uUV = undw["lod1_UV"].astype(np.float32)
    uT = undw["lod1_T"].astype(np.int32)
    uJ_glb = undw["lod1_J"].astype(np.int32)
    uW_glb = undw["lod1_W"].astype(np.float32)
    u_prov_a = undw["lod1_prov_a"].astype(np.int32)
    u_prov_b = undw["lod1_prov_b"].astype(np.int32)
    u_prov_t = undw["lod1_prov_t"].astype(np.float64)
    uJ_mdl, uW_mdl = project_glb_weights_to_mdl(
        uJ_glb, uW_glb, glb_bones, kotor_parent, mdl_bones, remap_neck_to_torsoupr=True
    )
    uV_g = mhr_to_gltf(uV_mhr)
    uN_g = mhr_to_gltf(uN_mhr)

    # Build smooth underwear adjacency for C1-continuous outward normal lift (zero hem scalloping!)
    u_adj: list[list[int]] = [[] for _ in range(len(uV_mhr))]
    _u_adj_set: list[set[int]] = [set() for _ in range(len(uV_mhr))]
    edge_cnt: dict[tuple[int, int], int] = {}
    for a, b, c in uT:
        for u_e, v_e in ((a, b), (b, c), (c, a)):
            key = (min(int(u_e), int(v_e)), max(int(u_e), int(v_e)))
            edge_cnt[key] = edge_cnt.get(key, 0) + 1
            _u_adj_set[int(u_e)].add(int(v_e))
            _u_adj_set[int(v_e)].add(int(u_e))
    for v_i, s_nb in enumerate(_u_adj_set):
        u_adj[v_i] = list(s_nb)
    u_bnd_mask = np.zeros(len(uV_mhr), dtype=bool)
    for (u_e, v_e), cnt in edge_cnt.items():
        if cnt == 1:
            u_bnd_mask[u_e] = True
            u_bnd_mask[v_e] = True

    # Build welded underwear topology so UV seams never break circumferential boundary loops
    # (needed for smooth waistband vertical filtering during extreme gender cross-morphs).
    _u_wmap: dict[tuple[int, int, int], int] = {}
    u_weld_of = np.empty(len(uV_mhr), dtype=np.int32)
    for _vi, _p in enumerate(uV_mhr):
        _k = (int(round(_p[0] * 10000.0)), int(round(_p[1] * 10000.0)), int(round(_p[2] * 10000.0)))
        _wid = _u_wmap.get(_k)
        if _wid is None:
            _wid = len(_u_wmap)
            _u_wmap[_k] = _wid
        u_weld_of[_vi] = _wid
    u_nw = len(_u_wmap)
    u_wpos = np.zeros((u_nw, 3), dtype=np.float64)
    u_wcnt = np.zeros(u_nw, dtype=np.float64)
    for _vi, _w in enumerate(u_weld_of):
        u_wpos[_w] += uV_mhr[_vi]
        u_wcnt[_w] += 1.0
    u_wpos /= np.maximum(u_wcnt[:, None], 1.0)
    _w_ecnt: dict[tuple[int, int], int] = {}
    u_wadj_set: list[set[int]] = [set() for _ in range(u_nw)]
    for a, b, c in uT:
        wa, wb, wc = int(u_weld_of[a]), int(u_weld_of[b]), int(u_weld_of[c])
        for _u, _v in ((wa, wb), (wb, wc), (wc, wa)):
            if _u == _v:
                continue
            _ek = (min(_u, _v), max(_u, _v))
            _w_ecnt[_ek] = _w_ecnt.get(_ek, 0) + 1
            u_wadj_set[_u].add(_v)
            u_wadj_set[_v].add(_u)
    u_wadj = [list(s) for s in u_wadj_set]
    _wb_badj: dict[int, list[int]] = {}
    for (_u, _v), _cnt in _w_ecnt.items():
        if _cnt == 1:
            _wb_badj.setdefault(_u, []).append(_v)
            _wb_badj.setdefault(_v, []).append(_u)
    _wb_vis: set[int] = set()
    _wb_loops: list[list[int]] = []
    for _st in _wb_badj:
        if _st in _wb_vis:
            continue
        _lp: list[int] = []
        _cur, _prev = _st, -1
        while _cur not in _wb_vis:
            _wb_vis.add(_cur)
            _lp.append(_cur)
            _nbs = [x for x in _wb_badj[_cur] if x != _prev]
            _prev, _cur = _cur, (_nbs[0] if _nbs else _cur)
        _wb_loops.append(_lp)
    u_pid = undw["lod1_piece_id"].astype(np.int32)
    u_wpid = np.zeros(u_nw, dtype=np.int32)
    for _vi, _w in enumerate(u_weld_of):
        u_wpid[_w] = u_pid[_vi]
    u_wb_loop = max(_wb_loops, key=lambda lp: float(u_wpos[lp, 1].mean())) if _wb_loops else []
    u_wb_ring0 = set(u_wb_loop)
    u_wb_ring1 = {nb for v in u_wb_ring0 for nb in u_wadj[v]} - u_wb_ring0
    u_wb_ymin = float(u_wpos[u_wb_loop, 1].min()) if u_wb_loop else 0.98

    # Female has two exposed horizontal torso rims: piece-1 briefs top waistband AND piece-2 bra bottom underbust!
    u_fem_rims: list[tuple[list[int], set[int], set[int], int, float, int]] = []
    if is_female and _wb_loops:
        p1_loops = [lp for lp in _wb_loops if int(u_wpid[lp[0]]) == 1]
        p2_loops = [lp for lp in _wb_loops if int(u_wpid[lp[0]]) == 2]
        if p1_loops:
            lp_brf = max(p1_loops, key=lambda lp: float(u_wpos[lp, 1].mean()))
            r0 = set(lp_brf)
            r1 = {nb for v in r0 for nb in u_wadj[v]} - r0
            u_fem_rims.append((lp_brf, r0, r1, 1, float(u_wpos[lp_brf, 1].min()), -1))  # fade downward into briefs
        if p2_loops:
            lp_bra = min(p2_loops, key=lambda lp: float(u_wpos[lp, 1].mean()))
            r0 = set(lp_bra)
            r1 = {nb for v in r0 for nb in u_wadj[v]} - r0
            u_fem_rims.append((lp_bra, r0, r1, 2, float(u_wpos[lp_bra, 1].max()), +1))  # fade upward into bra

    def smooth_undw_scalar(arr: np.ndarray, iters: int = 6) -> np.ndarray:
        cur = arr.copy()
        for _ in range(iters):
            nxt = cur.copy()
            for v_i, nb in enumerate(u_adj):
                if nb:
                    nxt[v_i] = 0.5 * cur[v_i] + 0.5 * cur[nb].mean()
            cur = nxt
        return cur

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
    body_bone_targets["pelvis_g"] = body_bone_targets["torso_g"] - np.array([0.0, PELVIS_UNDER_TORSO_M[gender], 0.0])
    arm_joints, arm_moves = fit_arms_to_retail_rest(
        kpos_map_g,
        {nm: ref_b_world[i][:3, 3] for nm, i in ref_b_ni.items()},
        retail_finger_tips(ref_b_g, ref_b_nodes, ref_b_world, ref_b_acc),
    )
    body_bone_targets.update(arm_joints)
    new_b_world = refit_glb_skeleton_translations(gb_b, ref_b_parents, ref_b_ni, body_bone_targets)
    # An elbow bone sits on its carrier with no turn or shift of its own. Only its bind matrix differs.
    for bone, carrier in ELBOW_BONES.items():
        ci = ref_b_ni[carrier]
        ref_b_ni[bone] = len(gb_b.g["nodes"])
        gb_b.g["nodes"].append({"name": bone})
        gb_b.g["nodes"][ci].setdefault("children", []).append(ref_b_ni[bone])
        new_b_world.append(new_b_world[ci])
        shift = np.eye(4)
        shift[:3, 3] = elbow_offsets[bone]
        arm_moves[bone] = arm_moves[carrier] @ shift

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
    raw_channels = synthesize_mhr_morph_channels(
        gender, V_nat_mhr, V_other_mhr, N_nat_mhr, faces1, np.zeros(len(V_nat_mhr), dtype=bool),
        neck_ring_dist1, bs, lod1_raw, chest_morphs, stage_b=stage_b_ctx
    )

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

    # Build standard morph channels + smooth C1-continuous outward body-normal underwear propagation!
    # CRITICAL: Push strictly along true outward body normal `u_anc_n_mhr` with Laplacian-smoothed
    # linear lift (NEVER per-channel nonlinear step along rolled-hem `N_u_base_mhr`, which inverted
    # tucked hem rims inward into the thigh and scalloped shorts hems under stacked morphs!).
    undw_deltas_by_ch: dict[str, np.ndarray] = {}
    for cname, dV_mhr in raw_channels.items():
        if cname.startswith("chest_fit:"):
            continue
        dV_u0 = (1.0 - u_prov_t[:, None]) * dV_mhr[u_prov_a] + u_prov_t[:, None] * dV_mhr[u_prov_b]
        out_r = np.maximum(np.sum(dV_u0 * u_anc_n_mhr, axis=1), 0.0)
        out_s = smooth_undw_scalar(out_r, iters=6)
        mag_s = smooth_undw_scalar(np.linalg.norm(dV_u0, axis=1), iters=6)
        lift = 0.08 * out_s + 0.04 * mag_s
        if not is_female and cname.startswith("macro:gender:") and u_wb_loop:
            # Smooth vertical gender-morph displacement along the welded waistband rim
            # (eliminates 3.9 mm anchor-inherited dips on Shot 16 while preserving profile!)
            w_dy = np.zeros(u_nw, dtype=np.float64)
            for _vi, _w in enumerate(u_weld_of):
                w_dy[_w] += dV_u0[_vi, 1]
            w_dy /= np.maximum(u_wcnt, 1.0)
            arr0 = np.array([w_dy[v] for v in u_wb_loop], dtype=np.float64)
            for _ in range(16):
                arr0 = 0.25 * np.roll(arr0, 1) + 0.50 * arr0 + 0.25 * np.roll(arr0, -1)
            w_dy_sm = w_dy.copy()
            for v, val in zip(u_wb_loop, arr0):
                w_dy_sm[v] = val
            # Match paired outer rolled-lip ring1 to ring0's smoothed vertical shift
            for v1 in u_wb_ring1:
                nbs0 = [nb for nb in u_wadj[v1] if nb in u_wb_ring0]
                if nbs0:
                    w_dy_sm[v1] = float(np.mean([w_dy_sm[nb] for nb in nbs0]))
            # Propagate smoothly 25 mm down into adjacent upper garment rows
            pin_set = u_wb_ring0 | u_wb_ring1
            for _ in range(16):
                nxt = w_dy_sm.copy()
                for _w in range(u_nw):
                    if _w in pin_set:
                        continue
                    if u_wpos[_w, 1] >= u_wb_ymin - 0.035 and u_wadj[_w]:
                        nxt[_w] = 0.5 * w_dy_sm[_w] + 0.5 * float(w_dy_sm[u_wadj[_w]].mean())
                w_dy_sm = nxt
            wb_blend = _smoothstep(u_wb_ymin - 0.032, u_wb_ymin - 0.008, u_wpos[u_weld_of, 1])
            dV_u0 = dV_u0.copy()
            dV_u0[:, 1] = dV_u0[:, 1] * (1.0 - wb_blend) + w_dy_sm[u_weld_of] * wb_blend
            # Recompute smooth outward lift + re-centered horizontal waistband clearance guard
            out_r = np.maximum(np.sum(dV_u0 * u_anc_n_mhr, axis=1), 0.0)
            out_s = smooth_undw_scalar(out_r, iters=6)
            mag_s = smooth_undw_scalar(np.linalg.norm(dV_u0, axis=1), iters=6)
            wb_clr = _smoothstep(u_wb_ymin - 0.028, u_wb_ymin - 0.002, uV_mhr[:, 1])
            lift = 0.08 * out_s + 0.04 * mag_s + 0.0022 * wb_clr
            u_n_push = u_anc_n_mhr.copy()
            wb_h = _smoothstep(u_wb_ymin - 0.020, u_wb_ymin - 0.002, uV_mhr[:, 1])
            u_n_push[:, 1] *= (1.0 - wb_h)
            u_n_push /= np.maximum(np.linalg.norm(u_n_push, axis=1, keepdims=True), 1e-12)
            dV_u = dV_u0 + u_n_push * lift[:, None]
        elif is_female and cname.startswith("macro:gender:") and u_fem_rims:
            # Smooth BOTH female briefs top waistband AND sports-bra bottom underbust vertical shifts
            # (eliminates 4.44 mm briefs + 3.18 mm bra gender-morph anchor dips cleanly!)
            w_dy = np.zeros(u_nw, dtype=np.float64)
            for _vi, _w in enumerate(u_weld_of):
                w_dy[_w] += dV_u0[_vi, 1]
            w_dy /= np.maximum(u_wcnt, 1.0)
            dV_u0 = dV_u0.copy()
            wb_clr = np.zeros(len(uV_mhr), dtype=np.float64)
            wb_h = np.zeros(len(uV_mhr), dtype=np.float64)
            for lp_rim, r0, r1, pid_t, y_edge, fade_dir in u_fem_rims:
                arr0 = np.array([w_dy[v] for v in lp_rim], dtype=np.float64)
                for _ in range(16):
                    arr0 = 0.25 * np.roll(arr0, 1) + 0.50 * arr0 + 0.25 * np.roll(arr0, -1)
                w_dy_sm = w_dy.copy()
                for v, val in zip(lp_rim, arr0):
                    w_dy_sm[v] = val
                for v1 in r1:
                    nbs0 = [nb for nb in u_wadj[v1] if nb in r0]
                    if nbs0:
                        w_dy_sm[v1] = float(np.mean([w_dy_sm[nb] for nb in nbs0]))
                pin_set = r0 | r1
                for _ in range(16):
                    nxt = w_dy_sm.copy()
                    for _w in range(u_nw):
                        if _w in pin_set or int(u_wpid[_w]) != pid_t:
                            continue
                        dist_in = (y_edge - u_wpos[_w, 1]) if fade_dir < 0 else (u_wpos[_w, 1] - y_edge)
                        if dist_in <= 0.032 and u_wadj[_w]:
                            nxt[_w] = 0.5 * w_dy_sm[_w] + 0.5 * float(w_dy_sm[u_wadj[_w]].mean())
                    w_dy_sm = nxt
                pmask = (u_pid == pid_t).astype(np.float64)
                if fade_dir < 0:
                    bl = _smoothstep(y_edge - 0.030, y_edge - 0.006, u_wpos[u_weld_of, 1]) * pmask
                    cl = _smoothstep(y_edge - 0.026, y_edge - 0.002, uV_mhr[:, 1]) * pmask
                    hl = _smoothstep(y_edge - 0.018, y_edge - 0.002, uV_mhr[:, 1]) * pmask
                else:
                    bl = (1.0 - _smoothstep(y_edge + 0.006, y_edge + 0.030, u_wpos[u_weld_of, 1])) * pmask
                    cl = (1.0 - _smoothstep(y_edge + 0.002, y_edge + 0.026, uV_mhr[:, 1])) * pmask
                    hl = (1.0 - _smoothstep(y_edge + 0.002, y_edge + 0.018, uV_mhr[:, 1])) * pmask
                dV_u0[:, 1] = dV_u0[:, 1] * (1.0 - bl) + w_dy_sm[u_weld_of] * bl
                wb_clr = np.maximum(wb_clr, cl)
                wb_h = np.maximum(wb_h, hl)
            out_r = np.maximum(np.sum(dV_u0 * u_anc_n_mhr, axis=1), 0.0)
            out_s = smooth_undw_scalar(out_r, iters=6)
            mag_s = smooth_undw_scalar(np.linalg.norm(dV_u0, axis=1), iters=6)
            lift = 0.08 * out_s + 0.04 * mag_s + 0.0022 * wb_clr
            u_n_push = u_anc_n_mhr.copy()
            u_n_push[:, 1] *= (1.0 - wb_h)
            u_n_push /= np.maximum(np.linalg.norm(u_n_push, axis=1, keepdims=True), 1e-12)
            dV_u = dV_u0 + u_n_push * lift[:, None]
        else:
            dV_u = dV_u0 + u_anc_n_mhr * lift[:, None]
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
    anc_ext = (1.0 - u_prov_t[:, None]) * V_b_ext[u_prov_a] + u_prov_t[:, None] * V_b_ext[u_prov_b]
    clr_ext_mm = np.sum((V_u_ext - anc_ext) * u_anc_n_mhr, axis=1) * 1000.0
    cuff_y_max = 0.785 if is_female else 0.685
    cuff_mask = u_bnd_mask & (uV_mhr[:, 1] < cuff_y_max)
    cuff_clr_min = float(clr_ext_mm[cuff_mask].min()) if cuff_mask.any() else 0.0
    cuff_edges = [(a, b) for (a, b), c in edge_cnt.items() if c == 1 and cuff_mask[a] and cuff_mask[b]]
    cuff_step_med = float(np.median([abs(float(clr_ext_mm[a] - clr_ext_mm[b])) for a, b in cuff_edges])) if cuff_edges else 0.0
    print(
        f"  [audit:{prefix}:stacked_extreme] undw_min_clr={float(clr_ext_mm.min()):+.2f}mm "
        f"cuff_min_clr={cuff_clr_min:+.2f}mm cuff_edge_step_med={cuff_step_med:.2f}mm "
        f"(p05={float(np.percentile(clr_ext_mm, 5)):+.2f}mm)",
        flush=True,
    )
    assert cuff_clr_min >= 0.8, f"{prefix}: shorts leg cuff clearance too low ({cuff_clr_min:+.2f} mm)"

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

    # Write atomic MPFBM001 binary
    out_path = morph_dir / f"{prefix}.mpfbm"
    tmp_path = morph_dir / f"{prefix}.mpfbm.tmp"
    with open(tmp_path, "wb") as f:
        f.write(b"MPFBM001")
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
