"""Builds the space of real body shapes on the MHR mesh, once per gender.

Two statistical models of scanned people are brought onto the same mesh in the same bind pose.
- Google's GNM Body v4 (Apache 2.0) has 100 soft-tissue controls. It is posed, sized and fitted to the base
  body, wrapped onto it, and its movements are then read off at each MHR vertex.
- MHR v1.2.2 (Apache 2.0) has 20 body controls on this very mesh. They are only turned into the bind pose.
Neither of them moves a joint, so the KOTOR skeleton keeps its limb lengths.

  python shape_space.py [female|male]
"""
from __future__ import annotations

import os
import sys
import time

os.environ.setdefault("XLA_FLAGS", "--xla_cpu_multi_thread_eigen=false")
import jax
import jax.numpy as jnp
import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sla

import base as B

jax.config.update("jax_enable_x64", False)

# GNM joint -> KOTOR bone at about the same place.
SAME = {
    "left_arm": "lbicep_g", "left_elbow": "lforearm_g", "left_hand": "lhand_g", "left_knee": "lshin_g",
    "left_foot": "lfoot_g", "left_toe_base": "ltoe_g", "neck": "necklwr_g",
}


# Bones whose length may change a little: collar bone (GNM calls it "arm"), side of the pelvis, lower neck, upper neck.
GROW = ("arm", "leg", "neck", "head")


def load_gnm() -> dict:
    d = np.load(B.WORK / "head_sources/cache/v4_0/gnm_body.npz", allow_pickle=True)
    g = {str(n): w > 0.5 for n, w in zip(d["vertex_group_names"], d["vertex_groups"])}
    keep = np.nonzero(g["skin"])[0]
    back = np.full(len(g["skin"]), -1)
    back[keep] = np.arange(len(keep))
    q = back[d["quads"]]
    q = q[(q >= 0).all(1)]
    m = back[d["mirror_indices"][keep]]
    basis = d["vertex_identity_basis"][:, keep]
    flip = np.array([-1, 1, 1], np.float32)
    body = basis[61:161]
    return {
        "v": d["template_vertex_positions"][keep], "f": np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]]),
        "skel": basis[:61], "body": 0.5 * (body + body[:, m] * flip), "mirror": m,
        "j": d["template_joint_positions"], "jskel": d["joint_identity_basis"][:61],
        "names": [str(n) for n in d["joint_names"]], "parent": d["joint_parent_indices"],
        "skel_names": [str(n)[5:] for n in d["identity_names"][:61]],
        "w": d["skinning_weights"][:, keep].T, "skel_std": np.linalg.norm(d["skeletal_pca_mapping"], axis=0),
        "head": g["head"][keep],
    }


def rodrigues(r):
    a = jnp.sqrt((r * r).sum(-1) + 1e-12)
    k = r / a[..., None]
    z = jnp.zeros_like(a)
    K = jnp.stack([jnp.stack([z, -k[..., 2], k[..., 1]], -1), jnp.stack([k[..., 2], z, -k[..., 0]], -1),
                   jnp.stack([-k[..., 1], k[..., 0], z], -1)], -2)
    s, c = jnp.sin(a)[..., None, None], jnp.cos(a)[..., None, None]
    return jnp.eye(3) + s * K + (1 - c) * (K @ K)


class Fit:
    """Poses, sizes and shapes GNM until its surface lies on the base body."""

    def __init__(self, g: dict, b: dict, modes: int = 40) -> None:
        self.g, self.b, self.modes = g, b, modes
        n = g["names"]
        self.left = [i for i, x in enumerate(n) if x.startswith("left_") and "eye" not in x]
        self.right = [n.index("right_" + n[i][5:]) for i in self.left]
        self.mid = [i for i, x in enumerate(n) if x in ("hips", "spine_1", "spine_2", "spine_3", "neck", "head")]
        sk = g["skel_names"]
        self.sl = [i for i, x in enumerate(sk) if x.startswith("left_")]
        self.sr = [sk.index("right_" + sk[i][5:]) for i in self.sl]
        self.sm = [i for i, x in enumerate(sk) if not x.startswith(("left_", "right_"))]
        self.sizes = [len(self.left) * 3, len(self.mid), len(self.sl), len(self.sm), 2, modes]

    def split(self, p):
        out, o = [], 0
        for s in self.sizes:
            out.append(p[o:o + s])
            o += s
        return out

    def place(self, p, v, skel, body, w):
        """The place of the points `v` for the parameters `p`, and the turn of each joint."""
        g = self.g
        pl, pm, sl, sm, move, z = self.split(p)
        pl = pl.reshape(-1, 3)
        rot = jnp.zeros((len(g["names"]), 3)).at[jnp.array(self.left)].set(pl)
        rot = rot.at[jnp.array(self.right)].set(pl * jnp.array([1.0, -1.0, -1.0]))
        rot = rot.at[jnp.array(self.mid), 0].set(pm)
        s = jnp.zeros(61).at[jnp.array(self.sl)].set(sl).at[jnp.array(self.sr)].set(sl).at[jnp.array(self.sm)].set(sm)
        v = v + jnp.tensordot(s, skel, 1) + jnp.tensordot(z, body[: self.modes], 1)
        j = jnp.asarray(g["j"]) + jnp.tensordot(s, jnp.asarray(g["jskel"]), 1)
        r = rodrigues(rot)
        R, T = [], []
        for i, pa in enumerate(g["parent"]):
            if pa < 0:
                R.append(r[i])
                T.append(j[i] + jnp.array([0.0, move[0], move[1]]))
            else:
                R.append(R[pa] @ r[i])
                T.append(R[pa] @ (j[i] - j[pa]) + T[pa])
        R, T = jnp.stack(R), jnp.stack(T)
        at = jnp.einsum("nj,jab,nb->na", w, R, v) + jnp.einsum("nj,ja->na", w, T - jnp.einsum("jab,jb->ja", R, j))
        return at, R, T

    def run(self):
        g, b = self.g, self.b
        rng = np.random.default_rng(1)
        ok = np.nonzero(~g["head"])[0]
        hand = g["w"][:, [i for i, n in enumerate(g["names"]) if "hand_" in n]].sum(1)
        pick = np.concatenate([rng.choice(ok[hand[ok] < 0.5], 2200, replace=False), rng.choice(ok[hand[ok] >= 0.5], 300, replace=False)])
        a = [jnp.asarray(x) for x in (g["v"][pick], g["skel"][:, pick], g["body"][:, pick], g["w"][pick])]
        goal = np.array([b["at"][k] for k in SAME.values()])
        ji = jnp.array([g["names"].index(n) for n in SAME])
        surf = B.Surface(b["v"], b["f"], 32)
        n0 = B.normals(g["v"], g["f"])[pick]
        std = jnp.asarray(g["skel_std"])
        p = jnp.zeros(sum(self.sizes))

        def residual(p, q, qn, wt, jw):
            at, _, T = self.place(p, *a)
            pl, pm, sl, sm, _, z = self.split(p)
            d = (at - q) * wt[:, None]
            return jnp.concatenate([
                ((d * qn).sum(1)) * 1000 / 4, d.ravel() * 1000 / 20, (T[ji] - goal).ravel() * 1000 / jw,
                pl * 2.0, pm * 6.0, sl / std[jnp.array(self.sl)] * 0.6, sm / std[jnp.array(self.sm)] * 0.6, z * 1.2,
            ])

        jac, res = jax.jit(jax.jacfwd(residual)), jax.jit(residual)
        turn = jax.jit(lambda p: self.place(p, *a)[:2])
        t0 = time.time()
        for it in range(16):
            at, R = (np.asarray(x) for x in turn(p))
            n = B.unit(np.einsum("nj,jab,nb->na", g["w"][pick], R, n0))
            q, t, _, d = surf.closest(at, n, 0.5)
            wt = np.where(np.abs(d) < max(0.12 * 0.72 ** it, 0.02), 1.0, 0.0)
            wt[(surf.fn[t] * n).sum(1) < 0.5] = 0
            jw = 6.0 if it < 8 else 25.0
            args = (jnp.asarray(q), jnp.asarray(surf.fn[t]), jnp.asarray(wt), jw)
            J, r = np.asarray(jac(p, *args), np.float64), np.asarray(res(p, *args), np.float64)
            p = p - jnp.asarray(np.linalg.solve(J.T @ J + 1e-3 * np.eye(len(p)), J.T @ r), jnp.float32)
            if it % 5 == 0:
                print(f"  fit {it}: the surfaces are {1000*np.median(np.abs(d)):.1f} mm apart (median), "
                      f"{1000*np.percentile(np.abs(d[wt > 0]), 95):.1f} mm (95%), {100*(wt > 0).mean():.0f}% matched, {time.time()-t0:.0f} s", flush=True)
        full = [jnp.asarray(x) for x in (g["v"], g["skel"], g["body"], g["w"])]
        at, R, T = self.place(p, *full)
        # How the skin and the joints move when a bone grows by 10%, on both sides at once.
        o = sum(self.sizes[:2])
        spot = {g["skel_names"][i][5:]: o + k for k, i in enumerate(self.sl)}
        spot.update({g["skel_names"][i]: o + self.sizes[2] + k for k, i in enumerate(self.sm)})
        self.grow = {}
        for n in GROW:
            a1, _, t1 = self.place(p.at[spot[n]].add(0.1), *full)
            self.grow[n] = (np.asarray(a1 - at, np.float64), np.asarray(t1 - T, np.float64))
        z = np.asarray(self.split(p)[-1])
        print("  shape controls used:", np.round(z[:12], 1), " bone sizes:",
              {g["skel_names"][i]: round(float(x), 2) for i, x in zip(self.sl, self.split(p)[2]) if "hand_" not in g["skel_names"][i]})
        return np.asarray(at, np.float64), np.asarray(R, np.float64), z


def wrap(at: np.ndarray, g: dict, b: dict) -> np.ndarray:
    """Pulls the fitted GNM surface smoothly onto the base body."""
    t0 = time.time()
    f = g["f"]
    lap = B.laplacian(at, f)
    lap = sp.diags(1.0 / np.maximum(lap.diagonal(), 1e-9)) @ lap
    surf = B.Surface(b["v"], b["f"], 32)
    out = at.copy()
    free = ~g["head"]
    for stiff in (200.0, 50.0, 15.0, 6.0, 5.0):
        n = B.normals(out, f)
        q, t, _, d = surf.closest(out, n, 0.6)
        w = np.where(free & (np.abs(d) < 0.03) & ((surf.fn[t] * n).sum(1) > 0.6), 1.0, 0.0)
        # Pull along the normal only, so that points do not bunch up.
        goal = surf.fn[t] * ((q - at) * surf.fn[t]).sum(1, keepdims=True)
        a = stiff * (lap.T @ lap) + sp.diags(w + 1e-3)
        out = at + sla.spsolve(a.tocsc(), w[:, None] * (goal + (out - at) - surf.fn[t] * ((out - at) * surf.fn[t]).sum(1, keepdims=True)))
    d = surf.closest(out, B.normals(out, f), 0.6)[3]
    print(f"  wrap: {1000*np.median(np.abs(d[free])):.2f} mm (median), {1000*np.percentile(np.abs(d[free]), 95):.2f} mm (95%), {time.time()-t0:.0f} s", flush=True)
    return out


def smooth_fields(b: dict, d: np.ndarray, reach_m: float) -> np.ndarray:
    """Removes ripples shorter than about `reach_m` from movements of the mesh. `d` is (fields, vertices, 3)."""
    lap, a = B.laplacian(b["v"], b["f"]), B.areas(b["v"], b["f"])
    k = (reach_m / (2 * np.pi)) ** 2
    s = sla.splu((sp.diags(a) + k * lap + 0.5 * k * k * (lap.T @ sp.diags(1 / a) @ lap)).tocsc())
    x = d.transpose(1, 0, 2).reshape(len(a), -1)
    return s.solve(x * a[:, None]).reshape(len(a), -1, 3).transpose(1, 0, 2)


def build(gender: str) -> None:
    t0 = time.time()
    b, g = B.body(gender), load_gnm()
    print(f"{gender}: fitting GNM Body to the base body")
    fit = Fit(g, b)
    at, R, z = fit.run()
    on = wrap(at, g, b)
    surf = B.Surface(on, g["f"], 40)
    _, t, bary, d = surf.closest(b["v"], b["n"], 0.4)
    turn = np.einsum("nj,jab->nab", g["w"], R)
    tri = g["f"][t]
    gnm = np.zeros((100, len(b["v"]), 3))
    for k in range(3):
        gnm += bary[None, :, k, None] * np.einsum("nab,knb->kna", turn[tri[:, k]], g["body"][:, tri[:, k]])
    grow = np.stack([sum(bary[:, k, None] * m[tri[:, k]] for k in range(3)) for m, _ in (fit.grow[n] for n in GROW)])
    joints = np.stack([j for _, j in (fit.grow[n] for n in GROW)])
    # The MHR controls, turned from MHR's rest pose into the bind pose.
    m = np.load(B.WORK / "mhr_v122/lod1.npz")
    q = np.einsum("nk,nkab->nab", m["skin_weights"].astype(float), b["Q_bind"][m["skin_indices"]])
    u, _, vt = np.linalg.svd(q)
    mhr = np.einsum("nab,knb->kna", u @ vt, m["shape_vectors"][:20].astype(float) * 0.01)
    gnm, mhr, grow = (smooth_fields(b, B.symmetric(x), 0.035) for x in (gnm, mhr, grow))
    far = np.abs(d)
    np.savez(B.OUT / f"shape_space_{gender}.npz", gnm=gnm.astype(np.float32), mhr=mhr.astype(np.float32),
             far=far.astype(np.float32), grow=grow.astype(np.float32), joints=joints, joint_names=np.array(g["names"]), z=z, wrapped=on.astype(np.float32))
    body = b["v"][:, 1] < b["v"][b["loop"], 1].min()
    print(f"  read off at {1000*np.percentile(far[body], [50, 95, 99.5])} mm (50, 95, 99.5%) in {time.time()-t0:.0f} s")
    for i, n in enumerate(GROW):
        print(f"  {n} +10%:", {j: np.round(1000 * joints[i][g['names'].index(j)], 1).tolist() for j in ('left_arm', 'left_hand', 'left_leg', 'left_foot', 'neck', 'head')})
    for n, x in (("GNM", gnm), ("MHR", mhr)):
        r = np.sqrt((x[:, body] ** 2).sum(2).mean(1)) * 1000
        print(f"  {n} controls move the body by (mm, root mean square):", np.round(r[:12], 1), f"all together {np.sqrt((r**2).sum()):.1f}")


if __name__ == "__main__":
    B.OUT.mkdir(parents=True, exist_ok=True)
    for x in sys.argv[1:] or B.GENDERS:
        build(x)
