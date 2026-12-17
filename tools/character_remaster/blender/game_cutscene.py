"""Step A5: build the cutscene body p_bastilabb02 from the same game mesh.

Run through run_blender.py with absolute paths:
    python run_blender.py game_cutscene.py -- --baked BAKED.blend
        --original01 p_bastilabb.mdl --original02 p_bastilabb02.mdl
        --out OVERRIDE_FOLDER --report REPORT.json [--texture p_bastilabb01]

KOTOR has two body models for Bastila. The cutscene body p_bastilabb02 has
the same skeleton as p_bastilabb, and 26 more bones for her skirt flaps and
the shoulder pieces. These are the differences between the two originals:
- Its 4 skirt flaps are skin meshes moved by the flap bones. In p_bastilabb
  they are dangly meshes.
- Its "backflaps" mesh is also linked to the 6 shoulder bones.
- Its torso is linked differently around the waist and the neck. 111 of the
  shared vertices have other bone links, and no vertex uses the neck bone.
  16 vertices at the front of the hips sit up to 1.3 cm from those of
  p_bastilabb.
- The arms are the same in both.

The script keeps these differences. It does these steps:
1. It imports the original p_bastilabb02 with KotorBlender. Its node tree,
   bones and hooks stay as they are.
2. For each drawn mesh, it works out how the bone links of p_bastilabb02
   differ from those of p_bastilabb, vertex by vertex. This is the link
   change.
3. It loads the game mesh from the baked blend file and puts it in place of
   each drawn mesh. The new mesh keeps its shape, its texture coordinates and
   its bone links.
4. It adds the link change to each new vertex. The change is read from the
   nearest face of the original p_bastilabb02 mesh. Where the two originals
   agree, the new links stay exactly as they are.
5. The skirt flaps lose their sway weights, because they are skin meshes
   here. The flaps and the shoulder pieces are made coarse, because kjk's
   robe solver simulates every outer vertex of them (see `thin`). They take
   their links straight from the original cutscene meshes. Each mesh keeps links only to the bones that its original uses.
   Every vertex then keeps its 4 strongest links, which add up to 1.
6. It exports the model as p_bastilabb02.mdl and p_bastilabb02.mdx.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.dirname(HERE))

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector, interpolate  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

import kb_common  # noqa: E402
import mdl  # noqa: E402
from game_mesh import snapshot, transfer, limit_links  # noqa: E402

MESHES = ["torso", "ArmL", "ArmR", "backflaps", "Object06", "Frntflap", "RLegFlap01", "LLegFlap"]
SWAY = "constraints"
SHEETS = ("Object06", "Frntflap", "RLegFlap01", "LLegFlap", "backflaps")
LINING_REACH = 0.008
LINING_GAP = 0.0006
LEAST = 1.0 / 255.0


def links_01(path: Path) -> dict[str, tuple[np.ndarray, list[dict]]]:
    """The local positions and bone links of each drawn mesh of p_bastilabb."""
    model = mdl.load(path)
    nodes = model.nodes if isinstance(model.nodes, list) else list(model.nodes.values())
    out = {}
    for node in nodes:
        if node.name in MESHES and node.mesh is not None:
            positions = np.array(node.mesh.positions, dtype=float)
            if node.skin is not None:
                links = [dict(node.skin.links(v)) for v in range(len(positions))]
            else:
                links = [{} for _ in range(len(positions))]
            out[node.name] = (positions, links)
    return out


def link_change(obj: bpy.types.Object, first: tuple[np.ndarray, list[dict]] | None) -> tuple[dict, float, int]:
    """Snapshot of the p_bastilabb02 mesh whose weights are the link change.

    Each vertex of p_bastilabb02 is matched with the nearest vertex of
    p_bastilabb in the mesh's own space. The two models put these meshes at
    the same place under their root.
    """
    snap = snapshot(obj)
    co = np.empty(len(obj.data.vertices) * 3)
    obj.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    if first is None:
        matched = [{} for _ in range(len(co))]
        farthest = 0.0
    else:
        positions, links = first
        d = np.linalg.norm(co[:, None, :] - positions[None, :, :], axis=2)
        nearest = d.argmin(axis=1)
        farthest = float(d.min(axis=1).max())
        matched = [links[i] for i in nearest]
    changes = []
    changed = 0
    for second, one in zip(snap["weights"], matched):
        delta = {}
        for name in set(second) | set(one):
            value = second.get(name, 0.0) - one.get(name, 0.0)
            if abs(value) >= LEAST:
                delta[name] = value
        changed += bool(delta)
        changes.append(delta)
    snap["second"] = snap["weights"]
    snap["weights"] = changes
    return snap, farthest, changed


def thin(obj: bpy.types.Object, faces: int) -> dict:
    """Make a sheet mesh of the cutscene body coarse enough for the cloth.

    kjk's robe solver simulates every outer vertex of the cutscene body's
    flaps and shoulder pieces. It was built for 100 to 400 particles per
    robe. With the dense flaps of the normal body, it made a sheet of 2,383
    particles, and each frame took 20 to 30 seconds.

    The outer layer is collapsed to about `faces` triangles. Blender's collapse
    keeps its texture coordinates. The lining is then made again from the
    coarse outer layer, one lining vertex behind each outer vertex, as step
    A1 made it. So the two layers stay matched and cannot cross. Each lining
    vertex takes its texture coordinates from the nearest point of the dense
    lining.
    """
    dense = obj.data
    lining = np.zeros(len(dense.polygons), dtype=np.int8)
    dense.attributes["lining"].data.foreach_get("value", lining)
    uv = dense.uv_layers["UVMap"].data
    verts = [v.co.copy() for v in dense.vertices]
    lining_polys = [p for p in dense.polygons if lining[p.index]]
    lining_faces = [list(p.vertices) for p in lining_polys]
    lining_uvs = [[uv[i].uv.copy() for i in p.loop_indices] for p in lining_polys]
    tree = BVHTree.FromPolygons(verts, lining_faces)

    outer_mesh = dense.copy()
    bm = bmesh.new()
    bm.from_mesh(outer_mesh)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.faces[i] for i in np.flatnonzero(lining)], context="FACES")
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    before = sum(len(f.verts) - 2 for f in bm.faces)
    bm.to_mesh(outer_mesh)
    bm.free()
    outer = bpy.data.objects.new(f"{obj.name}-outer", outer_mesh)
    bpy.context.scene.collection.objects.link(outer)
    bpy.context.view_layer.update()
    modifier = outer.modifiers.new("thin", "DECIMATE")
    modifier.decimate_type = "COLLAPSE"
    modifier.ratio = min(1.0, faces / max(before, 1))
    modifier.use_collapse_triangulate = True
    with bpy.context.temp_override(object=outer, active_object=outer):
        bpy.ops.object.modifier_apply(modifier=modifier.name)
    coarse = outer.data
    out_uv = coarse.uv_layers["UVMap"].data
    out_co = [v.co.copy() for v in coarse.vertices]
    out_normal = [v.normal.copy() for v in coarse.vertices]
    out_faces = [list(p.vertices) for p in coarse.polygons]
    out_uvs = [[out_uv[i].uv.copy() for i in p.loop_indices] for p in coarse.polygons]

    count = len(out_co)
    behind = []
    for co, normal in zip(out_co, out_normal):
        hit = tree.ray_cast(co - normal * 1e-5, -normal, LINING_REACH)
        behind.append(hit[0] if hit[0] is not None else co - normal * LINING_GAP)
    faces_all = out_faces + [[count + i for i in reversed(f)] for f in out_faces]
    uvs_all = list(out_uvs)
    for f in out_faces:
        corners = []
        for i in reversed(f):
            loc, _, index, _ = tree.find_nearest(behind[i])
            share = interpolate.poly_3d_calc([verts[k] for k in lining_faces[index]], loc)
            u = sum((s * c for s, c in zip(share, lining_uvs[index])), Vector((0.0, 0.0)))
            corners.append(u)
        uvs_all.append(corners)

    mesh = bpy.data.meshes.new(f"{obj.name}-cutscene")
    mesh.from_pydata([tuple(c) for c in out_co + behind], [], faces_all)
    for mat in dense.materials:
        mesh.materials.append(mat)
    layer_uv = mesh.uv_layers.new(name="UVMap")
    flat = [c for corners in uvs_all for c in corners]
    layer_uv.data.foreach_set("uv", np.array([x for c in flat for x in c], dtype=np.float32))
    mesh.polygons.foreach_set("use_smooth", np.ones(len(mesh.polygons), dtype=bool))
    flags = np.array([0] * len(out_faces) + [1] * len(out_faces), dtype=np.int8)
    mesh.attributes.new("lining", "INT8", "FACE").data.foreach_set("value", flags)
    mesh.update()
    obj.data = mesh
    bpy.data.objects.remove(outer, do_unlink=True)
    bpy.data.meshes.remove(coarse)
    bpy.data.meshes.remove(dense)
    return {"outer_triangles_before": before, "outer_triangles": len(out_faces), "vertices": len(mesh.vertices)}


def load_new(baked: Path) -> tuple[dict[str, bpy.types.Object], list[bpy.types.Object]]:
    """Load the drawn meshes of the baked game mesh, without linking them.

    Blender renames them, because the imported model already uses the names.
    The parents they bring along are returned too, so they can be removed.
    """
    before = set(bpy.data.objects)
    with bpy.data.libraries.load(str(baked), link=False) as (src, dst):
        missing = [name for name in MESHES if name not in src.objects]
        if missing:
            raise RuntimeError(f"the baked file has no mesh named {missing}")
        dst.objects = list(MESHES)
    loaded = dict(zip(MESHES, dst.objects))
    extra = [o for o in bpy.data.objects if o not in before and o not in loaded.values()]
    # Blender works out an object's place in the world only for objects in
    # the scene, so the loaded objects and their parents join it for a moment.
    holder = bpy.data.collections.new("game-mesh-loaded")
    bpy.context.scene.collection.children.link(holder)
    for obj in list(loaded.values()) + extra:
        holder.objects.link(obj)
    bpy.context.view_layer.update()
    return loaded, extra


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--baked", required=True)
    parser.add_argument("--original01", required=True)
    parser.add_argument("--original02", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--report", required=True)
    parser.add_argument("--texture", default="p_bastilabb01")
    parser.add_argument("--model", default="p_bastilabb02")
    parser.add_argument("--sheet-faces", type=int, default=80,
                        help="outer triangles left in each flap and in the shoulder pieces, for the robe solver; 0 keeps them dense")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    kb_common.enable_kotorblender()
    kb_common.empty_scene()
    bpy.ops.kb.mdlimport(filepath=str(Path(args.original02).resolve()), import_animations=False, import_walkmeshes=False)
    bpy.context.view_layer.update()
    targets = {name: bpy.data.objects.get(name) for name in MESHES}
    missing = [name for name, obj in targets.items() if obj is None]
    if missing:
        raise RuntimeError(f"p_bastilabb02 has no mesh named {missing}")
    first = links_01(Path(args.original01).resolve())
    report: dict = {"baked": str(Path(args.baked).resolve()), "meshes": {}}

    changes = {}
    allowed = {}
    for name, obj in targets.items():
        allowed[name] = {obj.vertex_groups[g.group].name for v in obj.data.vertices for g in v.groups if g.weight > 0.0}
        snap, farthest, changed = link_change(obj, first.get(name))
        changes[name] = snap
        report["meshes"][name] = {"original_vertices": len(obj.data.vertices), "vertices_with_link_change": changed,
                                  "farthest_match_cm": round(farthest * 100, 2)}

    new, extra = load_new(Path(args.baked).resolve())
    for name, obj in targets.items():
        source = new[name]
        mesh = source.data.copy()
        # From the game mesh's place in p_bastilabb to this node's space.
        mesh.transform(obj.matrix_world.inverted() @ source.matrix_world)
        mesh.name = f"{name}-cutscene"
        old = obj.data
        obj.data = mesh
        bpy.data.meshes.remove(old)
        sway = obj.vertex_groups.get(SWAY)
        if sway is not None:
            obj.vertex_groups.remove(sway)
        entry = report["meshes"][name]
        snap = changes[name]
        if name in SHEETS and args.sheet_faces > 0:
            entry["vertices_before_thinning"] = len(mesh.vertices)
            entry["thinning"] = thin(obj, args.sheet_faces)
            mesh = obj.data
            # The coarse mesh has no links yet. It takes them straight from
            # the original cutscene mesh, not as a change.
            obj.vertex_groups.clear()
            snap = dict(snap, weights=snap["second"])
        world = np.array([obj.matrix_world @ v.co for v in mesh.vertices])
        entry["vertices"] = len(mesh.vertices)
        if any(snap["weights"]):
            # Distance from each new vertex to the original surface, as a
            # check that the game mesh landed in the right place.
            near = [snap["tree"].find_nearest(Vector(p))[3] for p in world[:: max(1, len(world) // 2000)]]
            entry["distance_to_original_median_cm"] = round(float(np.median(near)) * 100, 2)
            groups = {g.name: g for g in obj.vertex_groups}
            index = {g.index: g.name for g in obj.vertex_groups}
            for i, delta in enumerate(transfer(snap, world)):
                if not delta:
                    continue
                v = mesh.vertices[i]
                weights = {index[g.group]: g.weight for g in v.groups}
                for bone, value in delta.items():
                    weights[bone] = weights.get(bone, 0.0) + value
                for bone, value in weights.items():
                    if bone not in groups:
                        groups[bone] = obj.vertex_groups.new(name=bone)
                        index[groups[bone].index] = bone
                    if value >= LEAST:
                        groups[bone].add([i], value, "REPLACE")
                    elif bone in groups and any(g.group == groups[bone].index for g in v.groups):
                        groups[bone].remove([i])
        # Only the bones that the original cutscene mesh uses stay. The
        # subdivision spreads a link a little further than the link change
        # reaches, so a trace of a dropped bone can be left over.
        dropped = 0
        for group in list(obj.vertex_groups):
            if group.name not in allowed[name]:
                members = [v.index for v in mesh.vertices if any(g.group == group.index and g.weight > 0.0 for g in v.groups)]
                dropped += len(members)
                obj.vertex_groups.remove(group)
        entry["links_to_unused_bones_dropped"] = dropped
        entry["links"] = limit_links(obj)
        unlinked = sum(1 for v in mesh.vertices if not any(g.weight > 0.0 for g in v.groups))
        entry["vertices_without_links"] = unlinked
        entry["bones"] = sorted({obj.vertex_groups[g.group].name for v in mesh.vertices for g in v.groups if g.weight > 0.0})
        print(f"[game_cutscene] {name}: {json.dumps(entry)}", flush=True)

    for obj in list(new.values()) + extra:
        bpy.data.objects.remove(obj, do_unlink=True)
    bpy.data.collections.remove(bpy.data.collections["game-mesh-loaded"])
    for obj in bpy.context.selected_objects:
        obj.select_set(False)
    target = out / f"{args.model}.mdl"
    result = bpy.ops.kb.mdlexport(filepath=str(target))
    report["export_result"] = sorted(result)
    report["written"] = target.exists() and target.with_suffix(".mdx").exists()
    report["seconds"] = round(time.time() - started, 1)
    Path(args.report).write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[game_cutscene] written {report['written']} in {report['seconds']} s", flush=True)
    if not report["written"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
