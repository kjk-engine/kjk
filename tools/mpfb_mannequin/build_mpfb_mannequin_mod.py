#!/usr/bin/env python3
"""Builds a clean, clothes-free KOTOR-rigged MPFB2 Naked Mannequin mod (`mod_mpfb_mannequin/`)
with:
  - Clean canonical-UV 2K Lee Perry-Smith scanned pore skin (`odyssey_skin.wesl` SSS + pores + sebum oil)
    shared seamlessly across head (`mpfbf_skin`/`mpfbm_skin`) and body (`p_bastilaba01`/`p_carthba01`)
  - Catmull-Clark LOD0 Subdivision (`levels=1`) applied BEFORE body/head split for 100% watertight
    neck welding (`torsoupr_g` / `necklwr_g`) with zero T-junctions
  - Natural eye-socket shading (soft sclera rim vignette + subtle warm upper-lid shadow gradient)
  - Soft alpha-blended tapered eyelashes (`eyelashes02` / `eyelashes01`, `transparency_hint = 2`)
  - Full MakeHuman macro + 1,200+ fine `.target.gz` morph & appearance recipe support (`--recipe <json>`)

Cross-platform (Windows 10, Linux, macOS). Environment variables & CLI args:
  - MPFB_WORK_DIR    : folder with mpfb2/, mpfb_user_data/, baked_hq/ (default: ./work_mpfb)
  - KJK_BIN          : path to `kjk` / `kjk.exe` (default: <repo>/target/release/kjk[.exe])
  - KJK_K1_DIR       : path to KOTOR 1 install (optional if kjk auto-detects Steam install)
  - MPFB_MOD_OUT     : output mod folder (default: <MPFB_WORK_DIR>/mod_mpfb_mannequin)
  - MPFB_RECIPE_JSON : optional JSON recipe overriding/adding characters (or pass `-- --recipe <path>`)
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import shutil
import struct
import subprocess
import sys
import time
import traceback
from pathlib import Path
from typing import Any

import bpy
import numpy as np
from mathutils import Matrix, Quaternion, Vector
from mathutils.kdtree import KDTree
from PIL import Image

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
MPFB_PARENT = WORK_ROOT / "mpfb2" / "src"
USER_DATA = WORK_ROOT / "mpfb_user_data"
BAKE_DIR = WORK_ROOT / "baked_hq"
TARGETS_ROOT = MPFB_PARENT / "mpfb" / "data" / "targets"

default_kjk = REPO_ROOT / "target" / "release" / ("kjk.exe" if os.name == "nt" else "kjk")
KJK_BIN = Path(os.environ.get("KJK_BIN", str(default_kjk))).resolve()
K1_DIR = os.environ.get("KJK_K1_DIR") or os.environ.get("KJK_KOTOR1") or ""
WORK_DIR = WORK_ROOT / "mannequin_build_tmp"
DEFAULT_MOD_DIR = Path(os.environ.get("MPFB_MOD_OUT", WORK_ROOT / "mod_mpfb_mannequin")).resolve()

DEFAULT_FEMALE_SKIN = "skins/young_caucasian_female2/young_caucasian_female2.mhmat"
DEFAULT_MALE_SKIN = "skins/young_caucasian_male2/young_caucasian_male2.mhmat"


def init_mpfb():
    ext_dir = Path(bpy.utils.user_resource("EXTENSIONS", path="user_default", create=True))
    dst = ext_dir / "mpfb"
    src = MPFB_PARENT / "mpfb"
    if not dst.exists():
        try:
            os.symlink(str(src), str(dst), target_is_directory=True)
        except OSError:
            shutil.copytree(src, dst)
    import addon_utils

    addon_utils.enable("bl_ext.user_default.mpfb", default_set=True, persistent=False)
    from bl_ext.user_default.mpfb.services.locationservice import LocationService

    LocationService._user_data = str(USER_DATA)
    LocationService._user_home = str(USER_DATA)
    LocationService.ensure_user_data_exists = lambda *a, **kw: None


def clear_scene():
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    for col in (
        bpy.data.meshes,
        bpy.data.materials,
        bpy.data.lights,
        bpy.data.cameras,
        bpy.data.worlds,
        bpy.data.images,
        bpy.data.armatures,
    ):
        for item in list(col):
            if item.users == 0:
                col.remove(item)


def run_kjk(args: list[str], capture: bool = False):
    env = os.environ.copy()
    if K1_DIR:
        env["KJK_KOTOR1"] = K1_DIR
        env["KJK_K1_DIR"] = K1_DIR
    bin_dir = str(KJK_BIN.parent)
    if os.name == "nt":
        env["PATH"] = bin_dir + os.pathsep + env.get("PATH", "")
    elif sys.platform == "darwin":
        env["DYLD_LIBRARY_PATH"] = bin_dir + ":" + env.get("DYLD_LIBRARY_PATH", "")
    else:
        env["LD_LIBRARY_PATH"] = bin_dir + ":" + env.get("LD_LIBRARY_PATH", "")
    cmd = [str(KJK_BIN)] + args
    print(f"[kjk] {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(
            f"kjk failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}"
        )
    return res.stdout if capture else None


def quat_xyzw_to_mat(q):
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
    parents = {}
    for pi, nd in enumerate(nodes):
        for ch in nd.get("children", []):
            parents[ch] = pi

    world = [None] * len(nodes)

    def get_world(i: int):
        if world[i] is not None:
            return world[i]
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

    ni_map = {nd.get("name", "").lower(): i for i, nd in enumerate(nodes)}
    return g, buf, nodes, parents, world, ni_map, read_acc


def world_to_local(V_w: np.ndarray, N_w: np.ndarray, M_world: np.ndarray):
    M_inv = np.linalg.inv(M_world)
    R_inv = M_inv[:3, :3]
    t_inv = M_inv[:3, 3]
    Vl = (V_w.astype(np.float64) @ R_inv.T) + t_inv
    Nl = N_w.astype(np.float64) @ R_inv.T
    lens = np.linalg.norm(Nl, axis=1, keepdims=True)
    Nl = np.where(lens > 1e-12, Nl / np.maximum(lens, 1e-12), np.array([0.0, 1.0, 0.0]))
    return Vl.astype(np.float32), Nl.astype(np.float32)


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
                    "roughnessFactor": 0.6,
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
        bv = {"buffer": 0, "byteOffset": off, "byteLength": len(raw)}
        if target is not None:
            bv["target"] = target
        bvi = len(self.g["bufferViews"])
        self.g["bufferViews"].append(bv)
        acc = {"bufferView": bvi, "componentType": comp_type, "count": int(arr.shape[0]), "type": acc_type}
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
        if idx_flat.max() < 65535:
            idx_acc = self._append_acc(idx_flat.astype(np.uint16), 5123, "SCALAR", 34963)
        else:
            idx_acc = self._append_acc(idx_flat.astype(np.uint32), 5125, "SCALAR", 34963)

        mi = len(self.g["meshes"])
        self.g["meshes"].append(
            {
                "name": name,
                "primitives": [{"attributes": attrs, "indices": idx_acc, "material": self.get_or_add_mat(bitmap), "mode": 4}],
            }
        )
        return mi

    def add_skin_no_ibm(self, name: str, joint_nodes: list[int]) -> int:
        si = len(self.g["skins"])
        self.g["skins"].append({"name": name, "joints": [int(j) for j in joint_nodes]})
        return si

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


def blender_to_gltf_pos(v: Vector) -> tuple[float, float, float]:
    return (-float(v.x), float(v.z), float(v.y))


def gltf_to_blender_pos(v) -> Vector:
    return Vector((-float(v[0]), float(v[2]), float(v[1])))


def blender_to_gltf_norm(n: Vector) -> tuple[float, float, float]:
    return (-float(n.x), float(n.z), float(n.y))


def _fit_hip_contour(
    mesh,
    mw: Matrix,
    hip_y: float,
    is_female: bool,
    taper_override: float | None = None,
    setback_override: float | None = None,
) -> None:
    """Fit the evaluated upper legs and pelvis around the retail hip sockets, in world metres."""
    # Work on the welded mesh before Blender computes normals and UV splits. The female
    # skeleton swings the thumb much closer to the pelvis than the male skeleton does.
    coords = np.empty((len(mesh.vertices), 3), dtype=np.float32)
    mesh.vertices.foreach_get("co", coords.ravel())
    world = np.asarray(mw, dtype=np.float64)
    x, depth, height = (coords @ world[:3, :3].T + world[:3, 3]).T
    dy = height - hip_y
    # Fade from knee to upper thigh and from iliac crest to waist. Arms lie outside
    # the pelvis in bind pose. Preserve the gluteal profile behind the hip sockets.
    blend = _smoothstep(-0.320, -0.070, dy) * (1.0 - _smoothstep(0.025, 0.255, dy))
    blend *= 1.0 - _smoothstep(0.215, 0.275, np.abs(x))
    # Keep the inner thigh and groin at their original offsets from the leg pivots.
    blend *= _smoothstep(0.055, 0.145, np.abs(x))
    taper, setback = (0.125, 0.016) if is_female else (0.035, 0.006)
    if taper_override is not None:
        taper = float(taper_override)
    if setback_override is not None:
        setback = float(setback_override)
    offset = np.zeros_like(coords)
    offset[:, 0] = -x * taper * blend
    offset[:, 1] = setback * blend * (1.0 - _smoothstep(-0.045, 0.105, depth))
    coords += offset @ np.linalg.inv(world[:3, :3]).T
    mesh.vertices.foreach_set("co", coords.ravel())
    mesh.update()


def _welded_area_normals(V: np.ndarray, T: np.ndarray, VI: np.ndarray) -> np.ndarray:
    """Computes area-weighted smooth unit normals accumulated per welded vertex `VI`."""
    V64 = V.astype(np.float64)
    p0 = V64[T[:, 0]]
    p1 = V64[T[:, 1]]
    p2 = V64[T[:, 2]]
    fn = np.cross(p1 - p0, p2 - p0)
    uniq, inv = np.unique(VI, return_inverse=True)
    acc = np.zeros((len(uniq), 3), dtype=np.float64)
    for k in range(3):
        np.add.at(acc, inv[T[:, k]], fn)
    acc /= np.maximum(np.linalg.norm(acc, axis=1, keepdims=True), 1e-12)
    return acc[inv]


def correct_bind_posture(
    Vw_b: np.ndarray,
    Nw_b: np.ndarray,
    T_b: np.ndarray,
    VI_b: np.ndarray,
    J4_b: np.ndarray,
    W4_b: np.ndarray,
    lower_arm_slots: set[int],
    is_female: bool,
    prefix: str,
    *,
    pelvis_scale: float | None = None,
    torso_scale: float | None = None,
    use_armpit_taper: bool = True,
) -> None:
    """Removes excess posterior pelvic tilt / swayback introduced by the bind-pose spine chord.

    Applies a smooth sagittal displacement in glTF world space (`+Y` up, `-Z` forward => `fwd=-z`)
    that fades identically to zero below the neck seam, above the knees, and on the arms/hands so
    head/eye attachments, arms/hands, and feet stay untouched. On Male, uses a bone-weight lower-arm
    exclusion plus an upper-chest armpit taper so the thighs move coherently without diagonal shear
    and the `rbicep_g <-> torsoupr_g` armpit seam stays anchored to the shoulder pivot. Rotates
    existing smooth normals by the minimal-arc Rodrigues rotation computed on the welded topology.
    """
    if pelvis_scale is None:
        pelvis_scale = 0.5 if is_female else 1.0
    if torso_scale is None:
        torso_scale = 0.5 if is_female else 1.0
    V_before = Vw_b.copy()
    x = Vw_b[:, 0].astype(np.float64) * 1000.0
    h = Vw_b[:, 1].astype(np.float64) * 1000.0
    S = _smoothstep
    if is_female:
        s1 = S(505.0, 910.0, h)
        s2 = S(965.0, 1250.0, h)
        s3 = S(1320.0, 1435.0, h)
        pelvis_bump = -14.0 * s1 * (1.0 - s2)
        chest_bump = 34.0 * s2 * (1.0 - s3)
        df = pelvis_scale * pelvis_bump + torso_scale * chest_bump
        mask = 1.0 - S(115.0, 190.0, np.abs(x))
    else:
        s1 = S(540.0, 950.0, h)
        s2 = S(1040.0, 1325.0, h)
        s3 = S(1380.0, 1510.0, h)
        pelvis_bump = -39.0 * s1 * (1.0 - s2)
        chest_bump = 28.0 * s2 * (1.0 - s3)
        df = pelvis_scale * pelvis_bump + torso_scale * chest_bump
        if lower_arm_slots:
            slot_arr = np.array(sorted(lower_arm_slots), dtype=J4_b.dtype)
            w_lower = np.zeros(len(Vw_b), dtype=np.float64)
            for k in range(4):
                w_lower += np.where(np.isin(J4_b[:, k], slot_arr), W4_b[:, k], 0.0)
            arm_free = np.clip(1.0 - w_lower, 0.0, 1.0)
        else:
            arm_free = 1.0 - S(115.0, 190.0, np.abs(x))
        armpit_taper = (1.0 - S(1240.0, 1340.0, h) * S(90.0, 160.0, np.abs(x))) if use_armpit_taper else 1.0
        mask = arm_free * armpit_taper
    dz = -(df * mask * 0.001)
    Vw_b[:, 2] = (Vw_b[:, 2].astype(np.float64) + dz).astype(Vw_b.dtype)

    n0 = _welded_area_normals(V_before, T_b, VI_b)
    n1 = _welded_area_normals(Vw_b, T_b, VI_b)
    n_old = Nw_b.astype(np.float64)
    v = np.cross(n0, n1)
    c = np.sum(n0 * n1, axis=1, keepdims=True)
    vxn = np.cross(v, n_old)
    vxvxn = np.cross(v, vxn)
    n_new = n_old + vxn + vxvxn / np.maximum(1.0 + c, 1e-6)
    n_new /= np.maximum(np.linalg.norm(n_new, axis=1, keepdims=True), 1e-12)
    Nw_b[:] = n_new.astype(Nw_b.dtype)

    fwd_mm = -dz * 1000.0
    max_deg = float(np.degrees(np.arccos(np.clip(c[:, 0], -1.0, 1.0))).max())
    print(
        f"[{prefix}:posture] pelvis_s={pelvis_scale:.2f} torso_s={torso_scale:.2f} armpit_taper={use_armpit_taper} "
        f"fwd_range=({float(fwd_mm.min()):+.1f},{float(fwd_mm.max()):+.1f})mm "
        f"max_norm_rot={max_deg:.2f}deg",
        flush=True,
    )


def _log_sagittal_sections(prefix: str, stage: str, pts_gltf: np.ndarray, stature_m: float, y0: float) -> None:
    """Logs central-torso (|x|<0.12m) sagittal forward/back extents in mm (glTF Y-up, -Z forward)."""
    parts = []
    for lbl, frac in (("sternum_74", 0.74), ("ribs_68", 0.68), ("waist_65", 0.65), ("navel_61", 0.61)):
        yc = y0 + frac * stature_m
        band = 0.015 * stature_m
        sel = pts_gltf[(np.abs(pts_gltf[:, 1] - yc) <= band) & (np.abs(pts_gltf[:, 0]) < 0.12)]
        if len(sel) == 0:
            parts.append(f"{lbl}=NA")
        else:
            fwd_mm = float((-sel[:, 2]).max() * 1000.0)
            back_mm = float(sel[:, 2].max() * 1000.0)
            depth_mm = fwd_mm + back_mm
            parts.append(f"{lbl}(fwd={fwd_mm:+.1f},back={back_mm:+.1f},d={depth_mm:.1f})")
    print(f"[{prefix}:sagittal:{stage}] " + " ".join(parts), flush=True)


def extract_blender_mesh_gltf(
    obj,
    y_min_filter: float | None = None,
    y_max_filter: float | None = None,
    x_side_filter: str | None = None,
    return_orig_vi: bool = False,
    allowed_vgroup_names: set[str] | None = None,
    hip_fit: tuple[float, bool] | None = None,
    hip_taper_override: float | None = None,
    hip_setback_override: float | None = None,
    return_basis_attrs: bool = False,
):
    deps = bpy.context.evaluated_depsgraph_get()
    ev = obj.evaluated_get(deps)
    mesh = ev.to_mesh()
    if hip_fit is not None:
        _fit_hip_contour(
            mesh,
            ev.matrix_world,
            *hip_fit,
            taper_override=hip_taper_override,
            setback_override=hip_setback_override,
        )
    mesh.calc_loop_triangles()
    mw = ev.matrix_world
    rot_m = mw.to_3x3().normalized()

    uv_layer = mesh.uv_layers.active.data if mesh.uv_layers.active else None
    v_pos_w = [blender_to_gltf_pos(mw @ v.co) for v in mesh.vertices]
    v_nrm_w = [blender_to_gltf_norm((rot_m @ v.normal).normalized()) for v in mesh.vertices]

    bco_all = None
    excl_all = None
    if return_basis_attrs:
        bco_attr = mesh.attributes.get("mpfb_basis_co")
        excl_attr = mesh.attributes.get("mpfb_undw_excl")
        if bco_attr is not None and excl_attr is not None:
            bco_all = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
            bco_attr.data.foreach_get("vector", bco_all)
            bco_all = bco_all.reshape(-1, 3)
            excl_all = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
            excl_attr.data.foreach_get("vector", excl_all)
            excl_all = excl_all.reshape(-1, 3)

    vg_idx_to_name: dict[int, str] | None = None
    orig_vweights: dict[int, dict[str, float]] | None = None
    if allowed_vgroup_names is not None:
        vg_idx_to_name = {
            vg.index: vg.name for vg in obj.vertex_groups if vg.name in allowed_vgroup_names
        }
        orig_vweights = {}

    vert_map: dict[tuple, int] = {}
    out_V, out_N, out_UV, out_T, out_VI, out_Bco, out_Excl = [], [], [], [], [], [], []

    for tri in mesh.loop_triangles:
        vis = tri.vertices
        p0, p1, p2 = v_pos_w[vis[0]], v_pos_w[vis[1]], v_pos_w[vis[2]]
        cy = (p0[1] + p1[1] + p2[1]) / 3.0
        cx = (p0[0] + p1[0] + p2[0]) / 3.0
        if y_min_filter is not None and cy < y_min_filter:
            continue
        if y_max_filter is not None and cy >= y_max_filter:
            continue
        if x_side_filter == "left" and cx >= 0.0:
            continue
        if x_side_filter == "right" and cx < 0.0:
            continue

        tri_idx = []
        for li, vi in zip(tri.loops, vis):
            if uv_layer:
                uv_b = uv_layer[li].uv
                u, v = float(uv_b.x), 1.0 - float(uv_b.y)
            else:
                u, v = 0.0, 0.0
            key = (vi, round(u, 4), round(v, 4))
            idx = vert_map.get(key)
            if idx is None:
                idx = len(out_V)
                vert_map[key] = idx
                out_V.append(v_pos_w[vi])
                out_N.append(v_nrm_w[vi])
                out_UV.append((u, v))
                out_VI.append(int(vi))
                if bco_all is not None:
                    out_Bco.append(bco_all[vi])
                    out_Excl.append(excl_all[vi])
                if orig_vweights is not None and int(vi) not in orig_vweights:
                    wd: dict[str, float] = {}
                    for g in mesh.vertices[vi].groups:
                        bname = vg_idx_to_name.get(g.group)
                        if bname is not None and g.weight > 1e-6:
                            wd[bname] = wd.get(bname, 0.0) + float(g.weight)
                    orig_vweights[int(vi)] = wd
            tri_idx.append(idx)
        out_T.append(tri_idx)

    ev.to_mesh_clear()
    if not out_T:
        return None
    res = (
        np.array(out_V, dtype=np.float32),
        np.array(out_N, dtype=np.float32),
        np.array(out_UV, dtype=np.float32),
        np.array(out_T, dtype=np.int32),
    )
    if return_orig_vi:
        res = res + (np.array(out_VI, dtype=np.int32),)
    if orig_vweights is not None:
        res = res + (orig_vweights,)
    if return_basis_attrs:
        if out_Bco:
            res = res + (np.array(out_Bco, dtype=np.float32), np.array(out_Excl, dtype=np.float32))
        else:
            res = res + (
                np.zeros((len(out_V), 3), dtype=np.float32),
                np.zeros((len(out_V), 3), dtype=np.float32),
            )
    return res


def _swing_twist_angle(q: Quaternion, axis: Vector) -> float:
    """Returns signed twist angle (radians) of unit quaternion `q` around unit `axis`."""
    ax = axis.normalized()
    proj = Vector((q.x, q.y, q.z)).dot(ax)
    twist = Quaternion((q.w, ax.x * proj, ax.y * proj, ax.z * proj))
    if twist.magnitude < 1e-8:
        return 0.0
    twist.normalize()
    angle = 2.0 * float(np.arccos(np.clip(twist.w, -1.0, 1.0)))
    if Vector((twist.x, twist.y, twist.z)).dot(ax) < 0.0:
        angle = -angle
    if angle > np.pi:
        angle -= 2.0 * np.pi
    elif angle < -np.pi:
        angle += 2.0 * np.pi
    return angle


def _pose_bone_to_segment(
    rig,
    bone_name: str,
    head_dst: Vector,
    tail_dst: Vector,
    *,
    snap_head: bool = True,
    scale_min: float = 0.78,
    scale_max: float = 1.28,
    uniform_scale: bool = False,
):
    """Poses one MPFB PoseBone in armature space so its axis aligns with `tail_dst - head_dst`
    using minimal-twist swing rotation and clamped axial (or uniform) length matching."""
    pb = rig.pose.bones.get(bone_name)
    if pb is None:
        return
    h_cur = pb.head.copy()
    t_cur = pb.tail.copy()
    vec_cur = t_cur - h_cur
    vec_dst = tail_dst - head_dst
    if vec_cur.length < 1e-5 or vec_dst.length < 1e-5:
        return

    q_swing = vec_cur.normalized().rotation_difference(vec_dst.normalized())
    r_cur = pb.matrix.to_quaternion().to_matrix()
    r_new = q_swing.to_matrix() @ r_cur

    rest_len = max(float(pb.bone.length), 1e-5)
    s_y = float(np.clip(vec_dst.length / rest_len, scale_min, scale_max))
    if uniform_scale:
        scale_mat = Matrix.Diagonal((s_y, s_y, s_y))
    else:
        scale_mat = Matrix.Diagonal((1.0, s_y, 1.0))

    m_new = (r_new @ scale_mat).to_4x4()
    m_new.translation = head_dst.copy() if snap_head else h_cur
    pb.matrix = m_new
    bpy.context.view_layer.update()


def _orthonormal_hand_frame(origin: Vector, fwd_pt: Vector, radial_pt: Vector, ulnar_pt: Vector) -> Matrix:
    """Builds a right-handed 3x3 basis `(fwd, radial, palm_normal)` for a hand."""
    fwd_raw = fwd_pt - origin
    if fwd_raw.length < 1e-6:
        return Matrix.Identity(3)
    fwd = fwd_raw.normalized()
    rad_raw = radial_pt - ulnar_pt
    rad_perp = rad_raw - fwd * rad_raw.dot(fwd)
    if rad_perp.length < 1e-6:
        # Select the cardinal axis least parallel to `fwd`
        axes = (Vector((1.0, 0.0, 0.0)), Vector((0.0, 1.0, 0.0)), Vector((0.0, 0.0, 1.0)))
        fallback = min(axes, key=lambda a: abs(a.dot(fwd)))
        rad_perp = fallback - fwd * fallback.dot(fwd)
    rad = rad_perp.normalized()
    nrm = fwd.cross(rad).normalized()
    rad = nrm.cross(fwd).normalized()
    return Matrix((fwd, rad, nrm)).transposed()


def _palm_inward_normal(
    origin,
    mid_pt,
    thumb_pt,
    pinky_pt,
    side: str,
    is_blender_space: bool = False,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Returns orthonormal `(fwd, rad, palm_in)` where `palm_in` points inward into the palm."""
    o = np.asarray(origin, dtype=np.float64)
    fwd = np.asarray(mid_pt, dtype=np.float64) - o
    fn = float(np.linalg.norm(fwd))
    fwd = (fwd / fn) if fn > 1e-6 else np.array([0.0, -1.0, 0.0], dtype=np.float64)
    rad = np.asarray(thumb_pt, dtype=np.float64) - np.asarray(pinky_pt, dtype=np.float64)
    rad = rad - fwd * float(np.dot(rad, fwd))
    rn = float(np.linalg.norm(rad))
    if rn < 1e-6:
        axes = np.eye(3, dtype=np.float64)
        fb = axes[int(np.argmin(np.abs(axes @ fwd)))]
        rad = fb - fwd * float(np.dot(fb, fwd))
        rn = float(np.linalg.norm(rad))
    rad = rad / max(rn, 1e-8)
    nrm = np.cross(fwd, rad)
    nn = float(np.linalg.norm(nrm))
    nrm = (nrm / nn) if nn > 1e-8 else np.array([1.0, 0.0, 0.0], dtype=np.float64)
    # In glTF (-X = left, +X = right), inward is +X for left and -X for right.
    # In Blender (+X = left, -X = right), inward is -X for left and +X for right.
    want_pos_x = (side == "l") if not is_blender_space else (side == "r")
    if (want_pos_x and nrm[0] < 0.0) or ((not want_pos_x) and nrm[0] > 0.0):
        nrm = -nrm
    return fwd, rad, nrm


def _bone_mesh_centroids_rig_local(
    basemesh,
    rig,
    bone_names: list[str],
    min_weight: float = 0.55,
) -> dict[str, Vector]:
    """Evaluates deformed `basemesh` vertices in `rig` local space and returns dominant-weight centroids."""
    want = set(bone_names)
    vg_to_name = {vg.index: vg.name for vg in basemesh.vertex_groups if vg.name in want}
    if not vg_to_name:
        return {}
    ev = basemesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    me = ev.to_mesh()
    xform = rig.matrix_world.inverted() @ ev.matrix_world
    accum: dict[str, list[Vector]] = {}
    for vtx in me.vertices:
        best_bn = None
        best_w = min_weight
        for g_el in vtx.groups:
            bn = vg_to_name.get(g_el.group)
            if bn is not None and g_el.weight > best_w:
                best_w = g_el.weight
                best_bn = bn
        if best_bn is not None:
            accum.setdefault(best_bn, []).append(xform @ vtx.co)
    ev.to_mesh_clear()
    out: dict[str, Vector] = {}
    for bn, pts in accum.items():
        s = Vector((0.0, 0.0, 0.0))
        for pt in pts:
            s += pt
        out[bn] = s / float(len(pts))
    return out


def fit_mpfb_rig_to_kotor_bind_pose(
    rig,
    basemesh,
    ref_b_ni: dict[str, int],
    ref_b_world: list[np.ndarray],
    prefix: str,
    is_female: bool,
    *,
    shoulder_cap_mm: float | None = None,
    arm_uniform_scale: str | None = None,
):
    """Articulated source-to-reference bind-pose fitting for MPFB2's `game_engine_with_breast` rig.

    Aligns pelvis, spine, clavicles, shoulders, elbows, wrists, 3D palm orientation, all 20
    digit joints, hips, knees, ankles, and feet to KOTOR's preserved retail skeleton while
    keeping `neck_01` and `head` locked at their exact eye-aligned world coordinates.
    """
    if shoulder_cap_mm is None:
        shoulder_cap_mm = 92.0 if is_female else 75.0
    if arm_uniform_scale is None:
        arm_uniform_scale = "auto" if is_female else "off"
    inv_rig = rig.matrix_world.inverted()

    def kpos(name: str) -> Vector | None:
        ni = ref_b_ni.get(name)
        if ni is None:
            return None
        return inv_rig @ gltf_to_blender_pos(ref_b_world[ni][:3, 3])

    bpy.context.view_layer.update()
    pbs = rig.pose.bones
    rig_s = max(float(rig.scale.x), 0.1)
    k_hh = kpos("headhook")

    # Lock `inherit_scale = 'NONE'` on `neck_01`/`head` so `spine_03` stretch never injects
    # scale/shear into the head, keeping eyes/lashes/brows/hair at 0.000 mm drift!
    for bn in ("neck_01", "head"):
        if bn in rig.data.bones:
            rig.data.bones[bn].inherit_scale = "NONE"

    # Snapshot exact eye-aligned neck/head transforms so head/eyes/hair never drift.
    orig_neck_mat = pbs["neck_01"].matrix.copy()
    orig_head_mat = pbs["head"].matrix.copy()
    orig_s3_tail = pbs["spine_03"].tail.copy()

    # 1. Align pelvis hip-socket midpoint to retail `(lthigh_g + rthigh_g) / 2`, then smoothly
    # compensate across spine_01 -> spine_02 -> spine_03 so neck_01/head remain 100% locked.
    k_lthigh, k_rthigh = kpos("lthigh_g"), kpos("rthigh_g")
    if k_lthigh is not None and k_rthigh is not None:
        mpfb_hip_mid = 0.5 * (pbs["thigh_l"].head + pbs["thigh_r"].head)
        kotor_hip_mid = 0.5 * (k_lthigh + k_rthigh)
        d_hip = kotor_hip_mid - mpfb_hip_mid
        # Clamp safety envelope in rig-local space so extreme custom recipes stay anatomical.
        d_hip = Vector(
            (
                float(np.clip(d_hip.x, -0.04, 0.04)),
                float(np.clip(d_hip.y, -0.09, 0.09)),
                float(np.clip(d_hip.z, -0.10, 0.10)),
            )
        )
        m_pelvis = pbs["pelvis"].matrix.copy()
        m_pelvis.translation = m_pelvis.translation + d_hip
        pbs["pelvis"].matrix = m_pelvis
        bpy.context.view_layer.update()

        # Smooth spine compensation from moved `spine_01.head` back to `orig_s3_tail`.
        s1_h = pbs["spine_01"].head.copy()
        l1 = max(float(pbs["spine_01"].bone.length), 1e-4)
        l2 = max(float(pbs["spine_02"].bone.length), 1e-4)
        l3 = max(float(pbs["spine_03"].bone.length), 1e-4)
        total_l = l1 + l2 + l3
        p_s2 = s1_h.lerp(orig_s3_tail, l1 / total_l)
        p_s3 = s1_h.lerp(orig_s3_tail, (l1 + l2) / total_l)
        _pose_bone_to_segment(rig, "spine_01", s1_h, p_s2, snap_head=True, scale_min=0.75, scale_max=1.25)
        _pose_bone_to_segment(rig, "spine_02", pbs["spine_01"].tail.copy(), p_s3, snap_head=True, scale_min=0.75, scale_max=1.25)
        _pose_bone_to_segment(rig, "spine_03", pbs["spine_02"].tail.copy(), orig_s3_tail, snap_head=True, scale_min=0.75, scale_max=1.25)

        pbs["neck_01"].matrix = orig_neck_mat
        bpy.context.view_layer.update()
        pbs["head"].matrix = orig_head_mat
        bpy.context.view_layer.update()

    # 2. Legs: thigh -> calf -> foot -> ball on each side
    for side in ("l", "r"):
        kt = kpos(f"{side}thigh_g")
        ks = kpos(f"{side}shin_g")
        kf = kpos(f"{side}foot_g")
        kft = kpos(f"{side}foott_g")
        if kt is not None and ks is not None:
            _pose_bone_to_segment(rig, f"thigh_{side}", kt, ks, snap_head=True, scale_min=0.78, scale_max=1.28)
        if ks is not None and kf is not None:
            _pose_bone_to_segment(
                rig, f"calf_{side}", pbs[f"thigh_{side}"].tail.copy(), kf, snap_head=True, scale_min=0.78, scale_max=1.28
            )
        if kf is not None and kft is not None:
            pb_foot = pbs.get(f"foot_{side}")
            if pb_foot is not None:
                # Keep MPFB2's natural flat-standing pitch/roll (0 deg sole tilt) and apply
                # ONLY horizontal Z-yaw to match KOTOR's ankle->toe heading so elevated KOTOR
                # ankle bones (e.g. male lfoot_g.y=+143mm) never pitch feet onto tippy-toes.
                m_h = Vector(
                    (
                        pb_foot.bone.tail_local.x - pb_foot.bone.head_local.x,
                        pb_foot.bone.tail_local.y - pb_foot.bone.head_local.y,
                        0.0,
                    )
                )
                k_h = Vector((kft.x - kf.x, kft.y - kf.y, 0.0))
                yaw_delta = 0.0
                if m_h.length > 1e-4 and k_h.length > 1e-4:
                    a_m = float(np.arctan2(m_h.y, m_h.x))
                    a_k = float(np.arctan2(k_h.y, k_h.x))
                    yaw_delta = ((a_k - a_m + np.pi) % (2.0 * np.pi)) - np.pi
                    yaw_delta = float(np.clip(yaw_delta, -np.radians(25.0), np.radians(25.0)))
                r_yaw = Matrix.Rotation(yaw_delta, 3, "Z")
                m_foot = (r_yaw @ pb_foot.bone.matrix_local.to_3x3()).to_4x4()
                m_foot.translation = pbs[f"calf_{side}"].tail.copy()
                pb_foot.matrix = m_foot
                bpy.context.view_layer.update()

                pb_ball = pbs.get(f"ball_{side}")
                if pb_ball is not None:
                    m_ball = (r_yaw @ pb_ball.bone.matrix_local.to_3x3()).to_4x4()
                    m_ball.translation = pb_foot.tail.copy()
                    pb_ball.matrix = m_ball
                    bpy.context.view_layer.update()

    # 3. Arms, 3D palm alignment (with split forearm pronation twist), and all 20 digits
    digit_map = (
        ("thumb", "thumbb_g", "thumbt_g"),
        ("index", "afngrb_g", "afngrt_g"),
        ("middle", "bfngrb_g", "bfngrt_g"),
        ("ring", "cfngrb_g", "cfngrt_g"),
        ("pinky", "dfngrb_g", "dfngrt_g"),
    )
    for side in ("l", "r"):
        kb = kpos(f"{side}bicep_g")
        kfa = kpos(f"{side}forearm_g")
        kh = kpos(f"{side}hand_g")
        kb_fit = kb
        sh_capped = False
        sh_drop_mm = 0.0
        max_sh_z_val = None
        if kb is not None and k_hh is not None and shoulder_cap_mm > 0.0:
            max_sh_z = float(k_hh.z) - ((shoulder_cap_mm * 0.001) / rig_s)
            max_sh_z_val = max_sh_z
            if float(kb.z) > max_sh_z:
                kb_fit = Vector((kb.x, kb.y, max_sh_z))
                sh_capped = True
                sh_drop_mm = (float(kb.z) - max_sh_z) * rig_s * 1000.0
        if arm_uniform_scale == "on":
            arm_uni = True
        elif arm_uniform_scale == "off":
            arm_uni = False
        else:
            arm_uni = not sh_capped
        print(
            f"[{prefix}:sh_fit:{side}] cap_mm={shoulder_cap_mm:.1f} sh_capped={sh_capped} "
            f"kb_z={(float(kb.z)*rig_s*1000.0 if kb is not None else -1.0):.1f}mm "
            f"max_sh_z={(max_sh_z_val*rig_s*1000.0 if max_sh_z_val is not None else -1.0):.1f}mm "
            f"drop={sh_drop_mm:.1f}mm arm_uni={arm_uni} (mode={arm_uniform_scale})",
            flush=True,
        )
        if kb_fit is not None:
            _pose_bone_to_segment(
                rig,
                f"clavicle_{side}",
                pbs[f"clavicle_{side}"].head.copy(),
                kb_fit,
                snap_head=False,
                scale_min=0.75,
                scale_max=1.30,
                uniform_scale=arm_uni,
            )
        if kb_fit is not None and kfa is not None:
            _pose_bone_to_segment(
                rig,
                f"upperarm_{side}",
                kb_fit,
                kfa,
                snap_head=True,
                scale_min=0.78,
                scale_max=1.30,
                uniform_scale=arm_uni,
            )
        if kfa is not None and kh is not None:
            _pose_bone_to_segment(
                rig,
                f"lowerarm_{side}",
                pbs[f"upperarm_{side}"].tail.copy(),
                kh,
                snap_head=True,
                scale_min=0.78,
                scale_max=1.30,
                uniform_scale=arm_uni,
            )

        # Align full 3D palm orientation (splitting forearm-axis twist 55% onto lowerarm to avoid wrist candy-wrap)
        k_mid = kpos(f"{side}bfngrb_g")
        k_thb = kpos(f"{side}thumbb_g")
        k_pnk = kpos(f"{side}dfngrb_g")
        if kh is not None and k_mid is not None and k_thb is not None and k_pnk is not None:
            b_kotor = _orthonormal_hand_frame(kh, k_mid, k_thb, k_pnk)
            b_mpfb = _orthonormal_hand_frame(
                pbs[f"hand_{side}"].head.copy(),
                pbs[f"middle_01_{side}"].head.copy(),
                pbs[f"thumb_01_{side}"].head.copy(),
                pbs[f"pinky_01_{side}"].head.copy(),
            )
            q_delta = (b_kotor @ b_mpfb.transposed()).to_quaternion()

            # Split pronation/supination twist across forearm (55%) and wrist/hand (45%)
            pb_la = pbs[f"lowerarm_{side}"]
            u_arm = (pb_la.tail - pb_la.head).normalized()
            twist_rad = _swing_twist_angle(q_delta, u_arm)
            if abs(twist_rad) > 1e-4:
                r_twist = Matrix.Rotation(0.55 * twist_rad, 3, u_arm)
                m_la = pb_la.matrix.copy()
                t_la = m_la.translation.copy()
                m_la_rot = r_twist @ m_la.to_3x3()
                m_la_new = m_la_rot.to_4x4()
                m_la_new.translation = t_la
                pb_la.matrix = m_la_new
                bpy.context.view_layer.update()

            # Recompute residual 3D hand rotation + uniform palm scale measured against rest-space palm length
            pb_h = pbs[f"hand_{side}"]
            pb_mid = pbs[f"middle_01_{side}"]
            b_mpfb2 = _orthonormal_hand_frame(
                pb_h.head.copy(),
                pb_mid.head.copy(),
                pbs[f"thumb_01_{side}"].head.copy(),
                pbs[f"pinky_01_{side}"].head.copy(),
            )
            r_hand_delta = b_kotor @ b_mpfb2.transposed()
            mpfb_palm_len = max((pb_mid.bone.head_local - pb_h.bone.head_local).length, 1e-4)
            kotor_palm_len = max((k_mid - kh).length, 1e-4)
            s_palm = float(np.clip(kotor_palm_len / mpfb_palm_len, 0.78, 1.25))

            r_h_cur = pb_h.matrix.to_quaternion().to_matrix()
            m_h_new = ((r_hand_delta @ r_h_cur) @ Matrix.Diagonal((s_palm, s_palm, s_palm))).to_4x4()
            m_h_new.translation = kh.copy()
            pb_h.matrix = m_h_new
            bpy.context.view_layer.update()

            # Center hand/knuckles dorsally so actual MPFB finger cylinders sit 5.5 mm dorsal of
            # KOTOR's knuckle plane (aligning the volar crease onto the single-joint pivot plane,
            # matching BioWare's retail hand offset so 70-99 deg flexion clears the palm).
            dorsal_hinge = 0.0055 / rig_s
            _, rad_k_np, palm_in_k_np = _palm_inward_normal(kh, k_mid, k_thb, k_pnk, side, is_blender_space=True)
            rad_k = Vector(rad_k_np.tolist())
            palm_in_k = Vector(palm_in_k_np.tolist())
            mid_cent = _bone_mesh_centroids_rig_local(basemesh, rig, [f"middle_01_{side}"])
            off_in = (
                float((mid_cent[f"middle_01_{side}"] - k_mid).dot(palm_in_k))
                if f"middle_01_{side}" in mid_cent
                else 0.0
            )
            shift_in = min(max(off_in, 0.0), 0.018) + dorsal_hinge
            m_shift = pb_h.matrix.copy()
            m_shift.translation = m_shift.translation - palm_in_k * shift_in
            pb_h.matrix = m_shift
            bpy.context.view_layer.update()
        else:
            dorsal_hinge = 0.0055 / rig_s
            rad_k = Vector((0.0, -1.0, 0.0))
            palm_in_k = Vector((-1.0 if side == "l" else 1.0, 0.0, 0.0))

        # Measure actual MPFB proximal finger mesh centroids in rig space before posing digits
        dig_cent_names = [f"{mpfb_dig}_01_{side}" for mpfb_dig, _, _ in digit_map]
        dig_cents = _bone_mesh_centroids_rig_local(basemesh, rig, dig_cent_names)

        # Fit all 5 finger chains with exact 2-segment alignment (`pb1 + pb2` spans `h_b -> h_t`,
        # `pb3` spans natural fingertip past `h_t`) and `uniform_scale=False` to preserve finger girth.
        for mpfb_dig, kb_suf, kt_suf in digit_map:
            kd_b = kpos(f"{side}{kb_suf}")
            kd_t = kpos(f"{side}{kt_suf}")
            if kd_b is None or kd_t is None:
                continue
            seg_vec = kd_t - kd_b
            if seg_vec.length < 1e-4:
                continue

            b1_name = f"{mpfb_dig}_01_{side}"
            b2_name = f"{mpfb_dig}_02_{side}"
            b3_name = f"{mpfb_dig}_03_{side}"
            pb1 = pbs.get(b1_name)
            pb2 = pbs.get(b2_name)
            pb3 = pbs.get(b3_name)
            if pb1 is None or pb2 is None or pb3 is None:
                continue

            # Perpendicular mesh-to-bone offset so the finger mesh cylinder aligns onto KOTOR's ray
            b1_axis_raw = pb1.tail - pb1.head
            v_perp = Vector((0.0, 0.0, 0.0))
            if b1_axis_raw.length > 1e-5 and b1_name in dig_cents:
                b1_axis = b1_axis_raw.normalized()
                v_raw = dig_cents[b1_name] - 0.5 * (pb1.head + pb1.tail)
                v_perp = v_raw - b1_axis * v_raw.dot(b1_axis)
                max_off = 0.012 / rig_s
                if v_perp.length > max_off:
                    v_perp = v_perp.normalized() * max_off

            if mpfb_dig == "thumb":
                # Keep smooth thenar palm attachment and apply palmar-radial opposition
                # so the flexed thumb clears the curled index finger instead of piercing it.
                h_b = pb1.head.lerp(
                    kd_b - 0.5 * v_perp + rad_k * (0.005 / rig_s) + palm_in_k * (0.005 / rig_s),
                    0.80,
                )
                # The smaller female hand needs less abduction to clear the curled
                # index. Excess radial reach swings medially into the hip in run.
                radial, palmar = (0.003, 0.009) if is_female else (0.016, 0.012)
                h_t = kd_t - 0.5 * v_perp + (rad_k * radial + palm_in_k * palmar) / rig_s
            else:
                h_b = kd_b - v_perp - palm_in_k * dorsal_hinge
                h_t = kd_t - v_perp - palm_in_k * dorsal_hinge
                if is_female and mpfb_dig == "pinky":
                    # The short palm ends inside the retail pinky knuckle. Ease the
                    # root back toward its metacarpal without shifting the tip pivot.
                    h_b = h_b.lerp(pb1.head, 0.32)

            span_vec = h_t - h_b
            seg_len = span_vec.length
            if seg_len < 1e-4:
                continue
            u_dig = span_vec / seg_len

            L1 = max(float(pb1.bone.length), 1e-5)
            L2 = max(float(pb2.bone.length), 1e-5)
            L3 = max(float(pb3.bone.length), 1e-5)
            frac1 = L1 / (L1 + L2)
            p_mid = h_b + u_dig * (seg_len * frac1)

            _pose_bone_to_segment(
                rig, b1_name, h_b, p_mid, snap_head=True, scale_min=0.68, scale_max=1.42, uniform_scale=False
            )
            _pose_bone_to_segment(
                rig,
                b2_name,
                pb1.tail.copy(),
                h_t,
                snap_head=True,
                scale_min=0.68,
                scale_max=1.42,
                uniform_scale=False,
            )

            if mpfb_dig == "thumb":
                lo, hi = (0.019, 0.020) if is_female else (0.022, 0.028)
                l3_target = float(np.clip(L3, lo / rig_s, hi / rig_s))
            else:
                l3_target = float(np.clip(L3 * 1.05, 0.020 / rig_s, 0.030 / rig_s))
            _pose_bone_to_segment(
                rig,
                b3_name,
                pb2.tail.copy(),
                pb2.tail + u_dig * l3_target,
                snap_head=True,
                scale_min=0.65,
                scale_max=1.35,
                uniform_scale=False,
            )

    # Re-lock neck_01 and head at the very end so head vertices remain 100% locked to eye/hair attachments.
    pbs["neck_01"].matrix = orig_neck_mat
    bpy.context.view_layer.update()
    pbs["head"].matrix = orig_head_mat
    bpy.context.view_layer.update()

    # Diagnostic readout of final joint fit accuracy in mm (world glTF space)
    mw = rig.matrix_world
    print(f"[{prefix}:rig_fit] rig.scale={[round(x,3) for x in rig.scale]}", flush=True)
    checks = [
        ("lhand", "hand_l", "lhand_g"),
        ("rhand", "hand_r", "rhand_g"),
        ("lforearm", "lowerarm_l", "lforearm_g"),
        ("rforearm", "lowerarm_r", "rforearm_g"),
        ("lthigh", "thigh_l", "lthigh_g"),
        ("rthigh", "thigh_r", "rthigh_g"),
        ("lshin", "calf_l", "lshin_g"),
        ("rshin", "calf_r", "rshin_g"),
        ("lfoot", "foot_l", "lfoot_g"),
        ("rfoot", "foot_r", "rfoot_g"),
        ("l_idx_b", "index_01_l", "lafngrb_g"),
        ("r_idx_b", "index_01_r", "rafngrb_g"),
        ("l_idx_t", "index_03_l", "lafngrt_g"),
        ("r_idx_t", "index_03_r", "rafngrt_g"),
        ("l_mid_t", "middle_03_l", "lbfngrt_g"),
        ("r_mid_t", "middle_03_r", "rbfngrt_g"),
        ("l_rng_t", "ring_03_l", "lcfngrt_g"),
        ("r_rng_t", "ring_03_r", "rcfngrt_g"),
        ("l_thb_t", "thumb_03_l", "lthumbt_g"),
        ("r_thb_t", "thumb_03_r", "rthumbt_g"),
    ]
    errs = []
    for label, mpfb_b, kotor_b in checks:
        pb = pbs.get(mpfb_b)
        ni = ref_b_ni.get(kotor_b)
        if pb is not None and ni is not None:
            p_m = np.array(blender_to_gltf_pos(mw @ pb.head), dtype=np.float64)
            p_k = ref_b_world[ni][:3, 3].astype(np.float64)
            errs.append(f"{label}={np.linalg.norm(p_m - p_k) * 1000.0:.1f}mm")
    print(f"[{prefix}:rig_fit] joint errors: " + ", ".join(errs), flush=True)


# Semantic mapping from MPFB2 `game_engine_with_breast` bone groups to KOTOR body bones.
MPFB_TO_KOTOR_BODY: dict[str, str] = {
    "pelvis": "pelvis_g",
    "spine_01": "torso_g",
    "spine_02": "torsoupr_g",
    "spine_03": "torsoupr_g",
    "neck_01": "torsoupr_g",
    "head": "torsoupr_g",
    "breast_l": "breastbone",
    "breast_r": "breastbone",
    "clavicle_l": "lcollar_g",
    "clavicle_r": "rcollar_g",
    "upperarm_l": "lbicep_g",
    "upperarm_r": "rbicep_g",
    "lowerarm_l": "lforearm_g",
    "lowerarm_r": "rforearm_g",
    "hand_l": "lhand_g",
    "hand_r": "rhand_g",
    "thumb_01_l": "lthumbb_g",
    "thumb_02_l": "lthumbt_g",
    "thumb_03_l": "lthumbt_g",
    "thumb_01_r": "rthumbb_g",
    "thumb_02_r": "rthumbt_g",
    "thumb_03_r": "rthumbt_g",
    "index_01_l": "lafngrb_g",
    "index_02_l": "lafngrt_g",
    "index_03_l": "lafngrt_g",
    "index_01_r": "rafngrb_g",
    "index_02_r": "rafngrt_g",
    "index_03_r": "rafngrt_g",
    "middle_01_l": "lbfngrb_g",
    "middle_02_l": "lbfngrt_g",
    "middle_03_l": "lbfngrt_g",
    "middle_01_r": "rbfngrb_g",
    "middle_02_r": "rbfngrt_g",
    "middle_03_r": "rbfngrt_g",
    "ring_01_l": "lcfngrb_g",
    "ring_02_l": "lcfngrt_g",
    "ring_03_l": "lcfngrt_g",
    "ring_01_r": "rcfngrb_g",
    "ring_02_r": "rcfngrt_g",
    "ring_03_r": "rcfngrt_g",
    "pinky_01_l": "ldfngrb_g",
    "pinky_02_l": "ldfngrt_g",
    "pinky_03_l": "ldfngrt_g",
    "pinky_01_r": "rdfngrb_g",
    "pinky_02_r": "rdfngrt_g",
    "pinky_03_r": "rdfngrt_g",
    "thigh_l": "lthigh_g",
    "thigh_r": "rthigh_g",
    "calf_l": "lshin_g",
    "calf_r": "rshin_g",
    "foot_l": "lfoot_g",
    "foot_r": "rfoot_g",
    "ball_l": "lfoott_g",
    "ball_r": "rfoott_g",
}


def _anatomical_zone_of_mpfb(wd: dict[str, float]) -> str:
    """Classifies a vertex into an isolated anatomical zone so smoothing never bleeds across
    separate fingers, opposite legs, or hand-to-body boundaries."""
    if not wd:
        return "core"
    dom = max(wd.items(), key=lambda kv: kv[1])[0]
    for side in ("l", "r"):
        for dig in ("thumb", "index", "middle", "ring", "pinky"):
            if dom.startswith(f"{dig}_") and dom.endswith(f"_{side}"):
                return f"{side}_{dig}"
        if dom == f"hand_{side}":
            return f"{side}_hand"
        if dom in (f"lowerarm_{side}", f"upperarm_{side}", f"clavicle_{side}"):
            return f"{side}_arm"
        if dom in (f"thigh_{side}", f"calf_{side}", f"foot_{side}", f"ball_{side}"):
            return f"{side}_leg"
    return "core"


def _allowed_bones_for_zone(zone: str, x_gltf: float) -> set[str] | None:
    """Returns the allowed KOTOR bone-name whitelist for smoothing/cleanup in `zone`."""
    if zone.startswith(("l_", "r_")):
        side = zone[0]
        kind = zone[2:]
        if kind == "thumb":
            return {f"{side}hand_g", f"{side}thumbb_g", f"{side}thumbt_g"}
        if kind == "index":
            return {f"{side}hand_g", f"{side}afngrb_g", f"{side}afngrt_g"}
        if kind == "middle":
            return {f"{side}hand_g", f"{side}bfngrb_g", f"{side}bfngrt_g"}
        if kind == "ring":
            return {f"{side}hand_g", f"{side}cfngrb_g", f"{side}cfngrt_g"}
        if kind == "pinky":
            return {f"{side}hand_g", f"{side}dfngrb_g", f"{side}dfngrt_g"}
        if kind == "hand":
            return {
                f"{side}forearm_g",
                f"{side}hand_g",
                f"{side}thumbb_g",
                f"{side}thumbt_g",
                f"{side}afngrb_g",
                f"{side}bfngrb_g",
                f"{side}cfngrb_g",
                f"{side}dfngrb_g",
            }
        if kind == "arm":
            return {
                "torsoupr_g",
                "breastbone",
                f"{side}collar_g",
                f"{side}bicep_g",
                f"{side}bicepl_g",
                f"{side}forearm_g",
                f"{side}hand_g",
            }
        if kind == "leg":
            # Strictly forbid opposite-leg leakage!
            return {"pelvis_g", "torso_g", f"{side}thigh_g", f"{side}shin_g", f"{side}foot_g", f"{side}foott_g"}
    # Core (pelvis/torso/chest): forbid hands/digits, forbid dual-thigh, and lock midline `|x| <= 8 mm`
    allowed = {
        "pelvis_g",
        "torso_g",
        "torsoupr_g",
        "breastbone",
        "lcollar_g",
        "rcollar_g",
        "lbicep_g",
        "rbicep_g",
    }
    if x_gltf < -0.008:
        allowed.add("lthigh_g")
    elif x_gltf > 0.008:
        allowed.add("rthigh_g")
    return allowed


def ground_feet_to_floor(
    Vw_b: np.ndarray,
    Nw_b: np.ndarray,
    T_b: np.ndarray,
    VI_b: np.ndarray,
    orig_vweights: dict[int, dict[str, float]],
    ref_b_ni: dict[str, int],
    ref_b_world: list[np.ndarray],
    prefix: str,
    target_sole_y: float = 0.0,
) -> None:
    """Shifts each foot's plantar surface cleanly onto `y = target_sole_y` after articulated
    posing & subdivision, with a smooth Hermite taper up the lower calf while leaving the
    preserved KOTOR skeleton, head vertices, and neck seam 100% untouched."""
    del Nw_b, T_b  # vertical taper < 3 deg slope change; keep signature uniform
    uniq_vis = sorted(set(int(v) for v in VI_b))
    vi_pos: dict[int, np.ndarray] = {}
    for i, vi in enumerate(VI_b):
        vi_i = int(vi)
        if vi_i not in vi_pos:
            vi_pos[vi_i] = Vw_b[i].astype(np.float64)

    dy_by_vi: dict[int, float] = {}
    logs = []
    for side in ("l", "r"):
        foot_bn = f"foot_{side}"
        ball_bn = f"ball_{side}"
        calf_bn = f"calf_{side}"
        k_foot = f"{side}foot_g"
        k_shin = f"{side}shin_g"
        if k_foot not in ref_b_ni or k_shin not in ref_b_ni:
            continue
        ankle_y = float(ref_b_world[ref_b_ni[k_foot]][1, 3])
        knee_y = float(ref_b_world[ref_b_ni[k_shin]][1, 3])
        y_lo = ankle_y + 0.010
        y_hi = min(knee_y - 0.040, ankle_y + 0.240)
        if y_hi <= y_lo + 1e-4:
            continue

        side_leg_vis = []
        foot_vis = []
        for vi in uniq_vis:
            p = vi_pos[vi]
            if side == "l" and p[0] >= 0.02:
                continue
            if side == "r" and p[0] <= -0.02:
                continue
            if p[1] >= knee_y:
                continue
            wd = orig_vweights.get(vi, {})
            w_fb = wd.get(foot_bn, 0.0) + wd.get(ball_bn, 0.0)
            w_leg = w_fb + wd.get(calf_bn, 0.0)
            if w_leg > 0.35:
                side_leg_vis.append(vi)
                if w_fb > 0.50:
                    foot_vis.append(vi)

        if not side_leg_vis:
            continue
        if not foot_vis:
            foot_vis = side_leg_vis

        sole_before = min(float(vi_pos[vi][1]) for vi in foot_vis)
        dy = float(np.clip(target_sole_y - sole_before, -0.08, 0.08))
        for vi in side_leg_vis:
            y = float(vi_pos[vi][1])
            if y >= y_hi:
                continue
            if y <= y_lo:
                blend = 1.0
            else:
                t = (y - y_lo) / (y_hi - y_lo)
                blend = 1.0 - (t * t * (3.0 - 2.0 * t))
            dy_by_vi[vi] = dy_by_vi.get(vi, 0.0) + dy * blend
        sole_after = min(float(vi_pos[vi][1]) + dy_by_vi.get(vi, 0.0) for vi in foot_vis)
        logs.append(f"{side.upper()}_sole={sole_before * 1000.0:+.2f}->{sole_after * 1000.0:+.2f}mm")

    if dy_by_vi:
        for i, vi in enumerate(VI_b):
            d = dy_by_vi.get(int(vi), 0.0)
            if d != 0.0:
                Vw_b[i, 1] += d
    if logs:
        print(f"[{prefix}:grounding] " + ", ".join(logs), flush=True)


def map_mpfb_native_body_weights(
    Vw_b: np.ndarray,
    T_b: np.ndarray,
    VI_b: np.ndarray,
    orig_vweights: dict[int, dict[str, float]],
    ref_b_ni: dict[str, int],
    ref_b_world: list[np.ndarray],
    b_j2l: dict[int, int],
    smooth_iters: int = 5,
    smooth_alpha: float = 0.40,
    *,
    hip_y: float,
) -> tuple[np.ndarray, np.ndarray]:
    """Maps MPFB2's native `game_engine_with_breast` anatomical weights directly to KOTOR's
    skeleton on the welded topology (`orig_vi`):
      - Splits each finger's MPFB phalanx weights cleanly across KOTOR's actual `*fngrb_g` ->
        `*fngrt_g` pivot coordinate (preventing see-saw foldovers behind the distal hinge!).
      - Anchors interdigital finger webbing cleanly to `{side}hand_g` (preventing cross-finger
        web tearing when adjacent fingers curl independently!).
      - Splits `upperarm` smoothly between `*bicep_g` and `*bicepl_g`.
      - Enforces strict anatomical zone isolation (zero opposite-leg / cross-digit / hand-body
        contamination) and runs constrained welded Laplacian smoothing before top-4 normalization."""
    # Precompute upper-arm bicep -> forearm segments for smooth bicep_g / bicepl_g split
    bicep_seg: dict[str, tuple[np.ndarray, np.ndarray, float]] = {}
    for side in ("l", "r"):
        if f"{side}bicep_g" in ref_b_ni and f"{side}bicepl_g" in ref_b_ni and f"{side}forearm_g" in ref_b_ni:
            p0 = ref_b_world[ref_b_ni[f"{side}bicep_g"]][:3, 3].astype(np.float64)
            p1 = ref_b_world[ref_b_ni[f"{side}forearm_g"]][:3, 3].astype(np.float64)
            d = p1 - p0
            d2 = float(np.dot(d, d))
            if d2 > 1e-6:
                bicep_seg[side] = (p0, d, d2)

    # Precompute retail KOTOR digit pivot axes `(p_base, p_tip, unit_axis, seg_len)` so each
    # finger's proximal/distal weight transition sits directly on KOTOR's actual `*_t_g` pivot!
    digit_defs = (
        ("thumb", "thumbb_g", "thumbt_g"),
        ("index", "afngrb_g", "afngrt_g"),
        ("middle", "bfngrb_g", "bfngrt_g"),
        ("ring", "cfngrb_g", "cfngrt_g"),
        ("pinky", "dfngrb_g", "dfngrt_g"),
    )
    digit_axes: dict[tuple[str, str], tuple[np.ndarray, np.ndarray, np.ndarray, float, str, str]] = {}
    for side in ("l", "r"):
        for dig, b_suf, t_suf in digit_defs:
            bn_b = f"{side}{b_suf}"
            bn_t = f"{side}{t_suf}"
            if bn_b in ref_b_ni and bn_t in ref_b_ni:
                pb = ref_b_world[ref_b_ni[bn_b]][:3, 3].astype(np.float64)
                pt = ref_b_world[ref_b_ni[bn_t]][:3, 3].astype(np.float64)
                v = pt - pb
                ln = float(np.linalg.norm(v))
                if ln > 1e-4:
                    digit_axes[(side, dig)] = (pb, pt, v / ln, ln, bn_b, bn_t)

    # Precompute retail KOTOR ball-of-foot pivot positions so the `foot_g` -> `foott_g` hinge blends
    # gently across ~32 mm instead of MPFB's sharp 2-edge toe cliff.
    foot_pivots: dict[str, np.ndarray] = {}
    for side in ("l", "r"):
        bn_ft = f"{side}foott_g"
        if bn_ft in ref_b_ni:
            foot_pivots[side] = ref_b_world[ref_b_ni[bn_ft]][:3, 3].astype(np.float64)

    pelvis_y = (
        float(ref_b_world[ref_b_ni["pelvis_g"]][1, 3])
        if "pelvis_g" in ref_b_ni
        else 1.05
    )

    # Collect unique welded vertex positions (one representative per `orig_vi`)
    uniq_vis = sorted(set(int(v) for v in VI_b))
    vi_pos: dict[int, np.ndarray] = {}
    for i, vi in enumerate(VI_b):
        vi_i = int(vi)
        if vi_i not in vi_pos:
            vi_pos[vi_i] = Vw_b[i].astype(np.float64)

    # Build welded adjacency graph over `orig_vi` with inverse-squared-rest-edge-length weights
    # so sub-millimeter interdigital web edges and tight crease loops equalize smoothly without
    # creating steep per-mm influence cliffs.
    adj: dict[int, set[int]] = {vi: set() for vi in uniq_vis}
    for a, b, c in T_b:
        va, vb, vc = int(VI_b[a]), int(VI_b[b]), int(VI_b[c])
        if va != vb:
            adj[va].add(vb)
            adj[vb].add(va)
        if vb != vc:
            adj[vb].add(vc)
            adj[vc].add(vb)
        if vc != va:
            adj[vc].add(va)
            adj[va].add(vc)

    adj_weighted: dict[int, list[tuple[int, float]]] = {}
    for vi in uniq_vis:
        p0 = vi_pos[vi]
        adj_weighted[vi] = [
            (nb, 1.0 / (max(float(np.linalg.norm(vi_pos[nb] - p0) * 1000.0), 0.35) ** 2))
            for nb in adj[vi]
        ]

    zone_by_vi: dict[int, str] = {vi: _anatomical_zone_of_mpfb(orig_vweights.get(vi, {})) for vi in uniq_vis}

    # Adjacent-finger pairs (only permitted to share proximal `*_b_g` weights inside the interdigital
    # web saddle `d_base < 20 mm`, where adjacent fingers curl together within ~6-8 mm rather than
    # shearing 22+ mm against the stationary palm!).
    adj_digit_bones: dict[tuple[str, str], tuple[str, ...]] = {}
    for side in ("l", "r"):
        adj_digit_bones[(side, "index")] = (f"{side}bfngrb_g",)
        adj_digit_bones[(side, "middle")] = (f"{side}afngrb_g", f"{side}cfngrb_g")
        adj_digit_bones[(side, "ring")] = (f"{side}bfngrb_g", f"{side}dfngrb_g")
        adj_digit_bones[(side, "pinky")] = (f"{side}cfngrb_g",)

    adj_digit_pairs = {
        ("index", "middle"),
        ("middle", "index"),
        ("middle", "ring"),
        ("ring", "middle"),
        ("ring", "pinky"),
        ("pinky", "ring"),
    }
    digit_zone_set = {f"{s}_{d}" for s in ("l", "r") for d, _, _ in digit_defs}

    # Precompute inward palm normal per side in glTF world space for volar-biased hinge blends
    palm_in_gltf: dict[str, np.ndarray] = {}
    for side in ("l", "r"):
        req = (f"{side}hand_g", f"{side}bfngrb_g", f"{side}thumbb_g", f"{side}dfngrb_g")
        if all(r in ref_b_ni for r in req):
            _, _, p_in = _palm_inward_normal(
                ref_b_world[ref_b_ni[req[0]]][:3, 3],
                ref_b_world[ref_b_ni[req[1]]][:3, 3],
                ref_b_world[ref_b_ni[req[2]]][:3, 3],
                ref_b_world[ref_b_ni[req[3]]][:3, 3],
                side,
                is_blender_space=False,
            )
            palm_in_gltf[side] = p_in
        else:
            palm_in_gltf[side] = np.array([1.0 if side == "l" else -1.0, 0.0, 0.0], dtype=np.float64)

    def _digit_in_dir(side: str, u_dig: np.ndarray) -> np.ndarray:
        """Inward palmar normal projected perpendicular to a digit's own axis so curved
        fingers (where `dot(pt - pb, palm_in)` reaches +17..+18 mm!) stay correctly split
        into dorsal (<= 0) vs volar (> 0) at BOTH the knuckle (`pb`) and PIP (`pt`)."""
        p_in = palm_in_gltf[side]
        d_in = p_in - u_dig * float(np.dot(p_in, u_dig))
        dn = float(np.linalg.norm(d_in))
        return (d_in / dn) if dn > 1e-6 else p_in

    kotor_by_vi: dict[int, dict[str, float]] = {}
    allowed_by_vi: dict[int, set[str]] = {}
    is_web_prox: dict[int, bool] = {}
    has_breastbone = "breastbone" in ref_b_ni and ref_b_ni["breastbone"] in b_j2l

    for vi in uniq_vis:
        raw_mpfb = orig_vweights.get(vi, {})
        zone = zone_by_vi[vi]
        p = vi_pos[vi]
        allowed = set(_allowed_bones_for_zone(zone, float(p[0])))
        # Strictly forbid opposite-side thigh and midline thigh (|x| <= 8 mm) below pelvis
        if float(p[1]) < pelvis_y + 0.04:
            if abs(float(p[0])) <= 0.008:
                allowed.discard("lthigh_g")
                allowed.discard("rthigh_g")
            elif float(p[0]) < 0.0:
                allowed.discard("rthigh_g")
            else:
                allowed.discard("lthigh_g")
        web_ok = False
        # Permit gentle interdigital web sharing ONLY proximal to the web saddle (`d_base < 20 mm`)
        if zone.startswith(("l_", "r_")) and zone[2:] in ("index", "middle", "ring", "pinky"):
            side, dig = zone[0], zone[2:]
            ax_z = digit_axes.get((side, dig))
            if ax_z is not None:
                d_b_z = float(np.dot(p - ax_z[0], ax_z[2]))
                d_t_z = float(np.dot(p - ax_z[1], ax_z[2]))
                d_in_z = _digit_in_dir(side, ax_z[2])
                v_palmar_bz = float(np.dot(p - ax_z[0], d_in_z))
                v_palmar_tz = float(np.dot(p - ax_z[1], d_in_z))
                behind_tol_b = -0.006 if v_palmar_bz <= 0.0 else -0.001
                behind_tol_t = -0.006 if v_palmar_tz <= 0.0 else -0.001
                if behind_tol_b <= d_b_z < 0.020:
                    web_ok = True
                    for nb_bn in adj_digit_bones.get((side, dig), ()):
                        allowed.add(nb_bn)
                # Strict zero-see-saw pivot locks so smoothing never bleeds 80-99 deg hinges behind pivots
                if d_b_z < behind_tol_b:
                    allowed.discard(ax_z[4])
                    allowed.discard(ax_z[5])
                    for nb_bn in adj_digit_bones.get((side, dig), ()):
                        allowed.discard(nb_bn)
                elif d_t_z < behind_tol_t:
                    allowed.discard(ax_z[5])
        elif zone in ("l_hand", "r_hand", "l_thumb", "r_thumb"):
            side = zone[0]
            for dig, b_suf, t_suf in digit_defs:
                if dig != "thumb" and zone.endswith("_thumb"):
                    continue
                ax_z = digit_axes.get((side, dig))
                if ax_z is not None:
                    # The thumb uses the same symmetric blend on both sides of the thenar web.
                    behind_tol_b = -0.006
                    if dig == "thumb":
                        if float(np.dot(p - ax_z[1], ax_z[2])) < -0.006:
                            allowed.discard(ax_z[5])
                    elif float(np.dot(p - ax_z[0], _digit_in_dir(side, ax_z[2]))) > 0.0:
                        behind_tol_b = -0.001
                    if float(np.dot(p - ax_z[0], ax_z[2])) < behind_tol_b:
                        allowed.discard(f"{side}{b_suf}")
                        allowed.discard(f"{side}{t_suf}")
        is_web_prox[vi] = web_ok
        allowed_by_vi[vi] = allowed

        # Aggregate per-digit total weight and per-foot total weight so hinges sit right on KOTOR pivots
        dig_total: dict[tuple[str, str], float] = {}
        foot_total: dict[str, float] = {}
        acc: dict[str, float] = {}
        for mpfb_name, w in raw_mpfb.items():
            if w <= 1e-6:
                continue
            matched_dig = False
            for side in ("l", "r"):
                if mpfb_name.endswith(f"_{side}"):
                    for dig, _, _ in digit_defs:
                        if mpfb_name.startswith(f"{dig}_"):
                            dig_total[(side, dig)] = dig_total.get((side, dig), 0.0) + w
                            matched_dig = True
                            break
                if matched_dig:
                    break
            if matched_dig:
                continue

            if mpfb_name in ("foot_l", "ball_l", "foot_r", "ball_r"):
                side = mpfb_name[-1]
                foot_total[side] = foot_total.get(side, 0.0) + w
                continue

            target = MPFB_TO_KOTOR_BODY.get(mpfb_name)
            if target is None:
                continue
            if target == "breastbone" and not has_breastbone:
                target = "torsoupr_g"
            if mpfb_name in ("upperarm_l", "upperarm_r"):
                side = mpfb_name[-1]
                seg = bicep_seg.get(side)
                if seg is not None:
                    p0, d, d2 = seg
                    t = float(np.clip(np.dot(p - p0, d) / d2, 0.0, 1.0))
                    u = float(np.clip((t - 0.35) / 0.50, 0.0, 1.0))
                    bicepl_frac = u * u * (3.0 - 2.0 * u)
                    acc[f"{side}bicep_g"] = acc.get(f"{side}bicep_g", 0.0) + w * (1.0 - bicepl_frac)
                    acc[f"{side}bicepl_g"] = acc.get(f"{side}bicepl_g", 0.0) + w * bicepl_frac
                    continue
            acc[target] = acc.get(target, 0.0) + w

        # Smooth ball-of-foot hinge centered right on KOTOR's `lfoott_g`/`rfoott_g` pivot (-Z is forward)
        for side, w_ft in foot_total.items():
            fp = foot_pivots.get(side)
            if fp is not None:
                d_fwd = float(fp[2] - p[2])
                u_toe = float(np.clip((d_fwd + 0.016) / 0.032, 0.0, 1.0))
                toe_share = u_toe * u_toe * (3.0 - 2.0 * u_toe)
                acc[f"{side}foot_g"] = acc.get(f"{side}foot_g", 0.0) + w_ft * (1.0 - toe_share)
                acc[f"{side}foott_g"] = acc.get(f"{side}foott_g", 0.0) + w_ft * toe_share
            else:
                acc[f"{side}foot_g"] = acc.get(f"{side}foot_g", 0.0) + w_ft

        # Assign digit weights with volar-biased crease blends right at KOTOR's fitted 3D pivots:
        # dorsal/outer stretch side stays wider & smooth; volar/inner fold side stays crisp & never
        # leaks backward behind the 80-99 deg hinge (zero see-saw palm/phalanx foldovers!).
        for (side, dig), w_d in dig_total.items():
            ax = digit_axes.get((side, dig))
            if ax is None:
                acc[f"{side}hand_g"] = acc.get(f"{side}hand_g", 0.0) + w_d
                continue
            pb, pt, u_dig, ln, bn_b, bn_t = ax
            d_base = float(np.dot(p - pb, u_dig))
            d_tip = float(np.dot(p - pt, u_dig))

            if dig == "thumb":
                u_k = float(np.clip((d_base + 0.006) / 0.024, 0.0, 1.0))
                u_t = float(np.clip((d_tip + 0.006) / 0.024, 0.0, 1.0))
            else:
                d_in = _digit_in_dir(side, u_dig)
                v_palmar_b = float(np.dot(p - pb, d_in))
                v_palmar_t = float(np.dot(p - pt, d_in))
                vp_bt = float(np.clip((v_palmar_b + 0.004) / 0.008, 0.0, 1.0))
                vp_bb = vp_bt * vp_bt * (3.0 - 2.0 * vp_bt)
                vp_tt = float(np.clip((v_palmar_t + 0.004) / 0.008, 0.0, 1.0))
                vp_tb = vp_tt * vp_tt * (3.0 - 2.0 * vp_tt)

                uk_dorsal = float(np.clip((d_base + 0.006) / 0.026, 0.0, 1.0))
                uk_volar = float(np.clip(d_base / 0.008, 0.0, 1.0))
                ut_dorsal = float(np.clip((d_tip + 0.006) / 0.026, 0.0, 1.0))
                ut_volar = float(np.clip(d_tip / 0.007, 0.0, 1.0))

                u_k = uk_dorsal * (1.0 - vp_bb) + uk_volar * vp_bb
                u_t = ut_dorsal * (1.0 - vp_tb) + ut_volar * vp_tb

            finger_share = u_k * u_k * (3.0 - 2.0 * u_k)
            distal_share = u_t * u_t * (3.0 - 2.0 * u_t)

            acc[f"{side}hand_g"] = acc.get(f"{side}hand_g", 0.0) + w_d * (1.0 - finger_share)
            acc[bn_b] = acc.get(bn_b, 0.0) + w_d * finger_share * (1.0 - distal_share)
            acc[bn_t] = acc.get(bn_t, 0.0) + w_d * finger_share * distal_share

        # Eliminate left+right thigh cross-tugging right at the crotch midline (`|x| < 56 mm`)
        # before smoothing so the transition tapers gently from 0% thigh at `|x| <= 8 mm` without a cliff.
        if float(p[1]) < pelvis_y + 0.04 and abs(float(p[0])) < 0.056:
            ax_x = abs(float(p[0]))
            u_mid = float(np.clip((ax_x - 0.008) / 0.048, 0.0, 1.0))
            thigh_keep = u_mid * u_mid * (3.0 - 2.0 * u_mid)
            for th_bn in ("lthigh_g", "rthigh_g"):
                w_th = acc.get(th_bn, 0.0)
                if w_th > 0.0:
                    same_side = (th_bn == "lthigh_g" and p[0] < 0.0) or (th_bn == "rthigh_g" and p[0] > 0.0)
                    kept = w_th * thigh_keep if same_side else 0.0
                    acc["pelvis_g"] = acc.get("pelvis_g", 0.0) + (w_th - kept)
                    acc[th_bn] = kept

        # Enforce strict anatomical zone isolation (zero opposite-leg / cross-digit leakage)
        filtered = {
            bn: w
            for bn, w in acc.items()
            if w > 1e-6 and bn in ref_b_ni and ref_b_ni[bn] in b_j2l and bn in allowed
        }
        if not filtered:
            # Missing source groups must still respect the zone and pivot exclusions.
            candidates = [bn for bn in allowed if bn in ref_b_ni and ref_b_ni[bn] in b_j2l]
            if not candidates:
                raise ValueError(f"No valid skin joint for vertex {vi} in {zone}")
            nearest = min(candidates, key=lambda bn: (np.linalg.norm(p - ref_b_world[ref_b_ni[bn]][:3, 3]), bn))
            filtered = {nearest: 1.0}
        s = sum(filtered.values())
        wmap = {bn: w / s for bn, w in filtered.items()}
        kotor_by_vi[vi] = wmap

    # Anatomically-isolated inverse-squared-rest-edge-length smoothing on welded topology.
    # Fixes stale `zone` bug and permits proximal interdigital web smoothing between adjacent
    # non-thumb fingers while keeping distal shafts, thumbs, and L/R legs strictly isolated.
    def _ok_smooth_pair(z_a: str, z_b: str, vi_a: int, vi_b: int) -> bool:
        if z_a == z_b:
            return True
        pair = {z_a, z_b}
        if (
            pair == {"core", "l_leg"}
            or pair == {"core", "r_leg"}
            or pair == {"core", "l_arm"}
            or pair == {"core", "r_arm"}
            or pair == {"l_arm", "l_hand"}
            or pair == {"r_arm", "r_hand"}
            or (z_a == "l_hand" and z_b.startswith("l_"))
            or (z_b == "l_hand" and z_a.startswith("l_"))
            or (z_a == "r_hand" and z_b.startswith("r_"))
            or (z_b == "r_hand" and z_a.startswith("r_"))
        ):
            return True
        if (
            z_a in digit_zone_set
            and z_b in digit_zone_set
            and z_a[0] == z_b[0]
            and (z_a[2:], z_b[2:]) in adj_digit_pairs
            and (is_web_prox.get(vi_a, False) or is_web_prox.get(vi_b, False))
        ):
            return True
        return False

    def _run_smooth_pass(target_vis: list[int], iters: int, alpha: float) -> None:
        nonlocal kotor_by_vi
        for _ in range(iters):
            next_w = dict(kotor_by_vi)
            for vi in target_vis:
                zone = zone_by_vi[vi]
                cur = kotor_by_vi[vi]
                nbs = adj_weighted[vi]
                if not nbs:
                    continue
                allowed = allowed_by_vi[vi]
                nb_acc: dict[str, float] = {}
                w_total = 0.0
                for nb, w_edge in nbs:
                    if not _ok_smooth_pair(zone, zone_by_vi[nb], vi, nb):
                        continue
                    w_nb_dict = kotor_by_vi[nb]
                    allowed_sum = sum(w for bn, w in w_nb_dict.items() if bn in allowed)
                    if allowed_sum <= 1e-8:
                        continue
                    w_total += w_edge
                    inv_s = 1.0 / allowed_sum
                    for bn, w in w_nb_dict.items():
                        if bn in allowed:
                            nb_acc[bn] = nb_acc.get(bn, 0.0) + w_edge * (w * inv_s)
                if w_total <= 1e-12 or not nb_acc:
                    continue
                merged: dict[str, float] = {}
                inv_wt = 1.0 / w_total
                for bn in set(cur.keys()) | set(nb_acc.keys()):
                    w_val = (1.0 - alpha) * cur.get(bn, 0.0) + alpha * (nb_acc.get(bn, 0.0) * inv_wt)
                    if w_val > 1e-5:
                        merged[bn] = w_val
                ms = sum(merged.values())
                if ms > 1e-8:
                    next_w[vi] = {bn: w / ms for bn, w in merged.items()}
            kotor_by_vi = next_w

    # Localized smoothing schedule (matching Astra's verified inverse-length-squared experiment):
    # base=3 global, arm/shoulder=7 total, pelvis/hip=6 total, hand/digit/web=14 total.
    _ = (smooth_iters, smooth_alpha)  # retain parameters for backwards signature compatibility
    base_alpha = 0.50
    _run_smooth_pass(uniq_vis, iters=3, alpha=base_alpha)

    arm_vis = [
        vi
        for vi in uniq_vis
        if zone_by_vi[vi] in ("l_arm", "r_arm")
        or (
            zone_by_vi[vi] == "core"
            and float(vi_pos[vi][1]) > pelvis_y + 0.15
            and (
                any(bn in kotor_by_vi[vi] for bn in ("lcollar_g", "rcollar_g", "lbicep_g", "rbicep_g"))
                or any(zone_by_vi[nb] in ("l_arm", "r_arm") for nb in adj[vi])
            )
        )
    ]
    _run_smooth_pass(arm_vis, iters=4, alpha=base_alpha)

    hip_vis = [
        vi
        for vi in uniq_vis
        if zone_by_vi[vi] in ("core", "l_leg", "r_leg")
        and (pelvis_y - 0.34 <= float(vi_pos[vi][1]) <= pelvis_y + 0.18)
        and (
            sum(1 for bn in ("pelvis_g", "lthigh_g", "rthigh_g") if kotor_by_vi[vi].get(bn, 0.0) > 1e-4) >= 2
            or any(zone_by_vi[nb] != zone_by_vi[vi] and zone_by_vi[nb] in ("core", "l_leg", "r_leg") for nb in adj[vi])
            or abs(float(vi_pos[vi][0])) < 0.075
        )
    ]
    _run_smooth_pass(hip_vis, iters=10, alpha=base_alpha)

    # Gently soften pelvis/thigh crease transitions (w^0.78, preserving sum & spatial support)
    # so 65 deg `run` hip flexion avoids anterior inguinal LBS pinching without widening into the midline.
    hip_bones = ("pelvis_g", "lthigh_g", "rthigh_g")
    for vi in uniq_vis:
        p_h = vi_pos[vi]
        # Include the full distal tail of the pelvis blend. A height cutoff through
        # the inner thigh would create a step between adjacent rows of vertices.
        if float(p_h[1]) > pelvis_y + 0.16 or abs(float(p_h[0])) <= 0.008:
            continue
        wm = kotor_by_vi[vi]
        present = [bn for bn in hip_bones if wm.get(bn, 0.0) > 1e-4]
        if len(present) < 2:
            continue
        orig_sum = sum(wm[bn] for bn in present)
        soft = {bn: wm[bn] ** 0.78 for bn in present}
        soft_sum = sum(soft.values())
        if soft_sum > 1e-12:
            new_wm = dict(wm)
            for bn in present:
                new_wm[bn] = orig_sum * (soft[bn] / soft_sum)
            # Below the groin the midline ramp can pin the inner thigh to the pelvis.
            # Return that influence gradually to the already active same-side thigh,
            # keeping a small pelvis blend so the lower edge of the crease stays soft.
            thigh = "lthigh_g" if p_h[0] < 0.0 else "rthigh_g"
            if thigh in present and "pelvis_g" in present and p_h[1] < hip_y - 0.090:
                release = 1.0 - _smoothstep(hip_y - 0.230, hip_y - 0.090, float(p_h[1]))
                transfer = 0.8 * release * new_wm["pelvis_g"]
                new_wm["pelvis_g"] -= transfer
                new_wm[thigh] += transfer
            kotor_by_vi[vi] = new_wm

    # Crease-safe hand smoothing (5 total) + heavy web-only smoothing (13 total ONLY on sub-mm web valleys)
    hand_vis = [
        vi for vi in uniq_vis if zone_by_vi[vi] in ("l_hand", "r_hand") or zone_by_vi[vi] in digit_zone_set
    ]
    _run_smooth_pass(hand_vis, iters=2, alpha=base_alpha)

    hand_vis_set = set(hand_vis)
    web_vis_set = {vi for vi in uniq_vis if is_web_prox.get(vi, False)}
    for vi in list(web_vis_set):
        for nb in adj[vi]:
            if nb not in hand_vis_set:
                continue
            z_nb = zone_by_vi[nb]
            if z_nb.startswith(("l_", "r_")) and z_nb[2:] in ("index", "middle", "ring", "pinky"):
                ax_nb = digit_axes.get((z_nb[0], z_nb[2:]))
                if ax_nb is not None and float(np.dot(vi_pos[nb] - ax_nb[0], ax_nb[2])) < 0.018:
                    web_vis_set.add(nb)
    web_vis = sorted(web_vis_set)
    _run_smooth_pass(web_vis, iters=8, alpha=base_alpha)

    # Dorsal-only hand/digit smoothing pass so the outer dorsal knuckle arc distributes
    # 5.5 mm dorsal-hinge tension smoothly (< 3.8x) without softening the volar crease.
    dorsal_hand_vis: list[int] = []
    for vi in hand_vis:
        z_vi = zone_by_vi[vi]
        if z_vi in ("l_hand", "r_hand"):
            side = z_vi[0]
            ax_d = digit_axes.get((side, "middle"))
            if ax_d is not None and float(np.dot(vi_pos[vi] - ax_d[0], palm_in_gltf[side])) <= 0.0:
                dorsal_hand_vis.append(vi)
        elif z_vi in ("l_thumb", "r_thumb"):
            dorsal_hand_vis.append(vi)
        elif z_vi in digit_zone_set:
            side = z_vi[0]
            ax_d = digit_axes.get((side, z_vi[2:]))
            if ax_d is not None:
                d_in_d = _digit_in_dir(side, ax_d[2])
                anchor = ax_d[0] if float(np.dot(vi_pos[vi] - ax_d[0], ax_d[2])) < 0.5 * ax_d[3] else ax_d[1]
                if float(np.dot(vi_pos[vi] - anchor, d_in_d)) <= 0.0:
                    dorsal_hand_vis.append(vi)
    _run_smooth_pass(dorsal_hand_vis, iters=4, alpha=base_alpha)

    # Assert/clean strict zero dual-thigh and zero midline thigh (already forbidden by `allowed_by_vi`
    # during smoothing, so this does NOT introduce any post-smoothing ramp cliff!).
    has_pelvis = "pelvis_g" in ref_b_ni and ref_b_ni["pelvis_g"] in b_j2l
    for vi in uniq_vis:
        p = vi_pos[vi]
        if float(p[1]) >= pelvis_y + 0.04:
            continue
        wmap = kotor_by_vi[vi]
        if "lthigh_g" not in wmap and "rthigh_g" not in wmap:
            continue
        x = float(p[0])
        nw = dict(wmap)
        changed = False
        if abs(x) <= 0.008:
            removed = nw.pop("lthigh_g", 0.0) + nw.pop("rthigh_g", 0.0)
            if removed > 0.0:
                dst = "pelvis_g" if has_pelvis else ("lthigh_g" if x < 0.0 else "rthigh_g")
                nw[dst] = nw.get(dst, 0.0) + removed
                changed = True
        else:
            opp = "rthigh_g" if x < 0.0 else "lthigh_g"
            same = "lthigh_g" if x < 0.0 else "rthigh_g"
            opp_w = nw.pop(opp, 0.0)
            if opp_w > 0.0:
                dst = "pelvis_g" if has_pelvis else same
                nw[dst] = nw.get(dst, 0.0) + opp_w
                changed = True
        if changed:
            nw = {bn: w for bn, w in nw.items() if w > 1e-7}
            ms = sum(nw.values())
            if ms > 1e-8:
                kotor_by_vi[vi] = {bn: w / ms for bn, w in nw.items()}

    # Reduce each unique welded vertex to top-4 normalized KOTOR local joint indices (deterministic tie-break)
    j4_by_vi: dict[int, tuple[list[int], list[float]]] = {}
    used_bones: set[str] = set()
    for vi in uniq_vis:
        top4 = sorted(kotor_by_vi[vi].items(), key=lambda kv: (-kv[1], kv[0]))[:4]
        top4 = [(bn, w) for bn, w in top4 if w > 1e-4]
        if not top4:
            raise ValueError(f"No surviving skin weights for vertex {vi} in {zone_by_vi[vi]}")
        s = sum(w for _, w in top4)
        js = [0, 0, 0, 0]
        ws = [0.0, 0.0, 0.0, 0.0]
        for slot, (bn, w) in enumerate(top4):
            js[slot] = b_j2l[ref_b_ni[bn]]
            ws[slot] = w / s
            used_bones.add(bn)
        j4_by_vi[vi] = (js, ws)

    # Broadcast bit-identical weights to all UV-split vertex copies sharing `orig_vi`
    n = len(Vw_b)
    J4 = np.zeros((n, 4), dtype=np.uint16)
    W4 = np.zeros((n, 4), dtype=np.float32)
    for i, vi in enumerate(VI_b):
        js, ws = j4_by_vi[int(vi)]
        J4[i] = js
        W4[i] = ws

    digit_used = sorted(b for b in used_bones if "fngr" in b or "thumb" in b)
    print(
        f"[weights] native MPFB2 semantic map: {len(used_bones)} active KOTOR bones "
        f"({len(digit_used)}/20 digit bones active)",
        flush=True,
    )
    return J4, W4


def collect_retail_skinned_weights(ref_g, ref_nodes, ref_world, read_acc):
    all_pts, all_wdicts = [], []
    all_joint_nodes = set()
    for ni, nd in enumerate(ref_nodes):
        if "mesh" not in nd or "skin" not in nd:
            continue
        skin = ref_g["skins"][nd["skin"]]
        jnodes = skin["joints"]
        M = ref_world[ni]
        for prim in ref_g["meshes"][nd["mesh"]]["primitives"]:
            attrs = prim["attributes"]
            if "POSITION" not in attrs or "JOINTS_0" not in attrs or "WEIGHTS_0" not in attrs:
                continue
            P = read_acc(attrs["POSITION"]).astype(np.float64)
            Pw = (P @ M[:3, :3].T) + M[:3, 3]
            J = read_acc(attrs["JOINTS_0"])
            W = read_acc(attrs["WEIGHTS_0"])
            for p, jrow, wrow in zip(Pw, J, W):
                wd = {}
                for ji, w in zip(jrow, wrow):
                    w = float(w)
                    if w > 1e-5 and int(ji) < len(jnodes):
                        jn = int(jnodes[int(ji)])
                        wd[jn] = wd.get(jn, 0.0) + w
                        all_joint_nodes.add(jn)
                if wd:
                    all_pts.append(p)
                    all_wdicts.append(wd)

    kd = KDTree(len(all_pts))
    for i, p in enumerate(all_pts):
        kd.insert(Vector(p), i)
    kd.balance()
    joint_list = sorted(all_joint_nodes)
    return kd, all_wdicts, joint_list, {jn: idx for idx, jn in enumerate(joint_list)}


def transfer_weights_kdtree(
    V_w: np.ndarray, kd: KDTree, all_wdicts: list[dict], jnode_to_local: dict[int, int], k_nn: int = 4
):
    n = len(V_w)
    J4 = np.zeros((n, 4), dtype=np.uint16)
    W4 = np.zeros((n, 4), dtype=np.float32)
    for i, p in enumerate(V_w):
        hits = kd.find_n(Vector(p), k_nn)
        acc: dict[int, float] = {}
        for _, idx, dist in hits:
            inv_d = 1.0 / (dist + 0.004)
            for jn, w in all_wdicts[idx].items():
                acc[jn] = acc.get(jn, 0.0) + w * inv_d
        top4 = sorted(acc.items(), key=lambda kv: kv[1], reverse=True)[:4]
        s = sum(w for _, w in top4)
        if s <= 1e-8:
            W4[i, 0] = 1.0
        else:
            for slot, (jn, w) in enumerate(top4):
                J4[i, slot] = jnode_to_local[jn]
                W4[i, slot] = w / s
    return J4, W4


def find_mhmat_textures(mhmat_path: Path) -> dict:
    base_dir = mhmat_path if mhmat_path.is_dir() else mhmat_path.parent
    out: dict = {}
    if mhmat_path.is_file():
        for line in mhmat_path.read_text(encoding="utf-8", errors="ignore").splitlines():
            s = line.strip()
            low = s.lower()
            if low.startswith("diffusecolor"):
                parts = s.split()
                if len(parts) >= 4:
                    try:
                        out["diffusecolor"] = (float(parts[1]), float(parts[2]), float(parts[3]))
                    except ValueError:
                        pass
            for key in ("diffusetexture", "normalmaptexture", "bumpmaptexture", "aomaptexture"):
                if low.startswith(key):
                    parts = s.split(None, 1)
                    if len(parts) == 2:
                        cand = base_dir / parts[1].strip()
                        if cand.is_file():
                            out[key] = str(cand)
    if "diffusetexture" not in out and base_dir.is_dir():
        for fn in sorted(base_dir.iterdir()):
            fl = fn.name.lower()
            if fn.is_file() and fl.endswith((".png", ".jpg", ".jpeg")) and not any(
                k in fl for k in ("norm", "bump", "ao", "rough", "spec", "thumb")
            ):
                out["diffusetexture"] = str(fn)
                break
    return out


def resolve_user_asset(rel_or_name: str, category: str, ext: str) -> str:
    """Resolves either an explicit relative path (e.g. `skins/foo/foo.mhmat`) or a short
    asset folder name (e.g. `foo`) inside `mpfb_user_data/<category>/`."""
    cand = USER_DATA / rel_or_name
    if cand.exists():
        return rel_or_name
    cat_dir = USER_DATA / category / rel_or_name
    if cat_dir.is_dir():
        matches = sorted(cat_dir.glob(f"*{ext}"))
        if matches:
            return str(matches[0].relative_to(USER_DATA)).replace("\\", "/")
    # Fallback search by stem
    root = USER_DATA / category
    if root.is_dir():
        low = rel_or_name.lower()
        for p in sorted(root.rglob(f"*{ext}")):
            if p.stem.lower() == low or p.parent.name.lower() == low:
                return str(p.relative_to(USER_DATA)).replace("\\", "/")
    return rel_or_name


def discover_eye_mhmat(preferred_names: tuple[str, ...] | list[str] | str) -> Path:
    eyes_root = USER_DATA / "eyes"
    if not eyes_root.exists():
        raise FileNotFoundError(f"MPFB eyes directory missing: {eyes_root}")
    if isinstance(preferred_names, str):
        preferred_names = (preferred_names,)
    mhmats = sorted(eyes_root.rglob("*.mhmat"))
    for pref in preferred_names:
        pl = pref.lower()
        # Exact stem match first, then substring match
        for p in mhmats:
            if p.stem.lower() == pl:
                print(f"[eye] resolved material {pref!r} -> {p}", flush=True)
                return p
        for p in mhmats:
            if pl in p.stem.lower():
                print(f"[eye] resolved material {pref!r} -> {p}", flush=True)
                return p
    if mhmats:
        print(f"[eye] fallback material -> {mhmats[0]}", flush=True)
        return mhmats[0]
    raise FileNotFoundError(f"No .mhmat eye materials found under {eyes_root}")


def grade_skin_rgb(col: np.ndarray, is_female: bool, warmth: float = 1.0) -> np.ndarray:
    """Shared deterministic skin color grading applied IDENTICALLY to BOTH the 4K Hero Head
    and 2K Body textures so the neck-to-chest seam is 100% invisible."""
    out = col.astype(np.float32).copy()
    luma = 0.299 * out[:, :, 0] + 0.587 * out[:, :, 1] + 0.114 * out[:, :, 2]
    if is_female:
        out = luma[:, :, None] + (out - luma[:, :, None]) * 1.12
        out[:, :, 0] *= 0.87
        out[:, :, 1] *= 0.83
        out[:, :, 2] *= 0.80
    else:
        out = luma[:, :, None] + (out - luma[:, :, None]) * 1.05
        out *= 0.94

    if abs(warmth - 1.0) > 1e-4:
        dw = float(np.clip(warmth - 1.0, -0.5, 0.5))
        out[:, :, 0] *= 1.0 + 0.10 * dw
        out[:, :, 1] *= 1.0 + 0.02 * dw
        out[:, :, 2] *= 1.0 - 0.10 * dw
    return np.clip(out, 0.0, 1.0)


def _height_to_normal_rgb(height: np.ndarray, strength: float) -> np.ndarray:
    gy, gx = np.gradient(height.astype(np.float32))
    nx = -gx * strength
    ny = -gy * strength
    nz = np.ones_like(nx)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-8)
    return np.stack(
        [
            np.clip(nx * inv_l * 0.5 + 0.5, 0.0, 1.0),
            np.clip(ny * inv_l * 0.5 + 0.5, 0.0, 1.0),
            np.clip(nz * inv_l * 0.5 + 0.5, 0.0, 1.0),
        ],
        axis=-1,
    )


def _build_skin_txi(appearance: dict, is_head: bool) -> str:
    sss = float(appearance.get("skin_sss", 0.62))
    sheen = float(appearance.get("skin_sheen", 0.28))
    oil_r = float(appearance.get("skin_oil_roughness", 0.26))
    oil_s = float(appearance.get("skin_oil_strength", 0.45))
    if is_head:
        micro_scale = float(appearance.get("head_micro_scale", 48.0))
        micro_strength = float(appearance.get("skin_micro_strength", 0.14))
    else:
        micro_scale = float(appearance.get("body_micro_scale", 72.0))
        # Scale body micro strength proportionally if user overrides skin_micro_strength
        base_head_ms = float(appearance.get("skin_micro_strength", 0.14))
        micro_strength = float(appearance.get("body_micro_strength", base_head_ms * (0.18 / 0.14)))
    return (
        f"skin_sss {sss:.3f}; skin_sheen {sheen:.3f}; "
        f"skin_micro_scale {micro_scale:.1f}; skin_micro_strength {micro_strength:.3f}; "
        f"skin_oil_roughness {oil_r:.3f}; skin_oil_strength {oil_s:.3f}"
    )


def _smoothstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / max(edge1 - edge0, 1e-8), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def compile_skin_pbr_tpc(
    tex_names: list[str],
    mhmat_rel: str,
    is_female: bool,
    appearance: dict,
    tex_work: Path,
    override_dir: Path,
):
    """Builds clean canonical-UV 2K uncompressed `rgb8` diffuse + 2K Lee Perry-Smith pore `_n`
    + 2K cross-polarized `_rm` (`odyssey_skin.wesl`) and copies it under BOTH head (`mpfbf_skin` /
    `mpfbm_skin`) and KOTOR body (`p_bastilaba01` / `p_carthba01`) for 100% exact MakeHuman UV
    alignment and an invisible neck seam."""
    tex_info = find_mhmat_textures(USER_DATA / mhmat_rel)
    diff_src = tex_info["diffusetexture"]
    size = 2048
    warmth = float(appearance.get("skin_warmth", 1.0))

    base = (
        np.array(Image.open(diff_src).convert("RGB").resize((size, size), Image.Resampling.LANCZOS), dtype=np.float32)
        / 255.0
    )
    hp = (
        np.array(
            Image.open(BAKE_DIR / "mpfb_lps_highpass_4k.png").convert("RGB").resize((size, size), Image.Resampling.LANCZOS),
            dtype=np.float32,
        )
        / 255.0
    )

    fac = 0.50 if is_female else 0.62
    soft = (1.0 - 2.0 * hp) * (base * base) + 2.0 * hp * base
    col = base * (1.0 - fac) + np.clip(soft, 0.0, 1.0) * fac
    col = grade_skin_rgb(col, is_female=is_female, warmth=warmth)

    diff_png = tex_work / f"{tex_names[0]}.png"
    Image.fromarray((np.clip(col, 0.0, 1.0) * 255.0).astype(np.uint8), mode="RGB").save(diff_png)

    mask = (
        np.array(
            Image.open(BAKE_DIR / "mpfb_lps_mask_2k.png").convert("L").resize((size, size), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )
        / 255.0
    )
    p4_raw = np.array(
        Image.open(BAKE_DIR / "mpfb_lps_pore_detail_4k.png").resize((size, size), Image.Resampling.BILINEAR),
        dtype=np.float32,
    )
    p4 = p4_raw / (65535.0 if p4_raw.max() > 256.0 else 255.0)
    pt_raw = np.array(Image.open(BAKE_DIR / "lps_pore_tile_1k.png"), dtype=np.float32)
    pt_norm = pt_raw / (65535.0 if pt_raw.max() > 256.0 else 255.0)
    pt_small = (
        np.array(
            Image.fromarray((np.clip(pt_norm, 0.0, 1.0) * 255.0).astype(np.uint8)).resize((128, 128), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )
        / 255.0
    )
    pt_tiled = np.tile(pt_small, (size // 128, size // 128))
    height = pt_tiled * (1.0 - mask) + p4 * mask

    n_strength = 4.2 if is_female else 6.2
    n_rgb = _height_to_normal_rgb(height, strength=n_strength)
    n_png = tex_work / f"{tex_names[0]}_n.png"
    Image.fromarray((n_rgb * 255.0).astype(np.uint8), mode="RGB").save(n_png)

    spec = (
        np.array(
            Image.open(BAKE_DIR / "mpfb_lps_spec_2k.png").convert("L").resize((size, size), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )
        / 255.0
    )
    face_rough = np.clip(0.58 - 0.22 * np.clip((spec - 0.15) / 0.70, 0.0, 1.0), 0.36, 0.58)
    rough = 0.52 * (1.0 - mask) + face_rough * mask
    metal = np.zeros_like(rough)
    ao = np.clip(0.86 + 0.14 * np.clip((height - 0.35) / 0.35, 0.0, 1.0), 0.76, 1.0)
    alpha = np.zeros_like(rough)

    rm_rgba = np.stack([rough, metal, ao, alpha], axis=-1)
    rm_png = tex_work / f"{tex_names[0]}_rm.png"
    Image.fromarray((rm_rgba * 255.0).astype(np.uint8), mode="RGBA").save(rm_png)

    sss = float(appearance.get("skin_sss", 0.62))
    sheen = float(appearance.get("skin_sheen", 0.30))
    oil_r = float(appearance.get("skin_oil_roughness", 0.28))
    oil_s = float(appearance.get("skin_oil_strength", 0.44))
    micro_scale = float(appearance.get("skin_micro_scale", 64.0))
    micro_strength = float(appearance.get("skin_micro_strength", 0.18))
    rm_txi = (
        f"skin_sss {sss:.3f}; skin_sheen {sheen:.3f}; "
        f"skin_micro_scale {micro_scale:.1f}; skin_micro_strength {micro_strength:.3f}; "
        f"skin_oil_roughness {oil_r:.3f}; skin_oil_strength {oil_s:.3f}"
    )

    first = tex_names[0]
    run_kjk(["mdl", "tex", str(diff_png), "--out", str(override_dir / f"{first}.tpc"), "--format", "rgb8"])
    run_kjk(["mdl", "tex", str(n_png), "--out", str(override_dir / f"{first}_n.tpc"), "--format", "dxt5", "--normal-map"])
    run_kjk(["mdl", "tex", str(rm_png), "--out", str(override_dir / f"{first}_rm.tpc"), "--format", "dxt5", "--txi", rm_txi])

    for alias in tex_names[1:]:
        for suf in ("", "_n", "_rm"):
            shutil.copy2(override_dir / f"{first}{suf}.tpc", override_dir / f"{alias}{suf}.tpc")


def compile_eye_tpc(tex_name: str, eye_mhmat: Path, tex_work: Path, override_dir: Path, res: int = 512):
    """Compiles single-shell wet eye texture with natural eye-socket shading:
      - Soft radial sclera-rim darkening (~14-17% warm shadow around outer rim of each eyeball)
      - Subtle warm upper-eyelid shadow gradient across each eyeball's top hemisphere
    Handles MakeHuman's dual-eyeball diagonal UV layout (`left=(0.703, 0.297)`, `right=(0.292, 0.700)`).
    """
    info = find_mhmat_textures(eye_mhmat)
    if "diffusetexture" not in info:
        raise FileNotFoundError(f"Required eye diffuse texture not found: {eye_mhmat}")

    raw_im = Image.open(info["diffusetexture"]).convert("RGBA")
    bg = Image.new("RGBA", raw_im.size, (234, 227, 220, 255))
    comp = Image.alpha_composite(bg, raw_im).convert("RGB")
    if max(comp.size) > res:
        comp = comp.resize((res, res), Image.Resampling.LANCZOS)

    arr = np.array(comp, dtype=np.float32) / 255.0
    h, w = arr.shape[:2]
    luma = 0.299 * arr[:, :, 0] + 0.587 * arr[:, :, 1] + 0.114 * arr[:, :, 2]

    # Auto-detect each eyeball's dark pupil centroid in upper-right and lower-left quadrants
    # (exact fallback matches `eyes/low-poly` verified UV centers)
    centers = []
    for (u_lo, u_hi, v_lo, v_hi), fallback in [
        ((0.50, 0.95, 0.05, 0.50), (0.703, 0.297)),
        ((0.05, 0.50, 0.50, 0.95), (0.292, 0.700)),
    ]:
        y0, y1 = int(v_lo * h), int(v_hi * h)
        x0, x1 = int(u_lo * w), int(u_hi * w)
        sub = luma[y0:y1, x0:x1]
        pupil = sub < 0.12
        if np.count_nonzero(pupil) > 12:
            py, px = np.where(pupil)
            centers.append(((x0 + float(px.mean())) / float(w), (y0 + float(py.mean())) / float(h)))
        else:
            centers.append(fallback)

    c_u = (np.arange(w, dtype=np.float32) + 0.5) / float(w)
    c_v = (np.arange(h, dtype=np.float32) + 0.5) / float(h)
    uu = c_u[None, :]
    vv = c_v[:, None]

    eye_radius = 0.268
    shade = np.ones((h, w, 3), dtype=np.float32)

    for cx, cy in centers:
        du = uu - cx
        dv = vv - cy  # dv < 0 is UPPER hemisphere (under the upper eyelid!)
        r = np.sqrt(du * du + dv * dv) / eye_radius
        in_ball = 1.0 - _smoothstep(1.02, 1.30, r)

        # 1. Soft radial sclera-rim darkening (~12-17% warm flesh-tinted socket AO outside iris)
        rim_t = _smoothstep(0.42, 1.02, r) * in_ball
        rim_mul = 1.0 - rim_t[:, :, None] * np.array([0.12, 0.15, 0.18], dtype=np.float32)[None, None, :]

        # 2. Subtle warm upper-eyelid shadow gradient across top hemisphere (casts gentle shadow
        #    onto upper sclera & very top rim of iris so eye sits inside socket naturally)
        top_t = _smoothstep(0.06, 0.92, -dv / eye_radius) * in_ball
        top_mul = 1.0 - top_t[:, :, None] * np.array([0.13, 0.16, 0.19], dtype=np.float32)[None, None, :]

        shade = np.minimum(shade, rim_mul * top_mul)

    arr = np.clip(arr * shade, 0.0, 1.0)
    dp = tex_work / f"{tex_name}.png"
    Image.fromarray((arr * 255.0).astype(np.uint8), mode="RGB").save(dp)
    run_kjk(["mdl", "tex", str(dp), "--out", str(override_dir / f"{tex_name}.tpc"), "--format", "rgb8"])

    rm_sz = 256
    rm_arr = np.zeros((rm_sz, rm_sz, 4), dtype=np.uint8)
    rm_arr[:, :, 0] = int(round(0.06 * 255))  # wet glossy cornea
    rm_arr[:, :, 1] = 0
    rm_arr[:, :, 2] = 245
    rm_arr[:, :, 3] = 255
    rm_p = tex_work / f"{tex_name}_rm.png"
    Image.fromarray(rm_arr, mode="RGBA").save(rm_p)
    run_kjk(["mdl", "tex", str(rm_p), "--out", str(override_dir / f"{tex_name}_rm.tpc"), "--format", "dxt5"])


def compile_eyelash_tpc(
    tex_name: str,
    src_mhmat: Path,
    tex_work: Path,
    override_dir: Path,
    warm_brown_rgb: tuple[int, int, int] = (36, 24, 18),
    max_res: int = 512,
    lower_alpha_scale: float = 1.0,
):
    """Compiles soft alpha-blended tapered eyelashes (`eyelashes02`/`eyelashes01`) with warm dark
    brown RGB + full RGB dilation, NO `blending punchthrough` TXI, for `transparency_hint = 2`."""
    info = find_mhmat_textures(src_mhmat)
    dp = tex_work / f"{tex_name}.png"
    if "diffusetexture" in info:
        raw_im = Image.open(info["diffusetexture"]).convert("RGBA")
        arr = np.array(raw_im, dtype=np.float32)
        alpha = arr[:, :, 3]
        if lower_alpha_scale < 0.999:
            h_l = alpha.shape[0]
            alpha = alpha.copy()
            alpha[int(h_l * 0.48) :, :] *= float(lower_alpha_scale)
        valid = alpha > 16.0
        # If lash RGB is near pure black (as in MakeHuman eyelashes01/02), tint uniformly to
        # warm dark brown (36, 24, 18) with subtle natural strand variation; otherwise dilate RGB.
        mean_luma = float(arr[valid, :3].mean()) if valid.any() else 0.0
        if mean_luma < 45.0:
            # Fill ENTIRE canvas with warm dark brown so bilinear & coarse mipmaps have ZERO dark/white fringe!
            base_c = np.array(warm_brown_rgb, dtype=np.float32)[None, None, :]
            # Preserve subtle density variation from alpha (slightly warmer/lighter at thin tips)
            tip_lift = 1.0 + 0.18 * (1.0 - np.clip(alpha / 255.0, 0.0, 1.0))[:, :, None]
            rgb = np.clip(base_c * tip_lift, 0.0, 255.0)
            out = np.empty_like(arr, dtype=np.uint8)
            out[:, :, :3] = rgb.astype(np.uint8)
            out[:, :, 3] = np.clip(alpha, 0.0, 255.0).astype(np.uint8)
            im = Image.fromarray(out, mode="RGBA")
        else:
            im = _dilate_alpha_rgb(raw_im, alpha_thresh=48, iters=24)

        if max(im.size) > max_res:
            im = im.resize((max_res, max_res), Image.Resampling.LANCZOS)
        im.save(dp)
        # Soft alpha-blended DXT5 (NO `blending punchthrough`!)
        run_kjk(["mdl", "tex", str(dp), "--out", str(override_dir / f"{tex_name}.tpc"), "--format", "dxt5"])
    else:
        Image.new("RGB", (64, 64), warm_brown_rgb).save(dp)
        run_kjk(["mdl", "tex", str(dp), "--out", str(override_dir / f"{tex_name}.tpc"), "--format", "dxt1"])

    rm_sz = 256
    rm_arr = np.zeros((rm_sz, rm_sz, 4), dtype=np.uint8)
    rm_arr[:, :, 0] = int(round(0.65 * 255))
    rm_arr[:, :, 1] = 0
    rm_arr[:, :, 2] = 240
    rm_arr[:, :, 3] = 255
    rm_p = tex_work / f"{tex_name}_rm.png"
    Image.fromarray(rm_arr, mode="RGBA").save(rm_p)
    run_kjk(["mdl", "tex", str(rm_p), "--out", str(override_dir / f"{tex_name}_rm.tpc"), "--format", "dxt5"])


def weld_neck_seam_weights(
    V_world_y: np.ndarray,
    orig_vi: np.ndarray,
    seam_vis: set[int],
    J4: np.ndarray,
    W4: np.ndarray,
    anchor_local_idx: int,
    neck_y: float,
    is_body: bool,
    lock_band: float = 0.008,
    ramp_band: float = 0.035,
):
    """Welds neck-seam vertices on body (`torsoupr_g`) and head (`necklwr_g`) so
    the non-overlapping partition stays 100% watertight under every animation clip."""
    J4 = J4.copy()
    W4 = W4.copy()
    for i in range(len(V_world_y)):
        vi = int(orig_vi[i])
        y = float(V_world_y[i])
        dist = (neck_y - y) if is_body else (y - neck_y)
        if vi in seam_vis or dist <= lock_band:
            blend = 1.0
        elif dist < lock_band + ramp_band:
            t = 1.0 - (dist - lock_band) / ramp_band
            blend = t * t * (3.0 - 2.0 * t)
        else:
            continue

        if blend >= 0.999:
            J4[i] = [anchor_local_idx, 0, 0, 0]
            W4[i] = [1.0, 0.0, 0.0, 0.0]
        else:
            acc: dict[int, float] = {anchor_local_idx: blend}
            for slot in range(4):
                w = float(W4[i, slot]) * (1.0 - blend)
                if w > 1e-6:
                    j = int(J4[i, slot])
                    acc[j] = acc.get(j, 0.0) + w
            top4 = sorted(acc.items(), key=lambda kv: kv[1], reverse=True)[:4]
            s = sum(w for _, w in top4)
            J4[i] = [0, 0, 0, 0]
            W4[i] = [0.0, 0.0, 0.0, 0.0]
            for slot, (j, w) in enumerate(top4):
                J4[i, slot] = j
                W4[i, slot] = w / s
    return J4, W4


def _dilate_alpha_rgb(im_rgba: Image.Image, alpha_thresh: int = 96, iters: int = 20) -> Image.Image:
    """Bleeds neighboring opaque RGB colors outward into transparent pixels so
    bilinear mipmaps and DXT5 compression never produce black or white fringes."""
    arr = np.array(im_rgba, dtype=np.float32)
    rgb = arr[:, :, :3].copy()
    alpha = arr[:, :, 3]
    valid = alpha >= float(alpha_thresh)
    if not valid.any() or valid.all():
        return im_rgba

    mean_rgb = rgb[valid].mean(axis=0)
    rgb[~valid] = 0.0
    for _ in range(iters):
        if valid.all():
            break
        v_pad = np.pad(valid.astype(np.float32), 1, mode="edge")
        r_pad = np.pad(rgb, ((1, 1), (1, 1), (0, 0)), mode="edge")
        acc_w = np.zeros(valid.shape, dtype=np.float32)
        acc_c = np.zeros_like(rgb)
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                if dy == 0 and dx == 0:
                    continue
                ys = slice(1 + dy, 1 + dy + valid.shape[0])
                xs = slice(1 + dx, 1 + dx + valid.shape[1])
                w = v_pad[ys, xs]
                acc_w += w
                acc_c += r_pad[ys, xs] * w[:, :, None]
        fill = (~valid) & (acc_w > 0.0)
        if not fill.any():
            break
        rgb[fill] = acc_c[fill] / acc_w[fill, None]
        valid[fill] = True
    if (~valid).any():
        rgb[~valid] = mean_rgb

    out = np.empty_like(arr, dtype=np.uint8)
    out[:, :, :3] = np.clip(rgb, 0.0, 255.0).astype(np.uint8)
    out[:, :, 3] = np.clip(alpha, 0.0, 255.0).astype(np.uint8)
    return Image.fromarray(out, mode="RGBA")


def compile_simple_pbr_tpc(
    tex_name: str,
    src_dir_or_mhmat: Path,
    has_alpha: bool,
    roughness: float,
    tex_work: Path,
    override_dir: Path,
    max_res: int = 1024,
    flatten_white_bg: bool = False,
    require_texture: bool = False,
    fallback_rgb: tuple[float, float, float] | None = None,
    punchthrough: bool = False,
):
    info = find_mhmat_textures(src_dir_or_mhmat)
    dp = tex_work / f"{tex_name}.png"
    if "diffusetexture" in info:
        raw_im = Image.open(info["diffusetexture"]).convert("RGBA")
        if has_alpha:
            raw_im = _dilate_alpha_rgb(raw_im, alpha_thresh=96, iters=20)
        if max(raw_im.size) > max_res:
            raw_im = raw_im.resize((max_res, max_res), Image.Resampling.LANCZOS)
        if flatten_white_bg and not has_alpha:
            bg = Image.new("RGBA", raw_im.size, (238, 232, 226, 255))
            im = Image.alpha_composite(bg, raw_im).convert("RGB")
        else:
            im = raw_im if has_alpha else raw_im.convert("RGB")
        im.save(dp)
        fmt = "dxt5" if has_alpha else "dxt1"
    else:
        if require_texture:
            raise FileNotFoundError(f"Required diffuse texture not found for {tex_name}: {src_dir_or_mhmat}")
        rgb = fallback_rgb if fallback_rgb is not None else info.get("diffusecolor", (0.12, 0.08, 0.06))
        c = tuple(int(round(max(0.0, min(1.0, v)) * 255)) for v in rgb)
        Image.new("RGB", (64, 64), c).save(dp)
        fmt = "dxt1"

    tex_args = ["mdl", "tex", str(dp), "--out", str(override_dir / f"{tex_name}.tpc"), "--format", fmt]
    if fmt == "dxt5" and punchthrough:
        tex_args += ["--txi", "blending punchthrough"]
    run_kjk(tex_args)

    rm_sz = 256
    r_val = int(round(max(0.04, min(0.95, roughness)) * 255))
    rm_arr = np.zeros((rm_sz, rm_sz, 4), dtype=np.uint8)
    rm_arr[:, :, 0] = r_val
    rm_arr[:, :, 1] = 0
    rm_arr[:, :, 2] = 240
    rm_arr[:, :, 3] = 255
    rm_p = tex_work / f"{tex_name}_rm.png"
    Image.fromarray(rm_arr, mode="RGBA").save(rm_p)
    run_kjk(["mdl", "tex", str(rm_p), "--out", str(override_dir / f"{tex_name}_rm.tpc"), "--format", "dxt5"])
    return fmt == "dxt5"


def write_custom_sidecar(ref_sidecar_path: Path, out_sidecar_path: Path, mesh_entries: list[dict]):
    txt = ref_sidecar_path.read_text(encoding="utf-8")
    lines = txt.splitlines()
    kept = []
    skip_mesh = False
    for line in lines:
        s = line.strip()
        if s.startswith("[["):
            skip_mesh = s == "[[meshes]]"
        elif s.startswith("[") and not s.startswith("[["):
            skip_mesh = False
        if not skip_mesh:
            kept.append(line)

    out_lines = list(kept)
    for me in mesh_entries:
        out_lines.append("")
        out_lines.append("[[meshes]]")
        out_lines.append(f'node = "{me["node"]}"')
        out_lines.append(f'kind = "{me["kind"]}"')
        out_lines.append(f'bitmap = "{me["bitmap"]}"')
        out_lines.append('lightmap = ""')
        out_lines.append("render = true")
        out_lines.append(f'shadow = {"true" if me.get("shadow", True) else "false"}')
        out_lines.append("lightmapped = false")
        out_lines.append("beaming = false")
        out_lines.append("background = false")
        out_lines.append("rotate_texture = false")
        out_lines.append(f'transparency_hint = {int(me.get("transparency_hint", 0))}')
        out_lines.append("tangentspace = true")
        out_lines.append("diffuse = [0.85, 0.85, 0.85]")
        out_lines.append("ambient = [0.25, 0.25, 0.25]")
        out_lines.append("shininess = 1.0")
        out_lines.append("alpha = 1.0")
        out_lines.append("self_illum = [0.0, 0.0, 0.0]")

    out_sidecar_path.write_text("\n".join(out_lines) + "\n", encoding="utf-8")


def resolve_mpfb_target_paths(target_key: str, TargetService) -> list[Path]:
    """Resolves a MakeHuman fine morph target key from `mpfb2/src/mpfb/data/targets/`.

    Accepts:
      - Direct relative paths like `"nose/nose-width1-incr"` or `"nose/nose-width1-incr.target.gz"`
      - Symmetric shorthand like `"cheek/cheek-bones-incr"` or `"eyes/eye-scale-incr"` (auto-expands
        to BOTH `l-<name>` and `r-<name>` when both exist!)
      - Bare target names like `"chin-prominent-incr"` resolved via `TargetService.target_full_path()`
    """
    norm = target_key.strip().replace("\\", "/")
    if norm.endswith(".target.gz"):
        base_rel = norm[: -len(".target.gz")]
    elif norm.endswith(".target"):
        base_rel = norm[: -len(".target")]
    else:
        base_rel = norm

    # 1. Exact relative path under mpfb/data/targets
    for ext in (".target.gz", ".target"):
        p = TARGETS_ROOT / f"{base_rel}{ext}"
        if p.is_file():
            return [p]

    # 2. Symmetric l-/r- expansion (e.g. `cheek/cheek-bones-incr` -> `l-cheek-bones-incr` + `r-cheek-bones-incr`)
    if "/" in base_rel:
        folder, leaf = base_rel.rsplit("/", 1)
        if not (leaf.startswith("l-") or leaf.startswith("r-")):
            for ext in (".target.gz", ".target"):
                pl = TARGETS_ROOT / folder / f"l-{leaf}{ext}"
                pr = TARGETS_ROOT / folder / f"r-{leaf}{ext}"
                if pl.is_file() and pr.is_file():
                    return [pl, pr]

    # 3. Bare stem fallback via MPFB2 TargetService (and symmetric l-/r- fallback)
    leaf_only = base_rel.rsplit("/", 1)[-1]
    found = TargetService.target_full_path(leaf_only)
    if found and Path(found).is_file():
        return [Path(found)]

    if not (leaf_only.startswith("l-") or leaf_only.startswith("r-")):
        fl = TargetService.target_full_path(f"l-{leaf_only}")
        fr = TargetService.target_full_path(f"r-{leaf_only}")
        if fl and fr and Path(fl).is_file() and Path(fr).is_file():
            return [Path(fl), Path(fr)]

    raise FileNotFoundError(
        f"MakeHuman morph target not found: {target_key!r} (searched {TARGETS_ROOT})"
    )


SMOOTHED_TARGET_CONFIGS: dict[str, tuple[int, float, int, float]] = {
    "l-cheek-bones-incr": (16, 0.55, 10, 1.18),
    "r-cheek-bones-incr": (16, 0.55, 10, 1.18),
}


def _smooth_target_shapekey(
    basemesh: bpy.types.Object,
    sk_name: str,
    *,
    passes: int = 16,
    alpha: float = 0.55,
    max_hops: int = 10,
    boost: float = 1.18,
) -> tuple[float, float, int]:
    """Smooths localized spiky morph targets (e.g. MakeHuman cheekbones) across
    connected basemesh skin topology before subdivision and morph-bank baking."""
    mesh = basemesh.data
    kbs = mesh.shape_keys.key_blocks
    basis_kb = kbs["Basis"]
    sk_kb = kbs[sk_name]
    nv = len(basis_kb.data)
    basis_flat = np.empty(nv * 3, dtype=np.float32)
    sk_flat = np.empty(nv * 3, dtype=np.float32)
    basis_kb.data.foreach_get("co", basis_flat)
    sk_kb.data.foreach_get("co", sk_flat)
    basis_co = basis_flat.reshape(nv, 3).astype(np.float64)
    sk_co = sk_flat.reshape(nv, 3).astype(np.float64)
    dp = sk_co - basis_co

    mags = np.linalg.norm(dp, axis=1)
    raw_max = float(mags.max()) if nv > 0 else 0.0
    if raw_max <= 1e-6:
        return (0.0, 0.0, 0)

    pk = int(np.argmax(mags))
    peak_x = float(basis_co[pk, 0])
    side_sign = 1.0 if peak_x >= 0.0 else -1.0
    abs_pk_x = max(abs(peak_x), 1e-4)
    x_min = 0.08 * abs_pk_x
    x_full = 0.20 * abs_pk_x
    x_span = x_full - x_min

    nbrs: list[list[int]] = [[] for _ in range(nv)]
    for e in mesh.edges:
        a, b = int(e.vertices[0]), int(e.vertices[1])
        nbrs[a].append(b)
        nbrs[b].append(a)

    seed = set(int(i) for i in np.nonzero(mags > 1e-6)[0])
    region = set(seed)
    frontier = list(seed)
    for _ in range(max_hops):
        nxt: list[int] = []
        for u in frontier:
            for w in nbrs[u]:
                if w not in region and float(basis_co[w, 0]) * side_sign > x_min:
                    region.add(w)
                    nxt.append(w)
        if not nxt:
            break
        frontier = nxt

    reg_list = sorted(region)
    d = np.zeros_like(dp)
    for u in reg_list:
        d[u] = dp[u]

    for _ in range(passes):
        dn = d.copy()
        for u in reg_list:
            ns = nbrs[u]
            if not ns:
                continue
            avg = d[ns].mean(axis=0)
            val = (1.0 - alpha) * d[u] + alpha * avg
            x_side = float(basis_co[u, 0]) * side_sign
            if x_side < x_full:
                val *= max(0.0, (x_side - x_min) / x_span)
            dn[u] = val
        d = dn

    d *= float(boost)
    sk_out = (basis_co + d).astype(np.float32).ravel()
    sk_kb.data.foreach_set("co", sk_out)
    mesh.update()

    new_mags = np.linalg.norm(d, axis=1)
    new_max = float(new_mags.max())
    nz_count = int((new_mags > 1e-4).sum())
    print(
        f"[target_smooth] {sk_name}: raw_max={raw_max * 1000.0:.2f}mm -> "
        f"new_max={new_max * 1000.0:.2f}mm nz={nz_count} (passes={passes}, boost={boost:.2f})",
        flush=True,
    )
    return (raw_max, new_max, nz_count)


def apply_fine_targets(
    basemesh: bpy.types.Object,
    targets_dict: dict[str, float],
    TargetService,
    smoothed_sks: set[str] | None = None,
) -> int:
    """Loads fine MakeHuman `.target.gz` morphs onto `basemesh` BEFORE asset fitting (`refit`)."""
    loaded = 0
    for key, raw_val in targets_dict.items():
        val = float(raw_val)
        if abs(val) < 1e-5:
            continue
        paths = resolve_mpfb_target_paths(key, TargetService)
        for p in paths:
            sk = TargetService.load_target(basemesh, str(p), weight=val)
            stem = p.name.replace(".target.gz", "").replace(".target", "")
            cfg = SMOOTHED_TARGET_CONFIGS.get(stem)
            if cfg is not None and (smoothed_sks is None or sk.name not in smoothed_sks):
                passes, alpha, max_hops, boost = cfg
                _smooth_target_shapekey(
                    basemesh, sk.name, passes=passes, alpha=alpha, max_hops=max_hops, boost=boost
                )
                if smoothed_sks is not None:
                    smoothed_sks.add(sk.name)
            if val < sk.slider_min:
                sk.slider_min = val
            if val > sk.slider_max:
                sk.slider_max = val
            sk.value = val
            loaded += 1
            print(f"[target] applied {p.parent.name}/{p.name} weight={val:+.3f}", flush=True)
    return loaded


UNDERWEAR_PALETTES: dict[str, tuple[int, int, int]] = {
    "charcoal": (62, 68, 78),
    "navy": (38, 56, 86),
    "olive": (64, 77, 58),
    "sand": (146, 134, 118),
    "burgundy": (102, 42, 56),
}


def compile_underwear_pbr_tpc(
    tex_name: str,
    color_name: str,
    tex_work: Path,
    override_dir: Path,
    res: int = 1024,
    write_all_swatches: bool = True,
) -> list[str]:
    """Generates matte woven athletic knit PBR textures for underwear (NO skin_sss).
    Pre-compiles all 5 swatch diffuse TPCs (`{tex_name}_{cname}.tpc`) so Studio can
    hot-swap colors instantaneously without re-invoking Blender."""
    active_color = color_name.strip().lower()
    if active_color not in UNDERWEAR_PALETTES:
        active_color = "charcoal"
    rng = np.random.default_rng(1337)
    yy, xx = np.mgrid[0:res, 0:res].astype(np.float32)
    # glTF UV convention: v=0 is row 0 (top), v=1 is row H-1 (bottom).
    u = (xx + 0.5) / float(res)
    v = (yy + 0.5) / float(res)

    # Fine-gauge athletic knit twill + multi-scale marled heather variation
    twill_a = np.sin(2.0 * np.pi * (u * 124.0 + v * 124.0))
    twill_b = np.sin(2.0 * np.pi * (u * 124.0 - v * 124.0))
    weave = 0.58 * twill_a + 0.42 * twill_b
    h_fine = rng.normal(0.0, 1.0, (res // 2, res // 2)).astype(np.float32)
    h_fine = np.array(
        Image.fromarray(((h_fine * 0.25 + 0.5).clip(0.0, 1.0) * 255.0).astype(np.uint8)).resize(
            (res, res), Image.Resampling.BILINEAR
        ),
        dtype=np.float32,
    ) / 255.0 - 0.5
    h_coarse = rng.normal(0.0, 1.0, (res // 8, res // 8)).astype(np.float32)
    h_coarse = np.array(
        Image.fromarray(((h_coarse * 0.25 + 0.5).clip(0.0, 1.0) * 255.0).astype(np.uint8)).resize(
            (res, res), Image.Resampling.BILINEAR
        ),
        dtype=np.float32,
    ) / 255.0 - 0.5
    heather = 0.65 * h_fine + 0.35 * h_coarse

    # Elastic waistband (bottom piece V in [0.42, 0.50]) & underbust band (top piece V in [0.50, 0.58])
    in_waist_band = (v >= 0.420) & (v <= 0.498)
    in_bust_band = (v >= 0.502) & (v <= 0.580)
    in_band = in_waist_band | in_bust_band

    rib = np.sin(2.0 * np.pi * u * 160.0)
    accent_stripe = (
        ((v >= 0.436) & (v <= 0.445))
        | ((v >= 0.474) & (v <= 0.483))
        | ((v >= 0.517) & (v <= 0.526))
        | ((v >= 0.555) & (v <= 0.564))
    )
    stitch_band = (
        ((np.abs(v - 0.421) < 0.0028) | (np.abs(v - 0.579) < 0.0028) | (np.abs(v - 0.048) < 0.0026))
        & (np.sin(2.0 * np.pi * u * 88.0) > 0.10)
    )
    band_seam = (np.abs(v - 0.420) < 0.0042) | (np.abs(v - 0.580) < 0.0042) | (np.abs(v - 0.048) < 0.0036)

    mod = 1.0 + 0.044 * weave + 0.115 * heather
    mod = np.where(in_band, 0.68 + 0.072 * rib + 0.045 * heather, mod)
    mod = np.where(accent_stripe, mod * 1.38, mod)
    mod = np.where(band_seam, mod * 0.78, mod)
    mod = np.where(stitch_band, mod * 1.28, mod)

    generated: list[str] = []
    swatch_names = list(UNDERWEAR_PALETTES.keys()) if write_all_swatches else [active_color]
    for cname in swatch_names:
        rgb = np.array(UNDERWEAR_PALETTES[cname], dtype=np.float32)
        diff_rgb = np.clip(rgb[None, None, :] * mod[:, :, None], 0.0, 255.0).astype(np.uint8)
        sp_png = tex_work / f"{tex_name}_{cname}.png"
        sp_tpc = override_dir / f"{tex_name}_{cname}.tpc"
        Image.fromarray(diff_rgb, mode="RGB").save(sp_png)
        run_kjk(["mdl", "tex", str(sp_png), "--out", str(sp_tpc), "--format", "dxt1"])
        generated.append(sp_tpc.name)
    active_src = override_dir / f"{tex_name}_{active_color}.tpc"
    active_dst = override_dir / f"{tex_name}.tpc"
    shutil.copy2(active_src, active_dst)
    generated.append(active_dst.name)

    # Heightfield -> tangent-space normal map (readable twill + ribbed elastic + seam bevel)
    h = 0.055 * weave + 0.028 * heather
    h = np.where(in_band, 0.105 * rib + 0.015 * heather, h)
    h = np.where(band_seam, h - 0.12, h)
    h = np.where(stitch_band, h + 0.08, h)
    dhdx = (np.roll(h, -1, axis=1) - np.roll(h, 1, axis=1)) * 6.2
    dhdy = (np.roll(h, -1, axis=0) - np.roll(h, 1, axis=0)) * 6.2
    nx = -dhdx
    ny = dhdy
    nz = np.ones_like(h)
    inv_len = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    n_rgb = np.stack(
        [(nx * inv_len * 0.5 + 0.5), (ny * inv_len * 0.5 + 0.5), (nz * inv_len * 0.5 + 0.5)],
        axis=-1,
    )
    np_path = tex_work / f"{tex_name}_n.png"
    Image.fromarray(np.clip(n_rgb * 255.0, 0.0, 255.0).astype(np.uint8), mode="RGB").save(np_path)
    run_kjk(["mdl", "tex", str(np_path), "--out", str(override_dir / f"{tex_name}_n.tpc"), "--format", "dxt1"])

    # RM map: R=roughness (0.88 matte fabric / 0.76 elastic), G=0 metalness, B=cavity (0.88 / 0.70 seam), A=255 no coat
    rough = np.where(in_band, 0.76, 0.88) + 0.025 * weave
    cavity = np.where(band_seam, 0.70, np.where(in_band, 0.82, 0.88)) + 0.03 * weave
    rm = np.empty((res, res, 4), dtype=np.uint8)
    rm[:, :, 0] = np.clip(rough * 255.0, 10, 248).astype(np.uint8)
    rm[:, :, 1] = 0
    rm[:, :, 2] = np.clip(cavity * 255.0, 115, 250).astype(np.uint8)
    rm[:, :, 3] = 255
    rm_path = tex_work / f"{tex_name}_rm.png"
    Image.fromarray(rm, mode="RGBA").save(rm_path)
    run_kjk(["mdl", "tex", str(rm_path), "--out", str(override_dir / f"{tex_name}_rm.tpc"), "--format", "dxt5"])

    generated.extend([f"{tex_name}_n.tpc", f"{tex_name}_rm.tpc"])
    return generated


def attach_underwear_basis_attrs(basemesh: bpy.types.Object) -> None:
    """Stores canonical `Basis` coordinates and arm/head exclusion weights as FLOAT_VECTOR
    point attributes so `HeroSubdiv` smoothly interpolates them for exact SDF iso-contour clipping."""
    me = basemesh.data
    n_v = len(me.vertices)
    if me.shape_keys and "Basis" in me.shape_keys.key_blocks:
        basis_data = me.shape_keys.key_blocks["Basis"].data
        pts = np.array([[d.co.x, d.co.y, d.co.z] for d in basis_data], dtype=np.float32)
    else:
        pts = np.array([[v.co.x, v.co.y, v.co.z] for v in me.vertices], dtype=np.float32)

    vg_names = {vg.index: vg.name for vg in basemesh.vertex_groups}
    arm_outer = {
        nm for nm in vg_names.values()
        if nm.startswith(("upperarm_", "lowerarm_", "hand_", "index_", "middle_", "ring_", "pinky_", "thumb_"))
    }
    arm_distal = {
        nm for nm in vg_names.values()
        if nm.startswith(("lowerarm_", "hand_", "index_", "middle_", "ring_", "pinky_", "thumb_"))
    }
    excl = np.zeros((n_v, 3), dtype=np.float32)
    for v in me.vertices:
        vi = v.index
        for g in v.groups:
            nm = vg_names.get(g.group)
            if nm is None:
                continue
            w = float(g.weight)
            if nm in arm_outer:
                excl[vi, 0] += w
            if nm in arm_distal:
                excl[vi, 1] += w
            if nm == "head":
                excl[vi, 2] += w

    for aname, arr in (("mpfb_basis_co", pts), ("mpfb_undw_excl", excl)):
        old = me.attributes.get(aname)
        if old is not None:
            me.attributes.remove(old)
        attr = me.attributes.new(name=aname, type="FLOAT_VECTOR", domain="POINT")
        attr.data.foreach_set("vector", arr.ravel())


def _smoothstep_scalar(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / (edge1 - edge0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _smin(a: np.ndarray, b: np.ndarray, k: float) -> np.ndarray:
    h = np.clip(0.5 + 0.5 * (b - a) / k, 0.0, 1.0)
    return b * (1.0 - h) + a * h - k * h * (1.0 - h)


def _smax(a: np.ndarray, b: np.ndarray, k: float) -> np.ndarray:
    return -_smin(-a, -b, k)


def eval_underwear_sdfs(B_co: np.ndarray, B_excl: np.ndarray, is_female: bool):
    """Evaluates smooth analytical garment SDFs in canonical Basis space (x lateral, y<0 front, z up).

    Returns `(F_bot, F_top, z_top, z_bot)` where values >= 0 lie inside the garment.
    """
    x0 = B_co[:, 0].astype(np.float64)
    y0 = B_co[:, 1].astype(np.float64)
    z0 = B_co[:, 2].astype(np.float64)
    ax = np.abs(x0)
    w_arm_outer = B_excl[:, 0].astype(np.float64)
    w_arm_distal = B_excl[:, 1].astype(np.float64)
    w_head = B_excl[:, 2].astype(np.float64)

    # Bottoms (smooth continuous waistband & leg cuffs — zero rectangular steps!)
    excl_b = (w_arm_distal > 0.05) | (z0 > 1.05) | ((z0 < 1.15) & (ax > 0.22))
    if not is_female:
        z_top = 0.942 + 0.010 * (y0 / 0.14)
        z_bot = np.full_like(z0, 0.675)
    else:
        z_top = 0.932 + 0.014 * (y0 / 0.14)
        front_blend = _smoothstep_scalar(-0.02, -0.10, y0)
        z_bot = 0.715 + 0.032 * _smoothstep_scalar(0.05, 0.17, ax) * front_blend
    F_bot = np.where(excl_b, -1.0, np.minimum(z_top - z0, z0 - z_bot))

    # Female athletic sports-bra top with continuous over-the-shoulder straps
    if is_female:
        excl_t = (w_arm_outer > 0.45) | (w_head > 0.05) | (z0 > 1.42) | ((z0 < 1.15) & (ax > 0.22))
        x_armhole = 0.155 - 0.037 * _smoothstep_scalar(1.16, 1.32, z0)
        front_w = _smoothstep_scalar(0.02, -0.04, y0)
        z_front = 1.278 + 0.102 * (np.minimum(ax / 0.105, 1.0) ** 2)
        z_back = 1.245 + 0.135 * (np.minimum(ax / 0.105, 1.0) ** 2)
        z_neck = front_w * z_front + (1.0 - front_w) * z_back
        f_body = _smin(_smin(z0 - 1.120, z_neck - z0, 0.010), x_armhole - ax, 0.012)
        f_strap = np.minimum(0.020 - np.abs(ax - 0.096), np.minimum(z0 - 1.240, 1.415 - z0))
        F_top = np.where(excl_t, -1.0, _smax(f_body, f_strap, 0.014))
    else:
        F_top = np.full_like(F_bot, -1.0)

    return F_bot, F_top, z_top, z_bot


def _blend_skin_weights(
    ju: np.ndarray,
    wu: np.ndarray,
    jv: np.ndarray,
    wv: np.ndarray,
    t: float,
    px: float,
    py: float,
    pelvis_slot: int | None,
    lthigh_slot: int | None,
    rthigh_slot: int | None,
) -> tuple[np.ndarray, np.ndarray]:
    acc: dict[int, float] = {}
    for slot in range(4):
        w0 = float(wu[slot]) * (1.0 - t)
        if w0 > 1e-6:
            j0 = int(ju[slot])
            acc[j0] = acc.get(j0, 0.0) + w0
        w1 = float(wv[slot]) * t
        if w1 > 1e-6:
            j1 = int(jv[slot])
            acc[j1] = acc.get(j1, 0.0) + w1

    # Enforce anatomical hygiene invariants on clipped boundary vertices
    if lthigh_slot is not None and rthigh_slot is not None and lthigh_slot in acc and rthigh_slot in acc:
        if acc[lthigh_slot] >= acc[rthigh_slot]:
            drop_w = acc.pop(rthigh_slot)
            dst = pelvis_slot if (pelvis_slot is not None and abs(px) <= 0.0085 and py < 1.09) else lthigh_slot
            acc[dst] = acc.get(dst, 0.0) + drop_w
        else:
            drop_w = acc.pop(lthigh_slot)
            dst = pelvis_slot if (pelvis_slot is not None and abs(px) <= 0.0085 and py < 1.09) else rthigh_slot
            acc[dst] = acc.get(dst, 0.0) + drop_w

    if pelvis_slot is not None:
        if py < 1.09 and abs(px) <= 0.0083:
            for ts in (lthigh_slot, rthigh_slot):
                if ts is not None and ts in acc:
                    acc[pelvis_slot] = acc.get(pelvis_slot, 0.0) + acc.pop(ts)
        else:
            if px > 0.0148 and lthigh_slot is not None and lthigh_slot in acc:
                acc[pelvis_slot] = acc.get(pelvis_slot, 0.0) + acc.pop(lthigh_slot)
            if px < -0.0148 and rthigh_slot is not None and rthigh_slot in acc:
                acc[pelvis_slot] = acc.get(pelvis_slot, 0.0) + acc.pop(rthigh_slot)

    top4 = sorted(acc.items(), key=lambda kv: kv[1], reverse=True)[:4]
    j_out = np.zeros(4, dtype=ju.dtype)
    w_out = np.zeros(4, dtype=wu.dtype)
    s = sum(w for _, w in top4)
    if s > 1e-8:
        for slot, (j, w) in enumerate(top4):
            j_out[slot] = j
            w_out[slot] = w / s
    else:
        j_out[0] = int(ju[0])
        w_out[0] = 1.0
    return j_out, w_out


def build_fitted_underwear_and_cull_body(
    Vw_b: np.ndarray,
    Nw_b: np.ndarray,
    T_b: np.ndarray,
    VI_b: np.ndarray,
    J4_b: np.ndarray,
    W4_b: np.ndarray,
    B_co: np.ndarray,
    B_excl: np.ndarray,
    is_female: bool,
    pelvis_slot: int | None,
    lthigh_slot: int | None,
    rthigh_slot: int | None,
    prefix: str,
    return_provenance: bool = False,
):
    """Extracts crisp smooth underwear meshes via marching-triangles iso-contour clipping
    against canonical Basis SDFs, bridges female chest volume, adds rolled 3D hem rims,
    builds contour-aligned garment UVs, and culls strictly-interior body triangles (>=12mm inside)."""
    all_uniq, all_inv = np.unique(VI_b, return_inverse=True)
    n_uniq = len(all_uniq)
    rep_b = np.empty(n_uniq, dtype=np.int32)
    # Record first body vertex index for each unique welded vertex
    seen_rep = np.zeros(n_uniq, dtype=bool)
    for bi in range(len(VI_b)):
        wi = int(all_inv[bi])
        if not seen_rep[wi]:
            seen_rep[wi] = True
            rep_b[wi] = bi

    Vw_w = Vw_b[rep_b].astype(np.float64)
    Nw_w = Nw_b[rep_b].astype(np.float64)
    J4_w = J4_b[rep_b]
    W4_w = W4_b[rep_b]
    Bco_w = B_co[rep_b].astype(np.float64)
    Bexcl_w = B_excl[rep_b].astype(np.float64)

    F_bot_w, F_top_w, z_top_w, z_bot_w = eval_underwear_sdfs(Bco_w, Bexcl_w, is_female=is_female)
    Tw = all_inv[T_b]

    # 1. Cull strictly-interior body triangles (>= 12 mm inside either garment) keeping smooth skin skirt
    f_bot_min = np.minimum(np.minimum(F_bot_w[Tw[:, 0]], F_bot_w[Tw[:, 1]]), F_bot_w[Tw[:, 2]])
    f_top_min = np.minimum(np.minimum(F_top_w[Tw[:, 0]], F_top_w[Tw[:, 1]]), F_top_w[Tw[:, 2]])
    keep_body = (f_bot_min < 0.012) & (f_top_min < 0.012)
    T_body_culled = T_b[keep_body]

    thigh_slots = {s for s in (lthigh_slot, rthigh_slot) if s is not None}

    out_V_parts: list[np.ndarray] = []
    out_N_parts: list[np.ndarray] = []
    out_UV_parts: list[np.ndarray] = []
    out_T_parts: list[np.ndarray] = []
    out_J_parts: list[np.ndarray] = []
    out_W_parts: list[np.ndarray] = []
    out_prov_a: list[np.ndarray] = []
    out_prov_b: list[np.ndarray] = []
    out_prov_t: list[np.ndarray] = []
    top_smooth_meta: dict[str, Any] | None = None
    v_base = 0

    for pid, F_w in ((1, F_bot_w), (2, F_top_w)):
        if not np.any(F_w > 0.0):
            continue

        # 2. Exact marching-triangles clipping at iso-contour F == 0
        g_V: list[np.ndarray] = []
        g_N: list[np.ndarray] = []
        g_Bco: list[np.ndarray] = []
        g_zt: list[float] = []
        g_zb: list[float] = []
        g_F: list[float] = []
        g_J: list[np.ndarray] = []
        g_W: list[np.ndarray] = []
        g_prov: list[tuple[int, int, float]] = []
        Tu_list: list[tuple[int, int, int]] = []

        orig_map: dict[int, int] = {}
        edge_map: dict[tuple[int, int], int] = {}

        def _add_orig(wi: int) -> int:
            idx = orig_map.get(wi)
            if idx is None:
                idx = len(g_V)
                g_V.append(Vw_w[wi].copy())
                g_N.append(Nw_w[wi].copy())
                g_Bco.append(Bco_w[wi].copy())
                g_zt.append(float(z_top_w[wi]))
                g_zb.append(float(z_bot_w[wi]))
                g_F.append(float(F_w[wi]))
                g_J.append(J4_w[wi].copy())
                g_W.append(W4_w[wi].copy())
                sv = int(all_uniq[wi])
                g_prov.append((sv, sv, 0.0))
                orig_map[wi] = idx
            return idx

        def _add_cut(u: int, v: int) -> int:
            fu = float(F_w[u])
            fv = float(F_w[v])
            denom = fu - fv
            t = 0.5 if abs(denom) < 1e-12 else (fu / denom)
            if t <= 0.08:
                return _add_orig(u)
            if t >= 0.92:
                return _add_orig(v)
            ek = (u, v) if u < v else (v, u)
            idx = edge_map.get(ek)
            if idx is not None:
                return idx
            p_new = (1.0 - t) * Vw_w[u] + t * Vw_w[v]
            n_new = (1.0 - t) * Nw_w[u] + t * Nw_w[v]
            nl = float(np.linalg.norm(n_new))
            n_new = (n_new / nl) if nl > 1e-12 else Nw_w[u].copy()
            b_new = (1.0 - t) * Bco_w[u] + t * Bco_w[v]
            zt_new = (1.0 - t) * float(z_top_w[u]) + t * float(z_top_w[v])
            zb_new = (1.0 - t) * float(z_bot_w[u]) + t * float(z_bot_w[v])
            j_new, w_new = _blend_skin_weights(
                J4_w[u], W4_w[u], J4_w[v], W4_w[v], t, float(p_new[0]), float(p_new[1]),
                pelvis_slot, lthigh_slot, rthigh_slot,
            )
            idx = len(g_V)
            g_V.append(p_new)
            g_N.append(n_new)
            g_Bco.append(b_new)
            g_zt.append(zt_new)
            g_zb.append(zb_new)
            g_F.append(0.0)
            g_J.append(j_new)
            g_W.append(w_new)
            g_prov.append((int(all_uniq[u]), int(all_uniq[v]), float(t)))
            edge_map[ek] = idx
            return idx

        def _emit_tri(i0: int, i1: int, i2: int) -> None:
            if i0 != i1 and i1 != i2 and i2 != i0:
                Tu_list.append((i0, i1, i2))

        for wa, wb, wc in Tw:
            a, b, c = int(wa), int(wb), int(wc)
            fa, fb, fc = float(F_w[a]), float(F_w[b]), float(F_w[c])
            in_a, in_b, in_c = fa >= 0.0, fb >= 0.0, fc >= 0.0
            n_in = int(in_a) + int(in_b) + int(in_c)
            if n_in == 0:
                continue
            if n_in == 3:
                _emit_tri(_add_orig(a), _add_orig(b), _add_orig(c))
            elif n_in == 1:
                # Rotate so inside vertex is first (preserves original CCW winding!)
                if in_a:
                    v0, v1, v2 = a, b, c
                elif in_b:
                    v0, v1, v2 = b, c, a
                else:
                    v0, v1, v2 = c, a, b
                _emit_tri(_add_orig(v0), _add_cut(v0, v1), _add_cut(v0, v2))
            else:
                # Rotate so outside vertex is first (preserves original CCW winding!)
                if not in_a:
                    v0, v1, v2 = a, b, c
                elif not in_b:
                    v0, v1, v2 = b, c, a
                else:
                    v0, v1, v2 = c, a, b
                c1 = _add_cut(v1, v0)
                c2 = _add_cut(v2, v0)
                i1 = _add_orig(v1)
                i2 = _add_orig(v2)
                _emit_tri(i1, i2, c2)
                _emit_tri(i1, c2, c1)

        if not Tu_list:
            continue

        n_u = len(g_V)
        Tu = np.array(Tu_list, dtype=np.int32)
        V_orig = np.array(g_V, dtype=np.float64)
        Bco_u = np.array(g_Bco, dtype=np.float64)
        zt_u = np.array(g_zt, dtype=np.float64)
        zb_u = np.array(g_zb, dtype=np.float64)
        F_u = np.array(g_F, dtype=np.float64)
        J_u = np.array(g_J, dtype=J4_b.dtype)
        W_u = np.array(g_W, dtype=W4_b.dtype)
        VI_u = np.arange(n_u, dtype=np.int32)
        N_orig = _welded_area_normals(V_orig, Tu, VI_u)

        # Open boundary directed edges (clean closed iso-contour hem loops!)
        dir_edges: set[tuple[int, int]] = set()
        nbrs: list[set[int]] = [set() for _ in range(n_u)]
        for a, b, c in Tu:
            ai, bi, ci = int(a), int(b), int(c)
            dir_edges.add((ai, bi))
            dir_edges.add((bi, ci))
            dir_edges.add((ci, ai))
            nbrs[ai].add(bi); nbrs[ai].add(ci)
            nbrs[bi].add(ai); nbrs[bi].add(ci)
            nbrs[ci].add(ai); nbrs[ci].add(bi)
        bnd_edges = [(a, b) for (a, b) in dir_edges if (b, a) not in dir_edges]
        is_bnd = np.zeros(n_u, dtype=bool)
        for a, b in bnd_edges:
            is_bnd[a] = True
            is_bnd[b] = True

        # Strict X-band safety for thigh-weighted vertices (guarantees mid_thigh == 0.00000)
        has_thigh = np.zeros(n_u, dtype=bool)
        if thigh_slots:
            for slot in range(4):
                for ts in thigh_slots:
                    has_thigh |= (J_u[:, slot] == ts) & (W_u[:, slot] > 1e-5)

        def _clamp_x_safety(pos: np.ndarray) -> None:
            for idx in range(n_u):
                ox = float(V_orig[idx, 0])
                nx = float(pos[idx, 0])
                if ox > 0.0 and nx < 0.0005:
                    nx = 0.0005
                elif ox < 0.0 and nx > -0.0005:
                    nx = -0.0005
                if has_thigh[idx]:
                    aox = abs(ox)
                    sgn = 1.0 if ox >= 0.0 else -1.0
                    if aox > 0.0080 and abs(nx) <= 0.0083:
                        nx = sgn * 0.0084
                    elif aox <= 0.0080 and abs(nx) > 0.0080:
                        nx = sgn * 0.0079
                    if aox <= 0.0150 and abs(nx) > 0.0148:
                        nx = sgn * 0.0148
                pos[idx, 0] = nx

        # 3. Surface smoothing: Taubin on bottoms; Area-Weighted Smooth-Frame Quadratic MLS on female sports bra
        V_sm = V_orig.copy()
        cup_normal_blend = None
        top_fc_meta = None
        if pid == 1:
            for _ in range(3):
                for factor in (0.45, -0.47):
                    V_next = V_sm.copy()
                    for i in range(n_u):
                        if is_bnd[i] or not nbrs[i]:
                            continue
                        avg = V_sm[list(nbrs[i])].mean(axis=0)
                        V_next[i] = V_sm[i] + factor * (avg - V_sm[i])
                    dn = np.sum((V_next - V_orig) * N_orig, axis=1)
                    bad = (~is_bnd) & (dn < 0.0)
                    if np.any(bad):
                        V_next[bad] -= dn[bad, None] * N_orig[bad]
                    _clamp_x_safety(V_next)
                    V_sm = V_next
        else:
            # Gentle 3-pass Taubin on back/side interior vertices outside front chest
            fc_mask = (Bco_u[:, 1] < -0.01) & (Bco_u[:, 2] >= 1.10) & (Bco_u[:, 2] <= 1.36)
            for _ in range(3):
                for factor in (0.35, -0.36):
                    V_next = V_sm.copy()
                    for i in range(n_u):
                        if is_bnd[i] or fc_mask[i] or not nbrs[i]:
                            continue
                        avg = V_sm[list(nbrs[i])].mean(axis=0)
                        V_next[i] = V_sm[i] + factor * (avg - V_sm[i])
                    dn = np.sum((V_next - V_orig) * N_orig, axis=1)
                    bad = (~is_bnd) & (~fc_mask) & (dn < 0.0)
                    if np.any(bad):
                        V_next[bad] -= dn[bad, None] * N_orig[bad]
                    V_sm = V_next

            # Area-Weighted Smooth-Frame Quadratic MLS across front chest (suppresses dense 0.5mm nipple rings!)
            p0 = V_orig[Tu[:, 0]]
            p1 = V_orig[Tu[:, 1]]
            p2 = V_orig[Tu[:, 2]]
            t_area = 0.5 * np.linalg.norm(np.cross(p1 - p0, p2 - p0), axis=1)
            A_u = np.zeros(n_u, dtype=np.float64)
            for corner in range(3):
                np.add.at(A_u, Tu[:, corner], t_area / 3.0)

            fc_idx = np.where(fc_mask)[0]
            if len(fc_idx) > 0:
                nip_c = np.array([0.0803, -0.1579, 1.1997], dtype=np.float64)
                b_abs = Bco_u[fc_idx].copy()
                b_abs[:, 0] = np.abs(b_abs[:, 0])
                d_nip = np.linalg.norm(b_abs - nip_c[None, :], axis=1)
                cap_w = np.clip((d_nip - 0.022) / 0.012, 0.0, 1.0) ** 2

                V_fc = V_orig[fc_idx]
                N_fc = N_orig[fc_idx]
                A_fc = A_u[fc_idx]
                D2 = np.sum((V_fc[:, None, :] - V_fc[None, :, :]) ** 2, axis=2)

                # Smooth reference normal (excludes nipple/areola walls so flips == 0)
                W_n = A_fc[None, :] * np.exp(-0.5 * D2 / (0.038 ** 2)) * (0.0005 + 0.9995 * cap_w[None, :])
                N_ref = W_n @ N_fc
                N_ref /= np.maximum(np.linalg.norm(N_ref, axis=1, keepdims=True), 1e-12)

                V_mls = V_fc.copy()
                sigma = 0.038
                side_x = Bco_u[fc_idx, 0]
                ridge = np.diag([1e-8, 1e-4, 1e-4, 2e-3, 2e-3, 2e-3])
                for k in range(len(fc_idx)):
                    blend = float(np.clip((F_u[fc_idx[k]] - 0.008) / 0.020, 0.0, 1.0))
                    if blend <= 1e-4:
                        continue
                    cup_zone = float(np.clip((0.060 - d_nip[k]) / 0.024, 0.0, 1.0))
                    cup_zone = cup_zone * cup_zone * (3.0 - 2.0 * cup_zone)
                    if cup_zone <= 1e-4:
                        continue
                    pi = V_fc[k]
                    ni = N_ref[k]
                    ref_ax = np.array([1.0, 0.0, 0.0]) if abs(ni[0]) < 0.8 else np.array([0.0, 1.0, 0.0])
                    t1 = np.cross(ni, ref_ax)
                    t1 /= np.linalg.norm(t1)
                    t2 = np.cross(ni, t1)
                    same_side = (side_x * side_x[k]) >= -0.0001
                    loc = (D2[k] < (2.8 * sigma) ** 2) & same_side
                    w = A_fc[loc] * np.exp(-0.5 * D2[k, loc] / (sigma * sigma)) * (0.0002 + 0.9998 * cap_w[loc])
                    ws = float(w.sum())
                    if ws < 1e-12:
                        continue
                    wn = w / ws
                    dl = V_fc[loc] - pi[None, :]
                    un = (dl @ t1) / sigma
                    vn_l = (dl @ t2) / sigma
                    h_l = dl @ ni
                    X = np.column_stack([np.ones_like(un), un, vn_l, un * un, un * vn_l, vn_l * vn_l])
                    Xw = X * wn[:, None]
                    coef = np.linalg.solve(Xw.T @ X + ridge, Xw.T @ h_l)
                    V_mls[k] = pi + (blend * cup_zone * float(coef[0])) * ni

                # Outward-only spatial Gaussian sternum bridge (fades to 0 before neckline!)
                W_st = A_fc[None, :] * np.exp(-0.5 * D2 / (0.025 ** 2))
                W_st /= np.maximum(W_st.sum(axis=1, keepdims=True), 1e-12)
                V_avg = W_st @ V_mls
                dn_br = np.sum((V_avg - V_mls) * N_ref, axis=1)
                bridge_fade = _smoothstep_scalar(0.012, 0.038, F_u[fc_idx])
                V_br = V_mls + (np.maximum(dn_br, 0.0) * bridge_fade * 0.85)[:, None] * N_ref

                # Micro-ripple Gaussian polish on cup cap (sigma=9mm)
                D2_f = np.sum((V_br[:, None, :] - V_br[None, :, :]) ** 2, axis=2)
                W_pol = A_fc[None, :] * np.exp(-0.5 * D2_f / (0.009 ** 2))
                W_pol /= np.maximum(W_pol.sum(axis=1, keepdims=True), 1e-12)
                cap_pol = np.clip((0.036 - d_nip) / 0.014, 0.0, 1.0) * bridge_fade
                V_final = V_br * (1.0 - cap_pol[:, None]) + (W_pol @ V_br) * cap_pol[:, None]
                V_sm[fc_idx] = V_final

                cup_normal_blend = (fc_idx, A_fc, D2_f, cap_pol)
                top_fc_meta = {
                    "fc_idx": fc_idx,
                    "A_fc": A_fc,
                    "D2_f": D2_f,
                    "cap_w": cap_w,
                    "d_nip": d_nip,
                    "F_u": F_u,
                    "N_orig": N_orig,
                }

            # 4-pass tangential smoothing along open neckline/armhole/underbust boundary loops
            bnd_nbrs: dict[int, list[int]] = {}
            for ba, bb in bnd_edges:
                bnd_nbrs.setdefault(ba, []).append(bb)
                bnd_nbrs.setdefault(bb, []).append(ba)
            for _ in range(4):
                V_bnext = V_sm.copy()
                for bi, blist in bnd_nbrs.items():
                    if len(blist) < 2:
                        continue
                    avg = V_sm[blist].mean(axis=0)
                    delta = 0.30 * (avg - V_sm[bi])
                    delta = delta - float(np.dot(delta, N_orig[bi])) * N_orig[bi]
                    V_bnext[bi] = V_sm[bi] + delta
                V_sm = V_bnext

        N_sm = _welded_area_normals(V_sm, Tu, VI_u)
        if cup_normal_blend is not None:
            fc_idx, A_fc, D2_f, cap_pol = cup_normal_blend
            W_ns = A_fc[None, :] * np.exp(-0.5 * D2_f / (0.012 ** 2))
            N_sm_cap = W_ns @ N_sm[fc_idx]
            N_sm_cap /= np.maximum(np.linalg.norm(N_sm_cap, axis=1, keepdims=True), 1e-12)
            N_bl = N_sm[fc_idx] * (1.0 - cap_pol[:, None]) + N_sm_cap * cap_pol[:, None]
            N_bl /= np.maximum(np.linalg.norm(N_bl, axis=1, keepdims=True), 1e-12)
            N_sm[fc_idx] = N_bl
        flip_n = np.sum(N_sm * N_orig, axis=1) < 0.0
        if np.any(flip_n):
            N_sm[flip_n] = N_orig[flip_n]

        # 4. Outward clearance offset
        if pid == 1:
            ax = np.abs(V_orig[:, 0])
            hy = V_orig[:, 1]
            flank = _smoothstep_scalar(0.105, 0.145, ax) * (1.0 - _smoothstep_scalar(0.96, 1.05, hy))
            off_m = 0.0022 * (1.0 - flank) + 0.00145 * flank
            off_m = np.where(is_bnd, 0.00150, off_m)
        else:
            chest_off = _smoothstep_scalar(0.01, -0.025, Bco_u[:, 1]) * (
                _smoothstep_scalar(1.12, 1.16, Bco_u[:, 2]) * (1.0 - _smoothstep_scalar(1.30, 1.35, Bco_u[:, 2]))
            )
            off_m = 0.0018 * (1.0 - chest_off) + 0.0026 * chest_off
            off_m = np.where(is_bnd, 0.00140, off_m)

        V_outer = V_sm + N_sm * off_m[:, None]
        _clamp_x_safety(V_outer)

        # 5. Contour-aligned cylindrical garment UVs (glTF v=0 top, v=1 bottom)
        u_raw = (np.arctan2(V_orig[:, 0], -V_orig[:, 2]) / (2.0 * np.pi)) + 0.5
        if pid == 1:
            yn = np.clip((Bco_u[:, 2] - zb_u) / np.maximum(zt_u - zb_u, 0.05), 0.0, 1.0)
            v_raw = 0.03 + yn * 0.46
        else:
            yn = np.clip((Bco_u[:, 2] - 1.120) / 0.28, 0.0, 1.0)
            v_raw = 0.51 + yn * 0.46

        p_V: list[np.ndarray] = [V_outer[i] for i in range(n_u)]
        p_N: list[np.ndarray] = [N_sm[i] for i in range(n_u)]
        p_UV: list[tuple[float, float]] = [(float(u_raw[i]), float(v_raw[i])) for i in range(n_u)]
        p_J: list[np.ndarray] = [J_u[i] for i in range(n_u)]
        p_W: list[np.ndarray] = [W_u[i] for i in range(n_u)]
        p_prov: list[tuple[int, int, float]] = [g_prov[i] for i in range(n_u)]
        p_orig_u: list[int] = list(range(n_u))
        wrap_dup: dict[int, int] = {}

        def _get_wrapped(idx: int) -> int:
            d = wrap_dup.get(idx)
            if d is None:
                d = len(p_V)
                p_V.append(V_outer[idx])
                p_N.append(N_sm[idx])
                p_UV.append((float(u_raw[idx]) + 1.0, float(v_raw[idx])))
                p_J.append(J_u[idx])
                p_W.append(W_u[idx])
                p_prov.append(g_prov[idx])
                p_orig_u.append(idx)
                wrap_dup[idx] = d
            return d

        p_T: list[tuple[int, int, int]] = []
        for a, b, c in Tu:
            ia, ib, ic = int(a), int(b), int(c)
            us = (u_raw[ia], u_raw[ib], u_raw[ic])
            if max(us) - min(us) > 0.5:
                if u_raw[ia] < 0.5:
                    ia = _get_wrapped(ia)
                if u_raw[ib] < 0.5:
                    ib = _get_wrapped(ib)
                if u_raw[ic] < 0.5:
                    ic = _get_wrapped(ic)
            p_T.append((ia, ib, ic))

        # 6. Rolled 3D hem rim along every continuous boundary edge down to +0.25mm off skin
        V_inner = V_orig + N_orig * 0.00025
        if pid == 2:
            V_inner[is_bnd] = V_sm[is_bnd] + N_orig[is_bnd] * 0.00025
        _clamp_x_safety(V_inner)
        inner_dup: dict[tuple[int, bool], int] = {}

        def _get_inner(idx: int, wrap: bool) -> int:
            key = (idx, wrap)
            d = inner_dup.get(key)
            if d is None:
                d = len(p_V)
                p_V.append(V_inner[idx])
                p_N.append(N_orig[idx])
                p_UV.append((float(u_raw[idx]) + (1.0 if wrap else 0.0), float(v_raw[idx])))
                p_J.append(J_u[idx])
                p_W.append(W_u[idx])
                p_prov.append(g_prov[idx])
                p_orig_u.append(idx)
                inner_dup[key] = d
            return d

        for a, b in bnd_edges:
            oa, ob = int(a), int(b)
            wrap_seam = abs(float(u_raw[oa]) - float(u_raw[ob])) > 0.5
            wa_flag = wrap_seam and float(u_raw[oa]) < 0.5
            wb_flag = wrap_seam and float(u_raw[ob]) < 0.5
            oa_uv = _get_wrapped(oa) if wa_flag else oa
            ob_uv = _get_wrapped(ob) if wb_flag else ob
            ia = _get_inner(oa, wa_flag)
            ib = _get_inner(ob, wb_flag)
            e_dir = V_outer[ob] - V_outer[oa]
            in_dir = V_inner[oa] - V_outer[oa]
            n_tri = np.cross(V_inner[oa] - V_outer[oa], V_inner[ob] - V_outer[oa])
            out_edge = np.cross(e_dir, 0.5 * (N_sm[oa] + N_sm[ob]))
            if float(np.dot(n_tri, out_edge)) < 0.0:
                p_T.append((oa_uv, ib, ia))
                p_T.append((oa_uv, ob_uv, ib))
            else:
                p_T.append((oa_uv, ia, ib))
                p_T.append((oa_uv, ib, ob_uv))
            if np.linalg.norm(in_dir) > 1e-8 and np.linalg.norm(out_edge) > 1e-8:
                en = out_edge / np.linalg.norm(out_edge)
                p_N[ia] = 0.5 * p_N[ia] + 0.5 * en
                nl = float(np.linalg.norm(p_N[ia]))
                if nl > 1e-8:
                    p_N[ia] = p_N[ia] / nl

        arr_V = np.array(p_V, dtype=np.float32)
        arr_N = np.array(p_N, dtype=np.float32)
        arr_UV = np.array(p_UV, dtype=np.float32)
        arr_T = np.array(p_T, dtype=np.int32) + v_base
        arr_J = np.array(p_J, dtype=J4_b.dtype)
        arr_W = np.array(p_W, dtype=W4_b.dtype)
        arr_pa = np.array([pv[0] for pv in p_prov], dtype=np.int32)
        arr_pb = np.array([pv[1] for pv in p_prov], dtype=np.int32)
        arr_pt = np.array([pv[2] for pv in p_prov], dtype=np.float32)
        if pid == 2 and top_fc_meta is not None:
            top_fc_meta["v_offset"] = v_base
            top_fc_meta["n_u"] = n_u
            top_fc_meta["n_total"] = len(arr_V)
            top_fc_meta["orig_u_of_p"] = np.array(p_orig_u, dtype=np.int32)
            # Precompute smooth outward-biased weight matrix for female sports-bra morph deltas
            fc_idx = top_fc_meta["fc_idx"]
            A_fc = top_fc_meta["A_fc"]
            D2_f = top_fc_meta["D2_f"]
            cap_w = top_fc_meta["cap_w"]
            W_bra = A_fc[None, :] * np.exp(-0.5 * D2_f / (0.038 ** 2)) * (0.0005 + 0.9995 * cap_w[None, :])
            W_bra /= np.maximum(W_bra.sum(axis=1, keepdims=True), 1e-12)
            top_fc_meta["W_bra"] = W_bra
            F_fc = top_fc_meta["F_u"][fc_idx]
            top_fc_meta["F_fc"] = F_fc
            blend_fc = np.clip((F_fc - 0.008) / 0.016, 0.0, 1.0)
            cz_fc = np.clip((0.068 - top_fc_meta["d_nip"]) / 0.024, 0.0, 1.0)
            cz_fc = cz_fc * cz_fc * (3.0 - 2.0 * cz_fc)
            top_fc_meta["blend_fc"] = blend_fc * cz_fc
            top_smooth_meta = top_fc_meta
        v_base += len(arr_V)
        out_V_parts.append(arr_V)
        out_N_parts.append(arr_N)
        out_UV_parts.append(arr_UV)
        out_T_parts.append(arr_T)
        out_J_parts.append(arr_J)
        out_W_parts.append(arr_W)
        out_prov_a.append(arr_pa)
        out_prov_b.append(arr_pb)
        out_prov_t.append(arr_pt)

    if not out_T_parts:
        if return_provenance:
            return T_body_culled, None, None
        return T_body_culled, None

    undw = (
        np.concatenate(out_V_parts, axis=0),
        np.concatenate(out_N_parts, axis=0),
        np.concatenate(out_UV_parts, axis=0),
        np.concatenate(out_T_parts, axis=0),
        np.concatenate(out_J_parts, axis=0),
        np.concatenate(out_W_parts, axis=0),
    )
    print(
        f"[{prefix}:underwear] sdf_clipped=({len(undw[0])}v, {len(undw[3])}t) "
        f"body_culled={int((~keep_body).sum())}/{len(T_b)} tris",
        flush=True,
    )
    if return_provenance:
        undw_prov = {
            "vi_a": np.concatenate(out_prov_a, axis=0),
            "vi_b": np.concatenate(out_prov_b, axis=0),
            "t": np.concatenate(out_prov_t, axis=0),
            "top_smooth": top_smooth_meta,
        }
        return T_body_culled, undw, undw_prov
    return T_body_culled, undw


MACRO_KEYS: tuple[str, ...] = (
    "gender",
    "age",
    "muscle",
    "weight",
    "proportions",
    "height",
    "cupsize",
    "firmness",
)
RACE_KEYS: tuple[str, ...] = ("caucasian", "asian", "african")

# Exact 34 curated bipolar slider definitions (kept 100% synced with crates/kjk_studio/src/mpfb.rs).
CURATED_BIPOLAR_CHANNELS: tuple[tuple[str, str, str], ...] = (
    # Face (18)
    ("head_width", "head/head-scale-horiz-decr", "head/head-scale-horiz-incr"),
    ("head_length", "head/head-scale-vert-decr", "head/head-scale-vert-incr"),
    ("face_shape", "head/head-oval", "head/head-square"),
    ("forehead_height", "forehead/forehead-scale-vert-decr", "forehead/forehead-scale-vert-incr"),
    ("brow_height", "eyebrows/eyebrows-trans-down", "eyebrows/eyebrows-trans-up"),
    ("brow_tilt", "eyebrows/eyebrows-angle-down", "eyebrows/eyebrows-angle-up"),
    ("eye_size", "eyes/eye-scale-decr", "eyes/eye-scale-incr"),
    ("eye_spacing", "eyes/eye-trans-in", "eyes/eye-trans-out"),
    ("nose_width", "nose/nose-width1-decr", "nose/nose-width1-incr"),
    ("nose_length", "nose/nose-scale-vert-decr", "nose/nose-scale-vert-incr"),
    ("nose_tip", "nose/nose-point-down", "nose/nose-point-up"),
    ("cheekbones", "cheek/cheek-bones-decr", "cheek/cheek-bones-incr"),
    ("cheek_fullness", "cheek/cheek-volume-decr", "cheek/cheek-volume-incr"),
    ("mouth_width", "mouth/mouth-scale-horiz-decr", "mouth/mouth-scale-horiz-incr"),
    ("upper_lip", "mouth/mouth-upperlip-height-decr", "mouth/mouth-upperlip-height-incr"),
    ("chin_width", "chin/chin-width-decr", "chin/chin-width-incr"),
    ("chin_projection", "chin/chin-prominent-decr", "chin/chin-prominent-incr"),
    ("jaw_drop", "chin/chin-jaw-drop-decr", "chin/chin-jaw-drop-incr"),
    # Body (16)
    ("neck_width", "neck/neck-scale-horiz-decr", "neck/neck-scale-horiz-incr"),
    ("neck_length", "neck/neck-scale-vert-decr", "neck/neck-scale-vert-incr"),
    ("shoulder_width", "torso/measure-shoulder-dist-decr", "torso/measure-shoulder-dist-incr"),
    ("torso_width", "torso/torso-scale-horiz-decr", "torso/torso-scale-horiz-incr"),
    ("chest_depth", "torso/torso-scale-depth-decr", "torso/torso-scale-depth-incr"),
    ("torso_vshape", "torso/torso-vshape-decr", "torso/torso-vshape-incr"),
    ("pectorals", "torso/torso-muscle-pectoral-decr", "torso/torso-muscle-pectoral-incr"),
    ("waist_size", "torso/measure-waist-circ-decr", "torso/measure-waist-circ-incr"),
    ("stomach_tone", "stomach/stomach-tone-decr", "stomach/stomach-tone-incr"),
    ("hip_width", "hip/hip-scale-horiz-decr", "hip/hip-scale-horiz-incr"),
    ("hip_depth", "hip/hip-scale-depth-decr", "hip/hip-scale-depth-incr"),
    ("glute_volume", "buttocks/buttocks-volume-decr", "buttocks/buttocks-volume-incr"),
    ("upperarm_muscle", "arms/upperarm-muscle-decr", "arms/upperarm-muscle-incr"),
    ("forearm_muscle", "arms/lowerarm-muscle-decr", "arms/lowerarm-muscle-incr"),
    ("thigh_muscle", "legs/upperleg-muscle-decr", "legs/upperleg-muscle-incr"),
    ("calf_muscle", "legs/lowerleg-muscle-decr", "legs/lowerleg-muscle-incr"),
)


def _write_u16_str(f, s: str) -> None:
    b = s.encode("utf-8")
    f.write(struct.pack("<H", len(b)))
    f.write(b)


def _read_basemesh_subdiv_gltf(basemesh: bpy.types.Object) -> tuple[np.ndarray, np.ndarray]:
    deps = bpy.context.evaluated_depsgraph_get()
    ev = basemesh.evaluated_get(deps)
    me = ev.to_mesh()
    nv = len(me.vertices)
    co = np.empty(nv * 3, dtype=np.float32)
    nrm = np.empty(nv * 3, dtype=np.float32)
    me.vertices.foreach_get("co", co)
    me.vertices.foreach_get("normal", nrm)
    ev.to_mesh_clear()
    co = co.reshape(nv, 3).astype(np.float64)
    nrm = nrm.reshape(nv, 3).astype(np.float64)
    mw = np.asarray(ev.matrix_world, dtype=np.float64)
    rot = np.asarray(ev.matrix_world.to_3x3().normalized(), dtype=np.float64)
    bw = co @ mw[:3, :3].T + mw[:3, 3]
    bn = nrm @ rot.T
    bn /= np.maximum(np.linalg.norm(bn, axis=1, keepdims=True), 1e-12)
    # blender_to_gltf: (-x, z, y)
    V_g = np.column_stack([-bw[:, 0], bw[:, 2], bw[:, 1]])
    N_g = np.column_stack([-bn[:, 0], bn[:, 2], bn[:, 1]])
    return V_g, N_g


def _fast_vertex_normals(V: np.ndarray, T: np.ndarray) -> np.ndarray:
    accum = np.zeros_like(V, dtype=np.float64)
    p0 = V[T[:, 0]]
    p1 = V[T[:, 1]]
    p2 = V[T[:, 2]]
    fn = np.cross(p1 - p0, p2 - p0)
    np.add.at(accum, T[:, 0], fn)
    np.add.at(accum, T[:, 1], fn)
    np.add.at(accum, T[:, 2], fn)
    lens = np.linalg.norm(accum, axis=1, keepdims=True)
    ok = lens[:, 0] > 1e-12
    out = np.zeros_like(accum)
    out[ok] = accum[ok] / lens[ok]
    out[~ok] = np.array([0.0, 1.0, 0.0])
    return out


class _MhcloRig:
    """Vectorized NumPy evaluator matching MPFB2 `ClothesService.fit_clothes_to_human`."""

    def __init__(self, obj: bpy.types.Object, mhclo_path: Path, mw_saved: Matrix, scale_factor: float):
        from bl_ext.user_default.mpfb.entities.clothes.mhclo import Mhclo

        mhclo = Mhclo()
        mhclo.load(str(mhclo_path))
        nv = len(obj.data.vertices)
        v0 = np.zeros(nv, dtype=np.int32)
        v1 = np.zeros(nv, dtype=np.int32)
        v2 = np.zeros(nv, dtype=np.int32)
        w0 = np.zeros(nv, dtype=np.float64)
        w1 = np.zeros(nv, dtype=np.float64)
        w2 = np.zeros(nv, dtype=np.float64)
        off = np.zeros((nv, 3), dtype=np.float64)
        for i in range(nv):
            info = mhclo.verts[i]
            hv = info["verts"]
            hw = info["weights"]
            ho = info["offsets"]
            v0[i], v1[i], v2[i] = int(hv[0]), int(hv[1]), int(hv[2])
            w0[i], w1[i], w2[i] = float(hw[0]), float(hw[1]), float(hw[2])
            off[i] = (float(ho[0]), float(ho[1]), float(ho[2]))
        self.v0, self.v1, self.v2 = v0, v1, v2
        self.w0, self.w1, self.w2 = w0, w1, w2
        self.off = off
        self.x_scale = mhclo.x_scale
        self.y_scale = mhclo.y_scale
        self.z_scale = mhclo.z_scale
        self.scale_factor = float(scale_factor)
        self.mw = np.asarray(mw_saved, dtype=np.float64)
        me = obj.data
        me.calc_loop_triangles()
        self.tris = np.array([list(t.vertices) for t in me.loop_triangles], dtype=np.int32)

    def eval_gltf(self, H_local: np.ndarray, mw_override: Matrix | None = None) -> tuple[np.ndarray, np.ndarray]:
        n_h = len(H_local)
        if self.x_scale:
            x0, x1, xd = self.x_scale
            y0, y1, yd = self.y_scale
            z0, z1, zd = self.z_scale
            sx = abs(float(H_local[x0, 0] - H_local[x1, 0])) / float(xd)
            sy = abs(float(H_local[y0, 2] - H_local[y1, 2])) / float(yd)
            sz = abs(float(H_local[z0, 1] - H_local[z1, 1])) / float(zd)
        else:
            sx = sy = sz = self.scale_factor
        valid = (self.v0 < n_h) & (self.v1 < n_h) & (self.v2 < n_h)
        off_s = np.column_stack([self.off[:, 0] * sx, self.off[:, 1] * sz, self.off[:, 2] * sy])
        pos_l = (
            self.w0[:, None] * H_local[np.minimum(self.v0, n_h - 1)]
            + self.w1[:, None] * H_local[np.minimum(self.v1, n_h - 1)]
            + self.w2[:, None] * H_local[np.minimum(self.v2, n_h - 1)]
            + off_s
        )
        if not np.all(valid):
            pos_l[~valid] = 0.0
        mw = np.asarray(mw_override, dtype=np.float64) if mw_override is not None else self.mw
        pos_w = pos_l @ mw[:3, :3].T + mw[:3, 3]
        V_g = np.column_stack([-pos_w[:, 0], pos_w[:, 2], pos_w[:, 1]])
        N_g = _fast_vertex_normals(V_g, self.tris) if len(self.tris) > 0 else np.zeros_like(V_g)
        return V_g, N_g


def _build_kd_map_5d(src_pos: np.ndarray, src_uv: np.ndarray, dst_pos: np.ndarray, dst_uv: np.ndarray, label: str) -> tuple[np.ndarray, float]:
    kd = KDTree(len(src_pos))
    for i in range(len(src_pos)):
        p = src_pos[i]
        kd.insert((float(p[0]), float(p[1]), float(p[2])), i)
    kd.balance()
    out = np.empty(len(dst_pos), dtype=np.int32)
    max_d = 0.0
    for i in range(len(dst_pos)):
        p = dst_pos[i]
        du, dv = float(dst_uv[i, 0]), float(dst_uv[i, 1])
        hits = kd.find_range((float(p[0]), float(p[1]), float(p[2])), 0.0008)
        if not hits:
            _, best_idx, best_dist = kd.find((float(p[0]), float(p[1]), float(p[2])))
        else:
            best_idx = hits[0][1]
            best_dist = hits[0][2]
            best_score = best_dist + 0.01 * (abs(float(src_uv[best_idx, 0]) - du) + abs(float(src_uv[best_idx, 1]) - dv))
            for _, idx, dist in hits[1:]:
                score = dist + 0.01 * (abs(float(src_uv[idx, 0]) - du) + abs(float(src_uv[idx, 1]) - dv))
                if score < best_score:
                    best_score = score
                    best_idx = idx
                    best_dist = dist
        out[i] = int(best_idx)
        if best_dist > max_d:
            max_d = float(best_dist)
    if max_d > 0.0005:
        raise RuntimeError(f"Morph bank KDTree match error too high on {label}: {max_d * 1000.0:.3f}mm (> 0.5mm)")
    return out, max_d


AGE_MIN = 0.28
SKELETAL_BIPOLAR_IDS = {"shoulder_width", "neck_length", "torso_width", "hip_width"}


def _reset_rig_pose(rig: bpy.types.Object) -> None:
    for pb in rig.pose.bones:
        pb.location = (0.0, 0.0, 0.0)
        pb.rotation_quaternion = (1.0, 0.0, 0.0, 0.0)
        pb.rotation_euler = (0.0, 0.0, 0.0)
        pb.scale = (1.0, 1.0, 1.0)


def bake_realtime_morph_bank(
    *,
    prefix: str,
    is_female: bool,
    spec: dict[str, Any],
    macro_neutral: dict[str, Any],
    basemesh: bpy.types.Object,
    rig: bpy.types.Object,
    target_h: float,
    ref_eye_world: np.ndarray,
    ref_b_ni: dict[str, int],
    ref_b_world: list[np.ndarray],
    att_rigs: dict[str, _MhcloRig],
    hh_pos: np.ndarray,
    body_stem: str,
    head_stem: str,
    override_dir: Path,
    cwork: Path,
    morph_dir: Path,
    prepack_body: tuple[np.ndarray, np.ndarray, np.ndarray],
    prepack_undw: tuple[np.ndarray, np.ndarray, dict[str, Any]] | None,
    prepack_head: tuple[np.ndarray, np.ndarray, np.ndarray],
    att_ex_world: dict[str, tuple[str, np.ndarray]],
    VI_b: np.ndarray,
    VI_h: np.ndarray,
    TargetService,
    smoothed_sks: set[str] | None = None,
) -> Path:
    """Bakes a compact binary `.mpfbm` real-time morph bank mapped directly onto the
    packed body+head MDL vertex order so `kjk-studio` can drag every MakeHuman slider
    at 60+ FPS (< 2 ms) with zero Blender round-trip."""
    from bl_ext.user_default.mpfb.services.locationservice import LocationService
    from bl_ext.user_default.mpfb.services.rigservice import RigService

    t0 = time.perf_counter()
    if smoothed_sks is None:
        smoothed_sks = set()
    morph_dir.mkdir(parents=True, exist_ok=True)
    targets_dir = Path(LocationService.get_mpfb_data("targets"))

    # 1. Neutral snapshot of posed+subdivided basemesh & base shape-key deltas
    V0_subdiv, N0_subdiv = _read_basemesh_subdiv_gltf(basemesh)
    n_subdiv = len(V0_subdiv)
    kbs = basemesh.data.shape_keys.key_blocks
    n_base = len(kbs["Basis"].data)
    basis_co = np.empty(n_base * 3, dtype=np.float32)
    kbs["Basis"].data.foreach_get("co", basis_co)
    basis_co = basis_co.reshape(n_base, 3).astype(np.float64)

    sk_deltas_cache: dict[str, np.ndarray] = {}

    def _get_sk_delta(sk_name: str) -> np.ndarray:
        d = sk_deltas_cache.get(sk_name)
        if d is None:
            kb = basemesh.data.shape_keys.key_blocks[sk_name]
            arr = np.empty(n_base * 3, dtype=np.float32)
            kb.data.foreach_get("co", arr)
            d = arr.reshape(n_base, 3).astype(np.float64) - basis_co
            sk_deltas_cache[sk_name] = d
        return d

    def _eval_H_local() -> np.ndarray:
        H = basis_co.copy()
        for kb in basemesh.data.shape_keys.key_blocks:
            if kb.name == "Basis":
                continue
            w = float(kb.value)
            if abs(w) > 1e-7:
                H += w * _get_sk_delta(kb.name)
        return H

    H0 = _eval_H_local()
    att_V0: dict[str, np.ndarray] = {}
    att_N0: dict[str, np.ndarray] = {}
    for ak, rig_obj in att_rigs.items():
        v0, n0 = rig_obj.eval_gltf(H0)
        att_V0[ak] = v0
        att_N0[ak] = n0

    # Verify neutral vectorized MHCLO fit matches pre-rig extracted attachment positions
    for node_key, (ak, ex_w) in att_ex_world.items():
        _, drift = _build_kd_map_5d(
            att_V0[ak],
            np.zeros((len(att_V0[ak]), 2), dtype=np.float64),
            ex_w.astype(np.float64),
            np.zeros((len(ex_w), 2), dtype=np.float64),
            f"{prefix}:att_neutral:{node_key}",
        )
        print(f"[{prefix}:morph_att] {node_key} neutral_drift={drift * 1000.0:.4f}mm", flush=True)

    # 2. Unpack just-packed body & head MDLs to capture exact post-split/post-optimize vertex order
    packed_meshes: list[dict[str, Any]] = []
    max_match_mm = 0.0

    for is_head, stem in ((False, body_stem), (True, head_stem)):
        unp_dir = cwork / f"packed_unp_{stem}"
        if unp_dir.exists():
            shutil.rmtree(unp_dir, ignore_errors=True)
        unp_dir.mkdir(parents=True, exist_ok=True)
        run_kjk(["mdl", "unpack", str(override_dir / f"{stem}.mdl"), "--out", str(unp_dir)])
        pg, _, pnodes, _, pworld, _, pread = load_glb(unp_dir / f"{stem}.glb")
        for ni, nd in enumerate(pnodes):
            if "mesh" not in nd:
                continue
            nname = nd.get("name", "")
            nlow = nname.lower()
            mesh_obj = pg["meshes"][nd["mesh"]]
            prims = mesh_obj.get("primitives", [])
            if not prims:
                continue
            prim = prims[0]
            pos_l = pread(prim["attributes"]["POSITION"]).astype(np.float64)
            uv_l = (
                pread(prim["attributes"]["TEXCOORD_0"]).astype(np.float64)
                if "TEXCOORD_0" in prim["attributes"]
                else np.zeros((len(pos_l), 2), dtype=np.float64)
            )
            R_inv = pworld[ni][:3, :3].T.copy()

            entry: dict[str, Any] = {
                "is_head": is_head,
                "node_name": nname,
                "vert_count": len(pos_l),
                "R_inv": R_inv,
                "kind": None,
            }
            if not is_head and nlow.startswith("mpfb_body_skin"):
                Vl_b, UV_b, VI_b_arr = prepack_body
                src_idx, md = _build_kd_map_5d(Vl_b, UV_b, pos_l, uv_l, f"{stem}:{nname}")
                max_match_mm = max(max_match_mm, md * 1000.0)
                entry["kind"] = "subdiv"
                entry["subdiv_vi"] = VI_b_arr[src_idx]
            elif not is_head and nlow.startswith("mpfb_underwear") and prepack_undw is not None:
                uVl, uUV, u_prov = prepack_undw
                src_idx, md = _build_kd_map_5d(uVl, uUV, pos_l, uv_l, f"{stem}:{nname}")
                max_match_mm = max(max_match_mm, md * 1000.0)
                entry["kind"] = "underwear"
                entry["undw_src_idx"] = src_idx
                entry["undw_prov"] = u_prov
            elif is_head and (nlow == "head" or nlow.startswith("head_")):
                Vl_h, UV_h, VI_h_arr = prepack_head
                src_idx, md = _build_kd_map_5d(Vl_h, UV_h, pos_l, uv_l, f"{stem}:{nname}")
                max_match_mm = max(max_match_mm, md * 1000.0)
                entry["kind"] = "subdiv"
                entry["subdiv_vi"] = VI_h_arr[src_idx]
            elif is_head:
                att_key = None
                for cand, ak in (
                    ("eyela", "eye"),
                    ("eyera", "eye"),
                    ("mpfb_teeth", "teeth"),
                    ("mpfb_tongue", "tongue"),
                    ("mpfb_lashes", "lash"),
                    ("mpfb_brows", "brow"),
                    ("mpfb_hair", "hair"),
                ):
                    if nlow.startswith(cand):
                        att_key = ak
                        break
                if att_key is not None and att_key in att_V0:
                    pos_w = pos_l @ pworld[ni][:3, :3].T + pworld[ni][:3, 3] + hh_pos[None, :]
                    att_v0 = att_V0[att_key]
                    att_idx, md = _build_kd_map_5d(
                        att_v0,
                        np.zeros((len(att_v0), 2), dtype=np.float64),
                        pos_w,
                        np.zeros((len(pos_w), 2), dtype=np.float64),
                        f"{stem}:{nname}:att",
                    )
                    max_match_mm = max(max_match_mm, md * 1000.0)
                    entry["kind"] = "att"
                    entry["att_key"] = att_key
                    entry["att_vi"] = att_idx
            if entry["kind"] is not None:
                packed_meshes.append(entry)

    print(
        f"[{prefix}:morph_map] mapped {len(packed_meshes)} packed meshes max_kd_err={max_match_mm:.4f}mm",
        flush=True,
    )

    # 3. Record neutral shape key values & baked bipolar values
    neutral_sk_vals: dict[str, float] = {
        kb.name: float(kb.value)
        for kb in basemesh.data.shape_keys.key_blocks
        if kb.name != "Basis"
    }
    neutral_macro_vals = [float(macro_neutral.get(k, 0.5)) for k in MACRO_KEYS]
    rdict = macro_neutral.get("race", {})
    raw_race = [float(rdict.get(rk, 0.0)) for rk in RACE_KEYS]
    rsum = sum(raw_race)
    baked_race = [x / rsum for x in raw_race] if rsum > 1e-6 else [1.0, 0.0, 0.0]

    # Map spec["targets"] to bipolar IDs so Studio never double-applies already-baked targets
    spec_targets = spec.get("targets", {}) or {}
    baked_bipolar: dict[str, float] = {}
    for cid, neg_t, pos_t in CURATED_BIPOLAR_CHANNELS:
        neg_w = float(spec_targets.get(neg_t, 0.0))
        pos_w = float(spec_targets.get(pos_t, 0.0))
        net = pos_w - neg_w
        if abs(net) > 1e-5:
            baked_bipolar[cid] = net

    def _restore_neutral_sks() -> None:
        blocks = basemesh.data.shape_keys.key_blocks
        for kb in blocks:
            if kb.name == "Basis":
                continue
            target_v = neutral_sk_vals.get(kb.name, 0.0)
            if abs(float(kb.value) - target_v) > 1e-7:
                kb.value = target_v

    def _ensure_macro_sk(rel_target: str) -> str:
        to_load = str(targets_dir / (rel_target + ".target.gz"))
        sk_name = str(TargetService.macrodetail_filename_to_shapekey_name(to_load, encode_name=True)).strip()
        if sk_name not in basemesh.data.shape_keys.key_blocks:
            TargetService.load_target(basemesh, to_load, weight=0.0, name=sk_name)
            sk_deltas_cache.pop(sk_name, None)
        return sk_name

    def _apply_macro_dict(m_dict: dict[str, Any]) -> None:
        stack = TargetService.calculate_target_stack_from_macro_info_dict(m_dict)
        resolved = [(_ensure_macro_sk(item[0]), float(item[1])) for item in stack]
        blocks = basemesh.data.shape_keys.key_blocks
        for kb in blocks:
            if str(kb.name).startswith("$md"):
                kb.value = 0.0
        for sk_name, w in resolved:
            kb = blocks[sk_name]
            if w < kb.slider_min:
                kb.slider_min = w
            if w > kb.slider_max:
                kb.slider_max = w
            kb.value = w

    def _eval_current_delta_from_ref(
        V_ref: np.ndarray,
        N_ref: np.ndarray,
        att_V_ref: dict[str, np.ndarray],
        att_N_ref: dict[str, np.ndarray],
    ) -> tuple[np.ndarray, np.ndarray, dict[str, tuple[np.ndarray, np.ndarray]], bool]:
        bpy.context.view_layer.update()
        V1, N1 = _read_basemesh_subdiv_gltf(basemesh)
        if len(V1) != n_subdiv:
            raise RuntimeError(f"Subdiv vertex count changed during morph bake: {len(V1)} != {n_subdiv}")
        dV = V1 - V_ref
        dN = N1 - N_ref
        head_moved = float(np.abs(dV[VI_h]).max()) > 5e-5
        att_deltas: dict[str, tuple[np.ndarray, np.ndarray]] = {}
        if head_moved:
            H1 = _eval_H_local()
            for ak, rig_obj in att_rigs.items():
                va, na = rig_obj.eval_gltf(H1)
                att_deltas[ak] = (va - att_V_ref[ak], na - att_N_ref[ak])
        return dV, dN, att_deltas, head_moved

    foot_mask = V0_subdiv[VI_b, 1] < 0.06
    foot_y0 = float(V0_subdiv[VI_b, 1][foot_mask].min()) if np.any(foot_mask) else float(V0_subdiv[VI_b, 1].min())
    y_rest_sub = V0_subdiv[:, 1]
    leg_ground_w = np.clip((0.45 - y_rest_sub) / (0.45 - 0.10), 0.0, 1.0)
    leg_ground_w = leg_ground_w * leg_ground_w * (3.0 - 2.0 * leg_ground_w)

    rig_scale_0 = rig.scale.copy()
    rig_loc_0 = rig.location.copy()
    bm_loc_0 = basemesh.location.copy()

    def _refit_and_pose_for_current_shape() -> tuple[np.ndarray, np.ndarray, dict[str, tuple[np.ndarray, np.ndarray]]]:
        """Height-normalizes, eye-aligns, refits MPFB rig, and re-poses onto KOTOR bind pose
        so skeletal channels (height/age/gender/race/muscle/weight/proportions/shoulder/neck/torso/hip)
        never drift vertices off their KOTOR joint pivots."""
        if bpy.context.object and bpy.context.object.mode != "OBJECT":
            bpy.ops.object.mode_set(mode="OBJECT")
        _reset_rig_pose(rig)
        H_cur = _eval_H_local()
        zs = H_cur[:, 2]
        z0_l, z1_l = float(zs.min()), float(zs.max())
        s_pert = float(target_h) / max(z1_l - z0_l, 0.5)
        rig.scale = (s_pert, s_pert, s_pert)
        rig.location = (0.0, 0.0, -z0_l * s_pert)
        basemesh.location = (0.0, 0.0, 0.0)
        bpy.context.view_layer.update()

        eye_v, _ = att_rigs["eye"].eval_gltf(H_cur, mw_override=basemesh.matrix_world)
        mpfb_eye_mid = eye_v.mean(axis=0).astype(np.float64)
        shift_gltf = ref_eye_world - mpfb_eye_mid
        rig.location.x -= float(shift_gltf[0])
        rig.location.y += float(shift_gltf[2])
        rig.location.z += float(np.clip(shift_gltf[1], -0.025, 0.025))
        bpy.context.view_layer.update()

        bpy.context.view_layer.objects.active = rig
        RigService.refit_existing_armature(rig, basemesh)
        if bpy.context.object and bpy.context.object.mode != "OBJECT":
            bpy.ops.object.mode_set(mode="OBJECT")
        fit_mpfb_rig_to_kotor_bind_pose(rig, basemesh, ref_b_ni, ref_b_world, prefix, is_female)
        bpy.context.view_layer.update()

        V1, N1 = _read_basemesh_subdiv_gltf(basemesh)
        if len(V1) != n_subdiv:
            raise RuntimeError(f"Subdiv vertex count changed during skeletal refit: {len(V1)} != {n_subdiv}")
        mw_now = basemesh.matrix_world
        att_deltas: dict[str, tuple[np.ndarray, np.ndarray]] = {}
        for ak, rig_obj in att_rigs.items():
            va, na = rig_obj.eval_gltf(H_cur, mw_override=mw_now)
            att_deltas[ak] = (va - att_V0[ak], na - att_N0[ak])
        return V1 - V0_subdiv, N1 - N0_subdiv, att_deltas

    def _restore_neutral_rig() -> float:
        _restore_neutral_sks()
        if bpy.context.object and bpy.context.object.mode != "OBJECT":
            bpy.ops.object.mode_set(mode="OBJECT")
        _reset_rig_pose(rig)
        rig.scale = rig_scale_0.copy()
        rig.location = rig_loc_0.copy()
        basemesh.location = bm_loc_0.copy()
        bpy.context.view_layer.update()
        bpy.context.view_layer.objects.active = rig
        RigService.refit_existing_armature(rig, basemesh)
        if bpy.context.object and bpy.context.object.mode != "OBJECT":
            bpy.ops.object.mode_set(mode="OBJECT")
        fit_mpfb_rig_to_kotor_bind_pose(rig, basemesh, ref_b_ni, ref_b_world, prefix, is_female)
        bpy.context.view_layer.update()
        Vc, _ = _read_basemesh_subdiv_gltf(basemesh)
        err_mm = float(np.linalg.norm(Vc - V0_subdiv, axis=1).max() * 1000.0)
        return err_mm

    def _build_channel_deltas(
        dV_sub: np.ndarray,
        dN_sub: np.ndarray,
        att_deltas: dict[str, tuple[np.ndarray, np.ndarray]],
        dy_feet: float,
    ) -> list[tuple[int, float, np.ndarray, np.ndarray, np.ndarray]]:
        # Smooth lower-leg-only grounding so torso/neck/head/arms never shift off KOTOR joint pivots!
        if abs(dy_feet) > 1e-5:
            dV_sub = dV_sub.copy()
            dV_sub[:, 1] -= dy_feet * leg_ground_w
        out_mesh_deltas: list[tuple[int, float, np.ndarray, np.ndarray, np.ndarray]] = []
        for mi, pm in enumerate(packed_meshes):
            kind = pm["kind"]
            if kind == "subdiv":
                svi = pm["subdiv_vi"]
                dv_w = dV_sub[svi]
                dn_w = dN_sub[svi]
            elif kind == "underwear":
                u_src = pm["undw_src_idx"]
                u_prov = pm["undw_prov"]
                va = u_prov["vi_a"]
                vb = u_prov["vi_b"]
                tt = u_prov["t"][:, None]
                dv_full = (1.0 - tt) * dV_sub[va] + tt * dV_sub[vb]
                dn_full = (1.0 - tt) * dN_sub[va] + tt * dN_sub[vb]
                top_sm = u_prov.get("top_smooth")
                if top_sm is not None:
                    voff = top_sm["v_offset"]
                    n_u = top_sm["n_u"]
                    n_tot = top_sm["n_total"]
                    fc_idx = top_sm["fc_idx"]
                    W_bra = top_sm["W_bra"]
                    blend_fc = top_sm["blend_fc"]
                    F_fc = top_sm["F_fc"]
                    N_orig = top_sm["N_orig"]
                    orig_u_of_p = top_sm["orig_u_of_p"]
                    dv_top = dv_full[voff : voff + n_u].copy()
                    dn_top = dn_full[voff : voff + n_u].copy()
                    dv_fc = dv_top[fc_idx]
                    dv_avg = W_bra @ dv_fc
                    dv_bl = dv_fc * (1.0 - blend_fc[:, None]) + dv_avg * blend_fc[:, None]
                    # Only enforce outward clamp on un-culled border (F_fc < 0.014); NEVER
                    # re-project smoothed cup dome back onto the culled nipple apex!
                    dn_proj = np.sum((dv_bl - dv_fc) * N_orig[fc_idx], axis=1)
                    back = (dn_proj < 0.0) & (F_fc < 0.014)
                    if np.any(back):
                        dv_bl[back] -= dn_proj[back, None] * N_orig[fc_idx][back]
                    dv_top[fc_idx] = dv_bl
                    dn_top[fc_idx] = dn_top[fc_idx] * (1.0 - blend_fc[:, None]) + (W_bra @ dn_top[fc_idx]) * blend_fc[:, None]
                    dv_full[voff : voff + n_tot] = dv_top[orig_u_of_p]
                    dn_full[voff : voff + n_tot] = dn_top[orig_u_of_p]
                dv_w = dv_full[u_src]
                dn_w = dn_full[u_src]
            elif kind == "att":
                ak = pm["att_key"]
                if ak not in att_deltas:
                    continue
                dv_a, dn_a = att_deltas[ak]
                avi = pm["att_vi"]
                dv_w = dv_a[avi]
                dn_w = dn_a[avi]
            else:
                continue

            # World glTF -> node-local glTF -> KOTOR space [x, -z, y]
            R_inv = pm["R_inv"]
            dv_l = dv_w @ R_inv.T
            dn_l = dn_w @ R_inv.T
            dv_k = np.column_stack([dv_l[:, 0], -dv_l[:, 2], dv_l[:, 1]])
            dn_k = np.column_stack([dn_l[:, 0], -dn_l[:, 2], dn_l[:, 1]])

            keep = (np.abs(dv_k).max(axis=1) >= 0.00005) | (np.abs(dn_k).max(axis=1) >= 0.004)
            idxs = np.nonzero(keep)[0].astype(np.uint32)
            if len(idxs) == 0:
                continue
            dv_s = dv_k[idxs]
            dn_s = dn_k[idxs]
            max_abs = float(np.abs(dv_s).max())
            pos_scale = max(max_abs / 32767.0, 1e-7)
            dp_i16 = np.rint(np.clip(dv_s / pos_scale, -32767.0, 32767.0)).astype("<i2")
            dn_i8 = np.rint(np.clip(dn_s * (127.0 / 2.0), -127.0, 127.0)).astype("<i1")
            out_mesh_deltas.append((mi, pos_scale, idxs, dp_i16, dn_i8))
        return out_mesh_deltas

    def _compute_dy_feet(dV_sub: np.ndarray) -> float:
        if np.any(foot_mask):
            return float((V0_subdiv[VI_b, 1][foot_mask] + dV_sub[VI_b, 1][foot_mask]).min() - foot_y0)
        return float((V0_subdiv[VI_b, 1] + dV_sub[VI_b, 1]).min() - foot_y0)

    channels: list[tuple[str, list[tuple[int, float, np.ndarray, np.ndarray, np.ndarray]]]] = []

    # 4A. Skeletal macro pairs (height-normalized, eye-aligned, rig-refitted & re-posed!)
    for k in MACRO_KEYS:
        if k in ("cupsize", "firmness"):
            continue
        neut_v = float(macro_neutral.get(k, 0.5))
        min_v = AGE_MIN if k == "age" else 0.0
        for tag, target_v in (("min", min_v), ("max", 1.0)):
            if abs(target_v - neut_v) <= 1e-4:
                continue
            m_pert = copy.deepcopy(macro_neutral)
            m_pert[k] = target_v
            _apply_macro_dict(m_pert)
            dV, dN, att_d = _refit_and_pose_for_current_shape()
            dy_f = _compute_dy_feet(dV)
            md = _build_channel_deltas(dV, dN, att_d, dy_f)
            if md:
                channels.append((f"macro:{k}:{tag}", md))
            _restore_neutral_sks()

    # 4B. Race channels (3 extrema, skeletal refit)
    for rk in RACE_KEYS:
        m_pert = copy.deepcopy(macro_neutral)
        m_pert["race"] = {r: (1.0 if r == rk else 0.0) for r in RACE_KEYS}
        _apply_macro_dict(m_pert)
        dV, dN, att_d = _refit_and_pose_for_current_shape()
        dy_f = _compute_dy_feet(dV)
        md = _build_channel_deltas(dV, dN, att_d, dy_f)
        if md:
            channels.append((f"race:{rk}", md))
        _restore_neutral_sks()

    # 4B2. Skeletal bipolar channels (shoulder_width, neck_length, torso_width, hip_width)
    _restore_neutral_sks()
    skeletal_pairs = [t for t in CURATED_BIPOLAR_CHANNELS if t[0] in SKELETAL_BIPOLAR_IDS]
    local_pairs = [t for t in CURATED_BIPOLAR_CHANNELS if t[0] not in SKELETAL_BIPOLAR_IDS]
    for cid, neg_t, pos_t in skeletal_pairs:
        for tag, tkey in (("neg", neg_t), ("pos", pos_t)):
            paths = resolve_mpfb_target_paths(tkey, TargetService)
            loaded_names: list[str] = []
            saved_vals: dict[str, float] = {}
            for p in paths:
                stem = p.name.replace(".target.gz", "")
                existing = next(
                    (kb.name for kb in basemesh.data.shape_keys.key_blocks if kb.name in (stem, p.name)),
                    None,
                )
                if existing is None:
                    sk = TargetService.load_target(basemesh, str(p), weight=0.0)
                    existing = sk.name
                    sk_deltas_cache.pop(existing, None)
                if existing not in saved_vals:
                    saved_vals[existing] = float(basemesh.data.shape_keys.key_blocks[existing].value)
                loaded_names.append(existing)
            already_nonzero = any(abs(saved_vals[nm]) >= 1e-5 for nm in loaded_names)
            if already_nonzero:
                for nm in loaded_names:
                    basemesh.data.shape_keys.key_blocks[nm].value = 0.0
                Va_d, Na_d, att_ad = _refit_and_pose_for_current_shape()
                Va, Na = V0_subdiv + Va_d, N0_subdiv + Na_d
                att_Va = {ak: att_V0[ak] + att_ad[ak][0] for ak in att_V0}
                att_Na = {ak: att_N0[ak] + att_ad[ak][1] for ak in att_N0}
            else:
                Va, Na, att_Va, att_Na = V0_subdiv, N0_subdiv, att_V0, att_N0
            for nm in loaded_names:
                kb = basemesh.data.shape_keys.key_blocks[nm]
                if kb.slider_max < 1.0:
                    kb.slider_max = 1.0
                kb.value = 1.0
            dV_0, dN_0, att_d0 = _refit_and_pose_for_current_shape()
            dV = (V0_subdiv + dV_0) - Va
            dN = (N0_subdiv + dN_0) - Na
            att_d = {ak: ((att_V0[ak] + att_d0[ak][0]) - att_Va[ak], (att_N0[ak] + att_d0[ak][1]) - att_Na[ak]) for ak in att_V0}
            dy_f = _compute_dy_feet(dV) if not already_nonzero else float(
                (Va[VI_b, 1][foot_mask] + dV[VI_b, 1][foot_mask]).min() - Va[VI_b, 1][foot_mask].min()
            )
            md = _build_channel_deltas(dV, dN, att_d, dy_f)
            if md:
                channels.append((f"bipolar:{cid}:{tag}", md))
            for nm, sv in saved_vals.items():
                basemesh.data.shape_keys.key_blocks[nm].value = sv

    # Restore exact neutral rig before local breast & face/body bipolar channels
    restore_err_mm = _restore_neutral_rig()
    print(f"[{prefix}:morph_restore] neutral_rig_err={restore_err_mm:.4f}mm", flush=True)

    # 4C. Local breast macro channels (cupsize, firmness — female only!)
    if is_female or float(macro_neutral.get("gender", 0.0)) < 0.5:
        for k in ("cupsize", "firmness"):
            neut_v = float(macro_neutral.get(k, 0.5))
            for tag, target_v in (("min", 0.0), ("max", 1.0)):
                if abs(target_v - neut_v) <= 1e-4:
                    continue
                m_pert = copy.deepcopy(macro_neutral)
                m_pert[k] = target_v
                _apply_macro_dict(m_pert)
                dV, dN, att_d, _ = _eval_current_delta_from_ref(V0_subdiv, N0_subdiv, att_V0, att_N0)
                md = _build_channel_deltas(dV, dN, att_d, 0.0)
                if md:
                    channels.append((f"macro:{k}:{tag}", md))
                _restore_neutral_sks()

    # 4D. Remaining 30 purely-local face/body bipolar pairs
    _restore_neutral_sks()
    bpy.context.view_layer.update()
    for cid, neg_t, pos_t in local_pairs:
        for tag, tkey in (("neg", neg_t), ("pos", pos_t)):
            paths = resolve_mpfb_target_paths(tkey, TargetService)
            loaded_names = []
            saved_vals = {}
            for p in paths:
                stem = p.name.replace(".target.gz", "")
                existing = next(
                    (kb.name for kb in basemesh.data.shape_keys.key_blocks if kb.name in (stem, p.name)),
                    None,
                )
                if existing is None:
                    sk = TargetService.load_target(basemesh, str(p), weight=0.0)
                    existing = sk.name
                    sk_deltas_cache.pop(existing, None)
                stem = p.name.replace(".target.gz", "").replace(".target", "")
                cfg = SMOOTHED_TARGET_CONFIGS.get(stem)
                if cfg is not None and existing not in smoothed_sks:
                    passes, alpha, max_hops, boost = cfg
                    _smooth_target_shapekey(
                        basemesh, existing, passes=passes, alpha=alpha, max_hops=max_hops, boost=boost
                    )
                    smoothed_sks.add(existing)
                    sk_deltas_cache.pop(existing, None)
                if existing not in saved_vals:
                    saved_vals[existing] = float(basemesh.data.shape_keys.key_blocks[existing].value)
                loaded_names.append(existing)

            already_nonzero = any(abs(saved_vals[nm]) >= 1e-5 for nm in loaded_names)
            if already_nonzero:
                for nm in loaded_names:
                    basemesh.data.shape_keys.key_blocks[nm].value = 0.0
                bpy.context.view_layer.update()
                Va, Na = _read_basemesh_subdiv_gltf(basemesh)
                Ha = _eval_H_local()
                att_Va = {ak: rig_obj.eval_gltf(Ha)[0] for ak, rig_obj in att_rigs.items()}
                att_Na = {ak: rig_obj.eval_gltf(Ha)[1] for ak, rig_obj in att_rigs.items()}
            else:
                Va, Na, att_Va, att_Na = V0_subdiv, N0_subdiv, att_V0, att_N0

            for nm in loaded_names:
                kb = basemesh.data.shape_keys.key_blocks[nm]
                if kb.slider_max < 1.0:
                    kb.slider_max = 1.0
                kb.value = 1.0
            dV, dN, att_d, _ = _eval_current_delta_from_ref(Va, Na, att_Va, att_Na)
            dy_f = _compute_dy_feet(dV) if not already_nonzero else float(
                (Va[VI_b, 1][foot_mask] + dV[VI_b, 1][foot_mask]).min() - Va[VI_b, 1][foot_mask].min()
            )
            md = _build_channel_deltas(dV, dN, att_d, dy_f)
            if md:
                channels.append((f"bipolar:{cid}:{tag}", md))

            for nm, sv in saved_vals.items():
                basemesh.data.shape_keys.key_blocks[nm].value = sv

    _restore_neutral_sks()
    bpy.context.view_layer.update()

    # Log top 5 largest channel displacements as sanity check
    chan_stats = []
    for cname, md_list in channels:
        mx_b = mx_h = 0.0
        for mi, pos_scale, _, dp_i16, _ in md_list:
            m = float(np.linalg.norm(dp_i16.astype(np.float64) * pos_scale, axis=1).max()) * 1000.0
            if packed_meshes[mi]["is_head"]:
                mx_h = max(mx_h, m)
            else:
                mx_b = max(mx_b, m)
        chan_stats.append((max(mx_b, mx_h), mx_b, mx_h, cname))
    chan_stats.sort(reverse=True)
    for _, mb, mh, cn in chan_stats[:5]:
        print(f"[{prefix}:morph_top] {cn:30s} body_max={mb:5.1f}mm head_max={mh:5.1f}mm", flush=True)

    # 5. Write compact little-endian MPFBM001 binary atomically
    out_path = morph_dir / f"{prefix}.mpfbm"
    tmp_path = morph_dir / f"{prefix}.mpfbm.tmp"
    with open(tmp_path, "wb") as f:
        f.write(b"MPFBM001")
        _write_u16_str(f, prefix)
        f.write(struct.pack("<8f", *neutral_macro_vals))
        f.write(struct.pack("<3f", *baked_race))
        f.write(struct.pack("<H", len(baked_bipolar)))
        for cid, val in sorted(baked_bipolar.items()):
            _write_u16_str(f, cid)
            f.write(struct.pack("<f", float(val)))
        f.write(struct.pack("<H", len(packed_meshes)))
        for pm in packed_meshes:
            f.write(struct.pack("<B", 1 if pm["is_head"] else 0))
            _write_u16_str(f, pm["node_name"])
            f.write(struct.pack("<I", int(pm["vert_count"])))
        f.write(struct.pack("<H", len(channels)))
        for cname, md_list in channels:
            _write_u16_str(f, cname)
            f.write(struct.pack("<H", len(md_list)))
            for mi, pos_scale, idxs, dp_i16, dn_i8 in md_list:
                f.write(struct.pack("<HfI", int(mi), float(pos_scale), int(len(idxs))))
                f.write(idxs.astype("<u4").tobytes())
                f.write(dp_i16.tobytes())
                f.write(dn_i8.tobytes())
    os.replace(str(tmp_path), str(out_path))
    size_mb = out_path.stat().st_size / (1024.0 * 1024.0)
    elapsed_s = time.perf_counter() - t0
    print(
        f"[{prefix}:morph_bank] channels={len(channels)} meshes={len(packed_meshes)} "
        f"size={size_mb:.2f}MB elapsed={elapsed_s:.2f}s -> {out_path}",
        flush=True,
    )
    return out_path


def build_mannequin(
    spec: dict,
    override_dir: Path,
    models_dir: Path,
    *,
    skip_extract: bool = False,
    dirty_textures: set[str] | None = None,
    generate_lods: bool = True,
    ref_cache: dict[str, tuple] | None = None,
    bake_morph_bank: bool = True,
    morph_dir: Path | None = None,
    work_dir_override: Path | None = None,
    exp_opts: dict[str, Any] | None = None,
) -> dict[str, Any]:
    exp_opts = exp_opts or {}
    from bl_ext.user_default.mpfb.services.humanservice import HumanService
    from bl_ext.user_default.mpfb.services.targetservice import TargetService

    prefix = spec["prefix"]
    is_female = bool(spec["is_female"])
    head_stem = spec["head_stem"]
    body_stem = spec["body_stem"]
    body_tex_slot = spec["body_tex_slot"]
    appearance = spec.get("appearance", {})
    subdiv_levels = int(spec.get("subdiv_levels", 1))
    undw_style = str(appearance.get("underwear", "athletic")).strip().lower()
    undw_enabled = undw_style not in ("none", "off", "naked", "")
    undw_color = str(appearance.get("underwear_color", "charcoal")).strip().lower()

    skin_rel = resolve_user_asset(appearance.get("skin", spec["skin"]), "skins", ".mhmat")
    lash_rel = resolve_user_asset(appearance.get("eyelashes", spec["eyelashes"]), "eyelashes", ".mhclo")
    brow_rel = resolve_user_asset(appearance.get("eyebrows", spec["eyebrows"]), "eyebrows", ".mhclo")
    hair_rel = resolve_user_asset(appearance.get("hair", spec["hair"]), "hair", ".mhclo")
    eye_pref = appearance.get(
        "eye_color", ("brown", "hazel", "green", "blue") if is_female else ("blue", "grey", "brown")
    )

    cwork = (work_dir_override if work_dir_override is not None else WORK_DIR) / prefix
    cwork.mkdir(parents=True, exist_ok=True)
    tex_work = cwork / "tex"
    tex_work.mkdir(parents=True, exist_ok=True)
    dirty_files: list[str] = []

    def _want_tex(group: str) -> bool:
        return dirty_textures is None or group in dirty_textures

    # 1. Extract & unpack retail KOTOR 1 reference head & body (cached in warm worker!)
    for stem in (head_stem, body_stem):
        unp = cwork / f"unp_{stem}"
        if not (skip_extract and (cwork / f"{stem}.mdl").is_file() and (unp / f"{stem}.glb").is_file()):
            for ext in ("mdl", "mdx"):
                run_kjk(["extract", "k1", f"{stem}.{ext}", "--out", str(cwork)])
            unp.mkdir(parents=True, exist_ok=True)
            run_kjk(["mdl", "unpack", str(cwork / f"{stem}.mdl"), "--out", str(unp)])

    def _load_ref_cached(stem: str):
        if ref_cache is not None and stem in ref_cache:
            return ref_cache[stem]
        data = load_glb(cwork / f"unp_{stem}" / f"{stem}.glb")
        if ref_cache is not None:
            ref_cache[stem] = data
        return data

    ref_b_g, ref_b_buf, ref_b_nodes, _, ref_b_world, ref_b_ni, ref_b_acc = _load_ref_cached(body_stem)
    ref_h_g, ref_h_buf, ref_h_nodes, _, ref_h_world, ref_h_ni, ref_h_acc = _load_ref_cached(head_stem)

    hh_ni = ref_b_ni["headhook"]
    hh_pos = ref_b_world[hh_ni][:3, 3].copy()

    eyela_ni = ref_h_ni.get("eyela")
    eyera_ni = ref_h_ni.get("eyera")
    ref_eye_local = (
        0.5 * (ref_h_world[eyela_ni][:3, 3] + ref_h_world[eyera_ni][:3, 3])
        if (eyela_ni is not None and eyera_ni is not None)
        else np.array([0.0, 0.13, -0.07])
    )
    ref_eye_world = hh_pos + ref_eye_local

    # 2. Build clean clothes-free MPFB2 mannequin + apply ALL fine morph targets BEFORE refit
    clear_scene()
    macro = TargetService.get_default_macro_info_dict()
    for k, v in spec["macro"].items():
        if k == "race":
            for rk, rv in v.items():
                macro["race"][rk] = rv
        else:
            macro[k] = v

    basemesh = HumanService.create_human(
        mask_helpers=True,
        detailed_helpers=True,
        extra_vertex_groups=True,
        feet_on_ground=True,
        scale=0.1,
        macro_detail_dict=macro,
    )
    basemesh.name = f"mpfb_{prefix}"

    smoothed_sks: set[str] = set()
    targets_applied = 0
    if spec.get("targets"):
        targets_applied = apply_fine_targets(
            basemesh, spec["targets"], TargetService, smoothed_sks=smoothed_sks
        )

    bpy.context.view_layer.update()
    ev = basemesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    bm_tmp = ev.to_mesh()
    zs = [(ev.matrix_world @ v.co).z for v in bm_tmp.vertices]
    z0, z1 = min(zs), max(zs)
    ev.to_mesh_clear()

    target_h = float(ref_eye_world[1] + 0.118)
    s_fac = target_h / max(z1 - z0, 0.5)
    basemesh.scale = (basemesh.scale.x * s_fac, basemesh.scale.y * s_fac, basemesh.scale.z * s_fac)
    bpy.context.view_layer.update()

    ev = basemesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    bm_tmp = ev.to_mesh()
    z0b = min((ev.matrix_world @ v.co).z for v in bm_tmp.vertices)
    ev.to_mesh_clear()
    basemesh.location.z -= z0b
    bpy.context.view_layer.update()

    def equip(rel_path: str, asset_type: str):
        full = USER_DATA / rel_path
        if not full.is_file():
            raise FileNotFoundError(f"MPFB asset missing ({asset_type}): {full}")
        return HumanService.add_mhclo_asset(
            str(full), basemesh, asset_type=asset_type, subdiv_levels=0, material_type="NONE", set_up_rigging=False
        )

    # Single-shell eyeballs + soft alpha-blended tapered lashes + brows/teeth/tongue/hair
    eye_obj = equip("eyes/low-poly/low-poly.mhclo", "Eyes")
    lash_obj = equip(lash_rel, "Eyelashes")
    brow_obj = equip(brow_rel, "Eyebrows")
    teeth_obj = equip("teeth/teeth_base/teeth_base.mhclo", "Teeth")
    tongue_obj = equip("tongue/tongue01/tongue01.mhclo", "Tongue")
    hair_obj = equip(hair_rel, "Hair")

    try:
        HumanService.refit(basemesh)
    except Exception:
        pass
    bpy.context.view_layer.update()

    eye_m = extract_blender_mesh_gltf(eye_obj)
    mpfb_eye_mid = eye_m[0].mean(axis=0).astype(np.float64)
    shift_gltf = ref_eye_world - mpfb_eye_mid
    basemesh.location.x -= float(shift_gltf[0])
    basemesh.location.y += float(shift_gltf[2])
    basemesh.location.z += float(np.clip(shift_gltf[1], -0.025, 0.025))
    bpy.context.view_layer.update()

    # Snapshot head attachment meshes BEFORE rigging/re-posing the body (`neck_01`/`head`
    # remain locked at their eye-aligned world pose, so attachments stay 100% aligned!).
    att_objs_meta = {
        "eye": (eye_obj, USER_DATA / "eyes/low-poly/low-poly.mhclo", eye_obj.matrix_world.copy()),
        "lash": (lash_obj, USER_DATA / lash_rel, lash_obj.matrix_world.copy()),
        "brow": (brow_obj, USER_DATA / brow_rel, brow_obj.matrix_world.copy()),
        "teeth": (teeth_obj, USER_DATA / "teeth/teeth_base/teeth_base.mhclo", teeth_obj.matrix_world.copy()),
        "tongue": (tongue_obj, USER_DATA / "tongue/tongue01/tongue01.mhclo", tongue_obj.matrix_world.copy()),
        "hair": (hair_obj, USER_DATA / hair_rel, hair_obj.matrix_world.copy()),
    }
    eye_left_ex = extract_blender_mesh_gltf(eye_obj, x_side_filter="left")
    eye_right_ex = extract_blender_mesh_gltf(eye_obj, x_side_filter="right")
    head_attach_extracted = [
        ("mpfb_teeth", extract_blender_mesh_gltf(teeth_obj), f"{prefix}_tth", 0, False),
        ("mpfb_tongue", extract_blender_mesh_gltf(tongue_obj), f"{prefix}_tng", 0, False),
        ("mpfb_lashes", extract_blender_mesh_gltf(lash_obj), f"{prefix}_lash", 2, False),
        ("mpfb_brows", extract_blender_mesh_gltf(brow_obj), f"{prefix}_brow", 0, False),
        ("mpfb_hair", extract_blender_mesh_gltf(hair_obj), f"{prefix}_hair", 0, True),
    ]

    # Attach MPFB2's native `game_engine_with_breast` rig + clean anatomical weights, transfer
    # global `basemesh.scale` cleanly onto `rig.scale` (MPFB2 leaves `rig.scale = (1,1,1)` when
    # basemesh has child assets), enable DQS volume preservation, and pose-fit to KOTOR bind pose.
    saved_scale = basemesh.scale.copy()
    rig = HumanService.add_builtin_rig(basemesh, "game_engine_with_breast", import_weights=True)
    if max(abs(rig.scale[i] - saved_scale[i]) for i in range(3)) > 1e-4:
        rig.scale = saved_scale
        basemesh.scale = (1.0, 1.0, 1.0)
    for mod in basemesh.modifiers:
        if mod.type == "ARMATURE":
            mod.use_deform_preserve_volume = True
    bpy.context.view_layer.update()

    # Store canonical Basis coordinates & exclusion weights BEFORE HeroSubdiv for exact SDF clipping
    if undw_enabled:
        attach_underwear_basis_attrs(basemesh)

    # Record pre-fit head vertex positions to verify 0.0 mm drift vs eye/hair attachments
    _ev0 = basemesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    _me0 = _ev0.to_mesh()
    _pts0 = np.array([list(_ev0.matrix_world @ v.co) for v in _me0.vertices], dtype=np.float64)
    _ev0.to_mesh_clear()

    fit_mpfb_rig_to_kotor_bind_pose(
        rig,
        basemesh,
        ref_b_ni,
        ref_b_world,
        prefix,
        is_female,
        shoulder_cap_mm=exp_opts.get("shoulder_cap_mm"),
        arm_uniform_scale=exp_opts.get("arm_uniform_scale"),
    )

    _ev1 = basemesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    _me1 = _ev1.to_mesh()
    _pts1 = np.array([list(_ev1.matrix_world @ v.co) for v in _me1.vertices], dtype=np.float64)
    _ev1.to_mesh_clear()
    _pts0_g = np.column_stack([-_pts0[:, 0], _pts0[:, 2], _pts0[:, 1]])
    _pts1_g = np.column_stack([-_pts1[:, 0], _pts1[:, 2], _pts1[:, 1]])
    _stature0 = float(_pts0_g[:, 1].max() - _pts0_g[:, 1].min())
    _stature1 = float(_pts1_g[:, 1].max() - _pts1_g[:, 1].min())
    _log_sagittal_sections(prefix, "pre_rig_fit", _pts0_g, _stature0, float(_pts0_g[:, 1].min()))
    _log_sagittal_sections(prefix, "post_rig_fit_pre_posture", _pts1_g, _stature1, float(_pts1_g[:, 1].min()))
    _head_mask = _pts0[:, 2] > float(ref_eye_world[1] - 0.06)
    _forehead_mask = _pts0[:, 2] > float(ref_eye_world[1] + 0.02)
    if np.any(_head_mask):
        _hdrift = float(np.linalg.norm(_pts1[_head_mask] - _pts0[_head_mask], axis=1).max() * 1000.0)
        _fdrift = float(np.linalg.norm(_pts1[_forehead_mask] - _pts0[_forehead_mask], axis=1).max() * 1000.0) if np.any(_forehead_mask) else 0.0
        print(f"[{prefix}:rig_fit] face_drift_max={_hdrift:.3f}mm forehead_drift_max={_fdrift:.3f}mm", flush=True)

    # Apply Catmull-Clark LOD0 Subdivision (`levels=1`) AFTER Armature posing and BEFORE
    # splitting into body and head so Blender smoothly interpolates all 54 bone vertex
    # groups AND `poly.material_index` across the subdivided mesh!
    if subdiv_levels > 0:
        sub = basemesh.modifiers.new(name="HeroSubdiv", type="SUBSURF")
        sub.subdivision_type = "CATMULL_CLARK"
        sub.levels = subdiv_levels
        sub.render_levels = subdiv_levels
        for p in basemesh.data.polygons:
            p.use_smooth = True
        bpy.context.view_layer.update()

    # 3. Compile PBR textures (selectively skipped in warm worker when unchanged!)
    before_tex = {p.name for p in override_dir.iterdir()} if override_dir.exists() else set()
    if _want_tex("skin"):
        compile_skin_pbr_tpc(
            [f"{prefix}_skin", body_tex_slot],
            skin_rel,
            is_female=is_female,
            appearance=appearance,
            tex_work=tex_work,
            override_dir=override_dir,
        )

    if _want_tex("eye"):
        eye_mhmat = discover_eye_mhmat(eye_pref)
        compile_eye_tpc(f"{prefix}_eye", eye_mhmat, tex_work=tex_work, override_dir=override_dir, res=512)

    if _want_tex("hair"):
        compile_simple_pbr_tpc(
            f"{prefix}_hair",
            USER_DATA / hair_rel.replace(".mhclo", ".mhmat"),
            has_alpha=True,
            roughness=0.74,
            tex_work=tex_work,
            override_dir=override_dir,
            max_res=1024,
            punchthrough=True,
        )
    if _want_tex("lash"):
        compile_eyelash_tpc(
            f"{prefix}_lash",
            USER_DATA / lash_rel.replace(".mhclo", ".mhmat"),
            tex_work=tex_work,
            override_dir=override_dir,
            warm_brown_rgb=(36, 24, 18) if is_female else (42, 30, 22),
            max_res=512,
            lower_alpha_scale=0.72 if is_female else 0.38,
        )
    if _want_tex("brow"):
        brow_rgb = (0.14, 0.09, 0.06) if is_female else (0.15, 0.11, 0.08)
        compile_simple_pbr_tpc(
            f"{prefix}_brow",
            USER_DATA / brow_rel.replace(".mhclo", ".mhmat"),
            has_alpha=True,
            roughness=0.72,
            tex_work=tex_work,
            override_dir=override_dir,
            max_res=512,
            fallback_rgb=brow_rgb,
            punchthrough=True,
        )
    if _want_tex("teeth"):
        compile_simple_pbr_tpc(
            f"{prefix}_tth",
            USER_DATA / "teeth/teeth_base/teeth.mhmat",
            has_alpha=False,
            roughness=0.26,
            tex_work=tex_work,
            override_dir=override_dir,
            max_res=512,
        )
        compile_simple_pbr_tpc(
            f"{prefix}_tng",
            USER_DATA / "tongue/tongue01/tongue01.mhmat",
            has_alpha=False,
            roughness=0.35,
            tex_work=tex_work,
            override_dir=override_dir,
            max_res=512,
        )
    if undw_enabled and _want_tex("underwear"):
        compile_underwear_pbr_tpc(
            f"{prefix}_undw",
            color_name=undw_color,
            tex_work=tex_work,
            override_dir=override_dir,
        )
    after_tex = {p.name for p in override_dir.iterdir()} if override_dir.exists() else set()
    dirty_files.extend(sorted(after_tex - before_tex))

    # 4. Pack BODY MDL (`p_bastilaba` / `p_carthba`) — skin mesh + optional fitted athletic underwear
    b_kd, b_wdicts, b_joints, b_j2l = collect_retail_skinned_weights(ref_b_g, ref_b_nodes, ref_b_world, ref_b_acc)
    gb_b = GlbBuilder(ref_b_g, ref_b_buf)
    for nd in gb_b.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)

    root_b_ni = ref_b_ni.get("rootdummy", 0)
    b_skin_idx = gb_b.add_skin_no_ibm(f"skin_body_{prefix}", b_joints)
    neck_y = float(hh_pos[1])

    # Exact non-overlapping triangle partition at neck_y (cy < neck_y => body, cy >= neck_y => head)
    mpfb_bone_names = set(MPFB_TO_KOTOR_BODY.keys())
    hip_y = sum(float(ref_b_world[ref_b_ni[f"{s}thigh_g"]][1, 3]) for s in ("l", "r")) * 0.5
    ex_body = extract_blender_mesh_gltf(
        basemesh, y_max_filter=neck_y, return_orig_vi=True, allowed_vgroup_names=mpfb_bone_names,
        hip_fit=(hip_y, is_female),
        hip_taper_override=exp_opts.get("hip_taper"),
        hip_setback_override=exp_opts.get("hip_setback"),
        return_basis_attrs=undw_enabled,
    )
    ex_head = extract_blender_mesh_gltf(basemesh, y_min_filter=neck_y, return_orig_vi=True)
    if undw_enabled:
        Vw_b, Nw_b, UV_b, T_b, VI_b, body_orig_vweights, B_co_b, B_excl_b = ex_body
    else:
        Vw_b, Nw_b, UV_b, T_b, VI_b, body_orig_vweights = ex_body
        B_co_b = B_excl_b = None
    Vw_h_world, Nw_h_world, UV_h_canon, T_h, VI_h = ex_head
    seam_vis = set(int(v) for v in VI_b) & set(int(v) for v in VI_h)
    print(
        f"[{prefix}:mesh] subdiv={subdiv_levels} body=({len(Vw_b)}v, {len(T_b)}t) "
        f"head=({len(Vw_h_world)}v, {len(T_h)}t) shared_neck_seam_verts={len(seam_vis)} "
        f"feet_min_y={float(Vw_b[:, 1].min()):+.4f}m",
        flush=True,
    )

    UV_h = UV_h_canon

    # Plantar grounding AFTER articulated posing & subdivision (keeps skeleton & head seam untouched!)
    ground_feet_to_floor(Vw_b, Nw_b, T_b, VI_b, body_orig_vweights, ref_b_ni, ref_b_world, prefix)

    # Native MPFB2 semantic weight mapping + anatomically-isolated welded smoothing (ZERO KD-tree!)
    J4_b, W4_b = map_mpfb_native_body_weights(
        Vw_b, T_b, VI_b, body_orig_vweights, ref_b_ni, ref_b_world, b_j2l, hip_y=hip_y
    )
    if "torsoupr_g" in ref_b_ni and ref_b_ni["torsoupr_g"] in b_j2l:
        J4_b, W4_b = weld_neck_seam_weights(
            Vw_b[:, 1], VI_b, seam_vis, J4_b, W4_b, b_j2l[ref_b_ni["torsoupr_g"]], neck_y, is_body=True
        )
    lower_arm_slots = {
        b_j2l[ni]
        for bname, ni in ref_b_ni.items()
        if ni in b_j2l and any(k in bname for k in ("bicepl", "forearm", "hand", "fngr", "thumb"))
    }
    correct_bind_posture(
        Vw_b, Nw_b, T_b, VI_b, J4_b, W4_b, lower_arm_slots, is_female, prefix,
        pelvis_scale=exp_opts.get("posture_pelvis_scale"),
        torso_scale=exp_opts.get("posture_torso_scale"),
        use_armpit_taper=bool(exp_opts.get("armpit_taper", True)),
    )
    _log_sagittal_sections(prefix, "post_posture", Vw_b, _stature1, float(Vw_b[:, 1].min()))

    undw_data = None
    undw_prov = None
    if undw_enabled:
        pelvis_slot = b_j2l[ref_b_ni["pelvis_g"]] if "pelvis_g" in ref_b_ni and ref_b_ni["pelvis_g"] in b_j2l else None
        lthigh_slot = b_j2l[ref_b_ni["lthigh_g"]] if "lthigh_g" in ref_b_ni and ref_b_ni["lthigh_g"] in b_j2l else None
        rthigh_slot = b_j2l[ref_b_ni["rthigh_g"]] if "rthigh_g" in ref_b_ni and ref_b_ni["rthigh_g"] in b_j2l else None
        T_b, undw_data, undw_prov = build_fitted_underwear_and_cull_body(
            Vw_b, Nw_b, T_b, VI_b, J4_b, W4_b, B_co_b, B_excl_b, is_female,
            pelvis_slot, lthigh_slot, rthigh_slot, prefix,
            return_provenance=True,
        )

    Vl_b, Nl_b = world_to_local(Vw_b, Nw_b, ref_b_world[root_b_ni])
    mi_b = gb_b.add_mesh("mpfb_body_skin", body_tex_slot, Vl_b, Nl_b, UV_b, T_b, J4_b, W4_b)
    ni_b = len(gb_b.g["nodes"])
    gb_b.g["nodes"].append({"name": "mpfb_body_skin", "mesh": mi_b, "skin": b_skin_idx})
    gb_b.g["nodes"][root_b_ni].setdefault("children", []).append(ni_b)

    body_mesh_entries = [
        {"node": "mpfb_body_skin", "kind": "skin", "bitmap": body_tex_slot, "shadow": True, "transparency_hint": 0}
    ]
    uVl = uUV = None
    if undw_data is not None:
        uV, uN, uUV, uT, uJ4, uW4 = undw_data
        uVl, uNl = world_to_local(uV, uN, ref_b_world[root_b_ni])
        mi_u = gb_b.add_mesh("mpfb_underwear", f"{prefix}_undw", uVl, uNl, uUV, uT, uJ4, uW4)
        ni_u = len(gb_b.g["nodes"])
        gb_b.g["nodes"].append({"name": "mpfb_underwear", "mesh": mi_u, "skin": b_skin_idx})
        gb_b.g["nodes"][root_b_ni].setdefault("children", []).append(ni_u)
        body_mesh_entries.append(
            {"node": "mpfb_underwear", "kind": "skin", "bitmap": f"{prefix}_undw", "shadow": True, "transparency_hint": 0}
        )

    b_glb = cwork / f"{body_stem}_mpfb.glb"
    b_sc = cwork / f"{body_stem}_mpfb.kjkmdl.toml"
    gb_b.write(b_glb)
    write_custom_sidecar(cwork / f"unp_{body_stem}" / f"{body_stem}.kjkmdl.toml", b_sc, body_mesh_entries)

    b_pack_args = [
        "mdl",
        "pack",
        str(b_glb),
        "--meta",
        str(b_sc),
        "--reference",
        str(cwork / f"{body_stem}.mdl"),
        "--preserve-skeleton",
        "--auto-split-skin",
        "--optimize-cache",
    ]
    if generate_lods:
        b_pack_args.append("--lods")
    b_pack_args += ["--out", str(override_dir), "--json"]
    b_out = run_kjk(b_pack_args, capture=True)
    print(f"[{prefix}:body] packed OK: {b_out.strip()[:300]}", flush=True)
    if not generate_lods:
        for suf in ("_lod1", "_lod2"):
            for ext in ("mdl", "mdx"):
                shutil.copy2(override_dir / f"{body_stem}.{ext}", override_dir / f"{body_stem}{suf}.{ext}")
    for suf in ("", "_lod1", "_lod2"):
        for ext in ("mdl", "mdx"):
            fn = f"{body_stem}{suf}.{ext}"
            if (override_dir / fn).is_file():
                dirty_files.append(fn)

    # 5. Pack HEAD MDL (`p_bastilah` / `p_carthh`) in headhook-local space
    h_kd, h_wdicts, h_joints, h_j2l = collect_retail_skinned_weights(ref_h_g, ref_h_nodes, ref_h_world, ref_h_acc)
    gb_h = GlbBuilder(ref_h_g, ref_h_buf)
    for nd in gb_h.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)

    head_node_ni = ref_h_ni.get("head", 0)
    head_g_ni = ref_h_ni.get("head_g", head_node_ni)
    h_skin_idx = gb_h.add_skin_no_ibm(f"skin_head_{prefix}", h_joints)
    head_mesh_entries = []

    def to_hh(Vw, Nw):
        return (Vw.astype(np.float64) - hh_pos[None, :]).astype(np.float32), Nw

    Vw_h, Nw_h = to_hh(Vw_h_world, Nw_h_world)
    J4_h, W4_h = transfer_weights_kdtree(Vw_h, h_kd, h_wdicts, h_j2l, k_nn=4)
    if "necklwr_g" in ref_h_ni and ref_h_ni["necklwr_g"] in h_j2l:
        J4_h, W4_h = weld_neck_seam_weights(
            Vw_h_world[:, 1], VI_h, seam_vis, J4_h, W4_h, h_j2l[ref_h_ni["necklwr_g"]], neck_y, is_body=False
        )
    Vl_h, Nl_h = world_to_local(Vw_h, Nw_h, ref_h_world[head_node_ni])
    gb_h.g["nodes"][head_node_ni]["mesh"] = gb_h.add_mesh(
        "head", f"{prefix}_skin", Vl_h, Nl_h, UV_h, T_h, J4_h, W4_h
    )
    gb_h.g["nodes"][head_node_ni]["skin"] = h_skin_idx
    head_mesh_entries.append(
        {"node": "head", "kind": "skin", "bitmap": f"{prefix}_skin", "shadow": True, "transparency_hint": 0}
    )

    for ename, ex_e in (("eyela", eye_left_ex), ("eyera", eye_right_ex)):
        if ex_e is None:
            continue
        Vw_e, Nw_e = to_hh(ex_e[0], ex_e[1])
        ni = ref_h_ni.get(ename, head_g_ni)
        Vl_e, Nl_e = world_to_local(Vw_e, Nw_e, ref_h_world[ni])
        if ni != head_g_ni:
            gb_h.g["nodes"][ni]["mesh"] = gb_h.add_mesh(ename, f"{prefix}_eye", Vl_e, Nl_e, ex_e[2], ex_e[3])
            node_name = ref_h_nodes[ni]["name"]
        else:
            mi = gb_h.add_mesh(ename, f"{prefix}_eye", Vl_e, Nl_e, ex_e[2], ex_e[3])
            n_idx = len(gb_h.g["nodes"])
            gb_h.g["nodes"].append({"name": ename, "mesh": mi})
            gb_h.g["nodes"][head_g_ni].setdefault("children", []).append(n_idx)
            node_name = ename
        head_mesh_entries.append(
            {"node": node_name, "kind": "trimesh", "bitmap": f"{prefix}_eye", "shadow": False, "transparency_hint": 0}
        )

    # Note: `mpfb_lashes` uses `transparency_hint = 2` (`Surface::Blend`) for soft feathered lashes!
    for mname, ex, bmp, trans_hint, shadow in head_attach_extracted:
        if ex is None:
            continue
        Vw, Nw = to_hh(ex[0], ex[1])
        Vl, Nl = world_to_local(Vw, Nw, ref_h_world[head_g_ni])
        mi = gb_h.add_mesh(mname, bmp, Vl, Nl, ex[2], ex[3])
        n_idx = len(gb_h.g["nodes"])
        gb_h.g["nodes"].append({"name": mname, "mesh": mi})
        gb_h.g["nodes"][head_g_ni].setdefault("children", []).append(n_idx)
        head_mesh_entries.append(
            {"node": mname, "kind": "trimesh", "bitmap": bmp, "shadow": shadow, "transparency_hint": trans_hint}
        )

    h_glb = cwork / f"{head_stem}_mpfb.glb"
    h_sc = cwork / f"{head_stem}_mpfb.kjkmdl.toml"
    gb_h.write(h_glb)
    write_custom_sidecar(cwork / f"unp_{head_stem}" / f"{head_stem}.kjkmdl.toml", h_sc, head_mesh_entries)

    h_pack_args = [
        "mdl",
        "pack",
        str(h_glb),
        "--meta",
        str(h_sc),
        "--reference",
        str(cwork / f"{head_stem}.mdl"),
        "--preserve-skeleton",
        "--auto-split-skin",
        "--optimize-cache",
    ]
    if generate_lods:
        h_pack_args.append("--lods")
    h_pack_args += ["--out", str(override_dir), "--json"]
    h_out = run_kjk(h_pack_args, capture=True)
    print(f"[{prefix}:head] packed OK: {h_out.strip()[:300]}", flush=True)
    if not generate_lods:
        for suf in ("_lod1", "_lod2"):
            for ext in ("mdl", "mdx"):
                shutil.copy2(override_dir / f"{head_stem}.{ext}", override_dir / f"{head_stem}{suf}.{ext}")
    for suf in ("", "_lod1", "_lod2"):
        for ext in ("mdl", "mdx"):
            fn = f"{head_stem}{suf}.{ext}"
            if (override_dir / fn).is_file():
                dirty_files.append(fn)

    (models_dir / f"{head_stem}.toml").write_text("[speech]\ncoarticulation = true\n", encoding="utf-8")

    morph_bank_path = None
    if bake_morph_bank:
        from bl_ext.user_default.mpfb.entities.objectproperties import GeneralObjectProperties

        target_morph_dir = morph_dir if morph_dir is not None else (override_dir.parent / "mpfb_morphs")
        sf = GeneralObjectProperties.get_value("scale_factor", entity_reference=basemesh) or 1.0
        att_rigs = {
            ak: _MhcloRig(a_obj, a_path, a_mw, sf)
            for ak, (a_obj, a_path, a_mw) in att_objs_meta.items()
        }
        att_ex_world: dict[str, tuple[str, np.ndarray]] = {}
        if eye_left_ex is not None:
            att_ex_world["eyela"] = ("eye", eye_left_ex[0])
        if eye_right_ex is not None:
            att_ex_world["eyera"] = ("eye", eye_right_ex[0])
        for mname, ex, _, _, _ in head_attach_extracted:
            if ex is None:
                continue
            ak = {
                "mpfb_teeth": "teeth",
                "mpfb_tongue": "tongue",
                "mpfb_lashes": "lash",
                "mpfb_brows": "brow",
                "mpfb_hair": "hair",
            }.get(mname)
            if ak is not None:
                att_ex_world[mname] = (ak, ex[0])

        prepack_undw = (uVl, uUV, undw_prov) if (uVl is not None and undw_prov is not None) else None
        morph_bank_path = bake_realtime_morph_bank(
            prefix=prefix,
            is_female=is_female,
            spec=spec,
            macro_neutral=macro,
            basemesh=basemesh,
            rig=rig,
            target_h=target_h,
            ref_eye_world=ref_eye_world,
            ref_b_ni=ref_b_ni,
            ref_b_world=ref_b_world,
            att_rigs=att_rigs,
            hh_pos=hh_pos,
            body_stem=body_stem,
            head_stem=head_stem,
            override_dir=override_dir,
            cwork=cwork,
            morph_dir=target_morph_dir,
            prepack_body=(Vl_b, UV_b, VI_b),
            prepack_undw=prepack_undw,
            prepack_head=(Vl_h, UV_h, VI_h),
            att_ex_world=att_ex_world,
            VI_b=VI_b,
            VI_h=VI_h,
            TargetService=TargetService,
            smoothed_sks=smoothed_sks,
        )

    return {
        "prefix": prefix,
        "head_stem": head_stem,
        "body_stem": body_stem,
        "subdiv_levels": subdiv_levels,
        "body_verts": int(len(Vw_b)),
        "body_tris": int(len(T_b)),
        "head_verts": int(len(Vw_h_world)),
        "head_tris": int(len(T_h)),
        "seam_verts": int(len(seam_vis)),
        "targets_applied": targets_applied,
        "underwear": undw_style if undw_enabled else "none",
        "underwear_color": undw_color,
        "dirty_files": sorted(set(dirty_files)),
        "morph_bank": str(morph_bank_path) if morph_bank_path is not None else None,
        "body_pack": json.loads(b_out),
        "head_pack": json.loads(h_out),
    }


def get_default_specs() -> list[dict[str, Any]]:
    return [
        {
            "prefix": "mpfbf",
            "is_female": True,
            "head_stem": "p_bastilah",
            "body_stem": "p_bastilaba",
            "body_tex_slot": "p_bastilaba01",
            "subdiv_levels": 1,
            "macro": {
                "gender": 0.0,
                "age": 0.45,
                "muscle": 0.48,
                "weight": 0.43,
                "proportions": 0.52,
                "height": 0.50,
                "cupsize": 0.50,
                "firmness": 0.65,
                "race": {"caucasian": 0.85, "asian": 0.10, "african": 0.05},
            },
            "targets": {},
            "skin": DEFAULT_FEMALE_SKIN,
            "eyelashes": "eyelashes/eyelashes02/eyelashes02.mhclo",
            "eyebrows": "eyebrows/mindfront_eyebrows_04/mindfront_eyebrows_04.mhclo",
            "hair": "hair/ponytail01/ponytail01.mhclo",
            "appearance": {
                "underwear": "athletic",
                "underwear_color": "charcoal",
            },
        },
        {
            "prefix": "mpfbm",
            "is_female": False,
            "head_stem": "p_carthh",
            "body_stem": "p_carthba",
            "body_tex_slot": "p_carthba01",
            "subdiv_levels": 1,
            "macro": {
                "gender": 1.0,
                "age": 0.52,
                "muscle": 0.62,
                "weight": 0.48,
                "proportions": 0.54,
                "height": 0.54,
                "race": {"caucasian": 0.90, "asian": 0.05, "african": 0.05},
            },
            "targets": {},
            "skin": DEFAULT_MALE_SKIN,
            "eyelashes": "eyelashes/eyelashes01/eyelashes01.mhclo",
            "eyebrows": "eyebrows/mindfront_eyebrows_08/mindfront_eyebrows_08.mhclo",
            "hair": "hair/short02/short02.mhclo",
            "appearance": {
                "underwear": "athletic",
                "underwear_color": "charcoal",
            },
        },
    ]


def _merge_character_spec(base: dict[str, Any], override: dict[str, Any]) -> dict[str, Any]:
    out = copy.deepcopy(base)
    for k, v in override.items():
        if k == "macro" and isinstance(v, dict):
            for mk, mv in v.items():
                if mk == "race" and isinstance(mv, dict):
                    out["macro"].setdefault("race", {}).update(mv)
                else:
                    out["macro"][mk] = mv
        elif k == "targets" and isinstance(v, dict):
            out.setdefault("targets", {}).update(v)
        elif k == "appearance" and isinstance(v, dict):
            out.setdefault("appearance", {}).update(v)
        else:
            out[k] = copy.deepcopy(v)
    return out


def load_specs_with_recipe(recipe_path: Path | None) -> list[dict[str, Any]]:
    defaults = get_default_specs()
    if recipe_path is None:
        return defaults

    raw = json.loads(recipe_path.read_text(encoding="utf-8"))
    print(f"[recipe] loaded {recipe_path}", flush=True)

    # Normalize recipe into a list of character override entries
    if isinstance(raw, list):
        entries = raw
        replace_defaults = True
    elif isinstance(raw, dict) and "characters" in raw:
        entries = raw["characters"]
        replace_defaults = bool(raw.get("replace_defaults", True))
    elif isinstance(raw, dict):
        entries = [raw]
        replace_defaults = True
    else:
        raise ValueError(f"Unsupported recipe JSON structure in {recipe_path}")

    by_prefix = {s["prefix"]: s for s in defaults}
    by_head = {s["head_stem"]: s for s in defaults}
    result: list[dict[str, Any]] = [] if replace_defaults else copy.deepcopy(defaults)

    for entry in entries:
        pref = entry.get("prefix")
        hstem = entry.get("head_stem")
        if pref in by_prefix:
            base = by_prefix[pref]
        elif hstem in by_head:
            base = by_head[hstem]
        else:
            is_fem = entry.get("is_female")
            if is_fem is None:
                is_fem = float(entry.get("macro", {}).get("gender", 0.0)) < 0.5
            base = defaults[0] if is_fem else defaults[1]
        merged = _merge_character_spec(base, entry)
        if replace_defaults:
            result.append(merged)
        else:
            replaced = False
            for idx, existing in enumerate(result):
                if existing["prefix"] == merged["prefix"] or existing["head_stem"] == merged["head_stem"]:
                    result[idx] = merged
                    replaced = True
                    break
            if not replaced:
                result.append(merged)
    return result


def parse_args() -> argparse.Namespace:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    parser = argparse.ArgumentParser(description="Build KOTOR MPFB2 4K Mannequin Mod")
    parser.add_argument(
        "--recipe",
        type=str,
        default=os.environ.get("MPFB_RECIPE_JSON", ""),
        help="Optional MakeHuman character recipe JSON (macro + fine targets + appearance)",
    )
    parser.add_argument(
        "--out",
        type=str,
        default=str(DEFAULT_MOD_DIR),
        help="Output mod directory",
    )
    parser.add_argument("--tmp-dir", type=str, default=str(WORK_DIR), help="Temporary build directory")
    parser.add_argument("--only", type=str, default="", help="Only build the specified character prefix (e.g. mpfbm)")
    parser.add_argument("--no-morph-bank", action="store_true", help="Skip .mpfbm morph bank baking")
    parser.add_argument("--reuse-textures-from", type=str, default="", help="Copy *.tpc from dir and skip texture compile")
    parser.add_argument("--shoulder-cap-mm", type=float, default=None, help="Override max_sh_z cap (default: 75M / 92F; <=0 disables)")
    parser.add_argument("--arm-uniform-scale", choices=("auto", "on", "off"), default=None, help="Override arm uniform scaling (default: off M / auto F)")
    parser.add_argument("--armpit-taper", choices=("on", "off"), default="on")
    parser.add_argument("--posture-pelvis-scale", type=float, default=None, help="Override pelvis posture scale (default: 1.0 M / 0.5 F)")
    parser.add_argument("--posture-torso-scale", type=float, default=None, help="Override torso posture scale (default: 1.0 M / 0.5 F)")
    parser.add_argument("--hip-taper", type=float, default=None)
    parser.add_argument("--hip-setback", type=float, default=None)
    return parser.parse_args(argv)


def main():
    ns = parse_args()
    recipe_path = Path(ns.recipe).resolve() if ns.recipe else None
    mod_dir = Path(ns.out).resolve()
    tmp_dir = Path(ns.tmp_dir).resolve()
    init_mpfb()
    if mod_dir.exists():
        shutil.rmtree(mod_dir)
    override_dir = mod_dir / "override"
    models_dir = mod_dir / "models"
    override_dir.mkdir(parents=True, exist_ok=True)
    models_dir.mkdir(parents=True, exist_ok=True)
    tmp_dir.mkdir(parents=True, exist_ok=True)

    dirty_textures = None
    if ns.reuse_textures_from:
        src_tex_dir = Path(ns.reuse_textures_from).resolve()
        for tpc in src_tex_dir.glob("*.tpc"):
            shutil.copy2(tpc, override_dir / tpc.name)
        dirty_textures = set()

    exp_opts = {
        "shoulder_cap_mm": ns.shoulder_cap_mm,
        "arm_uniform_scale": ns.arm_uniform_scale,
        "armpit_taper": ns.armpit_taper == "on",
        "posture_pelvis_scale": ns.posture_pelvis_scale,
        "posture_torso_scale": ns.posture_torso_scale,
        "hip_taper": ns.hip_taper,
        "hip_setback": ns.hip_setback,
    }

    specs = load_specs_with_recipe(recipe_path)
    if ns.only:
        only_set = {x.strip() for x in ns.only.split(",") if x.strip()}
        specs = [s for s in specs if s["prefix"] in only_set]
        if not specs:
            raise ValueError(f"--only matched no character specs: {ns.only}")
    summaries = []
    for spec in specs:
        print(
            f"\n=== Building 4K Hero Mannequin Mod: {spec['prefix']} ({spec['head_stem']} + {spec['body_stem']}) ===",
            flush=True,
        )
        summaries.append(
            build_mannequin(
                spec,
                override_dir,
                models_dir,
                dirty_textures=dirty_textures,
                bake_morph_bank=not ns.no_morph_bank,
                work_dir_override=tmp_dir,
                exp_opts=exp_opts,
            )
        )

    print("\n=== BUILD SUMMARY ===", flush=True)
    for s in summaries:
        bp = s["body_pack"]
        hp = s["head_pack"]
        b_ok = bp.get("validation", bp).get("passed", True) if isinstance(bp, dict) else True
        h_ok = hp.get("validation", hp).get("passed", True) if isinstance(hp, dict) else True
        print(
            f"  {s['prefix']}: subdiv={s['subdiv_levels']} targets={s['targets_applied']} "
            f"head=({s['head_verts']}v, {s['head_tris']}t) "
            f"body=({s['body_verts']}v, {s['body_tris']}t) seam={s['seam_verts']}v "
            f"pack_ok=(body={b_ok}, head={h_ok})",
            flush=True,
        )

    print(f"\n[DONE] Clean Naked Mannequin mod written to {mod_dir}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
