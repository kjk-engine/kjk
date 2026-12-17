"""Print a model's nodes, meshes, bones and hooks.

For each model the census gives:
- the model's name, its supermodel, its classification and its node count;
- how many triangles it has in all, and how many of them are drawn;
- every mesh with its kind, triangles, vertices, texture, and the bones a skin uses;
- every dummy node, which is where KOTOR keeps its hooks;
- the animations the file holds.

A mesh counts as drawn when its render flag is on and its texture is not
`null`. The other meshes are the shapes of the bones.

Usage:
    python mdl_census.py model.mdl [more.mdl ...] [--json out.json] [--all-nodes]
    python mdl_census.py a.mdl --compare b.mdl
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import mdl  # noqa: E402


def skin_bones(node: mdl.Node) -> list[str]:
    """The bones that move at least one vertex of a skin, in bone index order."""
    used = set()
    for indices, weights in zip(node.skin.indices, node.skin.weights):
        for index, weight in zip(indices, weights):
            if index >= 0 and weight > 0:
                used.add(index)
    return [node.skin.bones[i] if i < len(node.skin.bones) else f"#{i}" for i in sorted(used)]


def census(model: mdl.Model) -> dict:
    meshes = []
    total = drawn = 0
    for node in model.nodes:
        if not node.mesh:
            continue
        tris = len(node.mesh.faces)
        total += tris
        if node.mesh.drawn:
            drawn += tris
        entry = {
            "name": node.name,
            "kind": node.kind,
            "parent": node.parent,
            "triangles": tris,
            "vertices": node.mesh.num_verts,
            "texture": node.mesh.texture1 or "",
            "texture2": node.mesh.texture2 or "",
            "render": node.mesh.render,
            "drawn": node.mesh.drawn,
            "transparency_hint": node.mesh.transparency_hint,
            "mdx_bitmap": f"0x{node.mesh.mdx_bitmap:04x}",
        }
        if node.skin:
            bones = skin_bones(node)
            entry["bones"] = bones
            entry["bonemap_bones"] = len([b for b in node.skin.bonemap if b >= 0])
        if node.dangly:
            entry["dangly"] = {
                "displacement": node.dangly.displacement,
                "tightness": node.dangly.tightness,
                "period": node.dangly.period,
                "constraints": len(node.dangly.constraints),
            }
        meshes.append(entry)
    dummies = [n.name for n in model.nodes if n.kind == "dummy"]
    return {
        "file": model.path.name,
        "name": model.name,
        "game": model.game,
        "supermodel": model.supermodel,
        "classification": model.classification,
        "animation_root": model.anim_root,
        "nodes": len(model.nodes),
        "triangles": total,
        "drawn_triangles": drawn,
        "meshes": meshes,
        "dummies": dummies,
        "animations": [
            {"name": a.name, "length": round(a.length, 4), "transition": a.transition, "root": a.root, "events": len(a.events)}
            for a in model.animations
        ],
        "node_order": [n.name for n in model.nodes],
    }


def print_census(c: dict, all_nodes: bool) -> None:
    print(f"== {c['file']}  (model {c['name']}, {c['game']})")
    print(f"supermodel {c['supermodel']}, classification {c['classification']}, animation root {c['animation_root']}")
    print(f"{c['nodes']} nodes. {c['triangles']} triangles, of which {c['drawn_triangles']} are drawn.")
    print("drawn meshes:")
    for m in c["meshes"]:
        if not m["drawn"]:
            continue
        line = f"  {m['name']:<14} {m['kind']:<7} {m['triangles']:>5} tris {m['vertices']:>5} verts  texture {m['texture']}"
        if "bones" in m:
            line += f"  {len(m['bones'])} bones: {', '.join(m['bones'])}"
        if "dangly" in m:
            d = m["dangly"]
            line += f"  dangly period {d['period']:g} tightness {d['tightness']:g} displacement {d['displacement']:g}"
        print(line)
    hidden = [m for m in c["meshes"] if not m["drawn"]]
    print(f"meshes not drawn ({len(hidden)}): " + ", ".join(f"{m['name']}[{m['texture'] or '-'}]" for m in hidden))
    print(f"dummy nodes ({len(c['dummies'])}): " + ", ".join(c["dummies"]))
    if c["animations"]:
        print(f"animations ({len(c['animations'])}): " + ", ".join(f"{a['name']} {a['length']}s" for a in c["animations"]))
    else:
        print("animations: none")
    if all_nodes:
        print("node order: " + ", ".join(c["node_order"]))
    print()


def compare(a: dict, b: dict) -> None:
    print(f"== {a['file']} against {b['file']}")
    names_a, names_b = set(a["node_order"]), set(b["node_order"])
    only_a, only_b = sorted(names_a - names_b), sorted(names_b - names_a)
    print(f"nodes only in {a['file']} ({len(only_a)}): {', '.join(only_a) or 'none'}")
    print(f"nodes only in {b['file']} ({len(only_b)}): {', '.join(only_b) or 'none'}")
    meshes_a = {m["name"]: m for m in a["meshes"]}
    meshes_b = {m["name"]: m for m in b["meshes"]}
    for name in sorted(set(meshes_a) & set(meshes_b)):
        ma, mb = meshes_a[name], meshes_b[name]
        diffs = [
            key
            for key in ("kind", "triangles", "vertices", "texture", "render", "bones", "dangly")
            if ma.get(key) != mb.get(key)
        ]
        if diffs:
            print(f"  mesh {name}: " + "; ".join(f"{k} {ma.get(k)} -> {mb.get(k)}" for k in diffs))
    print()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("models", nargs="+")
    parser.add_argument("--json", help="also write the census as JSON")
    parser.add_argument("--all-nodes", action="store_true", help="print every node name in file order")
    parser.add_argument("--compare", help="compare the first model with this one")
    args = parser.parse_args()
    results = [census(mdl.load(path)) for path in args.models]
    for c in results:
        print_census(c, args.all_nodes)
    if args.compare:
        compare(results[0], census(mdl.load(args.compare)))
    if args.json:
        Path(args.json).write_text(json.dumps(results, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
