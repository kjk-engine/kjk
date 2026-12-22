"""The axes of the game's models, and where the points of a packed model are.

Our bodies have the character's left on +X and the front on +Z. A .glb file has both the other way round, and the game's
meshes have Z up.
"""
from __future__ import annotations

import hashlib
import sys
from pathlib import Path

import numpy as np

import core as c

if str(c.REPO / "tools/mpfb_mannequin") not in sys.path:
    sys.path.append(str(c.REPO / "tools/mpfb_mannequin"))
import export_mhr_to_kjk_studio as mhr  # noqa: E402

BODIES = c.WORK / "h4_body"
BANK = {"female": "mpfbf", "male": "mpfbm"}
# How much a difference in the texture place counts beside a difference in the place, when points are found again.
UV = 0.002


def short(name: str, most: int = 12) -> str:
    """A name of at most `most` letters for a file of the game. A long name is cut, and four letters keep it different from others.

    The game allows 16 letters. A texture needs three for its ending and one for the number of its material, and a model
    needs five for "_lod1".
    """
    plain = name.replace("_", "")
    return plain if len(plain) <= most else plain[: most - 4] + hashlib.sha1(name.encode()).hexdigest()[:4]


def to_body(p: np.ndarray) -> np.ndarray:
    """From the axes of a .glb file to ours, and back again."""
    return p * np.array([-1.0, 1.0, -1.0])


def to_mesh(d: np.ndarray) -> np.ndarray:
    """From the axes of our bodies to those of the game's meshes."""
    g = to_body(d)
    return np.stack([g[:, 0], -g[:, 2], g[:, 1]], 1)


def from_mesh(d: np.ndarray) -> np.ndarray:
    """From the axes of the game's meshes to those of our bodies."""
    return to_body(np.stack([d[:, 0], d[:, 2], -d[:, 1]], 1))


def places(glb: Path) -> dict:
    """The points and texture places of every mesh of a model, in the order of the game."""
    g, _, nodes, _, world, _, acc = mhr.load_glb(glb)
    out = {}
    for i, nd in enumerate(nodes):
        if "mesh" in nd:
            p = g["meshes"][nd["mesh"]]["primitives"][0]["attributes"]
            v = acc(p["POSITION"]).astype(np.float64) @ world[i][:3, :3].T + world[i][:3, 3]
            out[nd["name"]] = (to_body(v), acc(p["TEXCOORD_0"]).astype(np.float64))
    return out
