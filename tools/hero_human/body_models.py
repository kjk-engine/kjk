"""Takes the bare body out of the body models of a finished character: `python body_models.py <Studio mod> <finished mod> <body> [--name p_candba]`.

The body models for Studio hold two versions of the skin. One is worn under clothes and has no skin where the clothes are.
The other is whole, and Studio shows only one of them. A game draws every part, so a finished character has only the first.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import struct
from pathlib import Path

import common as c

mhr = c.exporter()


def without_bare(glb: Path, sidecar: Path) -> int:
    """Removes the bare parts from an unpacked model. Returns how many there were."""
    d = glb.read_bytes()
    n = struct.unpack("<I", d[12:16])[0]
    g, rest = json.loads(d[20 : 20 + n]), d[20 + n :]
    names = [nd["name"] for nd in g["nodes"] if "mesh" in nd and "bare" in nd["name"].lower()]
    if not names:
        return 0
    gone = {i for i, nd in enumerate(g["nodes"]) if nd["name"] in names}
    if any(set(nd.get("children", [])) - gone for i, nd in enumerate(g["nodes"]) if i in gone):
        raise ValueError(f"{glb.name} has bones below a bare part")
    # The parts lie behind the bones, but every number is renewed so that their order does not matter.
    new = {i: k for k, i in enumerate(i for i in range(len(g["nodes"])) if i not in gone)}
    nodes = [nd for i, nd in enumerate(g["nodes"]) if i not in gone]
    for nd in nodes:
        if "children" in nd:
            nd["children"] = [new[k] for k in nd["children"] if k in new]
            if not nd["children"]:
                del nd["children"]
    g["nodes"] = nodes
    for s in g["scenes"]:
        s["nodes"] = [new[k] for k in s["nodes"] if k in new]
    for s in g.get("skins", []):
        s["joints"] = [new[k] for k in s["joints"]]
        if "skeleton" in s:
            s["skeleton"] = new[s["skeleton"]]
    if g.get("animations"):
        raise ValueError(f"{glb.name} has animations, which this script does not know")
    text = json.dumps(g, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    glb.write_bytes(struct.pack("<4sII", b"glTF", 2, 20 + len(text) + len(rest)) + struct.pack("<I4s", len(text), b"JSON") + text + rest)
    head, *blocks = re.split(r"(?m)^(?=\[\[)", sidecar.read_text(encoding="utf-8"))
    keep = [b for b in blocks if not any(f'node = "{x}"' in b for x in names)]
    sidecar.write_text(head + "".join(keep), encoding="utf-8")
    return len(names)


def rename(glb: Path, sidecar: Path, old: str, new: str) -> None:
    """Gives an unpacked body another name, and its skin the texture that belongs to that name."""
    d = glb.read_bytes()
    n = struct.unpack("<I", d[12:16])[0]
    g, rest = json.loads(d[20 : 20 + n]), d[20 + n :]
    for nd in g["nodes"]:
        if nd["name"].lower() == old:
            nd["name"] = new
    text = json.dumps(g, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    glb.write_bytes(struct.pack("<4sII", b"glTF", 2, 20 + len(text) + len(rest)) + struct.pack("<I4s", len(text), b"JSON") + text + rest)
    t = sidecar.read_text(encoding="utf-8")
    t = re.sub(r'(?m)^name = "[^"]*"', f'name = "{new}"', t, count=1)
    root = re.sub(r"_lod\d$", "", old)
    sidecar.write_text(t.replace(f'bitmap = "{root}01"', f'bitmap = "{re.sub(r"_lod[0-9]$", "", new)}01"').replace(f'node = "{old}"', f'node = "{new}"'), encoding="utf-8")


def finish(source: Path, mod: Path, body: str, name: str | None = None) -> None:
    """Makes the body models of a finished character in `mod` from the ones in the mod `source`."""
    name = name or body
    (mod / "override").mkdir(parents=True, exist_ok=True)
    for end in ("", "_lod1", "_lod2"):
        path = source / "override" / f"{body}{end}.mdl"
        if not path.is_file():
            continue
        work = c.HERO / "build" / "worn" / f"{name}{end}"
        shutil.rmtree(work, ignore_errors=True)
        (work / "out").mkdir(parents=True)
        mhr.run_kjk(["mdl", "unpack", str(path), "--out", str(work)], capture=True)
        glb, sidecar = work / f"{path.stem}.glb", work / f"{path.stem}.kjkmdl.toml"
        count = without_bare(glb, sidecar)
        if name != body:
            rename(glb, sidecar, path.stem, f"{name}{end}")
        mhr.run_kjk(["mdl", "pack", str(glb), "--meta", str(sidecar), "--reference", str(path),
                     "--auto-split-skin", "--optimize-cache", "--allow-bone-drift", "--out", str(work / "out"), "--json"], capture=True)
        for e in ("mdl", "mdx"):
            os.replace(work / "out" / f"{name}{end}.{e}", mod / "override" / f"{name}{end}.{e}")
        c.take_all_light(mod / "override" / f"{name}{end}.mdl")
        print(f"{name}{end}: {count} bare parts removed", flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("source", type=Path, help="the mod with the body models for Studio")
    p.add_argument("mod", type=Path, help="the mod of the finished character")
    p.add_argument("body", help="the body's name in the first mod, such as p_carthba")
    p.add_argument("--name", help="another name for the finished body, such as p_candba")
    a = p.parse_args()
    finish(a.source.resolve(), a.mod.resolve(), a.body, a.name)
