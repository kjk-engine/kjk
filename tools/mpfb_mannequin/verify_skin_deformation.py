#!/usr/bin/env python3
"""Numerical animation deformation & rigging regression validator for packed KOTOR MPFB2
mannequins (`p_bastilaba` + `p_carthba`, LOD0 / LOD1 / LOD2).

Implements Astra's hardened animation deformation acceptance suite by unpacking the packed
MDL/MDX and evaluating actual KOTOR 1 supermodel chains (resolved via `.kjkmdl.toml`
`supermodel` with nearest-ancestor precedence) using exact engine semantics:
  - Shortest-arc normalized linear interpolation (NLERP), matching `crates/asset_odyssey/src/anim.rs`
  - Animated-node whitelist & model `anim_scale` translation offsets
  - Dense 60 Hz sampling for `walk`/`run` (10 Hz for 10s `pause1`) unioned with ALL authored key times
  - Raw packed MDL check via `kjk mdl check --json`
  - Rest-pose reconstruction drift (< 0.1 mm), weight normalization, coincident vertex parity
  - Hand/body bleed, opposite-leg bleed, dual-thigh count == 0, midline thigh anchor check
  - Exact 20-digit bone set across ALL LODs (`LOD0`, `LOD1`, `LOD2`)
  - Separate left & right plantar sole grounding at rest & during `pause1` stance frames
  - True cofactor oriented-area triangle flip metric with surface area, collapse & region breakdown
"""

from __future__ import annotations

import argparse
import json
import os
import struct
import subprocess
import sys
import tempfile
import tomllib
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", SCRIPT_DIR / "work_mpfb")).resolve()
DEFAULT_MOD_DIR = Path(os.environ.get("MPFB_MOD_OUT", WORK_ROOT / "mod_mpfb_mannequin")).resolve()
KJK_BIN = Path(os.environ.get("KJK_BIN", REPO_ROOT / "target" / "release" / ("kjk.exe" if os.name == "nt" else "kjk"))).resolve()
K1_DIR = os.environ.get("KJK_K1_DIR") or os.environ.get("KJK_KOTOR1") or ""

EXPECTED_DIGITS = {
    f"{side}{suf}"
    for side in ("l", "r")
    for suf in (
        "thumbb_g",
        "thumbt_g",
        "afngrb_g",
        "afngrt_g",
        "bfngrb_g",
        "bfngrt_g",
        "cfngrb_g",
        "cfngrt_g",
        "dfngrb_g",
        "dfngrt_g",
    )
}


def run_kjk(args: list[str]) -> str:
    env = os.environ.copy()
    if K1_DIR:
        env["KJK_KOTOR1"] = K1_DIR
        env["KJK_K1_DIR"] = K1_DIR
    res = subprocess.run([str(KJK_BIN)] + args, env=env, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"kjk failed: {' '.join(args)}\n{res.stdout}\n{res.stderr}")
    return res.stdout


def load_glb(path: Path):
    raw = path.read_bytes()
    jlen = struct.unpack_from("<I", raw, 12)[0]
    g = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
    boff = 20 + jlen
    blen = struct.unpack_from("<I", raw, boff)[0]
    buf = raw[boff + 8 : boff + 8 + blen]

    def read_acc(ai: int) -> np.ndarray:
        a = g["accessors"][ai]
        bv = g["bufferViews"][a["bufferView"]]
        off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        dt = {5120: np.int8, 5121: np.uint8, 5122: np.int16, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}[
            a["componentType"]
        ]
        nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        arr = np.frombuffer(buf, dtype=dt, count=a["count"] * nc, offset=off)
        return arr.reshape(-1) if nc == 1 else arr.reshape(-1, nc)

    return g, read_acc


def quat_xyzw_to_mat(q: np.ndarray) -> np.ndarray:
    x, y, z, w = float(q[0]), float(q[1]), float(q[2]), float(q[3])
    n = np.sqrt(x * x + y * y + z * z + w * w)
    if n > 1e-8:
        x, y, z, w = x / n, y / n, z / n, w / n
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ],
        dtype=np.float64,
    )


def nlerp(q0: np.ndarray, q1: np.ndarray, t: float) -> np.ndarray:
    """Shortest-arc normalized linear interpolation matching `crates/asset_odyssey/src/anim.rs`."""
    d = float(np.dot(q0, q1))
    sign = -1.0 if d < 0.0 else 1.0
    out = q0 * (1.0 - t) + (sign * t) * q1
    n = float(np.linalg.norm(out))
    return (out / n) if n > 1e-12 else np.array([0.0, 0.0, 0.0, 1.0], dtype=np.float64)


def read_model_meta(toml_path: Path) -> dict:
    if not toml_path.exists():
        return {"supermodel": "", "anim_scale": 1.0, "animated_nodes": None}
    data = tomllib.loads(toml_path.read_text(encoding="utf-8", errors="replace"))
    model_sec = data.get("model", {})
    sm = str(model_sec.get("supermodel", "") or "").strip().lower()
    if sm == "null":
        sm = ""
    anim_scale = float(model_sec.get("anim_scale", 1.0))
    nodes = data.get("nodes")
    animated_nodes: set[str] | None = None
    if isinstance(nodes, list) and nodes:
        animated_nodes = {
            str(nd.get("name", "")).lower() for nd in nodes if bool(nd.get("animated", False)) and nd.get("name")
        }
    return {"supermodel": sm, "anim_scale": anim_scale, "animated_nodes": animated_nodes}


def parse_glb_animations(
    g: dict,
    read_acc,
    super_anim_scale: float = 1.0,
) -> dict[str, dict[str, dict[str, tuple[np.ndarray, np.ndarray]]]]:
    """Returns `{anim_name_lower: {node_name_lower: {'translation_delta'|'rotation': (times, vals)}}}`
    where `translation_delta` is the raw unscaled KOTOR position offset."""
    nodes = g.get("nodes", [])
    inv_scale = (1.0 / super_anim_scale) if abs(super_anim_scale) > 1e-6 else 1.0
    out: dict[str, dict[str, dict[str, tuple[np.ndarray, np.ndarray]]]] = {}
    for anim in g.get("animations", []):
        aname = anim.get("name", "").lower()
        samplers = anim.get("samplers", [])
        tracks: dict[str, dict[str, tuple[np.ndarray, np.ndarray]]] = defaultdict(dict)
        for ch in anim.get("channels", []):
            tgt = ch.get("target", {})
            if "node" not in tgt:
                continue
            ni = tgt["node"]
            nd = nodes[ni]
            nname = nd.get("name", "").lower()
            path = tgt.get("path", "")
            if path not in ("translation", "rotation"):
                continue
            smp = samplers[ch["sampler"]]
            times = read_acc(smp["input"]).astype(np.float64)
            vals = read_acc(smp["output"]).astype(np.float64)
            if path == "translation":
                rest_tr = np.array(nd.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64)
                vals = (vals - rest_tr[None, :]) * inv_scale
                tracks[nname]["translation_delta"] = (times, vals)
            else:
                tracks[nname]["rotation"] = (times, vals)
        out[aname] = tracks
    return out


def sample_track(times: np.ndarray, vals: np.ndarray, t: float, is_quat: bool) -> np.ndarray:
    if len(times) == 0:
        return vals[0]
    if t <= times[0] or len(times) == 1:
        return vals[0]
    if t >= times[-1]:
        return vals[-1]
    idx = int(np.searchsorted(times, t, side="right")) - 1
    idx = max(0, min(idx, len(times) - 2))
    dt = times[idx + 1] - times[idx]
    u = float((t - times[idx]) / dt) if dt > 1e-8 else 0.0
    if is_quat:
        return nlerp(vals[idx], vals[idx + 1], u)
    return vals[idx] * (1.0 - u) + vals[idx + 1] * u


def eval_skeleton_world(
    nodes: list[dict],
    anim_tracks: dict | None,
    t: float,
    model_anim_scale: float = 1.0,
    animated_nodes: set[str] | None = None,
) -> list[np.ndarray]:
    n = len(nodes)
    parent = [None] * n
    for i, nd in enumerate(nodes):
        for c in nd.get("children", []):
            parent[c] = i
    world: list[np.ndarray | None] = [None] * n

    def get_w(i: int) -> np.ndarray:
        if world[i] is not None:
            return world[i]
        nd = nodes[i]
        nname = nd.get("name", "").lower()
        tr = np.array(nd.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64)
        rot = np.array(nd.get("rotation", [0.0, 0.0, 0.0, 1.0]), dtype=np.float64)
        scl = np.array(nd.get("scale", [1.0, 1.0, 1.0]), dtype=np.float64)
        allow_anim = animated_nodes is None or nname in animated_nodes
        if anim_tracks is not None and allow_anim and nname in anim_tracks:
            nt = anim_tracks[nname]
            if "translation_delta" in nt:
                tr = tr + model_anim_scale * sample_track(
                    nt["translation_delta"][0], nt["translation_delta"][1], t, False
                )
            if "rotation" in nt:
                rot = sample_track(nt["rotation"][0], nt["rotation"][1], t, True)
        L = np.eye(4, dtype=np.float64)
        L[:3, :3] = quat_xyzw_to_mat(rot) * scl[None, :]
        L[:3, 3] = tr
        world[i] = L if parent[i] is None else (get_w(parent[i]) @ L)
        return world[i]

    return [get_w(i) for i in range(n)]


def build_sample_times(clip: str, tracks: dict) -> np.ndarray:
    authored = {0.0}
    max_t = 0.0
    for nt in tracks.values():
        for ts, _ in nt.values():
            if len(ts) > 0:
                max_t = max(max_t, float(ts[-1]))
                for val in ts:
                    authored.add(round(float(val), 6))
    if max_t > 1e-4:
        authored.add(round(max_t, 6))
        hz = 60.0 if clip in ("walk", "run") else 10.0
        step = 1.0 / hz
        t_cur = 0.0
        while t_cur <= max_t + 1e-9:
            authored.add(round(min(t_cur, max_t), 6))
            t_cur += step
    return np.array(sorted(authored), dtype=np.float64)


def _region_of_bone(bn: str) -> str:
    if bn.endswith(("hand_g", "fngrb_g", "fngrt_g", "thumbb_g", "thumbt_g")):
        return "hand_digit"
    if bn.endswith(("bicep_g", "collar_g")):
        return "shoulder_axilla"
    if bn.endswith(("bicepl_g", "forearm_g")):
        return "arm_elbow"
    if bn in ("pelvis_g", "lthigh_g", "rthigh_g"):
        return "hip_pelvis"
    if bn.endswith(("shin_g", "foot_g", "foott_g")):
        return "leg_knee"
    return "other"


def _extract_cached_supermodel(stem: str, cache_dir: Path) -> tuple[str, dict[str, dict]] | None:
    mdl = cache_dir / f"{stem}.mdl"
    if not mdl.exists():
        try:
            for ext in ("mdl", "mdx"):
                run_kjk(["extract", "k1", f"{stem}.{ext}", "--out", str(cache_dir)])
        except RuntimeError as exc:
            print(f"  [warn] supermodel extract failed for {stem}: {exc}", flush=True)
            return None
    unp = cache_dir / f"unp_{stem}"
    glb = unp / f"{stem}.glb"
    toml = unp / f"{stem}.kjkmdl.toml"
    if not glb.exists() or not toml.exists():
        unp.mkdir(parents=True, exist_ok=True)
        run_kjk(["mdl", "unpack", str(mdl), "--out", str(unp)])
    meta = read_model_meta(toml)
    g, read_acc = load_glb(glb)
    anims = parse_glb_animations(g, read_acc, super_anim_scale=meta["anim_scale"])
    return meta["supermodel"], anims


def resolve_supermodel_chain(
    start_super: str,
    cache_dir: Path,
    super_cache: dict[str, tuple[str, dict[str, dict]] | None],
) -> tuple[list[str], dict[str, dict]]:
    chain: list[str] = []
    merged: dict[str, dict] = {}
    seen: set[str] = set()
    cur = start_super.strip().lower()
    while cur and cur != "null" and cur not in seen:
        seen.add(cur)
        chain.append(cur)
        if cur not in super_cache:
            super_cache[cur] = _extract_cached_supermodel(cur, cache_dir)
        entry = super_cache[cur]
        if entry is None:
            break
        nxt, anims = entry
        # Nearest-ancestor precedence: keep first definition encountered along chain
        for k, v in anims.items():
            merged.setdefault(k, v)
        cur = nxt
    return chain, merged


def check_raw_mdl(mdl_path: Path) -> tuple[bool, list[str]]:
    out = run_kjk(["mdl", "check", "replacement", str(mdl_path), "--json"])
    data = json.loads(out)
    passed = bool(data.get("passed", False))
    errors = [str(e) for e in data.get("errors", [])]
    return passed, errors


def _moller_ray_tri_t(p0, p1, v0, v1, v2):
    """Vectorized segment-vs-triangle interior intersection test returning `(hit_mask, t)`."""
    d = p1 - p0
    e1 = v1 - v0
    e2 = v2 - v0
    h = np.cross(d, e2)
    det = np.einsum("ij,ij->i", e1, h)
    ok = np.abs(det) > 1e-12
    inv = np.where(ok, 1.0 / np.where(ok, det, 1.0), 0.0)
    s = p0 - v0
    u = np.einsum("ij,ij->i", s, h) * inv
    ok &= (u > 1e-5) & (u < 1.0 - 1e-5)
    q = np.cross(s, e1)
    vv = np.einsum("ij,ij->i", d, q) * inv
    ok &= (vv > 1e-5) & ((u + vv) < 1.0 - 1e-5)
    t = np.einsum("ij,ij->i", e2, q) * inv
    ok &= (t > 1e-5) & (t < 1.0 - 1e-5)
    return ok, t


def _moller_seg_tri_batch(p0, p1, v0, v1, v2):
    """Vectorized segment-vs-triangle interior intersection test (excludes boundary contacts)."""
    ok, _ = _moller_ray_tri_t(p0, p1, v0, v1, v2)
    return ok


_HB_BODY_BONES = {
    "pelvis_g",
    "torso_g",
    "torsoupr_g",
    "breastbone",
    "lthigh_g",
    "rthigh_g",
    "lshin_g",
    "rshin_g",
}
_HB_HAND_BONES = {
    side: {
        f"{side}{s}"
        for s in (
            "hand_g",
            "thumbb_g",
            "thumbt_g",
            "afngrb_g",
            "afngrt_g",
            "bfngrb_g",
            "bfngrt_g",
            "cfngrb_g",
            "cfngrt_g",
            "dfngrb_g",
            "dfngrt_g",
        )
    }
    for side in ("l", "r")
}


def build_hand_body_meta(parts, nodes) -> list[dict]:
    """Precompute static per-part bone masks, triangle index subsets, and bone labels once per model."""
    meta: list[dict] = []
    for P_local, _Pr, J, _W, I, jnodes, _ibms, *_ in parts:
        jnames = [nodes[jn]["name"].lower() for jn in jnodes]
        pbn = [jnames[int(J[i, 0])] for i in range(len(P_local))]
        is_b = np.array([b in _HB_BODY_BONES for b in pbn], dtype=bool)
        mb = is_b[I[:, 0]] | is_b[I[:, 1]] | is_b[I[:, 2]]
        Ib = I[mb]
        b_bns = [pbn[int(v0)] for v0 in Ib[:, 0]]
        sides: dict[str, tuple[np.ndarray, np.ndarray, list[str]]] = {}
        for side in ("l", "r"):
            hb = _HB_HAND_BONES[side]
            is_h = np.array([b in hb for b in pbn], dtype=bool)
            mh = is_h[I[:, 0]] | is_h[I[:, 1]] | is_h[I[:, 2]]
            Ih = I[mh]
            sides[side] = (is_h, Ih, [pbn[int(v0)] for v0 in Ih[:, 0]])
        meta.append({"Ib": Ib, "b_bns": b_bns, "sides": sides})
    return meta


def compute_hand_body_intersections(
    parts,
    nodes,
    pose_world,
    posed_pdefs: list[np.ndarray] | None = None,
    hb_meta: list[dict] | None = None,
) -> dict[str, tuple[int, float, list[tuple[tuple[str, str], int]]]]:
    """Checks hand-vs-body (torso/pelvis/thigh/shin) triangle intersections separately on
    Left (`l`) and Right (`r`) hands and estimates max outward lateral penetration depth (mm)
    via even-odd horizontal ray parity against body triangles."""
    if posed_pdefs is None:
        posed_pdefs = []
        for P_local, _Pr, J, W, _I, jnodes, ibms, *_ in parts:
            skin_mats = np.array([pose_world[jn] @ ibms[k] for k, jn in enumerate(jnodes)])
            M_v = np.zeros((len(P_local), 3, 4), dtype=np.float64)
            for s in range(4):
                M_v += W[:, s, None, None] * skin_mats[J[:, s], :3, :]
            posed_pdefs.append(np.einsum("nij,nj->ni", M_v[:, :, :3], P_local) + M_v[:, :, 3])
    if hb_meta is None:
        hb_meta = build_hand_body_meta(parts, nodes)

    b_tris_list = []
    b_bns: list[str] = []
    h_tris_by_side: dict[str, list[np.ndarray]] = {"l": [], "r": []}
    h_verts_by_side: dict[str, list[np.ndarray]] = {"l": [], "r": []}
    h_bns_by_side: dict[str, list[str]] = {"l": [], "r": []}

    for hm, P_def in zip(hb_meta, posed_pdefs):
        if len(hm["Ib"]) > 0:
            b_tris_list.append(P_def[hm["Ib"]])
            b_bns.extend(hm["b_bns"])
        for side in ("l", "r"):
            is_h, Ih, h_bn = hm["sides"][side]
            if np.any(is_h):
                h_verts_by_side[side].append(P_def[is_h])
            if len(Ih) > 0:
                h_tris_by_side[side].append(P_def[Ih])
                h_bns_by_side[side].extend(h_bn)

    if not b_tris_list:
        return {"l": (0, 0.0, []), "r": (0, 0.0, [])}

    Tb = np.concatenate(b_tris_list, axis=0)
    b_t_min = Tb.min(axis=1)
    b_t_max = Tb.max(axis=1)
    b_gmin = b_t_min.min(axis=0)
    b_gmax = b_t_max.max(axis=0)

    out: dict[str, tuple[int, float, list[tuple[tuple[str, str], int]]]] = {}
    for side in ("l", "r"):
        h_tris = h_tris_by_side[side]
        if not h_tris:
            out[side] = (0, 0.0, [])
            continue
        Th = np.concatenate(h_tris, axis=0)
        h_gmin = Th.min(axis=(0, 1))
        h_gmax = Th.max(axis=(0, 1))
        b_cand = np.where(np.all(b_t_max >= h_gmin, axis=1) & np.all(b_t_min <= h_gmax, axis=1))[0]
        if len(b_cand) == 0:
            out[side] = (0, 0.0, [])
            continue

        cell = 0.020
        grid: dict[tuple[int, int, int], list[int]] = defaultdict(list)
        bc0 = np.floor(b_t_min[b_cand] / cell).astype(np.int32)
        bc1 = np.floor(b_t_max[b_cand] / cell).astype(np.int32)
        for k_idx, bi in enumerate(b_cand):
            bi_i = int(bi)
            for ix in range(int(bc0[k_idx, 0]), int(bc1[k_idx, 0]) + 1):
                for iy in range(int(bc0[k_idx, 1]), int(bc1[k_idx, 1]) + 1):
                    for iz in range(int(bc0[k_idx, 2]), int(bc1[k_idx, 2]) + 1):
                        grid[(ix, iy, iz)].append(bi_i)

        h_t_min = Th.min(axis=1)
        h_t_max = Th.max(axis=1)
        hc0 = np.floor(h_t_min / cell).astype(np.int32)
        hc1 = np.floor(h_t_max / cell).astype(np.int32)
        pairs: set[tuple[int, int]] = set()
        for hi in range(len(Th)):
            for ix in range(int(hc0[hi, 0]), int(hc1[hi, 0]) + 1):
                for iy in range(int(hc0[hi, 1]), int(hc1[hi, 1]) + 1):
                    for iz in range(int(hc0[hi, 2]), int(hc1[hi, 2]) + 1):
                        bucket = grid.get((ix, iy, iz))
                        if bucket:
                            for bi_i in bucket:
                                pairs.add((hi, bi_i))
        if not pairs:
            out[side] = (0, 0.0, [])
            continue

        ci = np.array([p[0] for p in pairs], dtype=np.int32)
        cj = np.array([p[1] for p in pairs], dtype=np.int32)
        ov = np.all(h_t_max[ci] >= b_t_min[cj], axis=1) & np.all(b_t_max[cj] >= h_t_min[ci], axis=1)
        ci = ci[ov]
        cj = cj[ov]
        if len(ci) == 0:
            out[side] = (0, 0.0, [])
            continue

        hit = np.zeros(len(ci), dtype=bool)
        for e0, e1 in ((0, 1), (1, 2), (2, 0)):
            hit |= _moller_seg_tri_batch(Th[ci, e0], Th[ci, e1], Tb[cj, 0], Tb[cj, 1], Tb[cj, 2])
            hit |= _moller_seg_tri_batch(Tb[cj, e0], Tb[cj, e1], Th[ci, 0], Th[ci, 1], Th[ci, 2])
        n_pairs = int(np.sum(hit))
        if n_pairs == 0:
            out[side] = (0, 0.0, [])
            continue

        hbns = h_bns_by_side[side]
        pair_cnt = Counter((hbns[int(i)], b_bns[int(j)]) for i, j in zip(ci[hit], cj[hit]))

        # Estimate outward lateral penetration depth via even-odd horizontal ray parity
        max_pen_mm = 0.0
        Vh_all = np.concatenate(h_verts_by_side[side], axis=0)
        in_box = np.all(Vh_all >= b_gmin, axis=1) & np.all(Vh_all <= b_gmax, axis=1)
        if np.any(in_box):
            Vh_sub = Vh_all[in_box]
            # Deduplicate split vertices to 0.1 mm for speed and stability
            keys = np.round(Vh_sub * 10000.0).astype(np.int64)
            _, uniq_idx = np.unique(keys, axis=0, return_index=True)
            Vh_cand = Vh_sub[uniq_idx]
            sgn = -1.0 if side == "l" else 1.0
            ray_vec = np.array([sgn * 0.5, 0.0, 0.0], dtype=np.float64)
            # Pre-filter body triangles to the candidate vertex band once
            c_min = Vh_cand.min(axis=0)
            c_max = Vh_cand.max(axis=0)
            yz_ok = (
                (b_t_max[:, 1] >= c_min[1])
                & (b_t_min[:, 1] <= c_max[1])
                & (b_t_max[:, 2] >= c_min[2])
                & (b_t_min[:, 2] <= c_max[2])
            )
            Tb_band = Tb[yz_ok]
            bm_band = b_t_min[yz_ok]
            bx_band = b_t_max[yz_ok]
            if len(Tb_band) > 0:
                for p in Vh_cand:
                    px, py, pz = p[0], p[1], p[2]
                    if sgn < 0.0:
                        tmask = (bm_band[:, 0] <= px) & (bx_band[:, 1] >= py) & (bm_band[:, 1] <= py) & (bx_band[:, 2] >= pz) & (bm_band[:, 2] <= pz)
                    else:
                        tmask = (bx_band[:, 0] >= px) & (bx_band[:, 1] >= py) & (bm_band[:, 1] <= py) & (bx_band[:, 2] >= pz) & (bm_band[:, 2] <= pz)
                    if not np.any(tmask):
                        continue
                    Ts = Tb_band[tmask]
                    p0 = np.broadcast_to(p, (len(Ts), 3))
                    p1 = p0 + ray_vec
                    hok, ts = _moller_ray_tri_t(p0, p1, Ts[:, 0], Ts[:, 1], Ts[:, 2])
                    if not np.any(hok):
                        continue
                    hits_sorted = np.sort(ts[hok])
                    # Collapse shared-edge duplicate hits within 0.05 mm (t diff < 1e-4 on 500 mm ray)
                    uniq_hits = [float(hits_sorted[0])]
                    for hv in hits_sorted[1:]:
                        if float(hv) - uniq_hits[-1] > 1e-4:
                            uniq_hits.append(float(hv))
                    if len(uniq_hits) % 2 == 1:
                        pen_mm = uniq_hits[0] * 500.0
                        if pen_mm > max_pen_mm:
                            max_pen_mm = pen_mm

        out[side] = (n_pairs, float(max_pen_mm), pair_cnt.most_common(6))
    return out


def compute_hand_intersections(parts, nodes, pose_world, rest_world=None) -> dict[str, tuple[int, int, list[tuple[tuple[str, str], int]]]]:
    """Checks nonadjacent triangle self-intersections separately on Left (`l`) and Right (`r`) hands
    using a 12 mm spatial hash + vectorized NumPy edge-vs-triangle tests."""
    del rest_world
    out: dict[str, tuple[int, int, list[tuple[tuple[str, str], int]]]] = {}
    for side in ("l", "r"):
        hbones = {
            f"{side}{s}"
            for s in (
                "hand_g",
                "thumbb_g",
                "thumbt_g",
                "afngrb_g",
                "afngrt_g",
                "bfngrb_g",
                "bfngrt_g",
                "cfngrb_g",
                "cfngrt_g",
                "dfngrb_g",
                "dfngrt_g",
            )
        }
        tris_rest = []
        tris_def = []
        tris_bn = []
        for P_local, P_rest_w, J, W, I, jnodes, ibms, *_ in parts:
            jnames = [nodes[jn]["name"].lower() for jn in jnodes]
            skin_mats = np.array([pose_world[jn] @ ibms[k] for k, jn in enumerate(jnodes)])
            M_v = np.zeros((len(P_local), 3, 4), dtype=np.float64)
            for s in range(4):
                M_v += W[:, s, None, None] * skin_mats[J[:, s], :3, :]
            P_def = np.einsum("nij,nj->ni", M_v[:, :, :3], P_local) + M_v[:, :, 3]
            prim_is_h = np.array([jnames[int(J[i, 0])] in hbones for i in range(len(P_local))], dtype=bool)
            tri_mask = prim_is_h[I[:, 0]] | prim_is_h[I[:, 1]] | prim_is_h[I[:, 2]]
            if not np.any(tri_mask):
                continue
            I_h = I[tri_mask]
            tris_rest.append(P_rest_w[I_h])
            tris_def.append(P_def[I_h])
            tris_bn.extend(jnames[int(J[int(v0), 0])] for v0 in I_h[:, 0])

        if not tris_def:
            out[side] = (0, 0, [])
            continue
        Tr = np.concatenate(tris_rest, axis=0)
        Td = np.concatenate(tris_def, axis=0)
        bmin = Td.min(axis=1)
        bmax = Td.max(axis=1)
        cell = 0.012
        grid: dict[tuple[int, int, int], list[int]] = defaultdict(list)
        c0_all = np.floor(bmin / cell).astype(np.int32)
        c1_all = np.floor(bmax / cell).astype(np.int32)
        for idx in range(len(Td)):
            x0, y0, z0 = int(c0_all[idx, 0]), int(c0_all[idx, 1]), int(c0_all[idx, 2])
            x1, y1, z1 = int(c1_all[idx, 0]), int(c1_all[idx, 1]), int(c1_all[idx, 2])
            for ix in range(x0, x1 + 1):
                for iy in range(y0, y1 + 1):
                    for iz in range(z0, z1 + 1):
                        grid[(ix, iy, iz)].append(idx)

        seen: set[tuple[int, int]] = set()
        cand_i = []
        cand_j = []
        for idxs in grid.values():
            m = len(idxs)
            if m < 2:
                continue
            for a_k in range(m):
                i = idxs[a_k]
                for b_k in range(a_k + 1, m):
                    j = idxs[b_k]
                    pair = (i, j) if i < j else (j, i)
                    if pair in seen:
                        continue
                    seen.add(pair)
                    cand_i.append(pair[0])
                    cand_j.append(pair[1])

        if not cand_i:
            out[side] = (0, 0, [])
            continue
        ci = np.array(cand_i, dtype=np.int32)
        cj = np.array(cand_j, dtype=np.int32)
        ov = np.all(bmax[ci] >= bmin[cj], axis=1) & np.all(bmax[cj] >= bmin[ci], axis=1)
        ci = ci[ov]
        cj = cj[ov]
        if len(ci) == 0:
            out[side] = (0, 0, [])
            continue

        # Minimum rest vertex-to-vertex distance across all 9 vertex pairs (chunked for low memory)
        total_isect = 0
        far5_isect = 0
        pair_counts: Counter[tuple[str, str]] = Counter()
        chunk = 50000
        for st in range(0, len(ci), chunk):
            ai = ci[st : st + chunk]
            aj = cj[st : st + chunk]
            ta_r = Tr[ai]
            tb_r = Tr[aj]
            dmin = np.linalg.norm(ta_r[:, :, None, :] - tb_r[:, None, :, :], axis=-1).min(axis=(1, 2))
            keep = dmin >= 2e-4
            if not np.any(keep):
                continue
            ai = ai[keep]
            aj = aj[keep]
            dmin = dmin[keep]
            A = Td[ai]
            B = Td[aj]
            hit = (
                _moller_seg_tri_batch(A[:, 0], A[:, 1], B[:, 0], B[:, 1], B[:, 2])
                | _moller_seg_tri_batch(A[:, 1], A[:, 2], B[:, 0], B[:, 1], B[:, 2])
                | _moller_seg_tri_batch(A[:, 2], A[:, 0], B[:, 0], B[:, 1], B[:, 2])
                | _moller_seg_tri_batch(B[:, 0], B[:, 1], A[:, 0], A[:, 1], A[:, 2])
                | _moller_seg_tri_batch(B[:, 1], B[:, 2], A[:, 0], A[:, 1], A[:, 2])
                | _moller_seg_tri_batch(B[:, 2], B[:, 0], A[:, 0], A[:, 1], A[:, 2])
            )
            if np.any(hit):
                h_idx = np.where(hit)[0]
                total_isect += int(len(h_idx))
                far5_isect += int(np.sum(dmin[h_idx] > 0.005))
                for k in h_idx:
                    ba, bb = tris_bn[int(ai[k])], tris_bn[int(aj[k])]
                    pair_counts[(ba, bb) if ba <= bb else (bb, ba)] += 1
        out[side] = (total_isect, far5_isect, pair_counts.most_common(6))
    return out


def validate_model(
    mdl_path: Path,
    cache_dir: Path,
    super_cache: dict[str, tuple[str, dict[str, dict]] | None],
    clips: tuple[str, ...] = ("pause1", "walk", "run"),
) -> dict:
    raw_ok, raw_errors = check_raw_mdl(mdl_path)

    with tempfile.TemporaryDirectory() as td:
        unp = Path(td) / "unp"
        unp.mkdir()
        run_kjk(["mdl", "unpack", str(mdl_path), "--out", str(unp)])
        glb_path = unp / f"{mdl_path.stem}.glb"
        meta = read_model_meta(unp / f"{mdl_path.stem}.kjkmdl.toml")
        g, read_acc = load_glb(glb_path)

    model_anim_scale = meta["anim_scale"]
    animated_nodes = meta["animated_nodes"]
    super_chain, super_anims = resolve_supermodel_chain(meta["supermodel"], cache_dir, super_cache)

    nodes = g["nodes"]
    rest_world = eval_skeleton_world(nodes, None, 0.0, model_anim_scale=model_anim_scale)

    parts = []
    all_pos_rest = []
    all_wdicts: list[dict[str, float]] = []
    active_bones: set[str] = set()
    max_norm_err = 0.0
    max_rest_err_mm = 0.0
    total_rest_area_m2 = 0.0

    for ni, nd in enumerate(nodes):
        if "mesh" not in nd or "skin" not in nd:
            continue
        sk = g["skins"][nd["skin"]]
        jnodes = sk["joints"]
        jnames = [nodes[jn]["name"].lower() for jn in jnodes]
        ibms = read_acc(sk["inverseBindMatrices"]).astype(np.float64).reshape(-1, 4, 4).transpose(0, 2, 1)
        M_mesh = rest_world[ni]
        for prim in g["meshes"][nd["mesh"]]["primitives"]:
            attrs = prim["attributes"]
            P_local = read_acc(attrs["POSITION"]).astype(np.float64)
            J = read_acc(attrs["JOINTS_0"]).astype(np.int32)
            W = read_acc(attrs["WEIGHTS_0"]).astype(np.float64)
            I = read_acc(prim["indices"]).astype(np.int32).reshape(-1, 3)

            wsums = W.sum(axis=1)
            max_norm_err = max(max_norm_err, float(np.max(np.abs(wsums - 1.0))))

            P_rest_w = (P_local @ M_mesh[:3, :3].T) + M_mesh[:3, 3]
            skin_mats_rest = np.array([rest_world[jn] @ ibms[k] for k, jn in enumerate(jnodes)])
            P_rec = np.zeros_like(P_local)
            for s in range(4):
                w = W[:, s : s + 1]
                mats = skin_mats_rest[J[:, s]]
                P_rec += w * (np.einsum("nij,nj->ni", mats[:, :3, :3], P_local) + mats[:, :3, 3])
            rest_err = np.linalg.norm(P_rec - P_rest_w, axis=1) * 1000.0
            max_rest_err_mm = max(max_rest_err_mm, float(rest_err.max()))

            e1_loc = P_local[I[:, 1]] - P_local[I[:, 0]]
            e2_loc = P_local[I[:, 2]] - P_local[I[:, 0]]
            n_loc = np.cross(e1_loc, e2_loc)
            area_rest = 0.5 * np.linalg.norm(n_loc, axis=1)
            total_rest_area_m2 += float(area_rest.sum())

            primary_joint = np.array([jnames[int(J[v0, 0])] for v0 in I[:, 0]])
            primary_region = np.array([_region_of_bone(str(jn)) for jn in primary_joint])

            for p_w, jrow, wrow in zip(P_rest_w, J, W):
                wd = {}
                for ji, w in zip(jrow, wrow):
                    if w > 1e-5:
                        bn = jnames[int(ji)]
                        wd[bn] = wd.get(bn, 0.0) + float(w)
                        active_bones.add(bn)
                all_pos_rest.append(p_w)
                all_wdicts.append(wd)

            # Foot vertex masks for separate L/R plantar grounding checks
            l_foot_w = np.zeros(len(P_local), dtype=np.float64)
            r_foot_w = np.zeros(len(P_local), dtype=np.float64)
            for s in range(4):
                for k, jn in enumerate(jnames):
                    if jn in ("lfoot_g", "lfoott_g"):
                        l_foot_w += np.where(J[:, s] == k, W[:, s], 0.0)
                    elif jn in ("rfoot_g", "rfoott_g"):
                        r_foot_w += np.where(J[:, s] == k, W[:, s], 0.0)
            l_foot_mask = l_foot_w > 0.50
            r_foot_mask = r_foot_w > 0.50

            parts.append((P_local, P_rest_w, J, W, I, jnodes, ibms, e1_loc, e2_loc, area_rest, primary_region, l_foot_mask, r_foot_mask, primary_joint))

    # 1. Coincident vertex / partition-boundary weight parity
    buckets: dict[tuple[int, int, int], list[int]] = defaultdict(list)
    for idx, p in enumerate(all_pos_rest):
        key = (int(round(p[0] * 10000)), int(round(p[1] * 10000)), int(round(p[2] * 10000)))
        buckets[key].append(idx)
    max_coinc_diff = 0.0
    for idxs in buckets.values():
        if len(idxs) < 2:
            continue
        ref = all_wdicts[idxs[0]]
        for o in idxs[1:]:
            oth = all_wdicts[o]
            for bn in set(ref.keys()) | set(oth.keys()):
                max_coinc_diff = max(max_coinc_diff, abs(ref.get(bn, 0.0) - oth.get(bn, 0.0)))

    # 2. Anatomical hygiene + dual-thigh + midline + separate L/R rest grounding
    hand_bad_bleed = 0
    opp_leg_bleed = 0
    dual_thigh_verts = 0
    midline_thigh_max = 0.0
    for p, wd in zip(all_pos_rest, all_wdicts):
        has_hand = any(bn.endswith(("hand_g", "fngrb_g", "fngrt_g", "thumbb_g", "thumbt_g")) for bn in wd)
        if has_hand:
            if any(bn in wd for bn in ("lthigh_g", "rthigh_g", "pelvis_g", "torso_g")):
                hand_bad_bleed += 1
        wl = wd.get("lthigh_g", 0.0)
        wr = wd.get("rthigh_g", 0.0)
        if p[0] > 0.015 and wl > 1e-3:
            opp_leg_bleed += 1
        if p[0] < -0.015 and wr > 1e-3:
            opp_leg_bleed += 1
        if wl > 1e-4 and wr > 1e-4:
            dual_thigh_verts += 1
        if p[1] < 1.09 and abs(p[0]) <= 0.008:
            midline_thigh_max = max(midline_thigh_max, wl, wr)

    l_rest_vals = [float(pt[1][pt[11], 1].min()) for pt in parts if np.any(pt[11])]
    r_rest_vals = [float(pt[1][pt[12], 1].min()) for pt in parts if np.any(pt[12])]
    l_sole_rest_mm = (min(l_rest_vals) * 1000.0) if l_rest_vals else float("nan")
    r_sole_rest_mm = (min(r_rest_vals) * 1000.0) if r_rest_vals else float("nan")

    def _heel_toe_mm(mask_idx: int) -> float:
        pts_list = [pt[1][pt[mask_idx]] for pt in parts if np.any(pt[mask_idx])]
        if not pts_list:
            return float("nan")
        arr = np.concatenate(pts_list, axis=0)
        zmin = float(arr[:, 2].min())
        zmax = float(arr[:, 2].max())
        zspan = max(zmax - zmin, 1e-4)
        heel = arr[arr[:, 2] >= zmax - 0.30 * zspan]
        toe = arr[arr[:, 2] <= zmin + 0.30 * zspan]
        if len(heel) == 0 or len(toe) == 0:
            return float("nan")
        return float((heel[:, 1].min() - toe[:, 1].min()) * 1000.0)

    l_heel_toe_rest_mm = _heel_toe_mm(11)
    r_heel_toe_rest_mm = _heel_toe_mm(12)

    digit_bones = {bn for bn in active_bones if "fngr" in bn or "thumb" in bn}
    digits_exact = digit_bones == EXPECTED_DIGITS

    # Precompute static hand/body masks once per model so 60 Hz sweeps run quickly.
    hb_meta = build_hand_body_meta(parts, nodes)

    # 3. Dense 60 Hz animation sweep + authored keys + true cofactor flip + pause1 stance grounding
    #    + hand-vs-body clearance sweep across run/walk/pause1/rest.
    clip_reports = {}
    missing_clips = []
    pause1_l_min_mm = float("inf")
    pause1_r_min_mm = float("inf")
    hb_pause1 = {"pairs": 0, "pen_mm": 0.0, "side": "-", "t": 0.0, "top": []}
    hb_walk = {"pairs": 0, "pen_mm": 0.0, "side": "-", "t": 0.0, "top": []}
    hb_run = {"pairs": 0, "pen_mm": 0.0, "side": "-", "t": 0.0, "top": [], "frames_hit": 0, "frames_total": 0}

    def _record_hb(bucket: dict, res_hb: dict, side_t: float) -> bool:
        hit_any = False
        for s in ("l", "r"):
            np_s, pen_s, top_s = res_hb[s]
            if np_s > 0:
                hit_any = True
            if (pen_s > bucket["pen_mm"]) or (abs(pen_s - bucket["pen_mm"]) < 1e-9 and np_s > bucket["pairs"]):
                bucket["pairs"] = np_s
                bucket["pen_mm"] = pen_s
                bucket["side"] = s
                bucket["t"] = float(side_t)
                bucket["top"] = top_s
        return hit_any

    total_tris = sum(len(pt[4]) for pt in parts)
    for clip in clips:
        tracks = super_anims.get(clip)
        if tracks is None:
            missing_clips.append(clip)
            continue
        sample_ts = build_sample_times(clip, tracks)
        worst_ratio = 1.0
        p999_ratio = 1.0
        worst_edge_info = ""
        worst_flipped = 0
        worst_flip_area_mm2 = 0.0
        worst_collapsed = 0
        worst_flip_regions: dict[str, int] = {}
        peak_flip_t = 0.0
        peak_flip_regions: dict[str, int] = {}
        peak_flip_bones: dict[str, int] = {}
        peak_flip_centroid: list[float] | None = None

        for i_t, t in enumerate(sample_ts):
            pose_world = eval_skeleton_world(
                nodes,
                tracks,
                float(t),
                model_anim_scale=model_anim_scale,
                animated_nodes=animated_nodes,
            )
            all_ratios = []
            flipped_t = 0
            flip_area_t_m2 = 0.0
            collapsed_t = 0
            regions_t: Counter[str] = Counter()
            bones_t: Counter[str] = Counter()
            flip_pos_sum_t = np.zeros(3, dtype=np.float64)
            l_t_min = float("inf")
            r_t_min = float("inf")
            posed_pdefs: list[np.ndarray] = []

            for (
                P_local,
                P_rest_w,
                J,
                W,
                I,
                jnodes,
                ibms,
                e1_loc,
                e2_loc,
                area_rest,
                primary_region,
                l_mask,
                r_mask,
                primary_joint,
            ) in parts:
                skin_mats = np.array([pose_world[jn] @ ibms[k] for k, jn in enumerate(jnodes)])
                M_v = np.zeros((len(P_local), 3, 4), dtype=np.float64)
                for s in range(4):
                    w = W[:, s, None, None]
                    M_v += w * skin_mats[J[:, s], :3, :]
                P_def = np.einsum("nij,nj->ni", M_v[:, :, :3], P_local) + M_v[:, :, 3]
                posed_pdefs.append(P_def)

                if clip == "pause1":
                    if np.any(l_mask):
                        l_t_min = min(l_t_min, float(P_def[l_mask, 1].min()))
                    if np.any(r_mask):
                        r_t_min = min(r_t_min, float(P_def[r_mask, 1].min()))

                # Edge stretch ratios (edges >= 0.5 mm at rest; never drop short edges!)
                for ea, eb in ((I[:, 0], I[:, 1]), (I[:, 1], I[:, 2]), (I[:, 2], I[:, 0])):
                    L0 = np.linalg.norm(P_rest_w[eb] - P_rest_w[ea], axis=1)
                    L1 = np.linalg.norm(P_def[eb] - P_def[ea], axis=1)
                    valid = L0 >= 5e-4
                    if np.any(valid):
                        ratios = L1[valid] / L0[valid]
                        all_ratios.append(ratios)
                        rmax_i = int(np.argmax(ratios))
                        rmax = float(ratios[rmax_i])
                        if rmax > worst_ratio:
                            worst_ratio = rmax
                            v_idx = int(ea[valid][rmax_i])
                            p0 = P_rest_w[v_idx]
                            worst_edge_info = (
                                f"t={t:.3f}s rest={L0[valid][rmax_i]*1000:.2f}mm -> "
                                f"{L1[valid][rmax_i]*1000:.2f}mm at ({p0[0]:+.2f},{p0[1]:+.2f},{p0[2]:+.2f})"
                            )

                # True cofactor orientation check: cross(R_avg @ e1_loc, R_avg @ e2_loc)
                R_avg = (M_v[I[:, 0], :, :3] + M_v[I[:, 1], :, :3] + M_v[I[:, 2], :, :3]) / 3.0
                e1_exp = np.einsum("nij,nj->ni", R_avg, e1_loc)
                e2_exp = np.einsum("nij,nj->ni", R_avg, e2_loc)
                n_exp = np.cross(e1_exp, e2_exp)
                n_def = np.cross(P_def[I[:, 1]] - P_def[I[:, 0]], P_def[I[:, 2]] - P_def[I[:, 0]])
                area_def = 0.5 * np.linalg.norm(n_def, axis=1)
                area_ok = (area_rest > 5e-10) & (area_def > 5e-10)
                dots = np.einsum("ni,ni->n", n_def, n_exp)
                fl_mask = area_ok & (dots < 0.0)
                n_fl = int(np.sum(fl_mask))
                if n_fl > 0:
                    flipped_t += n_fl
                    flip_area_t_m2 += float(area_rest[fl_mask].sum())
                    for reg in primary_region[fl_mask]:
                        regions_t[str(reg)] += 1
                    for jn in primary_joint[fl_mask]:
                        bones_t[str(jn)] += 1
                    tri_c = (P_rest_w[I[fl_mask, 0]] + P_rest_w[I[fl_mask, 1]] + P_rest_w[I[fl_mask, 2]]) / 3.0
                    flip_pos_sum_t += tri_c.sum(axis=0)
                col_mask = (area_rest > 5e-10) & ((area_def / np.maximum(area_rest, 1e-15)) < 0.05)
                collapsed_t += int(np.sum(col_mask))

            if clip == "pause1":
                if l_t_min < float("inf"):
                    pause1_l_min_mm = min(pause1_l_min_mm, l_t_min * 1000.0)
                if r_t_min < float("inf"):
                    pause1_r_min_mm = min(pause1_r_min_mm, r_t_min * 1000.0)

            if all_ratios:
                cat = np.concatenate(all_ratios)
                p999_ratio = max(p999_ratio, float(np.percentile(cat, 99.9)))
            # Track peak global flips, flip area, and per-region flips INDEPENDENTLY across all frames!
            if flipped_t > worst_flipped:
                worst_flipped = flipped_t
                peak_flip_t = float(t)
                peak_flip_regions = dict(sorted(regions_t.items(), key=lambda kv: (-kv[1], kv[0])))
                peak_flip_bones = dict(sorted(bones_t.items(), key=lambda kv: (-kv[1], kv[0]))[:3])
                peak_flip_centroid = [round(float(x / flipped_t), 4) for x in flip_pos_sum_t]
            worst_flip_area_mm2 = max(worst_flip_area_mm2, flip_area_t_m2 * 1e6)
            for rk, rv in regions_t.items():
                if rv > worst_flip_regions.get(rk, 0):
                    worst_flip_regions[rk] = rv
            worst_collapsed = max(worst_collapsed, collapsed_t)

            if clip == "run":
                hb_run["frames_total"] += 1
                res_hb = compute_hand_body_intersections(parts, nodes, pose_world, posed_pdefs, hb_meta)
                if _record_hb(hb_run, res_hb, float(t)):
                    hb_run["frames_hit"] += 1
            elif clip == "walk":
                res_hb = compute_hand_body_intersections(parts, nodes, pose_world, posed_pdefs, hb_meta)
                _record_hb(hb_walk, res_hb, float(t))
            elif clip == "pause1" and (i_t % 4 == 0):
                res_hb = compute_hand_body_intersections(parts, nodes, pose_world, posed_pdefs, hb_meta)
                _record_hb(hb_pause1, res_hb, float(t))

        worst_flip_regions = dict(sorted(worst_flip_regions.items(), key=lambda kv: (-kv[1], kv[0])))

        clip_reports[clip] = {
            "samples": int(len(sample_ts)),
            "max_edge_stretch": float(worst_ratio),
            "p999_edge_stretch": float(p999_ratio),
            "worst_edge": worst_edge_info,
            "max_flipped_tris": int(worst_flipped),
            "flip_area_pct": float(100.0 * (worst_flip_area_mm2 / max(total_rest_area_m2 * 1e6, 1e-6))),
            "max_collapsed_tris": int(worst_collapsed),
            "flip_regions": worst_flip_regions,
            "peak_flip_t": peak_flip_t,
            "peak_flip_regions": peak_flip_regions,
            "peak_flip_bones": peak_flip_bones,
            "peak_flip_centroid": peak_flip_centroid,
            "total_tris": int(total_tris),
        }

    # Ensure pause1 t=1.500s is always checked explicitly for hand-vs-body clearance
    if "pause1" in super_anims:
        pw_p1 = eval_skeleton_world(
            nodes, super_anims["pause1"], 1.500, model_anim_scale=model_anim_scale, animated_nodes=animated_nodes
        )
        _record_hb(hb_pause1, compute_hand_body_intersections(parts, nodes, pw_p1, hb_meta=hb_meta), 1.500)

    # 3b. Hand self-intersection & rest hand-vs-body checks
    rest_isect = compute_hand_intersections(parts, nodes, rest_world)
    hb_rest_res = compute_hand_body_intersections(parts, nodes, rest_world, hb_meta=hb_meta)
    hb_rest_pairs = hb_rest_res["l"][0] + hb_rest_res["r"][0]
    run_isect_all = {"l": 0, "r": 0}
    run_isect_5mm = {"l": 0, "r": 0}
    run_top_pairs: Counter[tuple[str, str]] = Counter()
    if "run" in super_anims:
        run_tracks = super_anims["run"]
        run_ts = build_sample_times("run", run_tracks)
        check_ts = sorted({float(t) for t in (0.033, 0.180, 0.400, 0.633)} | {float(t) for t in run_ts[::5]})
        for t_check in check_ts:
            pw_c = eval_skeleton_world(
                nodes, run_tracks, t_check, model_anim_scale=model_anim_scale, animated_nodes=animated_nodes
            )
            res_c = compute_hand_intersections(parts, nodes, pw_c)
            for s in ("l", "r"):
                tot_s, f5_s, pairs_s = res_c[s]
                if f5_s > run_isect_5mm[s] or (f5_s == run_isect_5mm[s] and tot_s > run_isect_all[s]):
                    run_isect_all[s] = tot_s
                    run_isect_5mm[s] = f5_s
                for pk, cnt in pairs_s:
                    run_top_pairs[pk] = max(run_top_pairs[pk], cnt)

    # Regional hand flip limit by LOD tier
    stem_l = mdl_path.stem.lower()
    if stem_l.endswith("_lod2"):
        hand_flip_limit = 40
    elif stem_l.endswith("_lod1"):
        hand_flip_limit = 70
    else:
        hand_flip_limit = 120

    rest_isect_total = rest_isect["l"][0] + rest_isect["r"][0]
    run_isect_5mm_total = run_isect_5mm["l"] + run_isect_5mm["r"]
    max_hand_flips = max((cr["flip_regions"].get("hand_digit", 0) for cr in clip_reports.values()), default=0)

    ground_rest_ok = (
        (-6.0 <= l_sole_rest_mm <= 6.0)
        and (-6.0 <= r_sole_rest_mm <= 6.0)
        and (abs(l_heel_toe_rest_mm) <= 8.0)
        and (abs(r_heel_toe_rest_mm) <= 8.0)
    )
    ground_pause_ok = (
        ("pause1" not in clip_reports)
        or ((-6.0 <= pause1_l_min_mm <= 12.0) and (-6.0 <= pause1_r_min_mm <= 12.0))
    )
    hb_rest_ok = hb_rest_pairs == 0
    hb_pause1_ok = (hb_pause1["pairs"] <= 12) and (hb_pause1["pen_mm"] <= 2.5)
    hb_run_ok = (hb_run["pairs"] <= 40) and (hb_run["pen_mm"] <= 4.0)

    # Compare UNROUNDED metrics strictly against thresholds!
    ok = (
        raw_ok
        and not raw_errors
        and not missing_clips
        and max_rest_err_mm < 0.1
        and max_norm_err < 1e-4
        and max_coinc_diff < 1e-5
        and hand_bad_bleed == 0
        and opp_leg_bleed == 0
        and dual_thigh_verts == 0
        and midline_thigh_max < 1e-4
        and digits_exact
        and ground_rest_ok
        and ground_pause_ok
        and rest_isect_total <= 4
        and run_isect_5mm_total <= 40
        and hb_rest_ok
        and hb_pause1_ok
        and hb_run_ok
        and max_hand_flips <= hand_flip_limit
        and all(
            cr["p999_edge_stretch"] < 2.2
            and cr["max_edge_stretch"] < 4.0
            and cr["flip_area_pct"] < 0.50
            for cr in clip_reports.values()
        )
    )

    return {
        "model": mdl_path.name,
        "super_chain": super_chain,
        "passed": ok,
        "raw_mdl_ok": raw_ok,
        "raw_mdl_errors": raw_errors,
        "missing_clips": missing_clips,
        "max_rest_err_mm": float(max_rest_err_mm),
        "max_weight_norm_err": float(max_norm_err),
        "max_coinc_weight_diff": float(max_coinc_diff),
        "hand_bad_bleed": int(hand_bad_bleed),
        "opp_leg_bleed": int(opp_leg_bleed),
        "dual_thigh_verts": int(dual_thigh_verts),
        "midline_thigh_max": float(midline_thigh_max),
        "active_digit_bones": len(digit_bones),
        "digits_exact": digits_exact,
        "l_sole_rest_mm": float(l_sole_rest_mm),
        "r_sole_rest_mm": float(r_sole_rest_mm),
        "l_heel_toe_rest_mm": float(l_heel_toe_rest_mm),
        "r_heel_toe_rest_mm": float(r_heel_toe_rest_mm),
        "pause1_l_min_mm": float(pause1_l_min_mm) if pause1_l_min_mm < float("inf") else None,
        "pause1_r_min_mm": float(pause1_r_min_mm) if pause1_r_min_mm < float("inf") else None,
        "hand_isect_rest": (rest_isect["l"][0], rest_isect["r"][0]),
        "hand_isect_run_all": (run_isect_all["l"], run_isect_all["r"]),
        "hand_isect_run_5mm": (run_isect_5mm["l"], run_isect_5mm["r"]),
        "hand_isect_top_pairs": run_top_pairs.most_common(6),
        "hand_body_rest": (hb_rest_res["l"][0], hb_rest_res["r"][0]),
        "hand_body_pause1": hb_pause1,
        "hand_body_walk": hb_walk,
        "hand_body_run": hb_run,
        "hand_flip_limit": hand_flip_limit,
        "max_hand_flips": max_hand_flips,
        "clips": clip_reports,
    }


def main():
    parser = argparse.ArgumentParser(description="Validate packed KOTOR MPFB2 body MDL skin deformation")
    parser.add_argument("--mod-dir", type=str, default=str(DEFAULT_MOD_DIR), help="Mod directory containing override/")
    parser.add_argument("--partial", action="store_true", help="Allow missing expected models (for single-character recipes)")
    parser.add_argument("--models", nargs="*", default=None, help="Optional explicit list of model stems")
    args = parser.parse_args()

    mod_dir = Path(args.mod_dir).resolve()
    override = mod_dir / "override"
    cache_dir = WORK_ROOT / "mannequin_build_tmp" / "anim_cache"
    cache_dir.mkdir(parents=True, exist_ok=True)
    super_cache: dict[str, tuple[str, dict[str, dict]] | None] = {}

    default_stems = [
        "p_bastilaba",
        "p_bastilaba_lod1",
        "p_bastilaba_lod2",
        "p_carthba",
        "p_carthba_lod1",
        "p_carthba_lod2",
    ]
    stems = args.models if args.models else default_stems

    all_passed = True
    checked = 0
    for stem in stems:
        p = override / f"{stem}.mdl"
        if not p.exists():
            if args.partial:
                print(f"SKIP {stem}.mdl (not found; --partial)")
                continue
            print(f"[FAIL] {stem}.mdl MISSING")
            all_passed = False
            continue
        checked += 1
        rep = validate_model(p, cache_dir, super_cache)
        all_passed = all_passed and rep["passed"]
        status = "PASS" if rep["passed"] else "FAIL"
        print(f"\n[{status}] {rep['model']}  chain={' -> '.join(rep['super_chain']) or '<none>'}")
        p1_str = ""
        if rep["pause1_l_min_mm"] is not None:
            p1_str = f" pause1_sole=({rep['pause1_l_min_mm']:+.2f},{rep['pause1_r_min_mm']:+.2f})mm"
        print(
            f"  raw_ok={rep['raw_mdl_ok']} rest_err={rep['max_rest_err_mm']:.5f}mm "
            f"norm_err={rep['max_weight_norm_err']:.1e} coinc_diff={rep['max_coinc_weight_diff']:.1e} "
            f"hand_bleed={rep['hand_bad_bleed']} opp_leg={rep['opp_leg_bleed']} "
            f"dual_thigh={rep['dual_thigh_verts']} mid_thigh={rep['midline_thigh_max']:.5f} "
            f"digits={rep['active_digit_bones']}/20(exact={rep['digits_exact']}) "
            f"rest_sole=({rep['l_sole_rest_mm']:+.2f},{rep['r_sole_rest_mm']:+.2f})mm "
            f"heel_toe=({rep['l_heel_toe_rest_mm']:+.1f},{rep['r_heel_toe_rest_mm']:+.1f})mm{p1_str}"
        )
        pairs_s = ", ".join(f"{a}<->{b}:{c}" for (a, b), c in rep["hand_isect_top_pairs"])
        print(
            f"  hand_isect_rest={rep['hand_isect_rest']} hand_isect_run_all={rep['hand_isect_run_all']} "
            f"hand_isect_run_5mm={rep['hand_isect_run_5mm']} "
            f"hand_flips={rep['max_hand_flips']}/{rep['hand_flip_limit']} "
            f"top_pairs=[{pairs_s}]"
        )
        hb_p1 = rep["hand_body_pause1"]
        hb_wk = rep["hand_body_walk"]
        hb_rn = rep["hand_body_run"]
        hb_top_s = ", ".join(f"{a}<->{b}:{c}" for (a, b), c in hb_rn["top"])
        print(
            f"  hand_body_rest={rep['hand_body_rest']} "
            f"pause1={hb_p1['pairs']}/{hb_p1['pen_mm']:.2f}mm({hb_p1['side']}@{hb_p1['t']:.3f}s) "
            f"walk={hb_wk['pairs']}/{hb_wk['pen_mm']:.2f}mm({hb_wk['side']}@{hb_wk['t']:.3f}s) "
            f"run={hb_rn['pairs']}/{hb_rn['pen_mm']:.2f}mm({hb_rn['side']}@{hb_rn['t']:.3f}s,"
            f"{hb_rn['frames_hit']}/{hb_rn['frames_total']}f) hb_top=[{hb_top_s}]"
        )
        if rep["missing_clips"]:
            print(f"  MISSING CLIPS: {rep['missing_clips']}")
        if rep["raw_mdl_errors"]:
            print(f"  RAW MDL ERRORS: {rep['raw_mdl_errors']}")
        for cname, cr in rep["clips"].items():
            regs = ",".join(f"{k}:{v}" for k, v in cr["flip_regions"].items())
            print(
                f"  clip {cname:8s} ({cr['samples']:3d}f): max={cr['max_edge_stretch']:.3f}x "
                f"(p99.9={cr['p999_edge_stretch']:.3f}x) flip={cr['max_flipped_tris']}/{cr['total_tris']} "
                f"({cr['flip_area_pct']:.2f}% area, collapsed={cr['max_collapsed_tris']}, {regs}) "
                f"[{cr['worst_edge']}]"
            )
            if cr["max_flipped_tris"] > 0 and cr.get("peak_flip_centroid") is not None:
                cx, cy, cz = cr["peak_flip_centroid"]
                pb = ",".join(f"{k}:{v}" for k, v in cr["peak_flip_bones"].items())
                pr = ",".join(f"{k}:{v}" for k, v in cr["peak_flip_regions"].items())
                print(
                    f"    peak_flip@t={cr['peak_flip_t']:.3f}s centroid=({cx:+.3f},{cy:+.3f},{cz:+.3f}) "
                    f"regions=[{pr}] bones=[{pb}]"
                )

    if checked == 0:
        print("[FAIL] No models validated.")
        sys.exit(1)
    sys.exit(0 if all_passed else 1)


if __name__ == "__main__":
    main()
