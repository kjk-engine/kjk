"""Fix Bastila's HAIR physics:
1. Pin all gold tie rings, scalp/clasp/ears, forehead/temple cards, and tiny stray border bits.
2. Weld all detached hanging pigtail hair cards into their same-side pigtail core via
   1 invisible alpha=0 bridge triangle per card so Tresses simulates each pigtail + all its
   outer cards as 1 cohesive strand.
3. Repaint smooth, responsive constraints gradients on the 4 hanging strands:
   - Left & right front face-framing cheek locks (max_freedom = 0.52)
   - Left & right back pigtails below the gold rings (max_freedom = 0.65)

Usage:
    python run_blender.py hair_physics.py -- --src head-eyes.blend --out head-physics.blend
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from collections import defaultdict
from pathlib import Path

import bmesh
import bpy
import numpy as np
from mathutils.kdtree import KDTree

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import kb_common  # noqa: E402

ZERO_ALPHA_UV = (0.125, 0.4921875)
PIGTAIL_PIN_Z = -0.048  # root just above the gold tie bands so the ties move kinetically with the braids
FRONT_PIN_Z = 0.036


def smoothstep(edge0: float, edge1: float, t: float) -> float:
    x = max(0.0, min(1.0, (t - edge0) / max(edge1 - edge0, 1e-6)))
    return x * x * (3.0 - 2.0 * x)


def welded_components(pts: np.ndarray, faces: list[tuple[int, ...]], weld: float = 1e-4):
    place_of = {}
    welded = []
    for vi, p in enumerate(pts):
        key = (round(float(p[0]) / weld), round(float(p[1]) / weld), round(float(p[2]) / weld))
        if key not in place_of:
            place_of[key] = vi
        welded.append(place_of[key])
    adj = defaultdict(set)
    for f in faces:
        m = len(f)
        for k in range(m):
            a, b = welded[f[k]], welded[f[(k + 1) % m]]
            if a != b:
                adj[a].add(b)
                adj[b].add(a)
    vis = set()
    comps = []
    for i in range(len(pts)):
        wi = welded[i]
        if wi in vis:
            continue
        q = [wi]
        vis.add(wi)
        idx = 0
        while idx < len(q):
            for nb in adj[q[idx]]:
                if nb not in vis:
                    vis.add(nb)
                    q.append(nb)
            idx += 1
        qset = set(q)
        vs_in = [v for v in range(len(pts)) if welded[v] in qset]
        comps.append(vs_in)
    comps.sort(key=len, reverse=True)
    return welded, adj, comps


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--src", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args(kb_common.script_args())

    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.src).resolve()))

    obj = bpy.data.objects["HAIR"]
    me = obj.data
    old_grp = obj.vertex_groups.get(obj.kb.constraints or "constraints")
    n = len(me.vertices)
    pts = np.array([tuple(v.co) for v in me.vertices], dtype=np.float64)
    old_ws = np.zeros(n, dtype=np.float64)
    for vi, v in enumerate(me.vertices):
        for vg in v.groups:
            if vg.group == old_grp.index:
                old_ws[vi] = vg.weight

    uv_layer = me.uv_layers["UVMap"].data
    uv_sum = np.zeros((n, 2), dtype=np.float64)
    uv_cnt = np.zeros(n, dtype=np.float64)
    faces = []
    for poly in me.polygons:
        faces.append(tuple(poly.vertices))
        for li, vi in zip(poly.loop_indices, poly.vertices):
            uv_sum[vi] += uv_layer[li].uv
            uv_cnt[vi] += 1.0
    uvs = uv_sum / np.maximum(uv_cnt[:, None], 1.0)

    welded, adj, comps = welded_components(pts, faces)
    main_shell_vs = set(comps[0])

    pigtail_cards = []
    gold_bands = []
    pinned_detached = 0
    for c in comps[1:]:
        cp = pts[c]
        cu = uvs[c]
        is_card = float(cu[:, 1].max()) < 0.52
        in_pigtail_xy = float(cp[:, 1].max()) < -0.04 and float(np.abs(cp[:, 0]).min()) > 0.025
        in_pigtail_zone = in_pigtail_xy and float(cp[:, 2].min()) < -0.090
        is_gold_band = (
            (not is_card)
            and in_pigtail_xy
            and float(cp[:, 2].min()) >= -0.085
            and float(cp[:, 2].max()) <= -0.052
            and len(c) >= 8
        )
        if is_card and in_pigtail_zone and len(c) >= 24 and any(old_ws[v] > 0.0 for v in c):
            pigtail_cards.append(c)
        elif is_gold_band:
            gold_bands.append(c)
        elif any(old_ws[v] > 0.0 for v in c):
            pinned_detached += 1

    # Pigtail core on main shell: include upper gathered hair down through the gold ties (z < PIGTAIL_PIN_Z)
    core_pigtail_L = [
        v for v in main_shell_vs
        if pts[v, 1] < -0.048 and 0.028 < pts[v, 0] < 0.078 and pts[v, 2] < PIGTAIL_PIN_Z
    ]
    core_pigtail_R = [
        v for v in main_shell_vs
        if pts[v, 1] < -0.048 and -0.078 < pts[v, 0] < -0.028 and pts[v, 2] < PIGTAIL_PIN_Z
    ]

    def make_kd(vs):
        kd = KDTree(len(vs))
        for k, v in enumerate(vs):
            kd.insert(tuple(pts[v]), k)
        kd.balance()
        return kd

    kd_L = make_kd(core_pigtail_L)
    kd_R = make_kd(core_pigtail_R)

    raw_adj = defaultdict(set)
    for f in faces:
        m = len(f)
        for k in range(m):
            a, b = f[k], f[(k + 1) % m]
            if a != b:
                raw_adj[a].add(b)
                raw_adj[b].add(a)

    bridge_tris = []
    card_vs_all = set()
    for c in pigtail_cards + gold_bands:
        card_vs_all.update(c)
        free_in_card = [v for v in c if pts[v, 2] < PIGTAIL_PIN_Z]
        if not free_in_card:
            continue
        v0 = max(free_in_card, key=lambda v: pts[v, 2])
        cset = set(free_in_card)
        nbs = [nb for nb in raw_adj[v0] if nb in cset and nb != v0]
        v1 = max(nbs, key=lambda v: pts[v, 2]) if nbs else next((v for v in free_in_card if v != v0), None)
        if v1 is None:
            continue
        mean_x = float(pts[c, 0].mean())
        if mean_x >= 0.0:
            _, k, _ = kd_L.find(tuple(pts[v0]))
            v_core = core_pigtail_L[k]
        else:
            _, k, _ = kd_R.find(tuple(pts[v0]))
            v_core = core_pigtail_R[k]
        bridge_tris.append((v0, v1, v_core))

    bm = bmesh.new()
    bm.from_mesh(me)
    bm.verts.ensure_lookup_table()
    uv_bm = bm.loops.layers.uv["UVMap"]
    added_bridges = 0
    for v0, v1, v_core in bridge_tris:
        try:
            f = bm.faces.new((bm.verts[v0], bm.verts[v1], bm.verts[v_core]))
            for loop in f.loops:
                loop[uv_bm].uv = ZERO_ALPHA_UV
            added_bridges += 1
        except ValueError:
            pass
    bm.to_mesh(me)
    bm.free()
    me.update()

    new_ws = np.zeros(n, dtype=np.float64)

    pigtail_zmin = float(min(pts[v, 2] for v in (core_pigtail_L + core_pigtail_R + list(card_vs_all))))
    pigtail_len = max(PIGTAIL_PIN_Z - pigtail_zmin, 1e-4)
    pigtail_candidates = set(core_pigtail_L) | set(core_pigtail_R) | card_vs_all
    for v in pigtail_candidates:
        z = float(pts[v, 2])
        if z >= PIGTAIL_PIN_Z:
            new_ws[v] = 0.0
        else:
            t = max(0.0, min(1.0, (PIGTAIL_PIN_Z - z) / pigtail_len))
            # Smooth progressive kinetic ramp through the gold tie bands (t ~ 0.08..0.28)
            # into full 1.0 spline ride across the hanging braid below the tie bands.
            u = smoothstep(0.0, 0.32, t) * 0.88 + 0.12 * t
            freedom = max(0.02, min(0.78, 0.78 * u))
            new_ws[v] = round(1.0 - freedom, 4)

    front_candidates = [
        v for v in main_shell_vs
        if old_ws[v] > 0.0 and pts[v, 1] > 0.005 and abs(pts[v, 0]) > 0.045 and pts[v, 2] < FRONT_PIN_Z
    ]
    front_zmin = float(min(pts[v, 2] for v in front_candidates))
    front_len = max(FRONT_PIN_Z - front_zmin, 1e-4)
    for v in front_candidates:
        z = float(pts[v, 2])
        t = max(0.0, min(1.0, (FRONT_PIN_Z - z) / front_len))
        u = smoothstep(0.0, 0.18, t) * 0.90 + 0.10 * t
        freedom = max(0.02, min(0.58, 0.58 * u))
        new_ws[v] = round(1.0 - freedom, 4)

    new_faces = [tuple(poly.vertices) for poly in me.polygons]
    welded2, adj2, _ = welded_components(pts, new_faces)
    w_free = defaultdict(float)
    for v in range(n):
        if new_ws[v] > 0.0:
            fr = 1.0 - new_ws[v]
            if fr > w_free[welded2[v]]:
                w_free[welded2[v]] = fr
    for v in range(n):
        fr = w_free.get(welded2[v], 0.0)
        new_ws[v] = round(1.0 - fr, 4) if fr > 0.0 else 0.0

    free_flag = new_ws > 0.0
    vis = set()
    kept_pieces = []
    pruned_pieces = 0
    for i in range(n):
        wi = welded2[i]
        if wi != i or not free_flag[wi] or wi in vis:
            continue
        q = [wi]
        vis.add(wi)
        idx = 0
        while idx < len(q):
            for nb in adj2[q[idx]]:
                if free_flag[nb] and nb not in vis:
                    vis.add(nb)
                    q.append(nb)
            idx += 1
        roots = {nb for p in q for nb in adj2[p] if not free_flag[nb]}
        qset = set(q)
        vs_in = [v for v in range(n) if welded2[v] in qset]
        if len(roots) == 0 or len(vs_in) < 80:
            for v in vs_in:
                new_ws[v] = 0.0
            pruned_pieces += 1
        else:
            cp = pts[vs_in]
            kept_pieces.append({
                "verts": len(vs_in),
                "roots": len(roots),
                "freest": round(float(max(1.0 - new_ws[v] for v in vs_in)), 4),
                "x": [round(float(cp[:, 0].min()), 3), round(float(cp[:, 0].max()), 3)],
                "y": [round(float(cp[:, 1].min()), 3), round(float(cp[:, 1].max()), 3)],
                "z": [round(float(cp[:, 2].min()), 3), round(float(cp[:, 2].max()), 3)],
            })

    for g in list(obj.vertex_groups):
        obj.vertex_groups.remove(g)
    grp = obj.vertex_groups.new(name="constraints")
    for w in np.unique(new_ws):
        idxs = [int(i) for i in np.nonzero(new_ws == w)[0]]
        grp.add(idxs, float(w), "REPLACE")
    obj.kb.constraints = "constraints"

    out_path = Path(args.out).resolve()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(out_path))

    report = {
        "pigtail_cards_detected": len(pigtail_cards),
        "gold_bands_detected": len(gold_bands),
        "bridge_triangles_added": added_bridges,
        "detached_stray_pinned": pinned_detached,
        "pruned_tiny_pieces": pruned_pieces,
        "final_tress_pieces": kept_pieces,
        "total_sway_verts": int((new_ws > 0.0).sum()),
        "total_pinned_verts": int((new_ws == 0.0).sum()),
    }
    print("[hair_physics]", json.dumps(report, indent=2), flush=True)


if __name__ == "__main__":
    main()
