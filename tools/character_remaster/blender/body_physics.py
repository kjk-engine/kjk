"""Apply real-time dangly physics constraints to Bastila's body flaps and convert backflaps to DANGLYMESH.

Usage:
    python run_blender.py body_physics.py -- --src body-75-1-game-baked.blend --out body-physics.blend
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

import bpy
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import kb_common  # noqa: E402


def smootherstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / max(edge1 - edge0, 1e-6), 0.0, 1.0)
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0)


def _welded_components(me: bpy.types.Mesh, wpts: np.ndarray, weld: float = 1e-4) -> list[list[int]]:
    """Connected components after welding duplicate UV-seam vertices (matches loose::tress::WELD)."""
    keys = np.round(wpts / weld).astype(np.int64)
    place_of: dict[tuple[int, int, int], int] = {}
    welded = np.empty(len(me.vertices), dtype=np.int32)
    for i, k in enumerate(keys):
        tk = (int(k[0]), int(k[1]), int(k[2]))
        if tk not in place_of:
            place_of[tk] = i
        welded[i] = place_of[tk]

    adj: dict[int, set[int]] = {}
    for poly in me.polygons:
        vs = list(poly.vertices)
        n = len(vs)
        for j in range(n):
            a = int(welded[vs[j]])
            b = int(welded[vs[(j + 1) % n]])
            if a != b:
                adj.setdefault(a, set()).add(b)
                adj.setdefault(b, set()).add(a)

    members: dict[int, list[int]] = {}
    for i in range(len(me.vertices)):
        members.setdefault(int(welded[i]), []).append(i)

    visited: set[int] = set()
    comps: list[list[int]] = []
    for root in members:
        if root in visited:
            continue
        stack = [root]
        visited.add(root)
        comp_verts: list[int] = []
        while stack:
            u = stack.pop()
            comp_verts.extend(members[u])
            for nb in adj.get(u, ()):
                if nb not in visited:
                    visited.add(nb)
                    stack.append(nb)
        comps.append(comp_verts)
    return comps


def set_flap_constraints(
    obj: bpy.types.Object,
    width_axis: int,
    pin_rim_m: float,
    ramp_frac: float,
    max_freedom: float,
    min_comp_verts: int = 20,
) -> dict:
    """Paint a seam-free, curved-top-rim dangly gradient across the full height of a flap mesh."""
    mw = obj.matrix_world
    me = obj.data
    wpts = np.array([tuple(mw @ v.co) for v in me.vertices], dtype=np.float64)
    zs = wpts[:, 2]
    us = wpts[:, width_axis]

    for g in list(obj.vertex_groups):
        obj.vertex_groups.remove(g)
    grp = obj.vertex_groups.new(name="constraints")

    weights = np.zeros(len(me.vertices), dtype=np.float64)
    comps = _welded_components(me, wpts)
    main_comps = 0

    for comp in comps:
        if len(comp) < min_comp_verts:
            # Tiny hardware/strap islands stay rigidly pinned to the parent node.
            continue
        main_comps += 1
        idx = np.array(comp, dtype=np.int32)
        cu = us[idx]
        cz = zs[idx]
        zmin = float(cz.min())

        # Smooth local top-edge profile z_top(u) following the curved/sloped belt or shoulder seam.
        raw_top = np.empty(len(idx), dtype=np.float64)
        win = 0.018
        for k in range(len(idx)):
            m = np.abs(cu - cu[k]) <= win
            raw_top[k] = float(cz[m].max())
        sigma = 0.015
        z_top = np.empty(len(idx), dtype=np.float64)
        for k in range(len(idx)):
            du = (cu - cu[k]) / sigma
            gw = np.exp(-0.5 * du * du)
            z_top[k] = float(np.dot(gw, raw_top) / max(float(gw.sum()), 1e-12))

        for k, vi in enumerate(idx):
            top_line = z_top[k] - pin_rim_m
            if cz[k] >= top_line:
                weights[vi] = 0.0
            else:
                hang_len = max(top_line - zmin, 1e-4)
                d = float(np.clip((top_line - cz[k]) / hang_len, 0.0, 1.0))
                s = float(smootherstep(0.0, ramp_frac, np.array([d]))[0])
                u = 0.85 * s + 0.15 * d
                freedom = max(0.008, min(max_freedom, max_freedom * u))
                weights[vi] = round(1.0 - freedom, 4)

    for w in np.unique(weights):
        idxs = [int(i) for i in np.nonzero(weights == w)[0]]
        grp.add(idxs, float(w), "REPLACE")

    obj.kb.meshtype = "DANGLYMESH"
    obj.kb.constraints = "constraints"
    obj.kb.displacement = 0.03
    obj.kb.tightness = 3.0
    obj.kb.period = 8.0

    nz = weights[weights > 0.0]
    return {
        "verts": len(me.vertices),
        "main_comps": main_comps,
        "pinned": int((weights == 0.0).sum()),
        "pinned_pct": round(100.0 * float((weights == 0.0).mean()), 1),
        "free": int((weights > 0.0).sum()),
        "z_range": [round(float(zs.min()), 4), round(float(zs.max()), 4)],
        "pin_rim_m": pin_rim_m,
        "ramp_frac": ramp_frac,
        "w_nz_range": [round(float(nz.min()), 4), round(float(nz.max()), 4)] if len(nz) else [0.0, 0.0],
        "max_freedom": round(1.0 - float(nz.min()), 4) if len(nz) else 0.0,
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--src", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args(kb_common.script_args())

    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.src).resolve()))

    report = {}

    bf = bpy.data.objects["backflaps"]
    torso_upr = bpy.data.objects["torsoUpr_g"]
    for mod in list(bf.modifiers):
        if mod.type == "ARMATURE":
            bf.modifiers.remove(mod)
    world_mat = bf.matrix_world.copy()
    bf.parent = torso_upr
    bf.matrix_parent_inverse = torso_upr.matrix_world.inverted()
    bf.matrix_world = world_mat
    report["backflaps_parent"] = bf.parent.name
    report["backflaps"] = set_flap_constraints(
        bf, width_axis=0, pin_rim_m=0.012, ramp_frac=0.25, max_freedom=0.86
    )

    pelvis = bpy.data.objects["pelvis_g"]

    def reparent_to_pelvis(obj_name: str) -> bpy.types.Object:
        obj = bpy.data.objects[obj_name]
        wmat = obj.matrix_world.copy()
        obj.parent = pelvis
        obj.matrix_parent_inverse = pelvis.matrix_world.inverted()
        obj.matrix_world = wmat
        return obj

    report["Frntflap"] = set_flap_constraints(
        bpy.data.objects["Frntflap"], width_axis=0, pin_rim_m=0.012, ramp_frac=0.25, max_freedom=0.94
    )
    report["Object06"] = set_flap_constraints(
        bpy.data.objects["Object06"], width_axis=0, pin_rim_m=0.012, ramp_frac=0.40, max_freedom=0.94
    )
    # Reparent outer thigh flaps from lthigh_g/rthigh_g to pelvis_g so they hang
    # vertically from the hip belt under gravity instead of tilting rigidly with the femur.
    lleg = reparent_to_pelvis("LLegFlap")
    rleg = reparent_to_pelvis("RLegFlap01")
    report["LLegFlap_parent"] = lleg.parent.name
    report["RLegFlap01_parent"] = rleg.parent.name
    report["LLegFlap"] = set_flap_constraints(
        lleg, width_axis=1, pin_rim_m=0.012, ramp_frac=0.25, max_freedom=0.94
    )
    report["RLegFlap01"] = set_flap_constraints(
        rleg, width_axis=1, pin_rim_m=0.012, ramp_frac=0.25, max_freedom=0.94
    )

    out_path = Path(args.out).resolve()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(out_path))
    print("[body_physics]", json.dumps(report, indent=2), flush=True)


if __name__ == "__main__":
    main()
