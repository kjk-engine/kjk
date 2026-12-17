"""Step A7: export the baked game mesh as a KOTOR model with KotorBlender.

Run through run_blender.py with absolute paths:
    python run_blender.py game_export.py -- --baked BAKED.blend --out OVERRIDE_FOLDER
        --report REPORT.json [--model p_bastilabb] [--texture p_bastilabb01]

A model with more than one texture names them all, separated by commas, such
as `--model p_bastilah --texture p_bastilah04,p_bastilah_hr` for the head and
its hair.

The script does these steps:
1. It opens the blend file that game_bake.py saved. That file holds the game
   mesh with its final texture coordinates.
2. It deletes the helper objects that only the bake used. These are the
   objects in the collection "bake-sources", such as the copies of the
   original hands.
3. It checks every drawn mesh. Each one must have exactly one texture
   coordinate layer named "UVMap", because KotorBlender only exports that
   name. Each one must name one of the given textures.
4. It exports the model with KotorBlender as MODEL.mdl and MODEL.mdx into the
   output folder.

The report file records the vertex and
triangle count of each drawn mesh and what KotorBlender reported.
"""

from __future__ import annotations

import json
import os
import sys
import time
import argparse
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

import kb_common  # noqa: E402

HELPERS = "bake-sources"


def drawn_meshes(texture: str) -> list[bpy.types.Object]:
    return [
        o for o in bpy.data.objects
        if o.type == "MESH" and o.kb.render and (o.kb.bitmap or "").lower() == texture.lower()
    ]


def remove_helpers() -> list[str]:
    removed: list[str] = []
    collection = bpy.data.collections.get(HELPERS)
    if collection is None:
        return removed
    for obj in list(collection.all_objects):
        removed.append(obj.name)
        bpy.data.objects.remove(obj, do_unlink=True)
    bpy.data.collections.remove(collection)
    return removed


def fill_sway(obj: bpy.types.Object) -> int:
    """Put every vertex of a dangly mesh into its sway weight group.

    KotorBlender reads the sway weight of every vertex, and it stops with
    "Vertex not in group" when one is missing. A missing vertex gets 0.
    """
    if obj.kb.meshtype != "DANGLYMESH":
        return 0
    group = obj.vertex_groups.get(obj.kb.constraints or "constraints")
    if group is None:
        raise RuntimeError(f"{obj.name} is a dangly mesh without a sway weight group.")
    missing = [v.index for v in obj.data.vertices if all(g.group != group.index for g in v.groups)]
    if missing:
        group.add(missing, 0.0, "REPLACE")
    return len(missing)


def check_mesh(obj: bpy.types.Object) -> dict:
    mesh = obj.data
    names = [layer.name for layer in mesh.uv_layers]
    if names != ["UVMap"]:
        raise RuntimeError(f"{obj.name} has the texture coordinate layers {names}. It must have only UVMap.")
    mesh.calc_loop_triangles()
    links = [len([g for g in v.groups if g.weight > 0.0]) for v in mesh.vertices]
    return {
        "type": obj.kb.meshtype,
        "vertices": len(mesh.vertices),
        "triangles": len(mesh.loop_triangles),
        "most_links": max(links) if links else 0,
        "groups": len(obj.vertex_groups),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--baked", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--model", default="p_bastilabb")
    parser.add_argument("--texture", default="p_bastilabb01", help="the texture, or several separated by commas")
    parser.add_argument("--report", required=True, help="where to write the JSON report, outside the mod folder")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.baked).resolve()))
    report: dict = {"baked": str(Path(args.baked).resolve()), "removed": remove_helpers(), "meshes": {}}
    textures = [t.strip() for t in args.texture.split(",") if t.strip()]
    drawn = [o for o in bpy.data.objects if o.type == "MESH" and o.kb.render]
    stray = [o.name for o in drawn if (o.kb.bitmap or "").lower() not in {t.lower() for t in textures}]
    report["drawn_with_other_textures"] = stray
    for obj in [o for t in textures for o in drawn_meshes(t)]:
        report["meshes"][obj.name] = check_mesh(obj)
        report["meshes"][obj.name]["sway_weights_added"] = fill_sway(obj)
    report["triangles"] = sum(m["triangles"] for m in report["meshes"].values())
    for obj in bpy.context.selected_objects:
        obj.select_set(False)
    target = out / f"{args.model}.mdl"
    result = bpy.ops.kb.mdlexport(filepath=str(target))
    report["export_result"] = sorted(result)
    report["written"] = target.exists() and target.with_suffix(".mdx").exists()
    report["seconds"] = round(time.time() - started, 1)
    Path(args.report).write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[game_export] {json.dumps(report)}", flush=True)
    if not report["written"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
