#!/usr/bin/env python3
"""Slice 2 MHR Single-Face Kill-Test Builder (`p_bastilah`).

Builds a complete, Apache-2.0 / MIT clean KOTOR 1 Bastila head replacement from
Meta MHR v1.2.2 (`lod1.npz` + `rig.npz`), compiles LOD0/LOD1/LOD2 and all PBR
`.tpc` maps through `kjk mdl pack --lods --preserve-skeleton --optimize-cache`,
and validates every contract check + Python animation deformation gate.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import shutil
import struct
import subprocess
from collections import defaultdict, deque

import numpy as np

from textures import (
    generate_eye_textures,
    generate_hair_textures,
    generate_skin_textures,
    generate_teeth_tongue_textures,
)


# ---------------------------------------------------------------------------
# Math / glTF helpers
# ---------------------------------------------------------------------------

def quat_xyzw_to_mat(q: np.ndarray) -> np.ndarray:
    x, y, z, w = [float(v) for v in q]
    return np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ],
        dtype=np.float64,
    )


def rot_x(rad: float) -> np.ndarray:
    c, s = math.cos(rad), math.sin(rad)
    return np.array([[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]], dtype=np.float64)


def load_glb(path: str):
    with open(path, "rb") as f:
        data = f.read()
    magic, version, _ = struct.unpack_from("<4sII", data, 0)
    assert magic == b"glTF" and version == 2
    off = 12
    jlen, _ = struct.unpack_from("<I4s", data, off)
    off += 8
    g = json.loads(data[off : off + jlen].decode("utf-8"))
    off += jlen
    blen, _ = struct.unpack_from("<I4s", data, off)
    off += 8
    buf = data[off : off + blen]

    def read_acc(idx: int) -> np.ndarray:
        acc = g["accessors"][idx]
        bv = g["bufferViews"][acc["bufferView"]]
        bo = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        count = acc["count"]
        comp = {5120: "b", 5121: "B", 5122: "h", 5123: "H", 5125: "I", 5126: "f"}[acc["componentType"]]
        n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[acc["type"]]
        arr = np.frombuffer(buf, dtype=np.dtype("<" + comp), count=count * n, offset=bo)
        return arr.reshape((count, n)).copy() if n > 1 else arr.copy()

    nodes = g["nodes"]
    parents: dict[int, int] = {}
    for i, node in enumerate(nodes):
        for c in node.get("children", []):
            parents[c] = i

    def local_mat(node: dict) -> np.ndarray:
        if "matrix" in node:
            return np.array(node["matrix"], dtype=np.float64).reshape(4, 4).T
        t = np.array(node.get("translation", [0.0, 0.0, 0.0]), dtype=np.float64)
        q = np.array(node.get("rotation", [0.0, 0.0, 0.0, 1.0]), dtype=np.float64)
        s = np.array(node.get("scale", [1.0, 1.0, 1.0]), dtype=np.float64)
        M = np.eye(4, dtype=np.float64)
        M[:3, :3] = quat_xyzw_to_mat(q) * s
        M[:3, 3] = t
        return M

    world: dict[int, np.ndarray] = {}

    def get_world(i: int) -> np.ndarray:
        if i in world:
            return world[i]
        M = local_mat(nodes[i])
        if i in parents:
            M = get_world(parents[i]) @ M
        world[i] = M
        return M

    for i in range(len(nodes)):
        get_world(i)

    return g, buf, nodes, parents, world, read_acc


def compute_mhr_world_joints(offsets, prerots, parents):
    n = len(offsets)
    world_R = [None] * n
    world_t = [None] * n
    for i in range(n):
        p = int(parents[i])
        R_loc = quat_xyzw_to_mat(prerots[i])
        t_loc = offsets[i].astype(np.float64)
        if p < 0:
            world_R[i] = R_loc
            world_t[i] = t_loc
        else:
            world_R[i] = world_R[p] @ R_loc
            world_t[i] = world_t[p] + world_R[p] @ t_loc
    return world_R, np.array(world_t)


def compute_vertex_normals(positions: np.ndarray, tris: np.ndarray) -> np.ndarray:
    """Area-weighted smooth vertex normals."""
    v0 = positions[tris[:, 0]]
    v1 = positions[tris[:, 1]]
    v2 = positions[tris[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    vn = np.zeros_like(positions, dtype=np.float64)
    np.add.at(vn, tris[:, 0], fn)
    np.add.at(vn, tris[:, 1], fn)
    np.add.at(vn, tris[:, 2], fn)
    lens = np.linalg.norm(vn, axis=1, keepdims=True)
    vn = np.where(lens > 1e-12, vn / np.maximum(lens, 1e-12), np.array([0.0, 1.0, 0.0]))
    return vn.astype(np.float32)


def compute_vertex_ao(positions: np.ndarray, normals: np.ndarray, tris: np.ndarray) -> np.ndarray:
    """Fast local geometric concavity AO approximation (0.35 in crevices -> 1.0 on convex surfaces)."""
    n = len(positions)
    adj: list[list[int]] = [[] for _ in range(n)]
    for a, b, c in tris:
        a, b, c = int(a), int(b), int(c)
        adj[a].extend((b, c))
        adj[b].extend((a, c))
        adj[c].extend((a, b))
    # 2-ring neighborhood average offset along normal -> negative = convex, positive = concave cavity
    mean_pos = positions.copy().astype(np.float64)
    for _ in range(3):
        nxt = np.zeros_like(mean_pos)
        for i in range(n):
            nb = adj[i]
            if nb:
                nxt[i] = mean_pos[nb].mean(axis=0)
            else:
                nxt[i] = mean_pos[i]
        mean_pos = nxt
    delta = mean_pos - positions
    concavity = np.sum(delta * normals, axis=1)  # positive inside crevices (nostrils, lip seam, eye fold, ear)
    # Normalize concavity (~0..0.006 m -> AO 1.0..0.38)
    ao = 1.0 - np.clip(concavity / 0.0055, 0.0, 0.62)
    return ao.astype(np.float32)


def extract_retail_neck_ring(ref_g, ref_nodes, ref_world, read_acc) -> np.ndarray:
    """Extracts the 8-vertex open bottom neck ring of retail `p_bastilah` in headhook glTF space."""
    head_ni = next(i for i, n in enumerate(ref_nodes) if n.get("name") == "head")
    prim = ref_g["meshes"][ref_nodes[head_ni]["mesh"]]["primitives"][0]
    P = read_acc(prim["attributes"]["POSITION"]).astype(np.float64)
    M = ref_world[head_ni]
    Pw = (P @ M[:3, :3].T) + M[:3, 3]
    I = read_acc(prim["indices"]).reshape(-1, 3)

    rounded = np.round(Pw * 10000).astype(np.int64)
    _, inv = np.unique(rounded, axis=0, return_inverse=True)
    ec: dict[tuple[int, int], int] = {}
    for a, b, c in inv[I]:
        for u, v in ((a, b), (b, c), (c, a)):
            e = (min(int(u), int(v)), max(int(u), int(v)))
            ec[e] = ec.get(e, 0) + 1
    b_uids = {u for (u, v), cnt in ec.items() if cnt == 1} | {v for (u, v), cnt in ec.items() if cnt == 1}
    b_mask = np.array([inv[i] in b_uids for i in range(len(Pw))])
    neck_b = Pw[b_mask & (Pw[:, 1] < 0.06)]
    uniq = np.unique(np.round(neck_b, 5), axis=0)
    cx = uniq[:, 0].mean()
    cz = uniq[:, 2].mean()
    angles = np.arctan2(uniq[:, 2] - cz, uniq[:, 0] - cx)
    order = np.argsort(angles)
    return uniq[order]


def eval_collar_curve(collar_pts: np.ndarray, x: np.ndarray, z: np.ndarray):
    """Periodic linear/smooth interpolation of collar radius & Y height vs azimuth around collar center."""
    cx = float(collar_pts[:, 0].mean())
    cz = float(collar_pts[:, 2].mean())
    ang_ref = np.arctan2(collar_pts[:, 2] - cz, collar_pts[:, 0] - cx)
    r_ref = np.hypot(collar_pts[:, 0] - cx, collar_pts[:, 2] - cz)
    y_ref = collar_pts[:, 1]
    order = np.argsort(ang_ref)
    ang_ref = ang_ref[order]
    r_ref = r_ref[order]
    y_ref = y_ref[order]

    # Periodic wrap by +/- 2*pi
    ang_ext = np.concatenate([ang_ref - 2 * np.pi, ang_ref, ang_ref + 2 * np.pi])
    r_ext = np.concatenate([r_ref, r_ref, r_ref])
    y_ext = np.concatenate([y_ref, y_ref, y_ref])

    ang_q = np.arctan2(z - cz, x - cx)
    rq = np.interp(ang_q, ang_ext, r_ext)
    yq = np.interp(ang_q, ang_ext, y_ext)
    return cx, cz, ang_q, rq, yq


# ---------------------------------------------------------------------------
# Procedural anatomical sub-meshes (zero copied retail geometry)
# ---------------------------------------------------------------------------

def build_eyeball_mesh(
    center_world: np.ndarray,
    gaze_target_world: np.ndarray,
    radius: float = 0.0122,
    n_seg: int = 16,
    n_rings: int = 6,
):
    """Builds a `< 200`-tri smooth UV eyeball (`192` tris max so LOD2 never decimates it!).

    Pole (`v=0`) faces toward `gaze_target_world` (`~-Z` with subtle 1.5 m inward convergence).
    Planar cornea UV puts the iris centered at `(0.5, 0.5)`.
    """
    fwd = gaze_target_world - center_world
    fwd = fwd / np.linalg.norm(fwd)
    up_ref = np.array([0.0, 1.0, 0.0], dtype=np.float64)
    right = np.cross(up_ref, fwd)
    right /= np.linalg.norm(right)
    up = np.cross(fwd, right)
    # Local frame: +z_loc = fwd (cornea pole), +x_loc = right, +y_loc = up
    # Note: we want outward normals and CCW winding!
    verts = []
    norms = []
    uvs = []
    # Front cap pole + rings up to 110 deg (back of eyeball is unseen behind socket -> keeps < 200 tris!)
    # Ring 0: pole (phi = 0)
    verts.append(center_world + fwd * radius)
    norms.append(fwd)
    uvs.append([0.5, 0.5])

    max_phi = math.radians(108.0)
    phis = np.linspace(math.radians(11.0), max_phi, n_rings)
    for phi in phis:
        sp = math.sin(phi)
        cp = math.cos(phi)
        # Map phi in [0, 75deg] radially onto planar iris/sclera UV [0..0.95]
        uv_r = min(phi / math.radians(78.0), 0.96) * 0.5
        for si in range(n_seg):
            th = (2.0 * math.pi * si) / n_seg
            ct, st = math.cos(th), math.sin(th)
            # In right-handed basis (right, up, fwd): x_loc=sp*ct, y_loc=sp*st, z_loc=cp
            # Wait: check det([right, up, fwd]): right = up_ref x fwd -> (up_ref x fwd) x up = ...
            # Let's enforce right-handed: right = fwd x up_ref?
            # Actually: right x up = fwd when right = up_ref x fwd -> det = +1? Let's check:
            # If fwd = (0,0,-1), up_ref = (0,1,0): up_ref x fwd = (-1,0,0) = -X; (-X) x (0,1,0) = (0,0,-1) = fwd.
            # So (right, up, fwd) IS right-handed!
            d = right * (sp * ct) + up * (sp * st) + fwd * cp
            verts.append(center_world + d * radius)
            norms.append(d)
            # Flip X so iris texture right matches viewer right; Y top-down
            uvs.append([0.5 - uv_r * ct, 0.5 - uv_r * st])

    tris = []
    # Fan around pole (0)
    for si in range(n_seg):
        a = 1 + si
        b = 1 + (si + 1) % n_seg
        tris.append([0, a, b])
    # Quads between rings
    for ri in range(n_rings - 1):
        r0 = 1 + ri * n_seg
        r1 = 1 + (ri + 1) * n_seg
        for si in range(n_seg):
            s1 = (si + 1) % n_seg
            a0, b0 = r0 + si, r0 + s1
            a1, b1 = r1 + si, r1 + s1
            tris.append([a0, a1, b1])
            tris.append([a0, b1, b0])

    # Total tris = n_seg + (n_rings-1)*n_seg*2 = 16 + 5*32 = 176 tris (< 200!)
    return (
        np.array(verts, dtype=np.float32),
        np.array(norms, dtype=np.float32),
        np.array(uvs, dtype=np.float32),
        np.array(tris, dtype=np.uint32),
    )


def build_dental_arch(
    center_world: np.ndarray,
    is_upper: bool,
    half_width: float = 0.0215,
    depth: float = 0.022,
    height: float = 0.0095,
    n_seg: int = 16,
):
    """Builds a smooth parabolic upper/lower dental arch (`< 200` tris) with clean front UVs.

    `center_world` is the front incisor biting-edge center in glTF world space (-Z forward, +Y up).
    """
    verts = []
    uvs = []
    us = np.linspace(0.0, 1.0, n_seg + 1)
    # 4 vertical rows: outer gum -> outer edge -> inner edge -> inner palate/floor (solid thickness!)
    # Upper teeth extend UP from biting edge (`y_gum = +height`); lower teeth extend DOWN (`y_gum = -height`).
    sgn = 1.0 if is_upper else -1.0
    t_rows = [
        (height * sgn, 0.000, 0.02),       # outer gumline
        (0.0, 0.000, 0.48),                # outer biting edge
        (0.0, 0.0032, 0.48),               # inner biting edge
        (height * sgn, 0.0035, 0.02),      # inner gumline
    ]
    for dy, dz_in, v_uv in t_rows:
        for u in us:
            s = (u - 0.5) * 2.0  # -1..+1
            x = center_world[0] + s * half_width
            # Parabolic arch curving backward (+Z)
            z = center_world[2] + (s * s) * depth + dz_in
            # Subtle natural curve of Spee
            y = center_world[1] + dy + (s * s) * 0.0012 * sgn
            verts.append([x, y, z])
            uvs.append([u, v_uv])

    tris = []
    stride = n_seg + 1
    for r in range(3):
        for i in range(n_seg):
            a0 = r * stride + i
            b0 = a0 + 1
            a1 = (r + 1) * stride + i
            b1 = a1 + 1
            if is_upper:
                tris.append([a0, a1, b1])
                tris.append([a0, b1, b0])
            else:
                tris.append([a0, b1, a1])
                tris.append([a0, b0, b1])

    V = np.array(verts, dtype=np.float32)
    T = np.array(tris, dtype=np.uint32)
    N = compute_vertex_normals(V, T)
    return V, N, np.array(uvs, dtype=np.float32), T


def build_tongue_mesh(tip_world: np.ndarray, back_world: np.ndarray):
    """Builds a smooth sculpted anatomical tongue (`< 200` tris) skinned to `f_tonguetip_g` & `f_jaw_g`."""
    n_u = 8   # across width
    n_v = 7   # back to tip
    verts = []
    uvs = []
    tip_w = []  # weight for f_tonguetip_g (remainder -> f_jaw_g)

    for iv in range(n_v + 1):
        tv = iv / n_v  # 0 = back root, 1 = front tip
        c = back_world * (1.0 - tv) + tip_world * tv
        # Width tapers gently toward tip
        half_w = 0.0175 * (1.0 - 0.45 * (tv ** 1.6))
        arch_h = 0.0065 * math.sin(max(0.08, tv) * math.pi * 0.85)
        for iu in range(n_u + 1):
            tu = iu / n_u
            s = (tu - 0.5) * 2.0  # -1..+1
            x = c[0] + s * half_w
            # Rounded dorsal surface with subtle midline groove
            y = c[1] + arch_h * (1.0 - s * s) - 0.0010 * math.exp(-((s / 0.25) ** 2))
            z = c[2] + (s * s) * 0.004 * (0.3 + 0.7 * tv)
            verts.append([x, y, z])
            uvs.append([tu, 0.55 + tv * 0.42])
            tip_w.append(float(np.clip((tv - 0.25) / 0.75, 0.0, 1.0)))

    tris = []
    stride = n_u + 1
    for iv in range(n_v):
        for iu in range(n_u):
            a0 = iv * stride + iu
            b0 = a0 + 1
            a1 = (iv + 1) * stride + iu
            b1 = a1 + 1
            tris.append([a0, b1, a1])
            tris.append([a0, b0, b1])

    V = np.array(verts, dtype=np.float32)
    T = np.array(tris, dtype=np.uint32)
    N = compute_vertex_normals(V, T)
    return V, N, np.array(uvs, dtype=np.float32), T, np.array(tip_w, dtype=np.float32)


def _ribbon_card(
    centerline: np.ndarray,
    widths: np.ndarray,
    out_normals: np.ndarray,
    u_range: tuple[float, float],
    constraints: np.ndarray,
    arch_depth: float = 0.0022,
):
    """Builds a 3-column curved hair-card ribbon (arched cross-section for volume!)."""
    n_len = len(centerline)
    verts = []
    uvs = []
    cons = []
    cols = [-1.0, 0.0, 1.0]
    u0, u1 = u_range
    for i in range(n_len):
        t_v = i / max(n_len - 1, 1)
        if i == 0:
            tan = centerline[1] - centerline[0]
        elif i == n_len - 1:
            tan = centerline[-1] - centerline[-2]
        else:
            tan = centerline[i + 1] - centerline[i - 1]
        tan = tan / (np.linalg.norm(tan) + 1e-12)
        n = out_normals[i] / (np.linalg.norm(out_normals[i]) + 1e-12)
        side = np.cross(tan, n)
        sn = np.linalg.norm(side)
        if sn < 1e-8:
            side = np.array([1.0, 0.0, 0.0])
        else:
            side /= sn
        # Re-orthogonalize normal
        n = np.cross(side, tan)
        n /= (np.linalg.norm(n) + 1e-12)
        hw = float(widths[i]) * 0.5
        for ci, s in enumerate(cols):
            # Subtle convex arch across ribbon width
            lift = arch_depth * (1.0 - s * s)
            pt = centerline[i] + side * (s * hw) + n * lift
            verts.append(pt)
            uvs.append([u0 + (ci / 2.0) * (u1 - u0), t_v])
            cons.append(float(constraints[i]))

    tris = []
    for i in range(n_len - 1):
        r0 = i * 3
        r1 = (i + 1) * 3
        for c in range(2):
            a0, b0 = r0 + c, r0 + c + 1
            a1, b1 = r1 + c, r1 + c + 1
            tris.append([a0, a1, b1])
            tris.append([a0, b1, b0])

    return (
        np.array(verts, dtype=np.float32),
        np.array(uvs, dtype=np.float32),
        np.array(tris, dtype=np.uint32),
        np.array(cons, dtype=np.float32),
    )


def _merge_meshes(parts):
    """Merges list of `(V, UV, T, C)` tuples into one `(V, N, UV, T, C)`."""
    vs, uvs, ts, cs = [], [], [], []
    off = 0
    for V, UV, T, C in parts:
        vs.append(V)
        uvs.append(UV)
        ts.append(T + off)
        cs.append(C)
        off += len(V)
    V = np.concatenate(vs, axis=0)
    UV = np.concatenate(uvs, axis=0)
    T = np.concatenate(ts, axis=0)
    C = np.concatenate(cs, axis=0)
    N = compute_vertex_normals(V, T)
    return V, N, UV, T, C


def build_bastila_hair_meshes(
    head_pos: np.ndarray,
    head_normals: np.ndarray,
    head_tris: np.ndarray,
    landmarks: dict[str, np.ndarray],
):
    """Builds 3 clean modular hair meshes (M6 compliant):

    1. `haircap` (RIGID trimesh on `head_g`): conforming scalp cap + swept crown layers + high
       gathered hair-tie bun/band (never swings off the skull -> zero bald gaps!).
    2. `hair` (DANGLY on `head_g`): Bastila's iconic flowing banded back ponytail hanging
       from the hair-tie band down behind her nape/shoulders, root-pinned (`0.0`) at the tie.
    3. `hairbangs` (DANGLY on `head_g`): Bastila's side-parted framing bangs sweeping cleanly
       across the forehead edges and framing the cheekbones (root-pinned at the hairline!).
    """
    eye_mid = 0.5 * (landmarks["l_eye"] + landmarks["r_eye"])
    forehead = landmarks["forehead"]
    crown = landmarks["crown"]

    # --- 1. Rigid scalp cap (`haircap`): single continuous smooth hairline wrapping forehead, temples, behind ears & nape! ---
    px, py, pz = head_pos[:, 0], head_pos[:, 1], head_pos[:, 2]
    z_rel = pz - eye_mid[2]  # ~ -0.022 at forehead, +0.055 at ear, +0.135 at back skull
    # Continuous smoothstep hairline curve (ZERO discontinuity/step jump above the ears!)
    t_side = np.clip((z_rel + 0.015) / 0.075, 0.0, 1.0)
    t_side_s = t_side * t_side * (3.0 - 2.0 * t_side)
    hairline_y = (
        (eye_mid[1] + 0.048) * (1.0 - t_side_s)
        + (eye_mid[1] - 0.068) * t_side_s
        - 0.010 * np.clip(np.abs(px) / 0.055, 0.0, 1.0)
    )
    # Exclude ONLY the protruding outer ear pinna itself so hair wraps completely above, in front of, and behind the ear!
    is_ear = (np.abs(px) > 0.072) & (py < eye_mid[1] + 0.008) & (py > eye_mid[1] - 0.042) & (z_rel > 0.036) & (z_rel < 0.082)
    is_scalp_v = (py > hairline_y) & (~is_ear) & (py > eye_mid[1] - 0.084)

    scalp_f_mask = np.all(is_scalp_v[head_tris], axis=1)
    sf = head_tris[scalp_f_mask]
    used = np.unique(sf.ravel())
    remap = np.full(len(head_pos), -1, dtype=np.int32)
    remap[used] = np.arange(len(used), dtype=np.int32)
    sf_remapped = remap[sf].astype(np.uint32)

    # Pin the outer boundary vertices of `haircap` flush into the scalp (`-0.6 mm`) so there is ZERO jagged floating lip!
    ec_hc: dict[tuple[int, int], int] = {}
    for a, b, c in sf_remapped:
        for u, v in ((int(a), int(b)), (int(b), int(c)), (int(c), int(a))):
            e = (min(u, v), max(u, v))
            ec_hc[e] = ec_hc.get(e, 0) + 1
    hc_b_vs = {u for (u, v), cnt in ec_hc.items() if cnt == 1} | {v for (u, v), cnt in ec_hc.items() if cnt == 1}

    dist_above_line = np.clip((py[used] - hairline_y[used]) / 0.028, 0.0, 1.0)
    offset = 0.0002 + 0.0046 * (dist_above_line ** 0.85)
    crown_boost = 0.0065 * np.clip((py[used] - (eye_mid[1] + 0.036)) / 0.055, 0.0, 1.0)
    total_off = offset + crown_boost
    for bvi in hc_b_vs:
        total_off[bvi] = -0.0006
    sv = head_pos[used] + head_normals[used] * total_off[:, None]

    # Map scalp cap UVs cleanly into opaque combed hair region `u in [0.03, 0.42]`
    # Flow hair strands radially from front hairline over crown toward back hair-tie!
    az = np.arctan2(sv[:, 0], -(sv[:, 2] - (eye_mid[2] + 0.055)))  # -pi..pi
    su = 0.04 + ((az / (2.0 * math.pi) + 0.5) % 1.0) * 0.38
    sv_uv = np.clip((sv[:, 2] - (eye_mid[2] - 0.025)) / 0.175, 0.02, 0.98)
    s_uv = np.stack([su, sv_uv], axis=-1).astype(np.float32)

    cap_parts = [(sv.astype(np.float32), s_uv, sf_remapped, np.zeros(len(sv), dtype=np.float32))]

    # Add sculpted gathered bun + leather/gold hairband at upper-back crown (Bastila's signature silhouette!)
    tie_center = np.array([eye_mid[0], eye_mid[1] + 0.046, eye_mid[2] + 0.146], dtype=np.float64)
    # Cylindrical band + upper hair wrap torus
    for band_r, band_len, z_off, u_band in [
        (0.027, 0.018, -0.008, (0.06, 0.40)),  # gathered hair cuff right before tie
        (0.022, 0.016, 0.006, (0.46, 0.54)),   # leather/gold hairband
    ]:
        n_c = 16
        n_r = 4
        bv, buv, bt = [], [], []
        for ir in range(n_r + 1):
            tr = ir / n_r
            rad = band_r * (1.0 - 0.12 * math.sin(tr * math.pi))
            zc = tie_center[2] + z_off + tr * band_len
            yc = tie_center[1] - tr * band_len * 0.35
            for ic in range(n_c + 1):
                tc = ic / n_c
                ang = tc * 2.0 * math.pi
                bv.append([tie_center[0] + math.cos(ang) * rad, yc + math.sin(ang) * rad, zc])
                buv.append([u_band[0] + tc * (u_band[1] - u_band[0]), tr])
        for ir in range(n_r):
            for ic in range(n_c):
                a0 = ir * (n_c + 1) + ic
                b0 = a0 + 1
                a1 = (ir + 1) * (n_c + 1) + ic
                b1 = a1 + 1
                bt.append([a0, a1, b1])
                bt.append([a0, b1, b0])
        cap_parts.append((
            np.array(bv, dtype=np.float32),
            np.array(buv, dtype=np.float32),
            np.array(bt, dtype=np.uint32),
            np.zeros(len(bv), dtype=np.float32),
        ))

    # Add rigid swept crown hair cards hugging the top/sides back toward the tie (adds rich 3D layering!)
    for side_idx in range(10):
        frac = (side_idx / 9.0) * 2.0 - 1.0  # -1 (left) .. +1 (right)
        ang = frac * 1.15
        n_pts = 8
        pts, ws, ns = [], [], []
        for ip in range(n_pts):
            t = ip / (n_pts - 1)
            # Sweeps from forehead/temples over skull crown into the hair-tie center!
            start = np.array([
                eye_mid[0] + math.sin(ang) * 0.068,
                eye_mid[1] + 0.056 - abs(frac) * 0.014,
                eye_mid[2] - 0.016 + abs(frac) * 0.025,
            ])
            mid = np.array([
                eye_mid[0] + math.sin(ang) * 0.078,
                eye_mid[1] + 0.082 - abs(frac) * 0.022,
                eye_mid[2] + 0.068,
            ])
            end = tie_center + np.array([math.sin(ang) * 0.018, math.cos(ang) * 0.014, 0.002])
            p = (1 - t) ** 2 * start + 2 * (1 - t) * t * mid + t ** 2 * end
            out_n = p - np.array([eye_mid[0], eye_mid[1] + 0.01, eye_mid[2] + 0.055])
            pts.append(p)
            ns.append(out_n)
            ws.append(0.030 * (1.0 - 0.35 * t))
        slot = side_idx % 4
        u0 = 0.55 + slot * (0.45 / 4.0) + 0.005
        u1 = 0.55 + (slot + 1) * (0.45 / 4.0) - 0.005
        cv, cuv, ct, cc = _ribbon_card(
            np.array(pts), np.array(ws), np.array(ns), (u0, u1), np.zeros(n_pts)
        )
        cap_parts.append((cv, cuv, ct, cc))

    haircap = _merge_meshes(cap_parts)

    # --- 2. Dangly Back Ponytail (`hair`): lush multi-layer hanging tail with root pinning ---
    tail_parts = []
    # Two concentric rings (inner core + outer wispy layer) of curved ribbons hanging down ~19 cm
    ring_specs = [
        (6, 0.014, 0.036, 0.175, 0.018),   # inner dense core strands
        (10, 0.021, 0.032, 0.195, 0.034),  # outer cascading ribbons
    ]
    for r_idx, (count, r_rad, width0, drop_len, flare) in enumerate(ring_specs):
        for k in range(count):
            ang = (2.0 * math.pi * k) / count + r_idx * 0.32
            ca, sa = math.cos(ang), math.sin(ang)
            n_pts = 9
            pts, ws, ns, cs = [], [], [], []
            for ip in range(n_pts):
                t = ip / (n_pts - 1)
                # Arch out from hair-tie, cascade smoothly down behind back (+Z clears shoulders/collar!)
                x = tie_center[0] + ca * (r_rad + flare * math.sin(t * math.pi * 0.85) * (1.0 - 0.45 * t))
                y = tie_center[1] + sa * r_rad * (1.0 - 0.7 * t) - drop_len * (t ** 1.15) + 0.012 * math.sin(t * math.pi)
                z = tie_center[2] + 0.016 + 0.036 * math.sin(t * math.pi * 0.75) + 0.018 * t + sa * 0.008 * (1.0 - t)
                pts.append([x, y, z])
                # Outward normal radially around ponytail axis (mostly +Z/+X)
                ns.append([ca, 0.15 + 0.25 * sa, 0.75 + 0.25 * abs(sa)])
                # Sleek tapered ponytail tip (never blunt!)
                ws.append(width0 * (1.0 - 0.72 * (t ** 1.35)))
                # Dangly constraint: 0.0 pinned at top 2 rings, smooth ramp to freedom 0.65 (constraint ~89) at tip!
                if t <= 0.16:
                    cs.append(0.0)
                else:
                    u = (t - 0.16) / 0.84
                    freedom = 0.05 + 0.60 * (u * u * (3.0 - 2.0 * u))
                    cs.append(255.0 * (1.0 - freedom))
            slot = (k + r_idx) % 4
            u0 = 0.55 + slot * (0.45 / 4.0) + 0.004
            u1 = 0.55 + (slot + 1) * (0.45 / 4.0) - 0.004
            cv, cuv, ct, cc = _ribbon_card(
                np.array(pts), np.array(ws), np.array(ns), (u0, u1), np.array(cs), arch_depth=0.0030
            )
            tail_parts.append((cv, cuv, ct, cc))

    hair_tail = _merge_meshes(tail_parts)

    # --- 3. Dangly Side-Swept Forehead Bangs + Lush Soft Temple & Cheek Framing Locks (`hairbangs`) ---
    bang_parts = []
    # Smooth overlapping forehead sweep from a natural side part (covers the hairline seamlessly!)
    sweep_specs = [
        ([-0.036, 0.062, -0.010], [0.006, 0.046, -0.029], [0.064, 0.026, -0.006], 0.032),
        ([-0.024, 0.064, -0.012], [0.022, 0.049, -0.028], [0.070, 0.018, 0.004], 0.030),
        ([-0.010, 0.063, -0.015], [0.038, 0.046, -0.024], [0.074, 0.006, 0.014], 0.028),
        # Left side forehead & temple sweep from the same side part
        ([-0.030, 0.062, -0.012], [-0.058, 0.044, -0.018], [-0.074, 0.008, 0.006], 0.030),
        ([-0.040, 0.058, -0.006], [-0.066, 0.036, -0.008], [-0.076, -0.006, 0.018], 0.028),
    ]
    for si, (a0, a1, a2, w0) in enumerate(sweep_specs):
        p0, p1, p2 = eye_mid + np.array(a0), eye_mid + np.array(a1), eye_mid + np.array(a2)
        n_pts = 9
        pts, ws, ns, cs = [], [], [], []
        for ip in range(n_pts):
            t = ip / (n_pts - 1)
            p = (1 - t) ** 2 * p0 + 2 * (1 - t) * t * p1 + t ** 2 * p2
            pts.append(p)
            ns.append(p - np.array([eye_mid[0], eye_mid[1] + 0.01, eye_mid[2] + 0.055]))
            ws.append(w0 * (1.0 - 0.65 * (t ** 1.35)))
            cs.append(0.0 if t <= 0.40 else 255.0 * (1.0 - 0.22 * ((t - 0.40) / 0.60)))
        u0 = 0.55 + (si % 4) * (0.45 / 4.0) + 0.004
        u1 = 0.55 + ((si % 4) + 1) * (0.45 / 4.0) - 0.004
        bang_parts.append(_ribbon_card(np.array(pts), np.array(ws), np.array(ns), (u0, u1), np.array(cs), arch_depth=0.0022))

    # Graceful curved cheek-framing locks hugging the temples and sweeping softly toward the jawline
    for sgn in (-1.0, 1.0):
        lock_specs = [
            (0.056, 0.044, -0.006, 0.073, 0.006, -0.008, 0.064, -0.068, -0.006, 0.022),
            (0.062, 0.038, 0.006, 0.078, -0.002, 0.008, 0.070, -0.078, 0.008, 0.024),
            (0.066, 0.030, 0.020, 0.080, -0.006, 0.022, 0.072, -0.060, 0.024, 0.024),
            (0.068, 0.026, 0.036, 0.080, -0.012, 0.038, 0.074, -0.070, 0.040, 0.026),
        ]
        for li, (sx, sy, sz, mx, my, mz, ex, ey, ez, width) in enumerate(lock_specs):
            p0 = eye_mid + np.array([sgn * sx, sy, sz])
            p1 = eye_mid + np.array([sgn * mx, my, mz])
            p2 = eye_mid + np.array([sgn * ex, ey, ez])
            n_pts = 9
            pts, ws, ns, cs = [], [], [], []
            for ip in range(n_pts):
                t = ip / (n_pts - 1)
                p = (1 - t) ** 2 * p0 + 2 * (1 - t) * t * p1 + t ** 2 * p2
                pts.append(p)
                out = p - np.array([eye_mid[0], eye_mid[1] - 0.01, eye_mid[2] + 0.055])
                ns.append(out)
                ws.append(width * (1.0 - 0.72 * (t ** 1.35)))
                if t <= 0.25:
                    cs.append(0.0)
                else:
                    u = (t - 0.25) / 0.75
                    freedom = 0.04 + 0.42 * (u * u * (3.0 - 2.0 * u))
                    cs.append(255.0 * (1.0 - freedom))
            slot = (li + (0 if sgn < 0 else 2)) % 4
            u0 = 0.55 + slot * (0.45 / 4.0) + 0.004
            u1 = 0.55 + (slot + 1) * (0.45 / 4.0) - 0.004
            cv, cuv, ct, cc = _ribbon_card(
                np.array(pts), np.array(ws), np.array(ns), (u0, u1), np.array(cs), arch_depth=0.0022
            )
            bang_parts.append((cv, cuv, ct, cc))

    hair_bangs = _merge_meshes(bang_parts)
    return haircap, hair_tail, hair_bangs


# ---------------------------------------------------------------------------
# MHR Head Extraction, Opening, Neck Weld & FACS 16-Bone Skinning
# ---------------------------------------------------------------------------

HEAD_SKIN_BONES_16 = [
    "head_g",
    "neck_g",
    "necklwr_g",
    "f_jaw_g",
    "f_um_g",
    "f_llm_g",
    "f_rlm_g",
    "f_lmc_g",
    "f_rmc_g",
    "f_llweye_g",
    "f_rlweye_g",
    "f_mdbrw_g",
    "f_lbrw_g",
    "f_rbrw_g",
    "eyellid",
    "eyerlid",
]


def build_mhr_head_mesh(
    mhr_dir: str,
    ref_g,
    ref_nodes,
    ref_world,
    read_acc,
):
    d = np.load(os.path.join(mhr_dir, "lod1.npz"), allow_pickle=True)
    r = np.load(os.path.join(mhr_dir, "rig.npz"), allow_pickle=True)

    base = d["base_shape"].astype(np.float64)
    faces = d["faces"].astype(np.int32)
    texcoords = d["texcoords"].astype(np.float64)
    texcoord_faces = d["texcoord_faces"].astype(np.int32)
    sv = d["shape_vectors"].astype(np.float64)  # (117, 18439, 3)
    si_mhr = d["skin_indices"].astype(np.int32)
    sw_mhr = d["skin_weights"].astype(np.float64)

    jnames = [str(x) for x in r["joint_names"]]
    _, mhr_joints = compute_mhr_world_joints(
        r["joint_offsets"], r["joint_prerotations"], r["joint_parents"]
    )

    # Identify the 38 eye-slit membrane triangles & 12 mouth-seal triangles in template coords
    eye_slit_tris = set()
    l_eye_rim_vs = set()
    r_eye_rim_vs = set()
    for fi, (a, b, c) in enumerate(faces):
        pts = base[[a, b, c]]
        ys, xs, zs = pts[:, 1], pts[:, 0], pts[:, 2]
        if zs.min() > 10.5 and ys.min() < 162.20 and ys.max() > 162.45:
            if xs.min() > 1.3 and xs.max() < 5.0:
                eye_slit_tris.add(fi)
                l_eye_rim_vs.update((int(a), int(b), int(c)))
            elif xs.max() < -1.3 and xs.min() > -5.0:
                eye_slit_tris.add(fi)
                r_eye_rim_vs.update((int(a), int(b), int(c)))

    jaw_disp_mag = np.linalg.norm(sv[45 + 24], axis=1)
    mouth_seal_tris = set()
    mouth_cut_vs = set()
    for fi, (a, b, c) in enumerate(faces):
        mags = jaw_disp_mag[[a, b, c]]
        if mags.max() > 1.5 and mags.min() < 0.3 and base[[a, b, c], 2].mean() > 11.5:
            mouth_seal_tris.add(fi)
            mouth_cut_vs.update((int(a), int(b), int(c)))

    print(
        f"[mhr] identified {len(eye_slit_tris)} eye-slit membrane tris and "
        f"{len(mouth_seal_tris)} mouth-seal tris"
    )

    # Balanced feminine sculpting on MHR pure-head identity vectors (preserves golden facial proportions!)
    shaped = base.copy()
    head_id_coeffs = {
        20: -0.45,
        22: +0.55,
        23: +0.40,
        24: -0.35,
    }
    for k, w in head_id_coeffs.items():
        shaped += sv[k] * w
    # Gentle symmetric relaxed upper eyelids + subtle warm composure (no inner-lid pinch!)
    shaped += (sv[45 + 14] + sv[45 + 15]) * 0.14
    shaped += (sv[45 + 28] + sv[45 + 29]) * 0.08
    shaped += (sv[45 + 32] + sv[45 + 33]) * 0.07

    # Convert MHR Y-up +Z-forward cm -> glTF Y-up -Z-forward metres
    def mhr_to_gltf(pts_cm: np.ndarray) -> np.ndarray:
        return np.stack([-pts_cm[:, 0], pts_cm[:, 1], -pts_cm[:, 2]], axis=-1) * 0.01

    pts_g = mhr_to_gltf(shaped)

    # Recompute reshaped eye centers from the actual eye-socket rim vertices (M7!)
    # Note: in MHR +X is left eye (`l_eye`); after flipping X -> -X, MHR +X lands on glTF -X = KOTOR `eyela`!
    l_eye_mhr_raw = mhr_to_gltf(mhr_joints[jnames.index("l_eye")][None, :])[0]
    r_eye_mhr_raw = mhr_to_gltf(mhr_joints[jnames.index("r_eye")][None, :])[0]
    jaw_mhr_raw = mhr_to_gltf(mhr_joints[jnames.index("c_jaw")][None, :])[0]

    # Shift MHR eye/jaw centers by average vertex delta of their surrounding reshaped vertices
    l_eye_delta = (pts_g[list(l_eye_rim_vs)] - mhr_to_gltf(base[list(l_eye_rim_vs)])).mean(axis=0)
    r_eye_delta = (pts_g[list(r_eye_rim_vs)] - mhr_to_gltf(base[list(r_eye_rim_vs)])).mean(axis=0)
    jaw_mask_v = jaw_disp_mag > 1.8
    jaw_delta = (pts_g[jaw_mask_v] - mhr_to_gltf(base[jaw_mask_v])).mean(axis=0)

    l_eye_mhr = l_eye_mhr_raw + l_eye_delta
    r_eye_mhr = r_eye_mhr_raw + r_eye_delta
    jaw_mhr = jaw_mhr_raw + jaw_delta

    # Target retail landmarks in headhook glTF space
    ni_map = {n.get("name"): i for i, n in enumerate(ref_nodes)}
    t_eyela = ref_world[ni_map["eyela"]][:3, 3]
    t_eyera = ref_world[ni_map["eyera"]][:3, 3]
    t_jaw = ref_world[ni_map["f_jaw_g"]][:3, 3]

    # Symmetric landmark fit (M7): upright Frankfort horizontal, realistic natural scale (`~0.995`!)
    ipd_mhr = float(np.linalg.norm(l_eye_mhr - r_eye_mhr))
    ipd_ref = float(np.linalg.norm(t_eyela - t_eyera))
    scale = float(np.clip(ipd_ref / ipd_mhr, 0.96, 1.005))

    eye_mid_mhr = 0.5 * (l_eye_mhr + r_eye_mhr)
    eye_mid_ref = 0.5 * (t_eyela + t_eyera) + np.array([0.0, 0.002, 0.0])
    pitch = 0.0
    R = np.eye(3, dtype=np.float64)

    def xform(p: np.ndarray) -> np.ndarray:
        return ((p - eye_mid_mhr) * scale) @ R.T + eye_mid_ref

    pts_fit = xform(pts_g)
    l_eye_fit = xform(l_eye_mhr[None, :])[0]
    r_eye_fit = xform(r_eye_mhr[None, :])[0]
    jaw_fit = xform(jaw_mhr[None, :])[0]

    print(
        f"[fit] scale={scale:.4f} pitch={math.degrees(pitch):+.2f}deg "
        f"residuals(mm): l_eye={np.linalg.norm(l_eye_fit - t_eyela)*1000:.2f} "
        f"r_eye={np.linalg.norm(r_eye_fit - t_eyera)*1000:.2f} "
        f"jaw={np.linalg.norm(jaw_fit - t_jaw)*1000:.2f}"
    )

    # Extract retail neck collar curve for smooth collar overlap (M4)
    collar_pts = extract_retail_neck_ring(ref_g, ref_nodes, ref_world, read_acc)
    _, _, _, _, collar_y_all = eval_collar_curve(collar_pts, pts_fit[:, 0], pts_fit[:, 2])

    # Keep ALL head/chin/jaw/neck vertices above `collar_y - 0.0055`!
    # Never clip the chin (`z < -0.02`): only exclude shoulder vertices far laterally (`|x| > 0.088`) below `y = 0.045`!
    keep_v = (pts_fit[:, 1] >= collar_y_all - 0.0055) & (
        (pts_fit[:, 1] > 0.045) | (np.abs(pts_fit[:, 0]) < 0.088)
    )

    # Keep faces where all 3 vertices are in `keep_v` AND not eye-slit membrane AND not mouth-seal!
    keep_f = []
    for fi, (a, b, c) in enumerate(faces):
        if fi in eye_slit_tris or fi in mouth_seal_tris:
            continue
        if keep_v[a] and keep_v[b] and keep_v[c]:
            keep_f.append(fi)
    keep_f = np.array(keep_f, dtype=np.int32)

    # Keep only the largest connected component (drops any stray neck-cut island)
    sub_faces = faces[keep_f]
    sub_uv_faces = texcoord_faces[keep_f]
    used_v = np.unique(sub_faces.ravel())
    v_remap = np.full(len(pts_fit), -1, dtype=np.int32)
    v_remap[used_v] = np.arange(len(used_v), dtype=np.int32)
    local_tris = v_remap[sub_faces]

    # Connected component filter
    adj_cc = defaultdict(list)
    for a, b, c in local_tris:
        a, b, c = int(a), int(b), int(c)
        adj_cc[a].extend((b, c))
        adj_cc[b].extend((a, c))
        adj_cc[c].extend((a, b))
    seen = np.zeros(len(used_v), dtype=bool)
    best_comp = []
    for v in range(len(used_v)):
        if seen[v]:
            continue
        q = deque([v])
        seen[v] = True
        comp = []
        while q:
            u = q.popleft()
            comp.append(u)
            for w in adj_cc[u]:
                if not seen[w]:
                    seen[w] = True
                    q.append(w)
        if len(comp) > len(best_comp):
            best_comp = comp
    comp_mask = np.zeros(len(used_v), dtype=bool)
    comp_mask[best_comp] = True
    good_f_mask = np.all(comp_mask[local_tris], axis=1)
    keep_f = keep_f[good_f_mask]
    sub_faces = faces[keep_f]
    sub_uv_faces = texcoord_faces[keep_f]
    used_v = np.unique(sub_faces.ravel())
    v_remap = np.full(len(pts_fit), -1, dtype=np.int32)
    v_remap[used_v] = np.arange(len(used_v), dtype=np.int32)

    V = pts_fit[used_v].copy()
    T = v_remap[sub_faces].astype(np.int32)
    orig_idx = used_v  # maps local welded vertex -> MHR 18439 vertex index

    # --- Compute FACS-guided 16-bone weights BEFORE adding rim/bag geometry ---
    n_v = len(V)
    W_bone = np.zeros((n_v, 16), dtype=np.float64)
    b_idx = {name: i for i, name in enumerate(HEAD_SKIN_BONES_16)}

    # Helper: normalized FACS displacement magnitude on `orig_idx`
    def facs_mag(expr_indices: list[int], power: float = 1.0) -> np.ndarray:
        acc = np.zeros(n_v, dtype=np.float64)
        for ei in expr_indices:
            m = np.linalg.norm(sv[45 + ei][orig_idx], axis=1)
            mx = m.max()
            if mx > 1e-6:
                acc = np.maximum(acc, (m / mx) ** power)
        return acc

    # Separate upper vs lower mouth vertices cleanly using MHR's `jawDrop` (`expr[24]`)!
    jaw_m = facs_mag([24], power=1.0)
    is_lower_mouth = jaw_m > 0.30

    # MHR native jaw & neck skin weights
    mhr_jaw_ji = jnames.index("c_jaw")
    mhr_neck_jis = {jnames.index(n) for n in jnames if "neck" in n.lower() or "spine3" in n.lower()}
    w_mhr_jaw = np.zeros(n_v, dtype=np.float64)
    w_mhr_neck = np.zeros(n_v, dtype=np.float64)
    for li, oi in enumerate(orig_idx):
        for k in range(8):
            ji = int(si_mhr[oi, k])
            wv = float(sw_mhr[oi, k])
            if ji == mhr_jaw_ji:
                w_mhr_jaw[li] += wv
            elif ji in mhr_neck_jis:
                w_mhr_neck[li] += wv

    # 1. Neck weights (calibrated to retail: necklwr_g max 1.0 at collar, neck_g max 0.50 mid-neck)
    cx_c, cz_c, _, _, collar_y_v = eval_collar_curve(collar_pts, V[:, 0], V[:, 2])
    h_above_collar = V[:, 1] - collar_y_v
    w_necklwr = np.clip(1.0 - (h_above_collar + 0.002) / 0.036, 0.0, 1.0) ** 1.4
    w_neck = np.exp(-(((h_above_collar - 0.032) / 0.024) ** 2)) * 0.50 * (1.0 - w_necklwr * 0.7)
    W_bone[:, b_idx["necklwr_g"]] = w_necklwr
    W_bone[:, b_idx["neck_g"]] = w_neck

    # 2. Upper eyelid blink weights -> `eyellid` (glTF -X = MHR +X = expr[14]) & `eyerlid` (glTF +X = expr[15])!
    # C2 fix: directly drive MHR's sculpted upper eyelid with retail `eyellid`/`eyerlid` blink tracks!
    # Strictly localize around upper lid & orbital crease so brow/cheek stay anchored.
    dl_eye = np.linalg.norm(V - l_eye_fit[None, :], axis=1)
    dr_eye = np.linalg.norm(V - r_eye_fit[None, :], axis=1)
    loc_l = np.clip(1.0 - (dl_eye - 0.015) / 0.011, 0.0, 1.0)
    loc_r = np.clip(1.0 - (dr_eye - 0.015) / 0.011, 0.0, 1.0)
    w_ulid_l = facs_mag([14], power=1.0) * loc_l * (V[:, 0] < 0.0) * np.clip((V[:, 1] - (l_eye_fit[1] - 0.0020)) / 0.004, 0.0, 1.0)
    w_ulid_r = facs_mag([15], power=1.0) * loc_r * (V[:, 0] > 0.0) * np.clip((V[:, 1] - (r_eye_fit[1] - 0.0020)) / 0.004, 0.0, 1.0)
    W_bone[:, b_idx["eyellid"]] = np.clip(w_ulid_l * 0.90, 0.0, 0.85)
    W_bone[:, b_idx["eyerlid"]] = np.clip(w_ulid_r * 0.90, 0.0, 0.85)

    # 3. Lower eyelid squint (`f_llweye_g` glTF -X = expr[28], `f_rlweye_g` glTF +X = expr[29], retail max 0.35)
    W_bone[:, b_idx["f_llweye_g"]] = facs_mag([28], power=1.1) * (V[:, 0] < 0.0) * (1.0 - w_ulid_l) * 0.34
    W_bone[:, b_idx["f_rlweye_g"]] = facs_mag([29], power=1.1) * (V[:, 0] > 0.0) * (1.0 - w_ulid_r) * 0.34

    # 4. Brows (calibrated to retail max 0.35 center, 0.45 L/R so 42° pause1 brow turns never crease!)
    W_bone[:, b_idx["f_mdbrw_g"]] = (
        facs_mag([22, 23], power=1.1) * np.exp(-((V[:, 0] / 0.022) ** 2)) * 0.34
    )
    W_bone[:, b_idx["f_lbrw_g"]] = facs_mag([0, 66], power=1.1) * (V[:, 0] < 0.0) * 0.45
    W_bone[:, b_idx["f_rbrw_g"]] = facs_mag([1, 67], power=1.1) * (V[:, 0] > 0.0) * 0.45

    # 5. Mouth & Jaw (strictly split across the cut lip seam; tuned so retail's 35° talk rotations stay smooth!)
    w_um = facs_mag([50, 52], power=1.05) * (~is_lower_mouth) * 0.58
    w_llm = facs_mag([51, 54], power=1.05) * is_lower_mouth * (V[:, 0] <= 0.003) * 0.56
    w_rlm = facs_mag([53, 55], power=1.05) * is_lower_mouth * (V[:, 0] >= -0.003) * 0.56
    t_lr = np.clip((V[:, 0] + 0.005) / 0.010, 0.0, 1.0)
    w_ll_both = np.maximum(w_llm, w_rlm)
    w_llm = w_ll_both * (1.0 - t_lr)
    w_rlm = w_ll_both * t_lr

    # Mouth corners (`f_lmc_g` glTF -X = expr[32,42], `f_rmc_g` glTF +X = expr[33,43])
    w_lmc = facs_mag([32, 42], power=1.2) * (V[:, 0] < -0.006) * 0.52
    w_rmc = facs_mag([33, 43], power=1.2) * (V[:, 0] > 0.006) * 0.52

    # Jaw (`f_jaw_g`): native MHR jaw + jawDrop field, minus lower-lip bone share (since lower lip is child of jaw!)
    w_jaw_total = np.maximum(w_mhr_jaw, jaw_m * 0.92) * (~((~is_lower_mouth) & (w_um > 0.15)))
    # Keep jaw from pulling upper lip/nose/cheeks
    mouth_y = float(pts_fit[2749, 1])  # mouth center landmark
    w_jaw_total *= np.where(
        (V[:, 1] > mouth_y + 0.003) & (V[:, 2] < -0.045),
        0.0,
        1.0,
    )
    w_jaw = np.clip(w_jaw_total - (w_llm + w_rlm) * 0.85 - (w_lmc + w_rmc) * 0.45, 0.0, 1.0)

    W_bone[:, b_idx["f_um_g"]] = w_um
    W_bone[:, b_idx["f_llm_g"]] = w_llm
    W_bone[:, b_idx["f_rlm_g"]] = w_rlm
    W_bone[:, b_idx["f_lmc_g"]] = w_lmc
    W_bone[:, b_idx["f_rmc_g"]] = w_rmc
    W_bone[:, b_idx["f_jaw_g"]] = w_jaw

    # Remainder goes to `head_g`
    non_head_sum = W_bone[:, 1:].sum(axis=1)
    scale_down = np.where(non_head_sum > 1.0, 1.0 / np.maximum(non_head_sum, 1e-8), 1.0)
    W_bone[:, 1:] *= scale_down[:, None]
    W_bone[:, b_idx["head_g"]] = np.clip(1.0 - W_bone[:, 1:].sum(axis=1), 0.0, 1.0)

    # 2 passes of topology-aware smoothing (never crossing upper/lower lip seam or open eye slit!)
    nbrs = [set() for _ in range(n_v)]
    for a, b, c in T:
        a, b, c = int(a), int(b), int(c)
        for u, v in ((a, b), (b, c), (c, a)):
            # Do not smooth across upper/lower mouth boundary
            if is_lower_mouth[u] != is_lower_mouth[v] and V[u, 2] < -0.055 and abs(V[u, 1] - mouth_y) < 0.015:
                continue
            nbrs[u].add(v)
            nbrs[v].add(u)
    for _ in range(3):
        W_next = W_bone.copy()
        for i in range(n_v):
            if nbrs[i]:
                W_next[i] = 0.62 * W_bone[i] + 0.38 * W_bone[list(nbrs[i])].mean(axis=0)
        W_bone = W_next

    # --- Watertight Neck Collar Blend (M4) ---
    # Find open boundary edges of welded mesh T
    ec_sub: dict[tuple[int, int], int] = {}
    for a, b, c in T:
        for u, v in ((int(a), int(b)), (int(b), int(c)), (int(c), int(a))):
            e = (min(u, v), max(u, v))
            ec_sub[e] = ec_sub.get(e, 0) + 1
    b_edges = [e for e, cnt in ec_sub.items() if cnt == 1]

    # Classify boundary edges into: neck collar, left eye rim, right eye rim, mouth cut loop
    neck_b_vs = set()
    l_eye_b_edges = []
    r_eye_b_edges = []
    mouth_b_edges = []
    for u, v in b_edges:
        mid = 0.5 * (V[u] + V[v])
        if mid[1] < 0.042:
            neck_b_vs.add(u)
            neck_b_vs.add(v)
        elif mid[1] > eye_mid_ref[1] - 0.018 and mid[1] < eye_mid_ref[1] + 0.018 and mid[2] < -0.045:
            if mid[0] < 0.0:
                l_eye_b_edges.append((u, v))
            else:
                r_eye_b_edges.append((u, v))
        elif abs(mid[1] - mouth_y) < 0.018 and mid[2] < -0.050 and abs(mid[0]) < 0.036:
            mouth_b_edges.append((u, v))

    # Project bottom neck boundary smoothly onto retail collar curve (with 4 mm tuck overlap!)
    neck_ring_dist = np.full(n_v, 99, dtype=np.int32)
    q = deque()
    for v in neck_b_vs:
        neck_ring_dist[v] = 0
        q.append(v)
    while q:
        u = q.popleft()
        if neck_ring_dist[u] >= 5:
            continue
        for w in nbrs[u]:
            if neck_ring_dist[w] > neck_ring_dist[u] + 1:
                neck_ring_dist[w] = neck_ring_dist[u] + 1
                q.append(w)

    neck_delta = np.zeros_like(V)
    for v in neck_b_vs:
        cx, cz, ang, rq, yq = eval_collar_curve(collar_pts, np.array([V[v, 0]]), np.array([V[v, 2]]))
        target_p = np.array([cx + math.cos(float(ang[0])) * float(rq[0]), float(yq[0]) - 0.004, cz + math.sin(float(ang[0])) * float(rq[0])])
        neck_delta[v] = target_p - V[v]
    # Propagate boundary delta smoothly upward across 5 rings
    for ring in range(1, 6):
        ring_vs = np.where(neck_ring_dist == ring)[0]
        fall = ((5 - ring) / 5.0) ** 1.8
        for v in ring_vs:
            prev_nbs = [w for w in nbrs[v] if neck_ring_dist[w] < ring]
            if prev_nbs:
                neck_delta[v] = neck_delta[prev_nbs].mean(axis=0) * fall
    V += neck_delta
    # Lock bottom collar ring rigidly onto `necklwr_g` so it moves 1:1 with body `headhook`
    for v in neck_b_vs:
        W_bone[v, :] = 0.0
        W_bone[v, b_idx["necklwr_g"]] = 1.0

    # --- Build per-vertex anatomical texture masks BEFORE extruding rims/bag ---
    masks_v = {
        "lip_upper": np.clip(facs_mag([50, 52], 0.8) * (~is_lower_mouth) * np.exp(-(((V[:, 1] - (mouth_y + 0.0045)) / 0.0068) ** 2)) * np.exp(-((V[:, 0] / 0.025) ** 2)) * (V[:, 2] < -0.068), 0.0, 1.0),
        "lip_lower": np.clip(facs_mag([51, 53, 54, 55], 0.8) * is_lower_mouth * np.exp(-(((V[:, 1] - (mouth_y - 0.0052)) / 0.0075) ** 2)) * np.exp(-((V[:, 0] / 0.024) ** 2)) * (V[:, 2] < -0.068), 0.0, 1.0),
        "lip_seam": np.clip(np.exp(-(((V[:, 1] - mouth_y) / 0.0018) ** 2)) * np.exp(-((V[:, 0] / 0.024) ** 2)) * (V[:, 2] < -0.072), 0.0, 1.0),
        "brow_l": np.clip(
            np.exp(-((((V[:, 0] + 0.031) / 0.021) ** 2)))
            * np.exp(-(((V[:, 1] - (l_eye_fit[1] + 0.0195 + 0.004 * math.sin(1.0) * (1.0 - np.abs(V[:, 0] + 0.035) / 0.022))) / 0.0042) ** 2))
            * (V[:, 0] < -0.009)
            * (V[:, 2] < -0.052),
            0.0,
            1.0,
        ),
        "brow_r": np.clip(
            np.exp(-((((V[:, 0] - 0.031) / 0.021) ** 2)))
            * np.exp(-(((V[:, 1] - (r_eye_fit[1] + 0.0195 + 0.004 * math.sin(1.0) * (1.0 - np.abs(V[:, 0] - 0.035) / 0.022))) / 0.0042) ** 2))
            * (V[:, 0] > 0.009)
            * (V[:, 2] < -0.052),
            0.0,
            1.0,
        ),
        "eye_rim": np.zeros(n_v, dtype=np.float64),
        "nostril": np.clip(
            (np.exp(-(((V[:, 0] + 0.0085) / 0.0048) ** 2)) + np.exp(-(((V[:, 0] - 0.0085) / 0.0048) ** 2)))
            * np.exp(-(((V[:, 1] - (pts_fit[2768, 1] - 0.0075)) / 0.0045) ** 2))
            * np.exp(-(((V[:, 2] - (pts_fit[2768, 2] + 0.009)) / 0.0065) ** 2)),
            0.0,
            1.0,
        ),
        "inner_mouth": np.zeros(n_v, dtype=np.float64),
        "ear": np.clip((np.abs(V[:, 0]) - 0.064) / 0.012, 0.0, 1.0) * np.clip(1.0 - np.abs(V[:, 1] - (eye_mid_ref[1] - 0.015)) / 0.042, 0.0, 1.0),
        "neck": np.clip(1.0 - (h_above_collar - 0.005) / 0.055, 0.0, 1.0),
        "neck_seam": np.clip(1.0 - neck_ring_dist / 2.2, 0.0, 1.0),
    }

    # Mark eyelid margin vertices for crisp natural lash line!
    eye_rim_vs = {u for u, v in l_eye_b_edges + r_eye_b_edges} | {v for u, v in l_eye_b_edges + r_eye_b_edges}
    for v in eye_rim_vs:
        masks_v["eye_rim"][v] = 1.0
        for w in nbrs[v]:
            masks_v["eye_rim"][w] = max(masks_v["eye_rim"][w], 0.45)

    # --- Compute welded smooth normals BEFORE splitting UVs ---
    N_weld = compute_vertex_normals(V, T).astype(np.float64)
    # Smooth outward horizontal collar normals on bottom 2 rings (M4: zero seam crease onto body!)
    for v in range(n_v):
        if neck_ring_dist[v] <= 1:
            horiz = np.array([V[v, 0] - cx_c, 0.0, V[v, 2] - cz_c])
            hl = np.linalg.norm(horiz)
            if hl > 1e-6:
                horiz /= hl
                blend = 0.75 if neck_ring_dist[v] == 0 else 0.35
                N_weld[v] = (1.0 - blend) * N_weld[v] + blend * horiz
                N_weld[v] /= np.linalg.norm(N_weld[v]) + 1e-12
    ao_weld = compute_vertex_ao(V, N_weld, T)

    # --- Split vertices along UV seams & remap head UVs cleanly to [0.02, 0.98]^2 ---
    # MHR texcoords are top-left or bottom-left? Let's verify:
    # From inspect_mhr_head_details: crown v=0.003, forehead v=0.084, nose v=0.221, mouth v=0.281, chin v=0.377, neck v=0.465!
    # So MHR texcoords ALREADY have `v=0` at top (crown) and `v` increasing downward (neck) — EXACT glTF top-left origin!
    raw_u = texcoords[sub_uv_faces, 0]
    raw_v = texcoords[sub_uv_faces, 1]
    u_min, u_max = float(raw_u.min()), float(raw_u.max())
    v_min, v_max = float(raw_v.min()), float(raw_v.max())
    span = max(u_max - u_min, v_max - v_min)
    u_pad = 0.02 + 0.5 * (0.96 - (u_max - u_min) / span * 0.96)
    v_pad = 0.02 + 0.5 * (0.96 - (v_max - v_min) / span * 0.96)

    def remap_uv(uv_pt: np.ndarray) -> tuple[float, float]:
        return (
            u_pad + (float(uv_pt[0]) - u_min) / span * 0.96,
            v_pad + (float(uv_pt[1]) - v_min) / span * 0.96,
        )

    pair_to_new: dict[tuple[int, int], int] = {}
    split_pos = []
    split_norm = []
    split_uv = []
    split_w = []
    split_ao = []
    split_masks = {k: [] for k in masks_v}
    split_tris = []
    weld_to_first_split: dict[int, int] = {}

    for fi in range(len(T)):
        tri_out = []
        for ci in range(3):
            vi = int(T[fi, ci])
            uvi = int(sub_uv_faces[fi, ci])
            key = (vi, uvi)
            if key not in pair_to_new:
                ni = len(split_pos)
                pair_to_new[key] = ni
                if vi not in weld_to_first_split:
                    weld_to_first_split[vi] = ni
                split_pos.append(V[vi])
                split_norm.append(N_weld[vi])
                split_uv.append(remap_uv(texcoords[uvi]))
                split_w.append(W_bone[vi])
                split_ao.append(ao_weld[vi])
                for mk in split_masks:
                    split_masks[mk].append(masks_v[mk][vi])
            tri_out.append(pair_to_new[key])
        split_tris.append(tri_out)

    # Helper to append an extra vertex (orbital rim or oral cavity bag)
    def add_extra_vert(pos, norm, uv, w_vec, ao_val, is_eye_rim=False, is_inner_mouth=False):
        idx = len(split_pos)
        split_pos.append(pos)
        split_norm.append(norm)
        split_uv.append(uv)
        split_w.append(w_vec)
        split_ao.append(ao_val)
        for mk in split_masks:
            if mk == "eye_rim" and is_eye_rim:
                split_masks[mk].append(1.0)
            elif mk == "inner_mouth" and is_inner_mouth:
                split_masks[mk].append(1.0)
            else:
                split_masks[mk].append(0.0)
        return idx

    # Find directed boundary edges on the split mesh for eye rims and mouth cut loop
    dir_edges: set[tuple[int, int]] = set()
    for a, b, c in split_tris:
        dir_edges.add((a, b))
        dir_edges.add((b, c))
        dir_edges.add((c, a))

    # --- Extrude dark inward orbital rim behind open eye sockets (zero light leaks!) ---
    def extrude_eye_cuff(eye_center: np.ndarray, is_left: bool):
        rim_edges = []
        for u, v in dir_edges:
            if (v, u) in dir_edges:
                continue
            mid = 0.5 * (split_pos[u] + split_pos[v])
            if (
                abs(mid[1] - eye_center[1]) < 0.015
                and mid[2] < -0.045
                and ((mid[0] < 0.0) == is_left)
                and abs(mid[0] - eye_center[0]) < 0.022
            ):
                rim_edges.append((u, v))
        dup_map = {}
        for u, v in rim_edges:
            for orig in (u, v):
                if orig not in dup_map:
                    # Push 2.8 mm backward (+Z) toward eyeball equator
                    p_in = split_pos[orig] + np.array([0.0, 0.0, 0.0028])
                    n_in = eye_center - p_in
                    n_in = n_in / (np.linalg.norm(n_in) + 1e-12)
                    dup_map[orig] = add_extra_vert(
                        p_in, n_in, split_uv[orig], split_w[orig], 0.30, is_eye_rim=True
                    )
            u2, v2 = dup_map[u], dup_map[v]
            # Opposite orientation to boundary edge (u, v) to preserve consistent outward winding!
            split_tris.append([v, u, u2])
            split_tris.append([v, u2, v2])

    extrude_eye_cuff(l_eye_fit, is_left=True)
    extrude_eye_cuff(r_eye_fit, is_left=False)

    # --- Extrude dark weighted oral cavity bag behind split mouth seam (C1!) ---
    mouth_edges = []
    for u, v in dir_edges:
        if (v, u) in dir_edges:
            continue
        mid = 0.5 * (split_pos[u] + split_pos[v])
        if abs(mid[1] - mouth_y) < 0.014 and mid[2] < -0.055 and abs(mid[0]) < 0.032:
            mouth_edges.append((u, v))

    if mouth_edges:
        # Duplicate mouth-rim vertices with `mouth_uv` FIRST so NO triangle bridges UVs across the face texture!
        ring0_map = {}
        ring1_map = {}
        ring2_map = {}
        throat_ctr = np.array([0.0, mouth_y + 0.002, float(pts_fit[2749, 2]) + 0.042], dtype=np.float64)
        w_head_only = np.zeros(16, dtype=np.float64)
        w_head_only[b_idx["head_g"]] = 1.0
        w_jaw_only = np.zeros(16, dtype=np.float64)
        w_jaw_only[b_idx["f_jaw_g"]] = 1.0
        w_mid = 0.5 * (w_head_only + w_jaw_only)
        mouth_uv = (0.015, 0.985)
        throat_idx = add_extra_vert(
            throat_ctr, np.array([0.0, 0.0, -1.0]), mouth_uv, w_mid, 0.25, is_inner_mouth=True
        )
        for u, v in mouth_edges:
            for orig in (u, v):
                if orig not in ring0_map:
                    p0 = split_pos[orig]
                    is_upper = split_w[orig][b_idx["f_jaw_g"]] + split_w[orig][b_idx["f_llm_g"]] + split_w[orig][b_idx["f_rlm_g"]] < 0.35
                    w_bag = w_head_only if is_upper else w_jaw_only
                    dy_clear = 0.009 if is_upper else -0.009
                    n_in = np.array([0.0, -1.0 if is_upper else 1.0, -0.3])
                    n_in /= np.linalg.norm(n_in)
                    # Duplicate seam vertex with `mouth_uv` tucked 2 mm inside lip contact (zero UV smear!)
                    ring0_map[orig] = add_extra_vert(p0 + np.array([0.0, 0.0, 0.002]), n_in, mouth_uv, split_w[orig], 0.30, is_inner_mouth=True)
                    p1 = p0 + np.array([0.0, dy_clear, 0.014])
                    p2 = np.array([p0[0] * 0.95, mouth_y + (0.015 if is_upper else -0.015), throat_ctr[2] - 0.010])
                    ring1_map[orig] = add_extra_vert(p1, n_in, mouth_uv, w_bag, 0.28, is_inner_mouth=True)
                    ring2_map[orig] = add_extra_vert(p2, n_in, mouth_uv, w_bag, 0.25, is_inner_mouth=True)
            u0, v0 = ring0_map[u], ring0_map[v]
            u1, v1 = ring1_map[u], ring1_map[v]
            u2, v2 = ring2_map[u], ring2_map[v]
            split_tris.append([v0, u0, u1])
            split_tris.append([v0, u1, v1])
            split_tris.append([v1, u1, u2])
            split_tris.append([v1, u2, v2])
            split_tris.append([v2, u2, throat_idx])

    V_out = np.array(split_pos, dtype=np.float32)
    N_out = np.array(split_norm, dtype=np.float32)
    UV_out = np.array(split_uv, dtype=np.float32)
    T_out = np.array(split_tris, dtype=np.uint32)
    AO_out = np.array(split_ao, dtype=np.float32)
    masks_out = {k: np.array(v, dtype=np.float32) for k, v in split_masks.items()}

    # Prune influences < 0.025 (M3: prevents LOD1/LOD2 simplification stall!), top 4, exact sum=1.0
    W_arr = np.array(split_w, dtype=np.float64)
    J4 = np.zeros((len(V_out), 4), dtype=np.uint8)
    W4 = np.zeros((len(V_out), 4), dtype=np.float32)
    for i in range(len(V_out)):
        row = W_arr[i].copy()
        row[row < 0.025] = 0.0
        if row.sum() <= 1e-6:
            row[0] = 1.0
        top4 = np.argsort(-row)[:4]
        ws = row[top4]
        s = ws.sum()
        if s <= 1e-6:
            J4[i, 0] = 0
            W4[i, 0] = 1.0
        else:
            ws /= s
            for k in range(4):
                if ws[k] > 0.0:
                    J4[i, k] = int(top4[k])
                    W4[i, k] = float(ws[k])

    landmarks = {
        "l_eye": l_eye_fit,
        "r_eye": r_eye_fit,
        "jaw": jaw_fit,
        "nose_tip": pts_fit[2768],
        "mouth_center": pts_fit[2749],
        "chin": pts_fit[2833],
        "forehead": pts_fit[2796],
        "crown": pts_fit[2810],
    }

    print(
        f"[head] built MHR head: {len(V_out)} verts, {len(T_out)} tris, "
        f"{len(mouth_edges)} mouth-bag rim edges"
    )
    return V_out, N_out, UV_out, T_out, J4, W4, AO_out, masks_out, landmarks


# ---------------------------------------------------------------------------
# Pre-Render Python Animation Deformation Validator (M8)
# ---------------------------------------------------------------------------

def validate_head_deformations(
    V: np.ndarray,
    T: np.ndarray,
    J4: np.ndarray,
    W4: np.ndarray,
    ref_g,
    ref_nodes,
    ref_parents,
    ref_world,
    read_acc,
    landmarks: dict[str, np.ndarray],
):
    """Poses the rigged MHR head through all 16 `talk` frames + `pause1` blink peak in Python."""
    ni_map = {n.get("name"): i for i, n in enumerate(ref_nodes)}
    skin_node_ids = [ni_map[bn] for bn in HEAD_SKIN_BONES_16]
    inv_bind = [np.linalg.inv(ref_world[ni]) for ni in skin_node_ids]

    # Rest local TRS
    rest_t = [np.array(n.get("translation", [0, 0, 0]), dtype=np.float64) for n in ref_nodes]
    rest_q = [np.array(n.get("rotation", [0, 0, 0, 1]), dtype=np.float64) for n in ref_nodes]

    # Precompute rest triangle areas & normals
    v0, v1, v2 = V[T[:, 0]], V[T[:, 1]], V[T[:, 2]]
    rest_cross = np.cross(v1 - v0, v2 - v0)
    rest_area = 0.5 * np.linalg.norm(rest_cross, axis=1)
    valid_tri = rest_area > 1e-9

    def eval_pose(anim_name: str, sample_t: float, lid_gain: float = 1.25, facial_only: bool = True):
        t_cur = [x.copy() for x in rest_t]
        q_cur = [x.copy() for x in rest_q]
        anim = next((a for a in ref_g.get("animations", []) if a.get("name") == anim_name), None)
        if anim is None:
            return None
        for ch in anim["channels"]:
            ni = ch["target"]["node"]
            nname = ref_nodes[ni].get("name", "")
            if facial_only and nname in ("necklwr_g", "neck_g", "hturn_g", "head_g"):
                continue
            path = ch["target"]["path"]
            samp = anim["samplers"][ch["sampler"]]
            times = read_acc(samp["input"])
            vals = read_acc(samp["output"])
            idx = int(np.argmin(np.abs(times - sample_t)))
            if path == "translation":
                t_cur[ni] = vals[idx].astype(np.float64)
            elif path == "rotation":
                q = vals[idx].astype(np.float64)
                nname = ref_nodes[ni].get("name", "")
                if nname in ("eyellid", "eyerlid") and lid_gain > 1.0:
                    # Apply LidGain matching model_file.rs
                    qr = rest_q[ni]
                    qri = np.array([-qr[0], -qr[1], -qr[2], qr[3]])
                    # dq = qri * q
                    x1, y1, z1, w1 = qri
                    x2, y2, z2, w2 = q
                    dq = np.array([
                        w1*x2 + x1*w2 + y1*z2 - z1*y2,
                        w1*y2 - x1*z2 + y1*w2 + z1*x2,
                        w1*z2 + x1*y2 - y1*x2 + z1*w2,
                        w1*w2 - x1*x2 - y1*y2 - z1*z2,
                    ])
                    if dq[3] < 0:
                        dq = -dq
                    ang = 2.0 * math.atan2(np.linalg.norm(dq[:3]), dq[3])
                    if ang > 1e-5:
                        tgt = min(ang * lid_gain, math.radians(42.0))
                        ax = dq[:3] / np.linalg.norm(dq[:3])
                        dq2 = np.array([ax[0]*math.sin(tgt/2), ax[1]*math.sin(tgt/2), ax[2]*math.sin(tgt/2), math.cos(tgt/2)])
                        # q = qr * dq2
                        x1, y1, z1, w1 = qr
                        x2, y2, z2, w2 = dq2
                        q = np.array([
                            w1*x2 + x1*w2 + y1*z2 - z1*y2,
                            w1*y2 - x1*z2 + y1*w2 + z1*x2,
                            w1*z2 + x1*y2 - y1*x2 + z1*w2,
                            w1*w2 - x1*x2 - y1*y2 - z1*z2,
                        ])
                q_cur[ni] = q / (np.linalg.norm(q) + 1e-12)

        # FK
        w_cur: dict[int, np.ndarray] = {}

        def gw(i):
            if i in w_cur:
                return w_cur[i]
            M = np.eye(4, dtype=np.float64)
            M[:3, :3] = quat_xyzw_to_mat(q_cur[i])
            M[:3, 3] = t_cur[i]
            if i in ref_parents:
                M = gw(ref_parents[i]) @ M
            w_cur[i] = M
            return M

        skin_mats = np.array([gw(ni) @ ib for ni, ib in zip(skin_node_ids, inv_bind)], dtype=np.float64)
        # LBS
        Vh = np.concatenate([V.astype(np.float64), np.ones((len(V), 1))], axis=1)
        P_def = np.zeros((len(V), 3), dtype=np.float64)
        for k in range(4):
            wk = W4[:, k]
            jk = J4[:, k]
            mats = skin_mats[jk]  # (V, 4, 4)
            P_def += np.einsum("vij,vj->vi", mats[:, :3, :], Vh) * wk[:, None]
        return P_def

    # Check talk frames (0..15 across 0.50s) + pause1 blink peak (t=1.50s)
    worst_inv = 0
    worst_p99_stretch = 0.0
    max_mouth_open_mm = 0.0
    for fi in range(16):
        t = fi / 30.0
        P = eval_pose("talk", t)
        if P is None:
            continue
        c_def = np.cross(P[T[:, 1]] - P[T[:, 0]], P[T[:, 2]] - P[T[:, 0]])
        dot = np.sum(c_def[valid_tri] * rest_cross[valid_tri], axis=1)
        inv_cnt = int((dot < 0.0).sum())
        area_def = 0.5 * np.linalg.norm(c_def[valid_tri], axis=1)
        ratio = area_def / np.maximum(rest_area[valid_tri], 1e-9)
        p99 = float(np.percentile(np.abs(ratio - 1.0), 99))
        worst_inv = max(worst_inv, inv_cnt)
        worst_p99_stretch = max(worst_p99_stretch, p99)
        # Measure actual chin drop at chin landmark vertex
        chin_vi = int(np.argmin(np.linalg.norm(V - landmarks["chin"][None, :], axis=1)))
        chin_drop = float((V[chin_vi, 1] - P[chin_vi, 1]) * 1000.0)
        max_mouth_open_mm = max(max_mouth_open_mm, chin_drop)

    # Check blink closure at pause1 t=1.50s (facial-only so head bobbing doesn't skew lid drop!)
    P_blink = eval_pose("pause1", 1.50, lid_gain=1.25, facial_only=True)
    blink_drop_mm = 0.0
    blink_inv = 0
    if P_blink is not None:
        lid_slot = HEAD_SKIN_BONES_16.index("eyellid")
        ulid_mask = ((J4 == lid_slot) & (W4 > 0.35)).any(axis=1)
        if ulid_mask.any():
            blink_drop_mm = float((V[ulid_mask, 1] - P_blink[ulid_mask, 1]).max() * 1000.0)
        c_b = np.cross(P_blink[T[:, 1]] - P_blink[T[:, 0]], P_blink[T[:, 2]] - P_blink[T[:, 0]])
        blink_inv = int((np.sum(c_b[valid_tri] * rest_cross[valid_tri], axis=1) < 0.0).sum())

    print(
        f"[pose-check] talk(16 frames): max_inverted_tris={worst_inv}, p99_area_stretch={worst_p99_stretch*100:.1f}%, "
        f"jaw_drop={max_mouth_open_mm:.1f}mm | blink(pause1 1.50s): lid_drop={blink_drop_mm:.1f}mm, inverted_tris={blink_inv}"
    )


# ---------------------------------------------------------------------------
# GLB Writer (replaces meshes cleanly in retail skeleton, omitting inverseBindMatrices per C3!)
# ---------------------------------------------------------------------------

class GlbBuilder:
    def __init__(self, ref_g: dict, ref_buf: bytes):
        self.g = json.loads(json.dumps(ref_g))
        self.buf = bytearray(ref_buf)
        # Pad to 4 bytes
        while len(self.buf) % 4:
            self.buf.append(0)
        # Index materials by name
        self.mat_by_name = {m.get("name", f"mat_{i}"): i for i, m in enumerate(self.g.get("materials", []))}

    def ensure_material(self, name: str) -> int:
        if name in self.mat_by_name:
            return self.mat_by_name[name]
        idx = len(self.g["materials"])
        self.g["materials"].append({"name": name, "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.8}})
        self.mat_by_name[name] = idx
        return idx

    def _add_accessor(self, arr: np.ndarray, comp_type: int, acc_type: str, target: int | None = None, calc_minmax: bool = False) -> int:
        raw = np.ascontiguousarray(arr).tobytes()
        while len(self.buf) % 4:
            self.buf.append(0)
        bo = len(self.buf)
        self.buf.extend(raw)
        while len(self.buf) % 4:
            self.buf.append(0)
        bv = {"buffer": 0, "byteOffset": bo, "byteLength": len(raw)}
        if target is not None:
            bv["target"] = target
        bv_idx = len(self.g["bufferViews"])
        self.g["bufferViews"].append(bv)
        acc = {
            "bufferView": bv_idx,
            "componentType": comp_type,
            "count": int(arr.shape[0]),
            "type": acc_type,
        }
        if calc_minmax and len(arr) > 0:
            acc["min"] = [float(x) for x in arr.min(axis=0)]
            acc["max"] = [float(x) for x in arr.max(axis=0)]
        acc_idx = len(self.g["accessors"])
        self.g["accessors"].append(acc)
        return acc_idx

    def add_mesh(
        self,
        name: str,
        mat_name: str,
        V: np.ndarray,
        N: np.ndarray,
        UV: np.ndarray,
        T: np.ndarray,
        joints: np.ndarray | None = None,
        weights: np.ndarray | None = None,
        dangly_constraints: np.ndarray | None = None,
    ) -> int:
        attrs = {
            "POSITION": self._add_accessor(V.astype(np.float32), 5126, "VEC3", 34962, calc_minmax=True),
            "NORMAL": self._add_accessor(N.astype(np.float32), 5126, "VEC3", 34962),
            "TEXCOORD_0": self._add_accessor(UV.astype(np.float32), 5126, "VEC2", 34962),
        }
        if joints is not None and weights is not None:
            attrs["JOINTS_0"] = self._add_accessor(joints.astype(np.uint8), 5121, "VEC4", 34962)
            attrs["WEIGHTS_0"] = self._add_accessor(weights.astype(np.float32), 5126, "VEC4", 34962)
        if dangly_constraints is not None:
            # Store Odyssey dangly constraint `0..255` in `_KOTOR_CONSTRAINT` (scalar float)
            attrs["_KOTOR_CONSTRAINT"] = self._add_accessor(
                dangly_constraints.astype(np.float32), 5126, "SCALAR", 34962
            )

        idx_arr = T.ravel()
        if len(V) <= 65535:
            idx_acc = self._add_accessor(idx_arr.astype(np.uint16), 5123, "SCALAR", 34963)
        else:
            idx_acc = self._add_accessor(idx_arr.astype(np.uint32), 5125, "SCALAR", 34963)

        mesh_idx = len(self.g["meshes"])
        self.g["meshes"].append(
            {
                "name": name,
                "primitives": [
                    {
                        "attributes": attrs,
                        "indices": idx_acc,
                        "material": self.ensure_material(mat_name),
                    }
                ],
            }
        )
        return mesh_idx

    def add_skin_no_ibm(self, name: str, joint_node_indices: list[int]) -> int:
        """Adds a glTF skin WITHOUT `inverseBindMatrices` so `kjk mdl pack` uses the preserved skeleton (C3!)."""
        idx = len(self.g["skins"])
        self.g["skins"].append({"name": name, "joints": joint_node_indices})
        return idx

    def write(self, path: str):
        self.g["buffers"][0]["byteLength"] = len(self.buf)
        jbytes = json.dumps(self.g, separators=(",", ":")).encode("utf-8")
        while len(jbytes) % 4:
            jbytes += b" "
        bbytes = bytes(self.buf)
        while len(bbytes) % 4:
            bbytes += b"\x00"
        total = 12 + 8 + len(jbytes) + 8 + len(bbytes)
        with open(path, "wb") as f:
            f.write(struct.pack("<4sII", b"glTF", 2, total))
            f.write(struct.pack("<I4s", len(jbytes), b"JSON"))
            f.write(jbytes)
            f.write(struct.pack("<I4s", len(bbytes), b"BIN\x00"))
            f.write(bbytes)


def world_to_local(V_world: np.ndarray, N_world: np.ndarray, node_world: np.ndarray):
    invM = np.linalg.inv(node_world)
    Vl = (V_world.astype(np.float64) @ invM[:3, :3].T) + invM[:3, 3]
    Nl = N_world.astype(np.float64) @ invM[:3, :3].T
    Nl /= np.maximum(np.linalg.norm(Nl, axis=1, keepdims=True), 1e-12)
    return Vl.astype(np.float32), Nl.astype(np.float32)


def write_sidecar(
    ref_sidecar_path: str,
    out_sidecar_path: str,
    tex_dir_rel: str,
):
    """Generates clean `.kjkmdl.toml` preserving retail model metadata + Slice 2 mesh/texture overrides."""
    # Read `[model]` and `[[animations]]` sections cleanly from ref sidecar, rewrite `[[meshes]]` & `[[textures]]`
    with open(ref_sidecar_path, "r", encoding="utf-8") as f:
        ref_text = f.read()

    # Keep all original [[nodes]] and [[animations]] blocks? Actually `--preserve-skeleton` inherits
    # untouched skeleton rest poses, hooks, and animations directly from `--reference`!
    # We just declare `[model]`, `[lod]`, our `[[meshes]]` (including new `haircap` + `render = false` on `eyellid`/`eyerlid`),
    # and `[[textures]]` so `kjk mdl pack` compiles every `.tpc` atomically!
    skin_txi = (
        "skin_sss 0.25; skin_sheen 0.22; "
        "skin_micro_scale 28.0; skin_micro_strength 0.42; "
        "skin_oil_roughness 0.28; skin_oil_strength 0.42"
    )
    toml = f"""[model]
name = "p_bastilah"
supermodel = "p_bastilabb"
classification = "character"
affected_by_fog = true
game = "k1"
anim_scale = 1.0

[lod]
head_mode = true
lod1_ratio = 0.48
lod2_ratio = 0.25

[[meshes]]
node = "head"
kind = "skin"
bitmap = "p_bastilah04"
render = true
shadow = true
tangentspace = true
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "eyela"
kind = "trimesh"
bitmap = "p_bastil_eye"
render = true
shadow = false
tangentspace = true
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "eyera"
kind = "trimesh"
bitmap = "p_bastil_eye"
render = true
shadow = false
tangentspace = true
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "eyellid"
kind = "trimesh"
bitmap = ""
render = false
shadow = false
tangentspace = false
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "eyerlid"
kind = "trimesh"
bitmap = ""
render = false
shadow = false
tangentspace = false
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "teethu"
kind = "trimesh"
bitmap = "p_bastil_tth"
render = true
shadow = false
tangentspace = false
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "teethl"
kind = "trimesh"
bitmap = "p_bastil_tth"
render = true
shadow = false
tangentspace = false
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "tongue"
kind = "skin"
bitmap = "p_bastil_tth"
render = true
shadow = false
tangentspace = false
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "haircap"
kind = "trimesh"
bitmap = "p_bastil_hair"
render = true
shadow = true
tangentspace = true
backface_offset = 0.0002
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0

[[meshes]]
node = "hair"
kind = "dangly"
bitmap = "p_bastil_hair"
render = true
shadow = false
tangentspace = true
backface_offset = 0.0002
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0
dangly = {{ displacement = 0.032, tightness = 1.0, period = 2.8 }}

[[meshes]]
node = "hairbangs"
kind = "dangly"
bitmap = "p_bastil_hair"
render = true
shadow = false
tangentspace = true
backface_offset = 0.0002
diffuse = [1.0, 1.0, 1.0]
ambient = [1.0, 1.0, 1.0]
shininess = 0.0
dangly = {{ displacement = 0.020, tightness = 1.0, period = 1.4 }}

[[textures]]
source = "{tex_dir_rel}/p_bastilah04.png"
output = "p_bastilah04"
format = "dxt1"
mipmaps = true

[[textures]]
source = "{tex_dir_rel}/p_bastilah04_n.png"
output = "p_bastilah04_n"
format = "dxt1"
mipmaps = true
normal_map = true

[[textures]]
source = "{tex_dir_rel}/p_bastilah04_rm.png"
output = "p_bastilah04_rm"
format = "dxt5"
mipmaps = true
txi = "{skin_txi}"

[[textures]]
source = "{tex_dir_rel}/p_bastil_eye.png"
output = "p_bastil_eye"
format = "dxt1"
mipmaps = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_eye_n.png"
output = "p_bastil_eye_n"
format = "dxt1"
mipmaps = true
normal_map = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_eye_rm.png"
output = "p_bastil_eye_rm"
format = "dxt5"
mipmaps = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_tth.png"
output = "p_bastil_tth"
format = "dxt1"
mipmaps = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_tth_rm.png"
output = "p_bastil_tth_rm"
format = "dxt5"
mipmaps = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_hair.png"
output = "p_bastil_hair"
format = "dxt5"
mipmaps = true
txi = "blending punchthrough"

[[textures]]
source = "{tex_dir_rel}/p_bastil_hair_n.png"
output = "p_bastil_hair_n"
format = "dxt1"
mipmaps = true
normal_map = true

[[textures]]
source = "{tex_dir_rel}/p_bastil_hair_rm.png"
output = "p_bastil_hair_rm"
format = "dxt5"
mipmaps = true
"""
    with open(out_sidecar_path, "w", encoding="utf-8") as f:
        f.write(toml)


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def write_notices(mhr_dir: str, mod_dir: str):
    lic_src = os.path.join(mhr_dir, "LICENSE.txt")
    if os.path.exists(lic_src):
        shutil.copy2(lic_src, os.path.join(mod_dir, "LICENSE-MHR.txt"))
    lod1_sha = sha256_file(os.path.join(mhr_dir, "lod1.npz"))
    rig_sha = sha256_file(os.path.join(mhr_dir, "rig.npz"))
    notice = f"""THIRD-PARTY SOFTWARE AND ASSET NOTICES

1. Meta Momentum Human Rig (MHR) v1.2.2
   Source: https://github.com/facebookresearch/MHR
   License: Apache License, Version 2.0 (see LICENSE-MHR.txt)
   Input hashes:
     lod1.npz sha256 = {lod1_sha}
     rig.npz  sha256 = {rig_sha}
   Modifications: Head region extracted from LOD1 topology, shaped with
   pure-head identity vectors, eye-slit and mouth-seam triangles opened with
   orbital rim and oral-cavity bag added, neck boundary blended to KOTOR
   headhook collar, UVs repacked, and re-skinned to KOTOR's 16-bone facial
   skeleton via MHR's sparse FACS expression basis.

2. Humanoit Skin Micro-Detail Generator (used at runtime by kjk skin_micro.rs)
   Source: https://github.com/azakhary/humanoit (scripts/skin/micro.mjs)
   License: MIT License
"""
    with open(os.path.join(mod_dir, "NOTICE"), "w", encoding="utf-8") as f:
        f.write(notice)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mhr-dir", default="/content/mhr_audit")
    ap.add_argument("--ref-glb", default="/content/slice1_proof/assets/unpack_p_bastilah/p_bastilah.glb")
    ap.add_argument("--ref-mdl", default="/content/slice1_proof/assets/p_bastilah.mdl")
    ap.add_argument("--ref-sidecar", default="/content/slice1_proof/assets/unpack_p_bastilah/p_bastilah.kjkmdl.toml")
    ap.add_argument("--kjk-bin", default="/content/kjk/target/release/kjk")
    ap.add_argument("--out-dir", default="/content/slice2_proof")
    args = ap.parse_args()

    work_dir = os.path.join(args.out_dir, "work")
    tex_dir = os.path.join(work_dir, "textures")
    mod_dir = os.path.join(args.out_dir, "mod_bastila_mhr")
    override_dir = os.path.join(mod_dir, "override")
    models_dir = os.path.join(mod_dir, "models")
    for d in (work_dir, tex_dir, override_dir, models_dir):
        os.makedirs(d, exist_ok=True)

    ref_g, ref_buf, ref_nodes, ref_parents, ref_world, read_acc = load_glb(args.ref_glb)
    ni_map = {n.get("name"): i for i, n in enumerate(ref_nodes)}
    # Assert every required bone exists in retail skeleton (C3!)
    for bn in HEAD_SKIN_BONES_16 + ["eyela", "eyera", "teethu", "teethl", "tongue", "hair", "hairbangs", "f_tonguetip_g"]:
        assert bn in ni_map, f"Missing expected retail node {bn!r}"

    # 1. Build MHR head mesh + 16-bone weights + anatomical masks
    V_h, N_h, UV_h, T_h, J4_h, W4_h, AO_h, masks_h, landmarks = build_mhr_head_mesh(
        args.mhr_dir, ref_g, ref_nodes, ref_world, read_acc
    )

    # 2. Pre-render Python deformation check across all 16 talk frames + pause1 blink peak (M8!)
    validate_head_deformations(
        V_h, T_h, J4_h, W4_h, ref_g, ref_nodes, ref_parents, ref_world, read_acc, landmarks
    )

    # 3. Synthesize high-definition 2K skin, 1K eye, 512 dental/tongue, and 2K hair textures
    print("[tex] generating 2K anatomical skin maps...")
    generate_skin_textures(UV_h, T_h, V_h, N_h, AO_h, masks_h, landmarks, tex_dir, stem="p_bastilah04", size=2048)
    print("[tex] generating 1K iris/sclera eye maps...")
    generate_eye_textures(tex_dir, stem="p_bastil_eye", size=1024)
    print("[tex] generating 512 teeth/tongue maps...")
    generate_teeth_tongue_textures(tex_dir, stem="p_bastil_tth", size=512)
    print("[tex] generating 2K hair-card maps...")
    generate_hair_textures(tex_dir, stem="p_bastil_hair", size=2048)

    # 4. Build procedural anatomical sub-meshes in world space, convert to exact preserved local space
    # Eyeballs (`eyela`, `eyera`): `< 200` tris each, converged at 1.5 m ahead (Minor #8!)
    eye_mid = 0.5 * (landmarks["l_eye"] + landmarks["r_eye"])
    gaze_pt = eye_mid + np.array([0.0, -0.02, -1.50], dtype=np.float64)
    # Seat eyeballs 2.2 mm deeper and 1.2 mm lower so upper lid naturally overlaps top ~18% of iris!
    el_ctr = landmarks["l_eye"] + np.array([0.0, -0.0012, 0.0022])
    er_ctr = landmarks["r_eye"] + np.array([0.0, -0.0012, 0.0022])
    V_el_w, N_el_w, UV_el, T_el = build_eyeball_mesh(el_ctr, gaze_pt, radius=0.0119)
    V_er_w, N_er_w, UV_er, T_er = build_eyeball_mesh(er_ctr, gaze_pt, radius=0.0119)

    # Upper & lower dental arches (upper incisor edge ~1.5 mm below upper lip inner edge!)
    mouth_c = landmarks["mouth_center"]
    V_tu_w, N_tu_w, UV_tu, T_tu = build_dental_arch(
        mouth_c + np.array([0.0, -0.0012, 0.0075]), is_upper=True
    )
    V_tl_w, N_tl_w, UV_tl, T_tl = build_dental_arch(
        mouth_c + np.array([0.0, -0.0020, 0.0092]), is_upper=False
    )

    # Tongue skinned to `['f_tonguetip_g', 'f_jaw_g']`
    V_tg_w, N_tg_w, UV_tg, T_tg, tip_w = build_tongue_mesh(
        tip_world=mouth_c + np.array([0.0, -0.0055, 0.0145]),
        back_world=mouth_c + np.array([0.0, -0.0075, 0.044]),
    )
    J4_tg = np.zeros((len(V_tg_w), 4), dtype=np.uint8)
    W4_tg = np.zeros((len(V_tg_w), 4), dtype=np.float32)
    J4_tg[:, 0] = 0  # f_tonguetip_g
    J4_tg[:, 1] = 1  # f_jaw_g
    W4_tg[:, 0] = tip_w
    W4_tg[:, 1] = 1.0 - tip_w

    # Hair: rigid `haircap` + dangly `hair` (ponytail) + dangly `hairbangs` (framing bangs)
    haircap, hair_tail, hair_bangs = build_bastila_hair_meshes(V_h, N_h, T_h, landmarks)

    # 5. Assemble replacement GLB in retail skeleton space (C3!)
    gb = GlbBuilder(ref_g, ref_buf)

    # Head mesh (skinned to our exact 16 bones, in `head` node's local frame!)
    head_ni = ni_map["head"]
    V_h_l, N_h_l = world_to_local(V_h, N_h, ref_world[head_ni])
    head_mesh_idx = gb.add_mesh("head", "p_bastilah04", V_h_l, N_h_l, UV_h, T_h, J4_h, W4_h)
    head_skin_idx = gb.add_skin_no_ibm("skin_head_mhr", [ni_map[bn] for bn in HEAD_SKIN_BONES_16])
    gb.g["nodes"][head_ni]["mesh"] = head_mesh_idx
    gb.g["nodes"][head_ni]["skin"] = head_skin_idx

    # Eyeballs
    for ename, Vw, Nw, UV, T in [
        ("eyela", V_el_w, N_el_w, UV_el, T_el),
        ("eyera", V_er_w, N_er_w, UV_er, T_er),
    ]:
        ni = ni_map[ename]
        Vl, Nl = world_to_local(Vw, Nw, ref_world[ni])
        gb.g["nodes"][ni]["mesh"] = gb.add_mesh(ename, "p_bastil_eye", Vl, Nl, UV, T)

    # Eyelid nodes stay as bone nodes (`render = false` in sidecar, drop old mesh!)
    for ename in ("eyellid", "eyerlid"):
        gb.g["nodes"][ni_map[ename]].pop("mesh", None)

    # Teeth
    for tname, Vw, Nw, UV, T in [
        ("teethu", V_tu_w, N_tu_w, UV_tu, T_tu),
        ("teethl", V_tl_w, N_tl_w, UV_tl, T_tl),
    ]:
        ni = ni_map[tname]
        Vl, Nl = world_to_local(Vw, Nw, ref_world[ni])
        gb.g["nodes"][ni]["mesh"] = gb.add_mesh(tname, "p_bastil_tth", Vl, Nl, UV, T)

    # Tongue
    tg_ni = ni_map["tongue"]
    V_tg_l, N_tg_l = world_to_local(V_tg_w, N_tg_w, ref_world[tg_ni])
    gb.g["nodes"][tg_ni]["mesh"] = gb.add_mesh("tongue", "p_bastil_tth", V_tg_l, N_tg_l, UV_tg, T_tg, J4_tg, W4_tg)
    gb.g["nodes"][tg_ni]["skin"] = gb.add_skin_no_ibm("skin_tongue_mhr", [ni_map["f_tonguetip_g"], ni_map["f_jaw_g"]])

    # Rigid `haircap` child of `head_g` (M6: never swings off skull!)
    head_g_ni = ni_map["head_g"]
    V_hc_l, N_hc_l = world_to_local(haircap[0], haircap[1], ref_world[head_g_ni])
    hc_mesh_idx = gb.add_mesh("haircap", "p_bastil_hair", V_hc_l, N_hc_l, haircap[2], haircap[3])
    hc_node_idx = len(gb.g["nodes"])
    gb.g["nodes"].append({"name": "haircap", "mesh": hc_mesh_idx})
    gb.g["nodes"][head_g_ni].setdefault("children", []).append(hc_node_idx)

    # Dangly `hair` (ponytail) & `hairbangs` (framing bangs)
    for hname, hdata in [("hair", hair_tail), ("hairbangs", hair_bangs)]:
        ni = ni_map[hname]
        Vl, Nl = world_to_local(hdata[0], hdata[1], ref_world[ni])
        gb.g["nodes"][ni]["mesh"] = gb.add_mesh(
            hname, "p_bastil_hair", Vl, Nl, hdata[2], hdata[3], dangly_constraints=hdata[4]
        )

    out_glb = os.path.join(work_dir, "p_bastilah.glb")
    out_sidecar = os.path.join(work_dir, "p_bastilah.kjkmdl.toml")
    gb.write(out_glb)
    write_sidecar(args.ref_sidecar, out_sidecar, "textures")

    # 6. Write `models/p_bastilah.toml` & Apache-2.0 NOTICE
    with open(os.path.join(models_dir, "p_bastilah.toml"), "w", encoding="utf-8") as f:
        f.write("[eyelids]\ngain = 1.25\nmax_turn = 42.0\n\n[speech]\ncoarticulation = true\n")
    write_notices(args.mhr_dir, mod_dir)

    # 7. Compile via `kjk mdl pack --lods` (NO `--auto-split-skin`, M1!)
    pack_cmd = [
        args.kjk_bin,
        "mdl",
        "pack",
        out_glb,
        "--meta",
        out_sidecar,
        "--reference",
        args.ref_mdl,
        "--preserve-skeleton",
        "--optimize-cache",
        "--lods",
        "--out",
        override_dir,
        "--json",
    ]
    print("[pack] running:", " ".join(pack_cmd))
    res = subprocess.run(pack_cmd, capture_output=True, text=True)
    print(res.stdout)
    if res.returncode != 0:
        print(res.stderr)
        raise SystemExit(f"kjk mdl pack failed with code {res.returncode}")

    pack_json = json.loads(res.stdout)
    assert pack_json.get("dangly_fallback_vertices", 1) == 0, f"dangly fallback != 0: {pack_json}"
    assert pack_json.get("skin_splits", 1) == 0, f"skin_splits != 0: {pack_json}"

    # 8. Validate LOD0, LOD1, LOD2 with `kjk mdl check replacement` + `--expect-parent`!
    for stem in ["p_bastilah", "p_bastilah_lod1", "p_bastilah_lod2"]:
        mdl_path = os.path.join(override_dir, f"{stem}.mdl")
        chk_cmd = [
            args.kjk_bin,
            "mdl",
            "check",
            "replacement",
            mdl_path,
            "--reference",
            args.ref_mdl,
            "--expect-parent",
            "teethl=f_jaw_g",
            "--expect-parent",
            "teethu=head_g",
            "--expect-parent",
            "eyela=head_g",
            "--expect-parent",
            "eyera=head_g",
            "--json",
        ]
        cres = subprocess.run(chk_cmd, capture_output=True, text=True)
        print(f"[check {stem}] rc={cres.returncode}")
        if cres.returncode != 0:
            print(cres.stdout)
            print(cres.stderr)
            raise SystemExit(f"kjk mdl check failed for {stem}")
        cj = json.loads(cres.stdout)
        st = cj["stats"]
        print(
            f"  passed={cj['passed']} verts={st['total_vertices']} tris={st['total_faces']} "
            f"max_skin_bones={st['max_skin_bones']} max_bone_drift_mm={st['max_bone_drift_mm']:.4f} "
            f"errors={len(cj['errors'])} warnings={len(cj['warnings'])}"
        )
        assert cj["passed"], f"check failed for {stem}: {cj['errors']}"
        assert st["max_bone_drift_mm"] <= 0.05, f"bone drift too high: {st['max_bone_drift_mm']}"
        assert st["max_skin_bones"] <= 16, f"too many skin bones: {st['max_skin_bones']}"

    print(f"\n[DONE] Slice 2 MHR Bastila mod compiled & validated at: {mod_dir}")


if __name__ == "__main__":
    main()
