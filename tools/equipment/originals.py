"""Takes the original body models and their textures out of the installed games.

    python originals.py k1 pmbhm pmbh01        unpacks one model and one texture

The files go to the work folder, which git ignores. They never belong into the repository.
"""
from __future__ import annotations

import sys
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image

from common import GENDER, SOURCES, core, run
from read_files import read_gltf, without

SIZE = "m"              # the middle size of the three sizes that KOTOR has for each body
NAKED = {"m": "pmbam", "f": "pfbam"}


def model(game: str, name: str) -> Path:
    """The unpacked .glb file of a model."""
    folder = SOURCES / game / name
    done = folder / "model.glb"
    if not done.is_file():
        folder.mkdir(parents=True, exist_ok=True)
        for e in ("mdl", "mdx"):
            run("extract", game, f"{name}.{e}", "--out", folder)
        run("mdl", "unpack", folder / f"{name}.mdl", "--out", folder)
        # The unpacked file has the name that stands inside the model, and that is not always the name of the file.
        next(p for p in folder.glob("*.glb")).replace(done)
    return done


def texture(game: str, name: str) -> Path:
    folder = SOURCES / game / "textures"
    done = folder / f"{name.lower()}.png"
    if not done.is_file():
        folder.mkdir(parents=True, exist_ok=True)
        run("texture", game, name, "--out", folder)
        for p in folder.glob("*.png"):
            if p.stem.lower() == name.lower() and p.name != done.name:
                p.replace(done)
    return done


def picture(game: str, name: str) -> np.ndarray:
    """A texture as numbers from 0 to 1, with its alpha, in the brightness steps of the screen."""
    return np.asarray(Image.open(texture(game, name)).convert("RGBA"), np.float32) / 255


@lru_cache(maxsize=8)
def garment(game: str, name: str):
    """The drawn meshes of a model. Boxes around the bones and shadow meshes are left out."""
    g = read_gltf(model(game, name))
    boxes = np.isin(g.mat, [i for i, m in enumerate(g.materials) if m.name.lower().startswith("mat_") or m.name.lower() in ("plain", "null")])
    g = without(g, boxes) if boxes.any() else g
    # Two faces on the same points draw the back of thin cloth. One is enough, because linings are made later.
    _, first = np.unique(np.sort(g.f, 1), axis=0, return_index=True)
    twin = np.ones(len(g.f), bool)
    twin[first] = False
    return without(g, twin) if twin.any() else g


def body_model(letter: str, side: str) -> str:
    return f"p{side}b{letter}{SIZE}"


def naked(side: str):
    """The body in underwear of KOTOR 1. All outfits of both games were built around it."""
    return garment("k1", NAKED[side])


if __name__ == "__main__":
    game, name, *tex = sys.argv[1:]
    g = garment(game, name)
    print(name, len(g.v), "points", len(g.f), "triangles", [m.name for m in g.materials], g.meshes)
    print("size", np.round(np.ptp(g.v, 0), 3), "low", np.round(g.v.min(0), 3), "bones", len(g.bones))
    for t in tex:
        print(t, picture(game, t).shape)
