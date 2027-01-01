"""The underwear that the body model already wears. Clothes need room for it, and what they always cover is left out.

Its movement with the sliders comes from the slider bank of the base mod, and its skin weights come from the body model.
So it lies here exactly where the game draws it.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import core as c
import model_space as ms
import motion as mo
from bank_file import BankFile
from contact import Contact, tensor, torch

MODELS = ms.BODIES / "mod2_tmp"


class Underwear:
    """All underwear meshes of one gender as one mesh. `at` tells which triangles belong to which mesh of the model."""

    def __init__(self, gender: str) -> None:
        folder, stem = MODELS / gender / c.PREFIX[gender], c.BODY_MODEL[gender]
        g, _, nodes, _, _, _, acc = ms.mhr.load_glb(folder / f"{stem}_mhr.glb")
        names = mo.motion(gender).at
        vs, fs, ws, self.at, n, m = [], [], [], {}, 0, 0
        for nd in nodes:
            if "mesh" in nd and "underwear" in nd["name"]:
                p = g["meshes"][nd["mesh"]]["primitives"][0]
                v = ms.to_body(acc(p["attributes"]["POSITION"]).astype(float))
                f = acc(p["indices"]).reshape(-1, 3).astype(int)
                bones = np.array([names[nodes[k]["name"]] for k in g["skins"][nd["skin"]]["joints"]])
                w = np.zeros((len(v), len(names)))
                np.add.at(w, (np.arange(len(v))[:, None], bones[acc(p["attributes"]["JOINTS_0"]).astype(int)]), acc(p["attributes"]["WEIGHTS_0"]).astype(float))
                self.at[nd["name"]] = slice(m, m + len(f))
                vs.append(v)
                fs.append(f + n)
                ws.append(w)
                n, m = n + len(v), m + len(f)
        f, w = np.concatenate(fs), np.concatenate(ws)
        # Points that share a place keep one number here, so that the mesh has no open seams.
        self.v, new, first = c.weld(np.concatenate(vs))
        self.f, self.w = new[f], w[first] / w[first].sum(1, keepdims=True)
        self.moves = self._moves(gender, folder / "packed_body_unp" / f"{stem}.glb")
        self._over(gender)

    def _moves(self, gender: str, model) -> dict:
        """How each point moves with every channel of the bank."""
        bank = BankFile.read(ms.BODIES / "mod2/mpfb_morphs" / f"{ms.BANK[gender]}.mpfbm")
        place = ms.places(model)
        # For each point, a point of the packed model that lies on the same place.
        mine = [i for i, m in enumerate(bank.meshes) if "underwear" in m[1]]
        allv = np.concatenate([place[bank.meshes[i][1]][0] for i in mine])
        start = dict(zip(mine, np.cumsum([0] + [bank.meshes[i][2] for i in mine])))
        d, same = c.B.cKDTree(allv).query(self.v)
        if d.max() > 3e-4:
            raise ValueError(f"The underwear of the {gender} model is not the one of its slider bank ({1000 * d.max():.2f} mm)")
        out = {}
        for name, rows in bank.channels.items():
            move = np.zeros_like(allv)
            for mesh, scale, ids, p, _ in rows:
                if mesh in start:
                    move[start[mesh] + ids.astype(int)] = ms.from_mesh(p.astype(float) * scale)
            out[name] = move[same]
        return out

    def _over(self, gender: str) -> None:
        """Ties the underwear to the skin below it, to measure how thick it is on every body."""
        b = c.body(gender)
        self.worn, moves = tensor(b["v"] + b["held"]), c.moves(gender)
        self.channels = {n: i for i, n in enumerate(moves)}
        self.body = tensor(np.stack(list(moves.values())))
        self.contact = Contact(self.v, b["v"] + b["held"], b["f"])
        d, self.near = c.B.cKDTree(self.v).query(b["v"] + b["held"], k=6, distance_upper_bound=0.018)
        self.near[~np.isfinite(d)] = len(self.v)
        self.thick = self.thickness([])

    def on(self, parts) -> np.ndarray:
        """The underwear on the body of a list of (channel, weight)."""
        return self.v + sum((w * self.moves[n] for n, w in parts if n in self.moves), np.zeros_like(self.v))

    def thickness(self, parts) -> np.ndarray:
        """How far the underwear stands off each point of the skin. The skin beside its edge has the same room."""
        i = [self.channels[n] for n, _ in parts]
        skin = self.worn + (torch.tensordot(tensor([w for _, w in parts]), self.body[i], 1) if i else 0)
        return np.append(np.maximum(self.contact.measure(self.on(parts), skin), 0), 0)[self.near].max(1)


@lru_cache(maxsize=2)
def underwear(gender: str) -> Underwear:
    return Underwear(gender)
