#!/usr/bin/env python3
"""Builds a clean, clothes-free KOTOR-rigged MPFB2 Naked Mannequin mod (`mod_mpfb_mannequin/`)
with 2K Lee Perry-Smith real scanned skin (`odyssey_skin.wesl`: SSS + LEADR pores + sebum oil),
proper single-shell wet eyes (`eyes/low-poly`), exact neck partition, and 1:1 KOTOR `appearance.2da`
body texture matching (`p_bastilaba01` for Female / `p_carthba01` for Male).

Cross-platform (Windows 10, Linux, macOS). Environment variables:
  - MPFB_WORK_DIR : folder with mpfb2/, mpfb_user_data/, baked_hq/ (default: ./work_mpfb)
  - KJK_BIN       : path to `kjk` / `kjk.exe` (default: <repo>/target/release/kjk[.exe])
  - KJK_K1_DIR    : path to KOTOR 1 install (optional if kjk auto-detects Steam install)
  - MPFB_MOD_OUT  : output mod folder (default: <MPFB_WORK_DIR>/mod_mpfb_mannequin)
"""

from __future__ import annotations

import json
import os
import shutil
import struct
import subprocess
import sys
import traceback
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector
from mathutils.kdtree import KDTree
from PIL import Image

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
MPFB_PARENT = WORK_ROOT / "mpfb2" / "src"
USER_DATA = WORK_ROOT / "mpfb_user_data"
BAKE_DIR = WORK_ROOT / "baked_hq"

default_kjk = REPO_ROOT / "target" / "release" / ("kjk.exe" if os.name == "nt" else "kjk")
KJK_BIN = Path(os.environ.get("KJK_BIN", str(default_kjk))).resolve()
K1_DIR = os.environ.get("KJK_K1_DIR") or os.environ.get("KJK_KOTOR1") or ""
WORK_DIR = WORK_ROOT / "mannequin_build_tmp"
MOD_DIR = Path(os.environ.get("MPFB_MOD_OUT", WORK_ROOT / "mod_mpfb_mannequin")).resolve()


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
    blen, btype = struct.unpack_from("<II", raw, boff)
    assert btype == 0x004E4942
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
            f.write(struct.pack("<II", len(self.buf), 0x004E4942))
            f.write(self.buf)


def blender_to_gltf_pos(v: Vector) -> tuple[float, float, float]:
    return (-float(v.x), float(v.z), float(v.y))


def blender_to_gltf_norm(n: Vector) -> tuple[float, float, float]:
    return (-float(n.x), float(n.z), float(n.y))


def extract_blender_mesh_gltf(
    obj,
    y_min_filter: float | None = None,
    y_max_filter: float | None = None,
    x_side_filter: str | None = None,
):
    deps = bpy.context.evaluated_depsgraph_get()
    ev = obj.evaluated_get(deps)
    mesh = ev.to_mesh()
    mesh.calc_loop_triangles()
    mw = ev.matrix_world
    rot_m = mw.to_3x3().normalized()

    uv_layer = mesh.uv_layers.active.data if mesh.uv_layers.active else None
    v_pos_w = [blender_to_gltf_pos(mw @ v.co) for v in mesh.vertices]
    v_nrm_w = [blender_to_gltf_norm((rot_m @ v.normal).normalized()) for v in mesh.vertices]

    vert_map: dict[tuple, int] = {}
    out_V, out_N, out_UV, out_T = [], [], [], []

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
            tri_idx.append(idx)
        out_T.append(tri_idx)

    ev.to_mesh_clear()
    if not out_T:
        return None
    return (
        np.array(out_V, dtype=np.float32),
        np.array(out_N, dtype=np.float32),
        np.array(out_UV, dtype=np.float32),
        np.array(out_T, dtype=np.int32),
    )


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


def discover_eye_mhmat(preferred_names: tuple[str, ...]) -> Path:
    eyes_root = USER_DATA / "eyes"
    if not eyes_root.exists():
        raise FileNotFoundError(f"MPFB eyes directory missing: {eyes_root}")
    mhmats = sorted(eyes_root.rglob("*.mhmat"))
    for pref in preferred_names:
        for p in mhmats:
            if pref in p.stem.lower():
                print(f"[eye] resolved material {pref!r} -> {p}", flush=True)
                return p
    if mhmats:
        print(f"[eye] fallback material -> {mhmats[0]}", flush=True)
        return mhmats[0]
    raise FileNotFoundError(f"No .mhmat eye materials found under {eyes_root}")


def compile_skin_pbr_tpc(tex_names: list[str], mhmat_rel: str, is_female: bool, tex_work: Path, override_dir: Path):
    """Builds 2K diffuse + 2K Lee Perry-Smith pore `_n` + 2K cross-polarized `_rm` (`odyssey_skin.wesl`)
    and writes it under EVERY requested texture name (e.g. BOTH head `mpfbf_skin` AND KOTOR body slot `p_bastilaba01`).
    """
    tex_info = find_mhmat_textures(USER_DATA / mhmat_rel)
    diff_src = tex_info["diffusetexture"]
    size = 2048

    base = np.array(Image.open(diff_src).convert("RGB").resize((size, size), Image.Resampling.LANCZOS), dtype=np.float32) / 255.0
    hp = np.array(Image.open(BAKE_DIR / "mpfb_lps_highpass_4k.png").convert("RGB").resize((size, size), Image.Resampling.LANCZOS), dtype=np.float32) / 255.0

    fac = 0.50 if is_female else 0.62
    soft = (1.0 - 2.0 * hp) * (base * base) + 2.0 * hp * base
    col = base * (1.0 - fac) + np.clip(soft, 0.0, 1.0) * fac

    if is_female:
        luma = 0.299 * col[:, :, 0] + 0.587 * col[:, :, 1] + 0.114 * col[:, :, 2]
        col = luma[:, :, None] + (col - luma[:, :, None]) * 1.12
        col[:, :, 0] *= 0.87
        col[:, :, 1] *= 0.83
        col[:, :, 2] *= 0.80
    else:
        luma = 0.299 * col[:, :, 0] + 0.587 * col[:, :, 1] + 0.114 * col[:, :, 2]
        col = luma[:, :, None] + (col - luma[:, :, None]) * 1.05
        col *= 0.94

    diff_png = tex_work / f"{tex_names[0]}.png"
    Image.fromarray((np.clip(col, 0.0, 1.0) * 255.0).astype(np.uint8), mode="RGB").save(diff_png)

    mask = np.array(Image.open(BAKE_DIR / "mpfb_lps_mask_2k.png").convert("L").resize((size, size), Image.Resampling.BILINEAR), dtype=np.float32) / 255.0
    p4_raw = np.array(Image.open(BAKE_DIR / "mpfb_lps_pore_detail_4k.png").resize((size, size), Image.Resampling.BILINEAR), dtype=np.float32)
    p4 = p4_raw / (65535.0 if p4_raw.max() > 256.0 else 255.0)
    pt_raw = np.array(Image.open(BAKE_DIR / "lps_pore_tile_1k.png"), dtype=np.float32)
    pt_norm = pt_raw / (65535.0 if pt_raw.max() > 256.0 else 255.0)
    pt_small = np.array(Image.fromarray((np.clip(pt_norm, 0.0, 1.0) * 255.0).astype(np.uint8)).resize((128, 128), Image.Resampling.BILINEAR), dtype=np.float32) / 255.0
    pt_tiled = np.tile(pt_small, (size // 128, size // 128))
    height = pt_tiled * (1.0 - mask) + p4 * mask

    gy, gx = np.gradient(height)
    n_strength = 4.2 if is_female else 6.2
    nx = -gx * n_strength
    ny = -gy * n_strength
    nz = np.ones_like(nx)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-8)
    n_rgb = np.stack(
        [
            np.clip(nx * inv_l * 0.5 + 0.5, 0.0, 1.0),
            np.clip(ny * inv_l * 0.5 + 0.5, 0.0, 1.0),
            np.clip(nz * inv_l * 0.5 + 0.5, 0.0, 1.0),
        ],
        axis=-1,
    )
    n_png = tex_work / f"{tex_names[0]}_n.png"
    Image.fromarray((n_rgb * 255.0).astype(np.uint8), mode="RGB").save(n_png)

    spec = np.array(Image.open(BAKE_DIR / "mpfb_lps_spec_2k.png").convert("L").resize((size, size), Image.Resampling.BILINEAR), dtype=np.float32) / 255.0
    face_rough = np.clip(0.58 - 0.22 * np.clip((spec - 0.15) / 0.70, 0.0, 1.0), 0.36, 0.58)
    rough = 0.52 * (1.0 - mask) + face_rough * mask
    metal = np.zeros_like(rough)
    ao = np.clip(0.86 + 0.14 * np.clip((height - 0.35) / 0.35, 0.0, 1.0), 0.76, 1.0)
    alpha = np.zeros_like(rough)  # 0 => full skin SSS + LEADR pores + sebum oil in odyssey_skin.wesl

    rm_rgba = np.stack([rough, metal, ao, alpha], axis=-1)
    rm_png = tex_work / f"{tex_names[0]}_rm.png"
    Image.fromarray((rm_rgba * 255.0).astype(np.uint8), mode="RGBA").save(rm_png)

    rm_txi = "skin_sss 0.62; skin_sheen 0.30; skin_micro_scale 24.0; skin_micro_strength 0.38; skin_oil_roughness 0.28; skin_oil_strength 0.44"
    first = tex_names[0]
    run_kjk(["mdl", "tex", str(diff_png), "--out", str(override_dir / f"{first}.tpc"), "--format", "dxt1"])
    run_kjk(["mdl", "tex", str(n_png), "--out", str(override_dir / f"{first}_n.tpc"), "--format", "dxt5", "--normal-map"])
    run_kjk(["mdl", "tex", str(rm_png), "--out", str(override_dir / f"{first}_rm.tpc"), "--format", "dxt5", "--txi", rm_txi])

    for alias in tex_names[1:]:
        for suf in ("", "_n", "_rm"):
            shutil.copy2(override_dir / f"{first}{suf}.tpc", override_dir / f"{alias}{suf}.tpc")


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
):
    info = find_mhmat_textures(src_dir_or_mhmat)
    dp = tex_work / f"{tex_name}.png"
    if "diffusetexture" in info:
        raw_im = Image.open(info["diffusetexture"]).convert("RGBA")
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
        rgb = info.get("diffusecolor", (0.10, 0.07, 0.05))
        c = tuple(int(round(max(0.0, min(1.0, v)) * 255)) for v in rgb)
        Image.new("RGB", (64, 64), c).save(dp)
        fmt = "dxt1"

    run_kjk(["mdl", "tex", str(dp), "--out", str(override_dir / f"{tex_name}.tpc"), "--format", fmt])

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


def build_mannequin(spec: dict, override_dir: Path, models_dir: Path):
    from bl_ext.user_default.mpfb.services.humanservice import HumanService
    from bl_ext.user_default.mpfb.services.targetservice import TargetService

    prefix = spec["prefix"]
    is_female = spec["is_female"]
    head_stem = spec["head_stem"]
    body_stem = spec["body_stem"]
    body_tex_slot = spec["body_tex_slot"]

    cwork = WORK_DIR / prefix
    cwork.mkdir(parents=True, exist_ok=True)
    tex_work = cwork / "tex"
    tex_work.mkdir(parents=True, exist_ok=True)

    # 1. Extract & unpack retail KOTOR 1 reference head & body
    for stem in (head_stem, body_stem):
        for ext in ("mdl", "mdx"):
            run_kjk(["extract", "k1", f"{stem}.{ext}", "--out", str(cwork)])
        unp = cwork / f"unp_{stem}"
        unp.mkdir(parents=True, exist_ok=True)
        run_kjk(["mdl", "unpack", str(cwork / f"{stem}.mdl"), "--out", str(unp)])

    ref_b_g, ref_b_buf, ref_b_nodes, _, ref_b_world, ref_b_ni, ref_b_acc = load_glb(
        cwork / f"unp_{body_stem}" / f"{body_stem}.glb"
    )
    ref_h_g, ref_h_buf, ref_h_nodes, _, ref_h_world, ref_h_ni, ref_h_acc = load_glb(
        cwork / f"unp_{head_stem}" / f"{head_stem}.glb"
    )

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

    # 2. Build clean clothes-free MPFB2 mannequin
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
        return HumanService.add_mhclo_asset(
            str(full), basemesh, asset_type=asset_type, subdiv_levels=0, material_type="NONE", set_up_rigging=False
        )

    # Use single-shell low-poly eyeballs (no transparent outer cornea shell that turns black in DXT1)
    eye_obj = equip("eyes/low-poly/low-poly.mhclo", "Eyes")
    lash_obj = equip(spec["eyelashes"], "Eyelashes")
    brow_obj = equip(spec["eyebrows"], "Eyebrows")
    teeth_obj = equip("teeth/teeth_base/teeth_base.mhclo", "Teeth")
    tongue_obj = equip("tongue/tongue01/tongue01.mhclo", "Tongue")
    hair_obj = equip(spec["hair"], "Hair")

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

    # 3. Compile 2K PBR textures — save skin under BOTH head texture AND KOTOR body `appearance.2da` slot
    compile_skin_pbr_tpc(
        [f"{prefix}_skin", body_tex_slot], spec["skin"], is_female=is_female, tex_work=tex_work, override_dir=override_dir
    )

    eye_mhmat = discover_eye_mhmat(("brown", "hazel", "green", "blue") if is_female else ("blue", "grey", "brown"))
    compile_simple_pbr_tpc(
        f"{prefix}_eye",
        eye_mhmat,
        has_alpha=False,
        roughness=0.06,
        tex_work=tex_work,
        override_dir=override_dir,
        max_res=512,
        flatten_white_bg=True,
        require_texture=True,
    )
    hair_alpha = compile_simple_pbr_tpc(
        f"{prefix}_hair",
        USER_DATA / spec["hair"].replace(".mhclo", ".mhmat"),
        has_alpha=True,
        roughness=0.74,
        tex_work=tex_work,
        override_dir=override_dir,
        max_res=1024,
    )
    lash_alpha = compile_simple_pbr_tpc(
        f"{prefix}_lash",
        USER_DATA / spec["eyelashes"].replace(".mhclo", ".mhmat"),
        has_alpha=True,
        roughness=0.70,
        tex_work=tex_work,
        override_dir=override_dir,
        max_res=512,
    )
    brow_alpha = compile_simple_pbr_tpc(
        f"{prefix}_brow",
        USER_DATA / spec["eyebrows"].replace(".mhclo", ".mhmat"),
        has_alpha=True,
        roughness=0.72,
        tex_work=tex_work,
        override_dir=override_dir,
        max_res=512,
    )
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

    # 4. Pack NAKED BODY MDL (`p_bastilaba` / `p_carthba`) — single clean skin mesh matching `body_tex_slot`
    b_kd, b_wdicts, b_joints, b_j2l = collect_retail_skinned_weights(ref_b_g, ref_b_nodes, ref_b_world, ref_b_acc)
    gb_b = GlbBuilder(ref_b_g, ref_b_buf)
    for nd in gb_b.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)

    root_b_ni = ref_b_ni.get("rootdummy", 0)
    b_skin_idx = gb_b.add_skin_no_ibm(f"skin_body_{prefix}", b_joints)
    neck_y = float(hh_pos[1])

    # Exact non-overlapping triangle partition at neck_y (cy < neck_y => body, cy >= neck_y => head)
    ex_body = extract_blender_mesh_gltf(basemesh, y_max_filter=neck_y)
    Vw_b, Nw_b, UV_b, T_b = ex_body
    J4_b, W4_b = transfer_weights_kdtree(Vw_b, b_kd, b_wdicts, b_j2l, k_nn=4)
    Vl_b, Nl_b = world_to_local(Vw_b, Nw_b, ref_b_world[root_b_ni])
    mi_b = gb_b.add_mesh("mpfb_body_skin", body_tex_slot, Vl_b, Nl_b, UV_b, T_b, J4_b, W4_b)
    ni_b = len(gb_b.g["nodes"])
    gb_b.g["nodes"].append({"name": "mpfb_body_skin", "mesh": mi_b, "skin": b_skin_idx})
    gb_b.g["nodes"][root_b_ni].setdefault("children", []).append(ni_b)

    body_mesh_entries = [
        {"node": "mpfb_body_skin", "kind": "skin", "bitmap": body_tex_slot, "shadow": True, "transparency_hint": 0}
    ]
    b_glb = cwork / f"{body_stem}_mpfb.glb"
    b_sc = cwork / f"{body_stem}_mpfb.kjkmdl.toml"
    gb_b.write(b_glb)
    write_custom_sidecar(cwork / f"unp_{body_stem}" / f"{body_stem}.kjkmdl.toml", b_sc, body_mesh_entries)

    b_out = run_kjk(
        [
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
            "--lods",
            "--out",
            str(override_dir),
            "--json",
        ],
        capture=True,
    )
    print(f"[{prefix}:body] packed OK: {b_out.strip()[:260]}", flush=True)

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

    ex_head = extract_blender_mesh_gltf(basemesh, y_min_filter=neck_y)
    Vw_h, Nw_h = to_hh(ex_head[0], ex_head[1])
    J4_h, W4_h = transfer_weights_kdtree(Vw_h, h_kd, h_wdicts, h_j2l, k_nn=4)
    Vl_h, Nl_h = world_to_local(Vw_h, Nw_h, ref_h_world[head_node_ni])
    gb_h.g["nodes"][head_node_ni]["mesh"] = gb_h.add_mesh(
        "head", f"{prefix}_skin", Vl_h, Nl_h, ex_head[2], ex_head[3], J4_h, W4_h
    )
    gb_h.g["nodes"][head_node_ni]["skin"] = h_skin_idx
    head_mesh_entries.append(
        {"node": "head", "kind": "skin", "bitmap": f"{prefix}_skin", "shadow": True, "transparency_hint": 0}
    )

    for ename, side_f in (("eyela", "left"), ("eyera", "right")):
        ex_e = extract_blender_mesh_gltf(eye_obj, x_side_filter=side_f)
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

    for mname, bobj, bmp, trans_hint, shadow in [
        ("mpfb_teeth", teeth_obj, f"{prefix}_tth", 0, False),
        ("mpfb_tongue", tongue_obj, f"{prefix}_tng", 0, False),
        ("mpfb_lashes", lash_obj, f"{prefix}_lash", 1 if lash_alpha else 0, False),
        ("mpfb_brows", brow_obj, f"{prefix}_brow", 1 if brow_alpha else 0, False),
        ("mpfb_hair", hair_obj, f"{prefix}_hair", 1 if hair_alpha else 0, True),
    ]:
        ex = extract_blender_mesh_gltf(bobj)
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

    h_out = run_kjk(
        [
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
            "--lods",
            "--out",
            str(override_dir),
            "--json",
        ],
        capture=True,
    )
    print(f"[{prefix}:head] packed OK: {h_out.strip()[:260]}", flush=True)

    (models_dir / f"{head_stem}.toml").write_text("[speech]\ncoarticulation = true\n", encoding="utf-8")


def main():
    init_mpfb()
    if MOD_DIR.exists():
        shutil.rmtree(MOD_DIR)
    override_dir = MOD_DIR / "override"
    models_dir = MOD_DIR / "models"
    override_dir.mkdir(parents=True, exist_ok=True)
    models_dir.mkdir(parents=True, exist_ok=True)
    WORK_DIR.mkdir(parents=True, exist_ok=True)

    specs = [
        {
            "prefix": "mpfbf",
            "is_female": True,
            "head_stem": "p_bastilah",
            "body_stem": "p_bastilaba",
            "body_tex_slot": "p_bastilaba01",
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
            "skin": "skins/young_caucasian_female2/young_caucasian_female2.mhmat",
            "eyelashes": "eyelashes/mindfront_eyelashes_02/mindfront_eyelashes_02.mhclo",
            "eyebrows": "eyebrows/mindfront_eyebrows_04/mindfront_eyebrows_04.mhclo",
            "hair": "hair/ponytail01/ponytail01.mhclo",
        },
        {
            "prefix": "mpfbm",
            "is_female": False,
            "head_stem": "p_carthh",
            "body_stem": "p_carthba",
            "body_tex_slot": "p_carthba01",
            "macro": {
                "gender": 1.0,
                "age": 0.52,
                "muscle": 0.62,
                "weight": 0.48,
                "proportions": 0.54,
                "height": 0.54,
                "race": {"caucasian": 0.90, "asian": 0.05, "african": 0.05},
            },
            "skin": "skins/young_caucasian_male2/young_caucasian_male2.mhmat",
            "eyelashes": "eyelashes/eyelashes01/eyelashes01.mhclo",
            "eyebrows": "eyebrows/mindfront_eyebrows_08/mindfront_eyebrows_08.mhclo",
            "hair": "hair/short02/short02.mhclo",
        },
    ]

    for spec in specs:
        print(
            f"\n=== Building Naked Mannequin Mod: {spec['prefix']} ({spec['head_stem']} + {spec['body_stem']}) ===",
            flush=True,
        )
        build_mannequin(spec, override_dir, models_dir)

    print(f"\n[DONE] Clean Naked Mannequin mod written to {MOD_DIR}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
