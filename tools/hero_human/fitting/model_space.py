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
# How far the exporter may move the skin that the underwear hides inward, in metres (`cloth_skin.SINK`), with a little room.
SUNK = 0.0105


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


def ways(glb: Path) -> dict:
    """For each bone in the skin of a body model, the way from the pose of its mesh to the rest pose of the skeleton, 4 x 4, in the axes of the
    game's models. `glb` is the model before it is packed. A packed model has no such matrix for a bone that carries no skin."""
    g, _, nodes, _, world, _, acc = mhr.load_glb(glb)
    skin = g["skins"][next(n["skin"] for n in nodes if "mesh" in n)]
    binds = acc(skin["inverseBindMatrices"]).astype(np.float64).reshape(-1, 4, 4).transpose(0, 2, 1)
    axes = np.array([[1.0, 0, 0, 0], [0, 0, -1, 0], [0, 1, 0, 0], [0, 0, 0, 1]])
    return {nodes[k]["name"]: axes @ world[k] @ b @ axes.T for k, b in zip(skin["joints"], binds)}


def numbers(name: str, v: np.ndarray, uv: np.ndarray, body: dict, bare: tuple | None) -> np.ndarray:
    """For each point of a packed skin mesh, the number of its point in our own body `body`.

    The exporter moves the skin that the underwear hides inward by up to 10 mm, so that it does not come through in a deep
    bend. Such a point is not at its place any more. `bare` has the points and the texture places of the bare body in the
    same model, whose skin has not moved. The point is found through its texture place there.
    """
    worn = body["v"] + body["held"]
    d, i = c.B.cKDTree(worn).query(v)
    sunk = np.nonzero(d > 2e-4)[0]
    if not len(sunk):
        return i
    off = d.max()
    if bare is not None:
        there, mine = c.B.cKDTree(body["v"]).query(bare[0])
        far, near = c.B.cKDTree(bare[1]).query(uv[sunk], k=8)
        away = np.linalg.norm(worn[mine[near]] - v[sunk, None], axis=2)
        away[(far > 1e-5) | (there[near] > 2e-4)] = np.inf
        best = away.argmin(1)
        off = away[np.arange(len(sunk)), best].max()
        i[sunk] = mine[near[np.arange(len(sunk)), best]]
    if off > SUNK:
        raise ValueError(f"{name}: the model has another body than the sliders ({1000 * off:.2f} mm)")
    return i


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
