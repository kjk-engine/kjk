"""Fits our head to a head of the original game: `python original_heads.py p_carthh [more heads] [--game k1]`.

The original head is unpacked from the installed game and drawn from seven sides in even light. The head model's points are
found in the pictures, and the most likely face that explains all pictures together is solved. The results stay in
`hero/originals/<head>/`, because they are made from the game's own files.
"""
from __future__ import annotations

import argparse
import json
import os
import struct
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image

import common as c

FOLDER = c.HERO / "originals"
VIEWS = [(0, 0), (-28, 0), (28, 0), (-55, 0), (55, 0), (-15, 14), (15, -14)]
SIZE, FOCAL, FAR = 768, 3200.0, 1.45


def blender() -> str:
    return str(sorted(Path("C:/Program Files/Blender Foundation").glob("*/blender.exe"))[-1])


def drawn_parts(glb: Path) -> dict:
    """The meshes that the game draws, with their textures. The others only cast shadows."""
    b = glb.read_bytes()
    g = json.loads(b[20 : 20 + struct.unpack("<I", b[12:16])[0]])
    out = {}
    for nd in g["nodes"]:
        if "mesh" in nd:
            m = g["materials"][g["meshes"][nd["mesh"]]["primitives"][0].get("material", 0)]["name"]
            if not m.startswith("mat_"):
                out[nd["name"]] = m
    return out


def unpack(name: str, game: str) -> Path:
    mhr = c.exporter()
    out = FOLDER / name
    if not (out / "parts.json").is_file():
        out.mkdir(parents=True, exist_ok=True)
        for e in ("mdl", "mdx"):
            mhr.run_kjk(["extract", game, f"{name}.{e}", "--out", str(out)], capture=True)
        mhr.run_kjk(["mdl", "unpack", str(out / f"{name}.mdl"), "--out", str(out)], capture=True)
        parts = drawn_parts(out / f"{name}.glb")
        for t in sorted(set(parts.values())):
            mhr.run_kjk(["texture", game, t, "--out", str(out)], capture=True)
        (out / "parts.json").write_text(json.dumps(parts, indent=1), encoding="utf8")
    return out


def draw(folder: Path, name: str) -> list[Path]:
    pictures = [folder / f"view{k}.png" for k in range(len(VIEWS))]
    if not all(p.is_file() for p in pictures):
        job = {"glb": str(folder / f"{name}.glb"), "parts": json.loads((folder / "parts.json").read_text(encoding="utf8")), "folder": str(folder),
               "views": VIEWS, "size": SIZE, "focal": FOCAL, "far": FAR, "out": [str(p) for p in pictures]}
        (folder / "job.json").write_text(json.dumps(job), encoding="utf8")
        r = subprocess.run([blender(), "-b", "--factory-startup", "-P", str(Path(__file__).with_name("original_heads_blender.py")), "--", str(folder / "job.json")], capture_output=True, text=True)
        if not all(p.is_file() for p in pictures):
            raise RuntimeError(r.stdout[-2000:] + r.stderr[-2000:])
    return pictures


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("heads", nargs="+")
    p.add_argument("--game", default="k1")
    p.add_argument("--again", action="store_true", help="draw and find the points again")
    a = p.parse_args()
    todo, every = [], []
    for name in a.heads:
        try:
            f = unpack(name, a.game)
            draw(f, name)
        except Exception as e:  # noqa: BLE001 - one odd head must not stop the others
            print(f"{name} failed: {str(e)[-300:]}", flush=True)
            continue
        if a.again:
            for x in (*f.glob("view*.png"), f / "points.npz"):
                x.unlink(missing_ok=True)
        pics = draw(f, name)
        if not (f / "points.npz").is_file():
            todo.append((f, len(pics)))
            every += [str(x) for x in pics]
        print(name, "drawn", flush=True)
    if todo:
        from find_landmarks import find

        # The drawings show every head at the same place: 2.5 cm below the eyes is the middle.
        k, m = FOCAL / FAR, SIZE / 2
        r = find(every, [(m - 0.10 * k, m - 0.15 * k, m + 0.10 * k, m + 0.16 * k)] * len(every))
        at = 0
        for f, n in todo:
            cam = np.load(f / "cameras.npz")
            np.savez(f / "points.npz", points=r["points"][at : at + n], weights=r["weights"][at : at + n], index=r["index"], size=r["size"][at : at + n], **{k: cam[k] for k in cam.files})
            at += n


if __name__ == "__main__":
    main()
