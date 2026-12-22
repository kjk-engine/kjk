"""Checks of the body sliders in hard poses, with the game's own clips, bones and skin weights.

  python posed.py <female|male> <mod folder> [random bodies]

`posedump.exe` of the agent kit poses the exported body. The movement of every bone is read back from that, so any body
can be posed here. Each body is compared with the base body in the same pose. "fixed" keeps the joints where the base
body has them, as a version 1 bank does. "moved" also moves the joints with the shape, as a version 2 bank does.
"""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import scipy.sparse as sp

import bank
import base as B
from checks import STACKS, random_body
from cloth import Cloth

KIT = B.WORK / "agent_kit"
CLIPS = {
    "female": ("s_female03:run@0.269", "s_female03:run@0.5", "s_female03:walk@0.35", "s_female03:pause1@0.5"),
    "male": ("s_male02:run@0.269", "s_male02:run@0.5", "s_male02:walk@0.35", "s_male02:pause1@0.5"),
}
CLIPS = {g: c + ("s_male02:g2r1@0.5", "s_male02:g5r1@0.858", "s_male02:g7r1@0.382", "ja:BOTH_CROUCH1IDLE@0.0", "ja:BOTH_CROUCH1WALK@0.6",
                 "ja:BOTH_FLIP_B@0.257", "ja:BOTH_BUTTERFLY_LEFT@1.4", "ja:BOTH_ARIAL_LEFT@0.38", "ja:BOTH_ROLL_F@0.5") for g, c in CLIPS.items()}


def to_game(v):
    """MHR axes to the game's: X right, Y front, Z up."""
    return np.stack([-v[..., 0], v[..., 2], v[..., 1]], -1)


class Posed:
    def __init__(self, g: str, mod: Path) -> None:
        self.b = b = B.body(g)
        self.names, self.par, meshes, self.poses = [], [], [], []
        with tempfile.TemporaryDirectory() as t:
            o = str(Path(t) / "x").replace("\\", "/")
            stem = "p_bastilaba" if g == "female" else "p_carthba"
            subprocess.run([str(KIT / "bin/posedump.exe"), (mod / "override" / f"{stem}.mdl").as_posix(), "-", o, "auto", (KIT / "pose/ja").as_posix(),
                            (KIT / "pose/mdl").as_posix(), *CLIPS[g]], check=True, capture_output=True)
            raw = np.fromfile(o + ".bin", "<f4").astype(np.float64)
            for l in open(o + ".txt"):
                w = l.split()
                if w[0] == "node":
                    self.names.append(w[1])
                    self.par.append(int(w[2]))
                elif w[0] == "pose":
                    self.poses.append(w[1])
                else:
                    meshes.append((w[1], int(w[2]), int(w[3])))
            skinned = np.fromfile(o + ".skin", "<f4").astype(np.float64).reshape(len(self.poses), -1, 3)
        n, at = len(self.names), 0

        def take(k):
            nonlocal at
            at += k
            return raw[at - k:at]

        self.rest = take(n * 16).reshape(n, 4, 4)
        self.world = [take(n * 16).reshape(n, 4, 4) for _ in self.poses]
        body, cloth, start = [], [], 0
        for name, nv, ni in meshes:
            p, j, w, _ = take(nv * 3).reshape(nv, 3), take(nv * 4).reshape(nv, 4).astype(int), take(nv * 4).reshape(nv, 4), take(ni)
            a = np.zeros((nv, n))
            for k in range(4):
                np.add.at(a, (np.arange(nv), j[:, k]), w[:, k])
            a /= np.maximum(a.sum(1, keepdims=True), 1e-9)
            (body if name.startswith("mhr_body_bare") else cloth if "underwear" in name else []).append((p, a, skinned[:, start:start + nv]))
            start += nv
        self.cloth = Cloth(b["v"] + b["held"], b["f"], b["undw"])
        self.body = self._match(body, to_game(b["v"]))
        self.under = self._match(cloth, to_game(self.cloth.u))
        self.move = self._bones()

    def _match(self, parts, want):
        """The weights of the exported mesh, for our own numbering of its points."""
        p, a, s = (np.concatenate([x[i] for x in parts], 1 if i == 2 else 0) for i in range(3))
        d, i = B.cKDTree(p).query(want)
        ok = d < 2e-4
        assert ok.mean() > 0.55, f"only {ok.mean():.2f} of the points were found"
        return [ok, a[i], s[:, i], want]

    def _bones(self) -> list[np.ndarray]:
        """Each bone's 3x4 matrix in every pose, found from where the game put the skin."""
        used = np.nonzero(self.body[1].sum(0) + self.under[1].sum(0))[0]
        parts = (self.body, self.under)
        r = np.concatenate([(a[ok][:, used, None] * np.c_[p[ok], np.ones(ok.sum())][:, None, :]).reshape(ok.sum(), -1) for ok, a, s, p in parts])
        y = np.concatenate([s[:, ok] for ok, a, s, p in parts], 1).transpose(1, 0, 2).reshape(len(r), -1)
        x = np.linalg.solve(r.T @ r + 1e-7 * np.eye(r.shape[1]), r.T @ y)
        self.miss = float(np.abs(r @ x - y).max())
        out = np.zeros((len(self.poses), len(self.names), 3, 4))
        out[:, used] = x.reshape(len(used), 4, len(self.poses), 3).transpose(2, 0, 3, 1)
        for part in parts:
            part[1] = sp.csr_matrix(part[1])
        return list(out)

    def skin(self, which, pose: int, d: np.ndarray, joints: dict | None) -> np.ndarray:
        ok, a, _, p = which
        m = self.move[pose].copy()
        if joints:
            shift = np.zeros((len(self.names), 3))      # the joint in the mesh's own pose
            world = np.zeros((len(self.names), 3))      # the joint in this pose
            own = {k: to_game(np.asarray(v)) for k, v in joints.items()}
            for i, name in enumerate(self.names):
                up = self.par[i]
                shift[i] = own.get(name, shift[up] if up >= 0 else 0)
                if up >= 0:
                    step = self.rest[up][:3, :3].T @ (shift[i] - shift[up])
                    world[i] = world[up] + self.world[pose][up][:3, :3] @ step
            m[:, :, 3] += world - np.einsum("nij,nj->ni", m[:, :, :3], shift)
        q = p + to_game(d)
        return np.einsum("vij,vj->vi", (a @ m.reshape(len(m), 12)).reshape(-1, 3, 4), np.c_[q, np.ones(len(q))])


class Check:
    def __init__(self, g: str, mod: str) -> None:
        self.p = p = Posed(g, Path(mod))
        z, c = np.load(B.OUT / f"body_channels_{g}.npz"), np.load(B.OUT / f"body_cloth_{g}.npz")
        names = [k for k in z.files if ":" in k]
        self.d, self.u = {k: z[k].astype(np.float64) for k in names}, {k: c[k].astype(np.float64) for k in names}
        self.bones = json.loads(str(z["bones"]))
        b = p.b
        f = b["f"]
        near_neck = B.share(b, "neck", "head", "hturn") > 0.02
        self.f = f[p.body[0][f].all(1) & ~b["head_faces"] & ~near_neck[f].any(1)]
        self.e = B.edges(self.f)
        v = b["v"] + b["held"]
        self.long = np.linalg.norm(v[self.e[:, 0]] - v[self.e[:, 1]], axis=1) > 3e-3
        trunk = B.share(b, "torso", "pelvis") > 0.6
        self.trunk = self.f[trunk[self.f].all(1)]
        self.arm = np.nonzero(p.body[0] & (B.share(b, "forearm", "hand", "index", "middle", "ring", "pinky", "thumb") > 0.95))[0][::2]
        self.thigh = [self.f[(B.share(b, s + "thigh", s + "shin") > 0.8)[self.f].all(1)] for s in "lr"]
        self.leg = [np.nonzero(p.body[0] & (B.share(b, s + "thigh", s + "shin") > 0.95))[0][::2] for s in "lr"]
        self.v, self.zero = v, np.zeros_like(v)
        self.near = p.cloth.skin
        self.base = {(i, False): self.look([], i, False, True) for i in range(len(p.poses))}

    @staticmethod
    def inside(x, points, faces, deep):
        """How many of the points lie more than 1 mm and less than `deep` metres under the surface, and the deepest one in millimetres."""
        s = B.Surface(x, faces, 6)
        # Most points are nowhere near the other part, and a search for those would take the longest.
        q = x[points]
        q = q[((q > s.v[faces].min((0, 1)) - 0.01) & (q < s.v[faces].max((0, 1)) + 0.01)).all(1)]
        q = q[np.isfinite(s.tree.query(q, distance_upper_bound=deep + 0.02)[0])] if len(q) else q
        if not len(q):
            return 0, 0.0
        d = s.closest(q)[3]
        d = d[(d < -0.001) & (d > -deep)]
        return len(d), float(-1000 * d.min()) if len(d) else 0.0

    def look(self, parts, pose, moved, base=False):
        p = self.p
        # Version 1 has neither moved joints nor corrections.
        parts = [(n, w) for n, w in parts if n in self.d]
        parts = bank.with_corrections(parts, self.d) if moved else parts
        d = sum((w * self.d[n] for n, w in parts), self.zero)
        du = sum((w * self.u[n] for n, w in parts), np.zeros_like(p.cloth.u))
        joints = {}
        if moved:
            for n, w in parts:
                for k, x in self.bones.get(n, {}).items():
                    joints[k] = joints.get(k, 0) + w * np.asarray(x)
        x = p.skin(p.body, pose, d + p.b["held"], joints)
        u = p.skin(p.under, pose, du, joints)
        r = np.linalg.norm(x[self.e[:, 0]] - x[self.e[:, 1]], axis=1) / np.maximum(np.linalg.norm((self.v + d)[self.e[:, 0]] - (self.v + d)[self.e[:, 1]], axis=1), 1e-9)
        n = np.cross(x[self.f[:, 1]] - x[self.f[:, 0]], x[self.f[:, 2]] - x[self.f[:, 0]])
        out = {"n": n} if base else {}
        n0 = n if base else self.base[(pose, False)]["n"]
        out["turned"] = int((((n * n0).sum(1) < -0.2 * np.linalg.norm(n, axis=1) * np.linalg.norm(n0, axis=1))).sum())
        out["stretch"] = float(np.percentile(r[self.long], 99.9))
        out["squash"] = float(100 * (r[self.long] < 0.4).mean())
        out["arm_in"], out["arm_deep"] = self.inside(x, self.arm, self.trunk, 0.05)
        legs = [self.inside(x, self.leg[i], self.thigh[1 - i], 0.05) for i in (0, 1)]
        out["legs_in"], out["legs_deep"] = legs[0][0] + legs[1][0], max(legs[0][1], legs[1][1])
        at = p.cloth.at(B.normals(x, self.near))
        gap = B.Surface(x, self.near, 10).closest(u, B.unit(at), 0.0)[3]
        gap = gap[np.abs(gap) < 0.03]
        out["cloth_in"], out["cloth_deep"] = int((gap < -0.0005).sum()), float(max(-1000 * gap.min(), 0))
        return out


_made: dict = {}


def task(a):
    g, mod, jobs = a
    if g not in _made:
        _made[g] = Check(g, mod)
    c = _made[g]
    return [({k: v for k, v in c.base[(i, False)].items() if k != "n"} if not parts else c.look(parts, i, m)) for parts, i, m in jobs]


def main():
    g, mod = sys.argv[1], sys.argv[2]
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 200
    t = time.time()
    names = [k for k in np.load(B.OUT / f"body_channels_{g}.npz").files if ":" in k and "height" not in k and not k.startswith("corr:")]
    sliders = sorted({k.rsplit(":", 1)[0] for k in names})
    rng = np.random.default_rng(11)
    clips = CLIPS[g]
    jobs, tags = [], []

    def add(tag, parts, poses, moved=(True, False)):
        for i in poses:
            for m in moved:
                jobs.append((parts, i, m))
                tags.append((tag, i, m))

    every = range(len(clips))
    add("base", [], every, (False,))
    for k, n in enumerate(names):
        # Four of the poses for each single end, another four for the next one, and always the attack and the crouch.
        add(n, [(n, 1.0)], sorted({4, 7, *((k * 4 + j) % len(clips) for j in range(4))}), (True,))
    for n, c in STACKS.items():
        add(n, [(x, 1.0) for x in c], every)
    for k in range(count):
        add("random", random_body(sliders, rng), [(2 * k + j) % len(clips) for j in (0, 1)], (True,))
    order = 12
    with ProcessPoolExecutor(3) as pool:
        got = [None] * len(jobs)
        for i, r in enumerate(pool.map(task, [(g, mod, jobs[i::order]) for i in range(order)])):
            got[i::order] = r
    base = {i: r for (n, i, _), r in zip(tags, got) if n == "base"}
    keys = list(got[0])
    print("base body, by pose")
    for i, r in base.items():
        print(f"  {clips[i]:28s} " + " ".join(f"{k} {r[k]:.2f}" if isinstance(r[k], float) else f"{k} {r[k]}" for k in keys))
    print("change against the base body in the same pose, worst pose of each body (moved joints unless it says fixed)")
    rows = {}
    for (n, i, m), r in zip(tags, got):
        if n != "base":
            rows.setdefault((n, m), []).append((i, {k: r[k] - base[i][k] for k in keys}))
    for (n, m), r in rows.items():
        if n == "random":
            for k in keys:
                x = np.array([q[k] for _, q in r])
                print(f"  {len(r)} random bodies in poses: {k}: worst {x.max():+.2f} ({clips[r[int(x.argmax())][0]]}), middle {np.median(x):+.2f}, 95 percent under {np.percentile(x, 95):+.2f}")
        else:
            print(f"  {n + ('' if m else ' fixed'):34s} " + " ".join(f"{k} {max(q[k] for _, q in r):+.2f}" if isinstance(r[0][1][k], float) else f"{k} {max(q[k] for _, q in r):+d}" for k in keys))
    print(f"{len(jobs)} bodies in poses, done in {time.time()-t:.0f} s")


if __name__ == "__main__":
    main()
