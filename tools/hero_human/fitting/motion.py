"""Puts bodies and garments into the poses of the game's clips, many bodies at once.

`body_shape/posed.py` reads the movement of every bone from the game's own pose code. That takes a while, so the result
is kept on disk. The skin weights of the body come from the same place, so garments get exactly the weights of the game.
"""
from __future__ import annotations

import hashlib
import os
import time
from functools import lru_cache

import numpy as np

import core as c
from contact import tensor, torch

BODY_MOD = c.WORK / "h4_body/mod2"
CACHE = c.OUTFITS / "cache"
HEADS = {"female": "p_bastilah", "male": "p_carthh"}


class Motion:
    """The poses of one gender. `w` holds the body's skin weights: body points x bones."""

    def __init__(self, gender: str) -> None:
        self.gender = gender
        path = CACHE / f"motion_{gender}.npz"
        model = BODY_MOD / "override" / f"{c.BODY_MODEL[gender]}.mdl"
        # The file beside it names the program that made the poses. It is not in the file itself, so a new program that gives the same poses
        # gives the same file, and no garment has to be built again.
        note, program = path.with_suffix(".program"), self._program()
        if not path.is_file() or path.stat().st_mtime < model.stat().st_mtime or program not in ("", note.read_text() if note.is_file() else None):
            self._make(path)
            note.write_text(program)
        with np.load(path) as z:
            self.names = [str(x) for x in z["names"]]
            self.parent, self.rest, self.world, self.move, self.known = z["parent"], z["rest"], z["world"], z["move"], z["known"]
            self.poses = [str(x) for x in z["poses"]]
            w = z["w"].astype(np.float64)
        self.at = {n: i for i, n in enumerate(self.names)}
        # The head is a model of its own, so the body gives no movement for the neck. It comes from the bones themselves.
        self.neck = "neck_g" if "neck_g" in self.at else "headhook"
        if self.neck == "neck_g":
            self._turn_like_the_head()
        for n in {"necklwr_g", self.neck} & set(self.names):
            i = self.at[n]
            self.move[:, i] = (self.world[:, i] @ np.linalg.inv(self.rest[i]))[:, :3]
        self.w = self._fill(w)

    def _program(self) -> str:
        """The contents of `posedump.exe` as a short number, or nothing on a computer that only has the stored poses."""
        import posed

        exe = posed.KIT / "bin/posedump.exe"
        return hashlib.blake2b(exe.read_bytes(), digest_size=10).hexdigest() if exe.is_file() else ""

    def _make(self, path) -> None:
        from posed import CLIPS, Posed

        p = Posed(self.gender, BODY_MOD)
        move = np.stack(p.move)
        if any("hlp_" in n for n in p.names):
            move = self._bound(p, move)
        path.parent.mkdir(parents=True, exist_ok=True)
        ok, w = p.body[0], p.body[1].toarray()
        new = path.with_name(f"{path.stem}.{os.getpid()}.new.npz")
        np.savez_compressed(new, names=np.array(p.names), parent=np.array(p.par), rest=p.rest, world=np.stack(p.world), move=move,
                            known=ok, w=np.where(ok[:, None], w, 0).astype(np.float32), poses=np.array(CLIPS[self.gender]))
        for left in reversed(range(50)):          # Windows does not replace a file while another program reads it
            try:
                new.replace(path)
                break
            except PermissionError:
                if not left:
                    raise
                time.sleep(0.2)

    def _bound(self, p, learnt: np.ndarray) -> np.ndarray:
        """The movement of every bone from its bind matrix. `posed.py` learns it from the skin on the bone. On a body with helper bones that fails for
        a bone with little or no skin, such as the forearm. A bone without a bind matrix keeps what was learnt."""
        from model_space import ways

        out, world = learnt.copy(), np.stack(p.world)
        for n, way in ways(BODY_MOD.with_name(BODY_MOD.name + "_tmp") / self.gender / c.PREFIX[self.gender] / f"{c.BODY_MODEL[self.gender]}_mhr.glb").items():
            if n in p.names:
                i = p.names.index(n)
                out[:, i] = (world[:, i] @ np.linalg.inv(p.rest[i]) @ way)[:, :3]
        # Both ways must put the skin in the same place.
        ok, w, _, v = p.body
        some, w = np.nonzero(ok)[0][::7], np.asarray(w.todense())
        q = np.c_[v[some], np.ones(len(some))]
        off = max(np.linalg.norm(np.einsum("vb,bij,vj->vi", w[some], out[k] - learnt[k], q, optimize=True), axis=1).max() for k in range(0, len(out), 5))
        if off > 0.0005:
            raise SystemExit(f"The bind matrices of the {self.gender} body put its skin up to {1000 * off:.1f} mm away from where the game puts it")
        return out

    def _turn_like_the_head(self) -> None:
        """The neck bone of the old body model stands in another place than that of the new head, and only the head shows a neck."""
        i, up = self.at[self.neck], self.parent[self.at[self.neck]]
        old = np.linalg.inv(self.rest[up]) @ self.rest[i]
        move = np.eye(4)
        move[:3, 3] = to_game(head_neck(self.gender)[0]) - old[:3, 3]
        self.rest[i] = self.rest[up] @ move @ old
        for p in range(len(self.world)):
            self.world[p, i] = self.world[p, up] @ move @ np.linalg.inv(self.world[p, up]) @ self.world[p, i]

    def _fill(self, w: np.ndarray) -> np.ndarray:
        """The body model ends at the neck. The points above it take the weights of the head: the lowest skin stays with the chest."""
        b = c.body(self.gender)
        lost = ~self.known
        w[lost] = w[self.known][c.B.cKDTree(b["v"][self.known]).query(b["v"][lost])[1]]
        _, at, turns = head_neck(self.gender)
        head = turns[c.B.cKDTree(at + b["at"]["necklwr_g"]).query(b["v"])[1]] * lost
        only = np.zeros(len(self.names))
        only[self.at[self.neck]] = 1.0
        return w * (1 - head[:, None]) + head[:, None] * only

    def bones(self, pose: int, joints: dict | None = None) -> np.ndarray:
        """Each bone's 3x4 matrix in the axes of our bodies. `joints` tells how far each bone's joint moved with the shape."""
        m = self.move[pose].copy()
        if joints:
            n = len(self.names)
            shift, world = np.zeros((n, 3)), np.zeros((n, 3))
            for i, name in enumerate(self.names):
                up = self.parent[i]
                own = joints.get(name)
                shift[i] = to_game(np.asarray(own, float)) if own is not None else shift[up] if up >= 0 else 0
                if up >= 0:
                    world[i] = world[up] + self.world[pose][up][:3, :3] @ (self.rest[up][:3, :3].T @ (shift[i] - shift[up]))
            m[:, :, 3] += world - np.einsum("nij,nj->ni", m[:, :, :3], shift)
        # From the game's axes to ours, on both sides.
        a = FROM_GAME
        out = np.empty_like(m)
        out[:, :, :3] = a @ m[:, :, :3] @ a.T
        out[:, :, 3] = m[:, :, 3] @ a.T
        return out


FROM_GAME = np.array([[-1.0, 0, 0], [0, 0, 1], [0, 1, 0]])


def to_game(v):
    return np.stack([-v[..., 0], v[..., 2], v[..., 1]], -1)


@lru_cache(maxsize=2)
def head_neck(gender: str) -> tuple:
    """The neck of the head model: where its neck bone turns, its points, and how much each point goes with that bone.

    The places are measured from the lower neck, where the head hangs on the body, in the axes of our bodies.
    """
    from model_space import mhr, to_body

    g, _, nodes, _, world, _, acc = mhr.load_glb(c.HERO / "build" / HEADS[gender] / "packed" / f"{HEADS[gender]}.glb")
    at = {n.get("name"): i for i, n in enumerate(nodes)}
    root = np.linalg.inv(world[at["necklwr_g"]])
    points, turns = [], []
    for n in nodes:
        if "skin" not in n or "mesh" not in n:
            continue
        a = g["meshes"][n["mesh"]]["primitives"][0]["attributes"]
        still = np.array([nodes[k]["name"] == "necklwr_g" for k in g["skins"][n["skin"]]["joints"]])
        v = acc(a["POSITION"]).astype(float)
        points.append(v @ root[:3, :3].T + root[:3, 3])
        turns.append(1 - (acc(a["WEIGHTS_0"]) * still[acc(a["JOINTS_0"]).astype(int)]).sum(1))
    return to_body((root @ world[at["neck_g"]])[None, :3, 3])[0], to_body(np.concatenate(points)), np.concatenate(turns)


@lru_cache(maxsize=2)
def motion(gender: str) -> Motion:
    return Motion(gender)


def skin(p, w, bones):
    """The points of many bodies in a pose: bodies x points x 3. `bones` is bodies x bones x 3 x 4."""
    p = p if torch.is_tensor(p) else tensor(p)
    p = p[None] if p.ndim == 2 else p
    w = w if torch.is_tensor(w) else tensor(w)
    bones = bones if torch.is_tensor(bones) else tensor(bones)
    m = torch.einsum("pj,bjxy->bpxy", w, bones)
    return torch.einsum("bpxy,bpy->bpx", m[..., :3], p) + m[..., 3]


def joints_of(gender: str, parts) -> dict:
    """How far each bone moves for a list of (channel, weight), corrections included."""
    out: dict = {}
    table = c.joint_moves(gender)
    for n, w in parts:
        for k, x in table.get(n, {}).items():
            out[k] = out.get(k, 0) + w * np.asarray(x, float)
    return out
