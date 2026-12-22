"""Builds 2048x1024 teeth, gums, and tongue PBR textures mapped directly to GNM Head v4 UVs.

UV layout (v points up, image top is v = 1):
  - Left half  (u in [0.0, 0.5]): GNM teeth and gums tile (u_gnm * 0.5).
  - Right half (u in [0.5, 1.0]): GNM tongue tile (0.5 + u_gnm * 0.5).

Outputs in work_mpfb/hero/textures/shared/:
  - teeth_color.png  (RGB, natural ivory enamel, moist veined pink gums, bumpy pink-red tongue)
  - teeth_normal.png (RGB, OpenGL tangent-space normal map)
  - teeth_rough.png  (8-bit grayscale roughness map)

Run:
  python tools/hero_human/textures/details/build_teeth.py
"""
from __future__ import annotations

import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage
from scipy.sparse import csr_matrix
from scipy.sparse.csgraph import connected_components
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import common as c  # noqa: E402

from detail_utils import (
    CHECKS_DIR,
    SHARED_DIR,
    ensure_dirs,
    height_to_opengl_normal,
    make_contact_sheet,
    save_gray8_png,
    save_rgb_png,
)

W, H = 2048, 1024


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def value_noise_3d(pts: np.ndarray, scale: float, seed: int) -> np.ndarray:
    """Fast smooth trilinear 3D value noise evaluated at (N, 3) points."""
    p = pts * scale
    i0 = np.floor(p).astype(np.int64)
    f = p - i0
    f = f * f * (3.0 - 2.0 * f)

    def h3(ix, iy, iz):
        n = (
            ix * 374761393
            + iy * 668265263
            + iz * 2147483647
            + seed * 1274126177
        )
        n = (n ^ (n >> 13)) * 1274126177
        n = n ^ (n >> 16)
        return (n & 0xFFFF).astype(np.float32) / 65535.0

    ix, iy, iz = i0[..., 0], i0[..., 1], i0[..., 2]
    fx, fy, fz = f[..., 0], f[..., 1], f[..., 2]
    c000 = h3(ix, iy, iz)
    c100 = h3(ix + 1, iy, iz)
    c010 = h3(ix, iy + 1, iz)
    c110 = h3(ix + 1, iy + 1, iz)
    c001 = h3(ix, iy, iz + 1)
    c101 = h3(ix + 1, iy, iz + 1)
    c011 = h3(ix, iy + 1, iz + 1)
    c111 = h3(ix + 1, iy + 1, iz + 1)

    c00 = c000 * (1.0 - fx) + c100 * fx
    c10 = c010 * (1.0 - fx) + c110 * fx
    c01 = c001 * (1.0 - fx) + c101 * fx
    c11 = c011 * (1.0 - fx) + c111 * fx
    c0 = c00 * (1.0 - fy) + c10 * fy
    c1 = c01 * (1.0 - fy) + c11 * fy
    return (c0 * (1.0 - fz) + c1 * fz).astype(np.float32)


def worley_bumps_3d(pts: np.ndarray, freq: float, seed: int) -> tuple[np.ndarray, np.ndarray]:
    """Fast 3D cellular bump field (F1 distance and cell ID hash) for tongue papillae."""
    p = pts * freq
    cell = np.floor(p).astype(np.int64)
    frac = p - cell

    best_d2 = np.full(p.shape[:-1], 1e9, dtype=np.float32)
    best_id = np.zeros(p.shape[:-1], dtype=np.float32)

    def hash3(ix, iy, iz, salt):
        n = ix * 374761393 + iy * 668265263 + iz * 2147483647 + (seed + salt) * 1597334677
        n = (n ^ (n >> 13)) * 1274126177
        n = n ^ (n >> 16)
        return (n & 0xFFFF).astype(np.float32) / 65535.0

    for dx in (-1, 0, 1):
        for dy in (-1, 0, 1):
            for dz in (-1, 0, 1):
                cx = cell[..., 0] + dx
                cy = cell[..., 1] + dy
                cz = cell[..., 2] + dz
                jx = dx + 0.15 + 0.70 * hash3(cx, cy, cz, 1) - frac[..., 0]
                jy = dy + 0.15 + 0.70 * hash3(cx, cy, cz, 2) - frac[..., 1]
                jz = dz + 0.15 + 0.70 * hash3(cx, cy, cz, 3) - frac[..., 2]
                d2 = jx * jx + jy * jy + jz * jz
                better = d2 < best_d2
                best_d2 = np.where(better, d2, best_d2)
                cid = hash3(cx, cy, cz, 4)
                best_id = np.where(better, cid, best_id)

    return np.sqrt(best_d2), best_id


def compute_vertex_attributes(g) -> dict[str, np.ndarray]:
    """Compute exact 3D geometric features for every GNM mouth vertex."""
    v = g.template.astype(np.float64)
    n_v = len(v)
    normals = c.smooth_normals(v, g.triangles).astype(np.float32)

    m_teeth = g.group("teeth")
    m_gums = g.group("gums")
    m_tongue = g.group("tongue")
    m_upper = g.group("upper_teeth_and_gums")
    m_gumline = m_teeth & m_gums

    # Distance to the gumline (cervical margin where teeth meet gums)
    gumline_pts = v[m_gumline]
    tree_gumline = cKDTree(gumline_pts)
    d_gum_all, _ = tree_gumline.query(v)
    d_gum_mm = (d_gum_all * 1000.0).astype(np.float32)

    # Identify individual tooth connected components using teeth-only edges (excluding gum-only vertices)
    # Remove edges that go solely through gums so each tooth is its own component!
    teeth_only_v = m_teeth & ~m_gums
    q_teeth = m_teeth[g.quads].all(axis=1)
    edges_a = []
    edges_b = []
    for a, b, c_i, d in g.quads[q_teeth]:
        for u_i, v_i in ((a, b), (b, c_i), (c_i, d), (d, a)):
            if teeth_only_v[u_i] or teeth_only_v[v_i]:
                edges_a.append(u_i)
                edges_b.append(v_i)
    adj = csr_matrix(
        (np.ones(len(edges_a), dtype=np.int8), (edges_a, edges_b)),
        shape=(n_v, n_v),
    )
    adj = adj + adj.T
    n_comp, labels = connected_components(adj, directed=False)

    # Filter to real tooth components (size >= 15 vertices)
    tooth_id = np.full(n_v, -1, dtype=np.int32)
    t_crown = np.zeros(n_v, dtype=np.float32)
    d_neighbor_mm = np.full(n_v, 10.0, dtype=np.float32)
    tooth_center_x = np.zeros(n_v, dtype=np.float32)
    tooth_center_z = np.zeros(n_v, dtype=np.float32)

    valid_comps = []
    for cid in range(n_comp):
        idx = np.nonzero((labels == cid) & m_teeth)[0]
        if len(idx) >= 15:
            valid_comps.append(idx)

    print(f"Detected {len(valid_comps)} individual tooth components in GNM mesh")

    # Compute per-tooth normalized crown height (0 at gumline -> 1 at biting edge)
    # and distance to nearest vertex on any OTHER tooth (interproximal crevices!)
    comp_trees = [cKDTree(v[idx]) for idx in valid_comps]
    for tid, idx in enumerate(valid_comps):
        tooth_id[idx] = tid
        dg = d_gum_mm[idx]
        max_dg = float(np.percentile(dg, 98)) + 1e-4
        t_crown[idx] = np.clip(dg / max_dg, 0.0, 1.0)
        tooth_center_x[idx] = float(v[idx, 0].mean())
        tooth_center_z[idx] = float(v[idx, 2].mean())

        # Interproximal distance to other teeth in same jaw (upper or lower)
        is_up = bool(m_upper[idx].mean() > 0.5)
        min_d = np.full(len(idx), 10.0, dtype=np.float32)
        for oid, oidx in enumerate(valid_comps):
            if oid == tid:
                continue
            o_up = bool(m_upper[oidx].mean() > 0.5)
            if o_up != is_up:
                continue
            d_other, _ = comp_trees[oid].query(v[idx])
            min_d = np.minimum(min_d, (d_other * 1000.0).astype(np.float32))
        d_neighbor_mm[idx] = min_d

    # Outward arch normal alignment (distinguishes front labial/buccal face from back lingual/palatal face)
    arch_center = np.array([0.0, float(v[m_teeth, 1].mean()), float(v[m_teeth, 2].min()) - 0.015])
    out_dir = v - arch_center[None, :]
    out_dir[:, 1] = 0.0
    out_dir /= np.maximum(np.linalg.norm(out_dir, axis=1, keepdims=True), 1e-8)
    front_facing = np.sum(normals * out_dir.astype(np.float32), axis=1).astype(np.float32)

    return {
        "pos": v.astype(np.float32),
        "normal": normals,
        "d_gum_mm": d_gum_mm,
        "t_crown": t_crown,
        "d_neighbor_mm": d_neighbor_mm,
        "front_facing": front_facing,
        "is_upper": m_upper.astype(np.float32),
        "is_teeth": m_teeth.astype(np.float32),
        "is_gums": m_gums.astype(np.float32),
        "is_tongue": m_tongue.astype(np.float32),
        "tooth_id": tooth_id,
    }


def rasterize_uv_attributes(g, attrs: dict[str, np.ndarray]) -> dict[str, np.ndarray]:
    """Rasterize GNM teeth, gums, and tongue triangles into 2048x1024 UV attribute maps."""
    m_teeth = g.group("teeth")
    m_gums = g.group("gums")
    m_tongue = g.group("tongue")

    # Select quads for left half (teeth & gums) and right half (tongue)
    q_tg_mask = (m_teeth | m_gums)[g.quads].all(axis=1)
    q_to_mask = m_tongue[g.quads].all(axis=1)

    # Determine per-quad part code: 1 = teeth, 2 = gums, 3 = tongue
    # Quads containing only teeth vertices (including gumline ring) are teeth; quads with any non-teeth gum vert are gums.
    q_tg_idx = np.nonzero(q_tg_mask)[0]
    q_to_idx = np.nonzero(q_to_mask)[0]

    # Output buffers
    # Channels: pos(3), normal(3), d_gum_mm(1), t_crown(1), d_neighbor_mm(1), front_facing(1), is_upper(1) = 11 floats
    n_ch = 11
    vert_pack = np.concatenate([
        attrs["pos"],
        attrs["normal"],
        attrs["d_gum_mm"][:, None],
        attrs["t_crown"][:, None],
        attrs["d_neighbor_mm"][:, None],
        attrs["front_facing"][:, None],
        attrs["is_upper"][:, None],
    ], axis=1).astype(np.float32)

    buf = np.zeros((H, W, n_ch), dtype=np.float32)
    part_buf = np.zeros((H, W), dtype=np.uint8)  # 0=empty, 1=teeth, 2=gums, 3=tongue

    def raster_tri_list(q_indices: np.ndarray, u_offset: float, u_scale: float, is_tongue_set: bool) -> None:
        for qi in q_indices:
            q_v = g.quads[qi]
            q_uv = g.quad_uvs[qi]
            if is_tongue_set:
                part_code = 3
            else:
                # A quad is teeth if all 4 vertices belong to teeth group; otherwise gums
                part_code = 1 if bool(m_teeth[q_v].all()) else 2

            # Split quad (0,1,2,3) into two tris (0,1,2) and (0,2,3)
            for ia, ib, ic in ((0, 1, 2), (0, 2, 3)):
                va, vb, vc = q_v[ia], q_v[ib], q_v[ic]
                px = (u_offset + q_uv[[ia, ib, ic], 0] * u_scale) * W
                py = (1.0 - q_uv[[ia, ib, ic], 1]) * H

                x0 = max(0, int(math.floor(px.min())) - 1)
                x1 = min(W, int(math.ceil(px.max())) + 1)
                y0 = max(0, int(math.floor(py.min())) - 1)
                y1 = min(H, int(math.ceil(py.max())) + 1)
                if x1 <= x0 or y1 <= y0:
                    continue

                gx = np.arange(x0, x1, dtype=np.float32)[None, :] + 0.5
                gy = np.arange(y0, y1, dtype=np.float32)[:, None] + 0.5

                ax, ay = float(px[0]), float(py[0])
                bx, by = float(px[1]), float(py[1])
                cx, cy = float(px[2]), float(py[2])
                denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
                if abs(denom) < 1e-8:
                    continue
                inv_d = 1.0 / denom
                w0 = ((by - cy) * (gx - cx) + (cx - bx) * (gy - cy)) * inv_d
                w1 = ((cy - ay) * (gx - cx) + (ax - cx) * (gy - cy)) * inv_d
                w2 = 1.0 - w0 - w1

                inside = (w0 >= -1e-4) & (w1 >= -1e-4) & (w2 >= -1e-4)
                if not np.any(inside):
                    continue

                iy, ix = np.nonzero(inside)
                b0, b1, b2 = w0[iy, ix], w1[iy, ix], w2[iy, ix]
                vals = (
                    b0[:, None] * vert_pack[va][None, :]
                    + b1[:, None] * vert_pack[vb][None, :]
                    + b2[:, None] * vert_pack[vc][None, :]
                )
                buf[y0 + iy, x0 + ix] = vals
                part_buf[y0 + iy, x0 + ix] = part_code

    raster_tri_list(q_tg_idx, 0.0, 0.5, is_tongue_set=False)
    raster_tri_list(q_to_idx, 0.5, 0.5, is_tongue_set=True)

    return {
        "pos": buf[..., 0:3],
        "normal": buf[..., 3:6],
        "d_gum_mm": buf[..., 6],
        "t_crown": buf[..., 7],
        "d_neighbor_mm": buf[..., 8],
        "front_facing": buf[..., 9],
        "is_upper": buf[..., 10],
        "part": part_buf,
    }


def draw_gum_veins(mask_gums: np.ndarray, d_gum_mm: np.ndarray, pos_3d: np.ndarray) -> np.ndarray:
    """Generate delicate branching mucosal veins on the gums (stronger away from tooth sockets)."""
    vein = np.zeros((H, W), dtype=np.float32)
    # Use 3D multi-scale ridged noise to produce fine, organically branching sub-mucosal capillaries
    gy, gx = np.nonzero(mask_gums)
    pts = pos_3d[gy, gx]
    # Domain warp for natural meandering paths
    w1 = value_noise_3d(pts, 180.0, seed=3101)
    w2 = value_noise_3d(pts + 0.017, 180.0, seed=3102)
    w3 = value_noise_3d(pts + 0.031, 180.0, seed=3103)
    warped = pts + (np.stack([w1, w2, w3], axis=-1) - 0.5) * 0.0028

    r1 = 1.0 - np.abs(value_noise_3d(warped, 260.0, seed=3201) * 2.0 - 1.0)
    r2 = 1.0 - np.abs(value_noise_3d(warped * 1.15 + 0.011, 520.0, seed=3202) * 2.0 - 1.0)
    # Sharp thin vessel ridges
    v1 = np.power(np.clip((r1 - 0.78) / 0.22, 0.0, 1.0), 2.2)
    v2 = np.power(np.clip((r2 - 0.80) / 0.20, 0.0, 1.0), 2.4) * 0.65
    # Modulate by low-frequency vascular patches so veins appear in organic clusters, stronger > 3 mm from socket
    patch = smoothstep(0.38, 0.72, value_noise_3d(pts, 90.0, seed=3203))
    dist_w = smoothstep(2.4, 7.0, d_gum_mm[gy, gx])
    vein[gy, gx] = np.clip((v1 + v2) * (0.35 + 0.65 * patch) * dist_w, 0.0, 1.0)
    # Slight softening for moist mucosal depth
    vein = ndimage.gaussian_filter(vein, sigma=0.7) * mask_gums.astype(np.float32)
    return vein


def build_teeth_textures() -> None:
    ensure_dirs()
    g = c.gnm()
    attrs = compute_vertex_attributes(g)
    uv = rasterize_uv_attributes(g, attrs)

    part = uv["part"]
    m_teeth = part == 1
    m_gums = part == 2
    m_tongue = part == 3
    m_valid = part > 0

    pos = uv["pos"]
    nrm = uv["normal"]
    d_gum = uv["d_gum_mm"]
    t_crown = uv["t_crown"]
    d_nbr = uv["d_neighbor_mm"]
    front = uv["front_facing"]
    is_upper = uv["is_upper"]

    color = np.zeros((H, W, 3), dtype=np.float32)
    rough = np.full((H, W), 0.25, dtype=np.float32)
    height = np.full((H, W), 0.50, dtype=np.float32)

    # =========================================================================
    # 1. TEETH: natural ivory enamel (NOT bright white film teeth!)
    # =========================================================================
    ty, tx = np.nonzero(m_teeth)
    t_pts = pos[ty, tx]
    t_cr = t_crown[ty, tx]
    t_dg = d_gum[ty, tx]
    t_nb = d_nbr[ty, tx]
    t_fr = front[ty, tx]

    # Arch position: front incisors vs canines (abs(x) ~ 11..19 mm) vs back molars (abs(x) > 19 mm or z back)
    abs_x_mm = np.abs(t_pts[:, 0]) * 1000.0
    z_mm = t_pts[:, 2] * 1000.0
    z_front = float(np.percentile(z_mm, 96))
    z_back = float(np.percentile(z_mm, 4))
    back_factor = np.clip((z_front - z_mm) / max(z_front - z_back, 1.0), 0.0, 1.0)
    canine_warmth = np.exp(-(((abs_x_mm - 15.0) / 5.5) ** 2)) * (1.0 - smoothstep(0.35, 0.65, back_factor))

    # Natural enamel of the lightest common shades (A1 to B1). The light inside the mouth is low, so darker shades look grey there.
    # Near the gum the thinner enamel lets the warmer dentine through.
    col_cervical = np.array([0.89, 0.82, 0.73], dtype=np.float32)
    col_mid = np.array([0.93, 0.885, 0.825], dtype=np.float32)
    # The biting edge of the front teeth has no dentine behind it, so it is a little greyer.
    col_incisal = np.array([0.87, 0.845, 0.81], dtype=np.float32)

    w_mid = smoothstep(0.02, 0.45, t_cr)
    w_inc = smoothstep(0.80, 1.0, t_cr) * (1.0 - smoothstep(0.25, 0.50, back_factor))
    tooth_col = col_cervical * (1.0 - w_mid[:, None]) + col_mid * w_mid[:, None]
    tooth_col = tooth_col * (1.0 - 0.6 * w_inc[:, None]) + col_incisal * (0.6 * w_inc[:, None])

    # Subtle biological variation: vertical developmental lobes/striations & fine horizontal perikymata
    n_mottle = value_noise_3d(t_pts, 160.0, seed=1001)
    # Vertical enamel striations (high freq along x/z, low freq along y)
    pts_vert = np.stack([t_pts[:, 0] * 750.0, t_pts[:, 1] * 95.0, t_pts[:, 2] * 750.0], axis=-1)
    n_vert = value_noise_3d(pts_vert, 1.0, seed=1002)
    # Fine horizontal perikymata ridges (high freq along y, low along x/z)
    pts_horiz = np.stack([t_pts[:, 0] * 140.0, t_pts[:, 1] * 1200.0, t_pts[:, 2] * 140.0], axis=-1)
    n_horiz = value_noise_3d(pts_horiz, 1.0, seed=1003)

    # Slight canine warmth & natural micro-mottling
    canine_tint = np.array([1.01, 0.985, 0.95], dtype=np.float32)
    tooth_col = tooth_col * (1.0 - 0.45 * canine_warmth[:, None] + 0.45 * canine_warmth[:, None] * canine_tint[None, :])
    tooth_col *= (0.965 + 0.055 * n_mottle[:, None] + 0.020 * (n_vert[:, None] - 0.5))

    # `teeth_open.png` holds the shade inside the mouth, so only the narrow gaps and grooves are dark here.
    interprox = 1.0 - smoothstep(0.0, 0.7, t_nb)
    crevice = 1.0 - smoothstep(0.0, 0.45, t_dg)
    fissure_ridge = 1.0 - np.abs(value_noise_3d(t_pts, 480.0, seed=1009) * 2.0 - 1.0)
    chews = smoothstep(0.45, 0.85, np.abs(nrm[ty, tx][:, 1]))
    molar_fissure = smoothstep(0.40, 0.70, back_factor) * chews * smoothstep(0.60, 0.90, t_cr) * (np.clip((fissure_ridge - 0.74) / 0.26, 0.0, 1.0) ** 2.0)

    # Light goes through enamel from the sides, so the line between two teeth is only a little darker and warmer than they are.
    ao_dark = np.clip(0.22 * interprox + 0.14 * crevice + 0.35 * molar_fissure, 0.0, 0.4)[:, None]
    crevice_col = np.array([0.66, 0.52, 0.43], dtype=np.float32)
    tooth_col = tooth_col * (1.0 - ao_dark) + crevice_col * ao_dark

    color[ty, tx] = np.clip(tooth_col, 0.0, 1.0)
    # Glossy wet enamel (~0.13-0.20), rougher in crevices/fissures
    rough[ty, tx] = np.clip(0.14 + 0.04 * (1.0 - n_mottle) + 0.14 * interprox + 0.10 * crevice + 0.08 * molar_fissure, 0.11, 0.38)
    # Tactile subtle vertical developmental grooves + fine perikymata height
    height[ty, tx] = np.clip(
        0.52 + 0.14 * (n_vert - 0.5) + 0.06 * (n_horiz - 0.5) - 0.05 * crevice - 0.04 * interprox - 0.10 * molar_fissure,
        0.10, 0.90,
    )

    # =========================================================================
    # 2. GUMS: moist pink gingiva, paler scallops at teeth, deeper veined mucosa
    # =========================================================================
    gy, gx = np.nonzero(m_gums)
    g_pts = pos[gy, gx]
    g_dg = d_gum[gy, gx]
    g_fr = front[gy, gx]
    g_up = is_upper[gy, gx]
    g_vein_map = draw_gum_veins(m_gums, d_gum, pos)
    g_vein = g_vein_map[gy, gx]

    g_mottle = value_noise_3d(g_pts, 130.0, seed=2001)
    g_stipple = value_noise_3d(g_pts, 1600.0, seed=2002)
    g_z_mm = g_pts[:, 2] * 1000.0
    g_back = np.clip((z_front - g_z_mm) / max(z_front - z_back, 1.0), 0.0, 1.0)

    # Attached gingiva near teeth (coral-pink, slightly paler over tooth roots)
    col_gingiva = np.array([0.87, 0.60, 0.565], dtype=np.float32)
    # Deeper vascular alveolar mucosa away from teeth
    col_mucosa = np.array([0.76, 0.42, 0.42], dtype=np.float32)
    # Palate / inner roof: soft moist rose
    col_palate = np.array([0.72, 0.38, 0.39], dtype=np.float32)

    w_mucosa = smoothstep(3.5, 9.0, g_dg)
    w_palate = (1.0 - smoothstep(-0.20, 0.25, g_fr)) * smoothstep(2.5, 6.0, g_dg)

    gum_col = col_gingiva[None, :] * (1.0 - w_mucosa[:, None]) + col_mucosa[None, :] * w_mucosa[:, None]
    gum_col = gum_col * (1.0 - 0.60 * w_palate[:, None]) + col_palate[None, :] * (0.60 * w_palate[:, None])
    gum_col *= (0.93 + 0.14 * g_mottle[:, None])

    # Fine soft branching mucosal veins (deeper crimson-magenta)
    vein_col = np.array([0.46, 0.14, 0.19], dtype=np.float32)
    gum_col = gum_col * (1.0 - 0.45 * g_vein[:, None]) + vein_col[None, :] * (0.45 * g_vein[:, None])

    # A slightly deeper pink where the gum meets a tooth. A dark line here looks like a disease.
    g_seam = 1.0 - smoothstep(0.0, 0.85, g_dg)
    seam_col = np.array([0.70, 0.38, 0.37], dtype=np.float32)
    gum_col = gum_col * (1.0 - 0.35 * g_seam[:, None]) + seam_col[None, :] * (0.35 * g_seam[:, None])

    # Gentle darkening toward back of mouth
    gum_col *= (1.0 - 0.22 * g_back[:, None])

    # Subtle palatal rugae (transverse wavy ridges on upper palate)
    rugae_mask = w_palate * g_up * smoothstep(0.15, 0.55, 1.0 - g_back)
    rugae_wave = 0.5 + 0.5 * np.sin((g_pts[:, 2] * 1000.0 + 1.8 * g_mottle) * 2.4)
    gum_col *= (1.0 + 0.05 * (rugae_wave[:, None] - 0.5) * rugae_mask[:, None])

    color[gy, gx] = np.clip(gum_col, 0.0, 1.0)
    # Wet gums: glossy wet sheen (~0.19-0.28)
    rough[gy, gx] = np.clip(0.20 + 0.06 * (1.0 - g_stipple) + 0.05 * g_seam - 0.02 * g_vein, 0.16, 0.34)
    # Gum height: orange-peel stippling on attached gingiva + slight vessel relief + palatal rugae + recessed socket seam
    stip_w = smoothstep(0.6, 2.0, g_dg) * (1.0 - smoothstep(4.5, 8.0, g_dg))
    height[gy, gx] = np.clip(
        0.50
        + 0.10 * (g_stipple - 0.5) * stip_w
        + 0.08 * (g_mottle - 0.5)
        + 0.10 * g_vein
        + 0.14 * (rugae_wave - 0.5) * rugae_mask
        - 0.07 * g_seam,
        0.10, 0.90,
    )

    # =========================================================================
    # 3. TONGUE: moist pink-red with small papillae bumps and a centre line
    # =========================================================================
    oy, ox = np.nonzero(m_tongue)
    o_pts = pos[oy, ox]
    o_nrm = nrm[oy, ox]

    # Tongue local normalized coordinates from 3D mesh extents
    o_x = o_pts[:, 0] * 1000.0  # mm, 0 is exact centre line!
    o_z = o_pts[:, 2] * 1000.0
    o_z_min, o_z_max = float(o_z.min()), float(o_z.max())
    z_norm = np.clip((o_z - o_z_min) / max(o_z_max - o_z_min, 1.0), 0.0, 1.0)  # 0=back, 1=tip
    x_abs = np.abs(o_x)
    x_max = float(np.percentile(x_abs, 98)) + 1e-4
    x_norm = np.clip(x_abs / x_max, 0.0, 1.0)

    # Top dorsum vs underside (ventral) from 3D normal Y
    is_top = smoothstep(-0.15, 0.35, o_nrm[:, 1])

    # Median sulcus (anatomical centre line down the middle of the tongue dorsum)
    sulcus_z = smoothstep(0.08, 0.25, z_norm) * (1.0 - smoothstep(0.84, 0.96, z_norm))
    sulcus = np.exp(-((x_abs / 1.45) ** 2)) * is_top * sulcus_z

    # Multi-scale 3D papillae bumps (zero UV stretching!)
    # 1) Fine dense filiform papillae (~0.65 mm cells) across dorsum
    f1_fine, id_fine = worley_bumps_3d(o_pts, freq=1450.0, seed=5001)
    bump_fine = np.clip(1.0 - f1_fine * 1.45, 0.0, 1.0) ** 1.35

    # 2) Slightly larger scattered rounded fungiform papillae (~1.5 mm cells, rosier dots near tip/edges)
    f1_med, id_med = worley_bumps_3d(o_pts, freq=620.0, seed=5002)
    fungiform_keep = (id_med > 0.62).astype(np.float32)
    bump_fungi = (np.clip(1.0 - f1_med * 1.65, 0.0, 1.0) ** 1.5) * fungiform_keep

    # 3) Slightly larger circumvallate papillae near the very back of the tongue
    f1_back, _ = worley_bumps_3d(o_pts, freq=320.0, seed=5003)
    bump_back = (np.clip(1.0 - f1_back * 1.55, 0.0, 1.0) ** 1.4) * (1.0 - smoothstep(0.10, 0.28, z_norm))

    o_mottle = value_noise_3d(o_pts, 110.0, seed=5004)
    # Subtle transverse micro-creases radiating slightly from the centre line
    o_crease = value_noise_3d(np.stack([o_pts[:, 0] * 160.0, o_pts[:, 1] * 220.0, o_pts[:, 2] * 520.0], axis=-1), 1.0, seed=5005)

    # Healthy moist pink-red tongue color palette
    col_tip_side = np.array([0.74, 0.34, 0.36], dtype=np.float32)    # healthy rose pink-red
    col_mid_base = np.array([0.67, 0.30, 0.33], dtype=np.float32)    # deeper moist pink-red
    col_coating = np.array([0.80, 0.56, 0.54], dtype=np.float32)     # subtle pale keratin tips on mid-dorsum
    col_sulcus = np.array([0.48, 0.16, 0.20], dtype=np.float32)      # deeper crimson centre line
    col_fungi = np.array([0.80, 0.33, 0.36], dtype=np.float32)       # slightly brighter rosy fungiform bumps
    col_under = np.array([0.62, 0.28, 0.34], dtype=np.float32)       # smoother slightly purplish underside

    # Tip and lateral edges are cleaner pink-red; central dorsum has delicate pale papillae crests
    edge_tip = np.clip(smoothstep(0.68, 0.96, z_norm) + 0.65 * smoothstep(0.55, 0.92, x_norm), 0.0, 1.0)
    t_col = col_mid_base[None, :] * (1.0 - edge_tip[:, None]) + col_tip_side[None, :] * edge_tip[:, None]
    t_col *= (0.92 + 0.16 * o_mottle[:, None])

    # Delicate pale pinkish-white tips on filiform papillae across mid-dorsum (adds real macro realism!)
    coat_zone = is_top * (1.0 - 0.78 * edge_tip) * smoothstep(0.08, 0.35, z_norm) * (1.0 - 0.85 * sulcus)
    coat_w = np.clip(bump_fine * (0.32 + 0.28 * o_mottle) * coat_zone, 0.0, 0.52)
    t_col = t_col * (1.0 - coat_w[:, None]) + col_coating[None, :] * coat_w[:, None]

    # Rosy fungiform bumps pop subtly against the dorsum
    fungi_w = np.clip(bump_fungi * is_top * 0.52, 0.0, 0.55)
    t_col = t_col * (1.0 - fungi_w[:, None]) + col_fungi[None, :] * fungi_w[:, None]

    # Darken slightly in the tiny valleys between papillae
    valley = (1.0 - bump_fine) * is_top * 0.16
    t_col *= (1.0 - valley[:, None])

    # Blend median sulcus (centre line)
    t_col = t_col * (1.0 - 0.62 * sulcus[:, None]) + col_sulcus[None, :] * (0.62 * sulcus[:, None])

    # Underside of tongue (smoother, slightly deeper vascular pink)
    t_col = t_col * is_top[:, None] + col_under[None, :] * (1.0 - is_top[:, None])

    # Gentle back-of-tongue shadow
    t_col *= (0.72 + 0.28 * smoothstep(0.0, 0.42, z_norm))[:, None]

    color[oy, ox] = np.clip(t_col, 0.0, 1.0)

    # Tongue roughness: wet saliva sheen on papillae crests (~0.24-0.32), rougher in micro-valleys (~0.42)
    rough[oy, ox] = np.clip(
        0.38 - 0.13 * bump_fine * is_top - 0.08 * bump_fungi * is_top - 0.10 * (1.0 - is_top) + 0.06 * sulcus,
        0.18, 0.48,
    )

    # Tongue height: crisp papillae bumps + indented median sulcus + subtle transverse micro-creases
    height[oy, ox] = np.clip(
        0.48
        + (0.24 * bump_fine + 0.16 * bump_fungi + 0.16 * bump_back) * is_top
        + 0.05 * (o_crease - 0.5) * is_top
        - 0.30 * sulcus,
        0.05, 0.98,
    )

    # =========================================================================
    # 4. Dilate UV island gutters cleanly & derive OpenGL normal map
    # =========================================================================
    _, idx = ndimage.distance_transform_edt(~m_valid, return_indices=True)
    color = color[idx[0], idx[1]]
    rough = rough[idx[0], idx[1]]
    height = height[idx[0], idx[1]]
    part_dil = part[idx[0], idx[1]]

    # Build OpenGL tangent-space normal map with calibrated per-material bump strength
    n_teeth = height_to_opengl_normal(height, strength=2.2)
    n_gums = height_to_opengl_normal(height, strength=2.4)
    n_tongue = height_to_opengl_normal(height, strength=3.6)

    normal = np.where((part_dil == 1)[..., None], n_teeth,
                      np.where((part_dil == 2)[..., None], n_gums, n_tongue))

    save_rgb_png(SHARED_DIR / "teeth_color.png", color)
    save_rgb_png(SHARED_DIR / "teeth_normal.png", normal)
    save_gray8_png(SHARED_DIR / "teeth_rough.png", rough)
    print("Wrote teeth_color.png, teeth_normal.png, teeth_rough.png")

    # Build check sheet showing color, normal, roughness, and UV-masked color
    col_im = Image.fromarray(np.clip(np.rint(color * 255.0), 0, 255).astype(np.uint8))
    nrm_im = Image.fromarray(np.clip(np.rint(normal * 255.0), 0, 255).astype(np.uint8))
    rgh_im = Image.fromarray(np.clip(np.rint(rough * 255.0), 0, 255).astype(np.uint8), mode="L").convert("RGB")
    masked_rgb = np.where(m_valid[..., None], color, 0.12)
    msk_im = Image.fromarray(np.clip(np.rint(masked_rgb * 255.0), 0, 255).astype(np.uint8))

    sheet = make_contact_sheet(
        [
            ("teeth_color (full padded)", col_im),
            ("teeth_color (UV islands)", msk_im),
            ("teeth_normal (OpenGL)", nrm_im),
            ("teeth_rough (roughness)", rgh_im),
        ],
        cols=2, tile_w=1024, tile_h=512,
    )
    sheet.save(CHECKS_DIR / "check_teeth.png", optimize=True)
    print(f"Wrote check sheet: {CHECKS_DIR / 'check_teeth.png'}")


if __name__ == "__main__":
    build_teeth_textures()
