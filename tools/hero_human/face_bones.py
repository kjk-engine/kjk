"""Finds the face bones: where they sit, which skin they move, and how every control moves them.

The method is smooth skinning decomposition. It looks for a small set of bones whose movement repeats a large set of
example faces as closely as possible, with at most four bones for each point. The bones' six numbers are linear in the
control weights, because the engine computes them that way.
"""
from __future__ import annotations

import sys
import time

import numpy as np
from scipy.sparse import coo_matrix

import common as c
import expressions as ex
import neck

STILL = 0  # bone 0 is the head itself


def example_weights(names: list[str], rng) -> np.ndarray:
    """Control weights of the example faces."""
    n = len(names)
    at = {x: i for i, x in enumerate(names)}
    out = [np.eye(n)[i] for i in range(n) if not names[i].startswith("tongue")]
    for t in (0.25, 0.5, 0.75):
        for s in "lr":
            out.append(np.eye(n)[at[f"eyes_closed_{s}"]] * t)
        out.append(np.eye(n)[at["jaw_drop"]] * t)
    # A closed eye shows every gap, so it counts several times.
    for s in "lr":
        out += [np.eye(n)[at[f"eyes_closed_{s}"]] * t for t in (0.85, 0.999, 0.998, 0.997, 0.996)]
    for t in (0.5, 1.0):
        for _, v in ex.VISEMES[1:]:
            out.append(ex.both_sides(v, names) * t)
    pairs = [n[:-2] for n in names if n.endswith("_l")] + ["lip_funneler_t", "lip_funneler_b", "lip_suck_t", "lip_suck_b"]
    both = lambda d: ex.both_sides(d, names)  # noqa: E731
    for d in (
        {"lip_corner_puller": 0.8, "cheek_raiser": 0.7, "eyes_closed": 0.2}, {"lip_corner_puller": 0.9, "jaw_drop": 0.35, "cheek_raiser": 0.6},
        {"lip_corner_puller": 0.6, "cheek_raiser": 0.35}, {"lip_corner_puller": 1.0, "lower_lip_depressor": 0.5, "cheek_raiser": 0.6},
        {"lip_corner_puller": 1.0, "lower_lip_depressor": 0.6, "jaw_drop": 0.15, "cheek_raiser": 1.0, "lid_tightener": 0.3},
        {"brow_lowerer": 1, "lid_tightener": 0.8, "nose_wrinkler": 0.5}, {"inner_brow_raiser": 1, "lip_corner_depressor": 0.8, "chin_raiser_b": 0.6},
        {"inner_brow_raiser": 1, "outer_brow_raiser": 1, "upper_lid_raiser": 1, "jaw_drop": 0.5}, {"jaw_drop": 1, "upper_lip_raiser": 1, "lower_lip_depressor": 1},
        {"eyes_closed": 1, "cheek_raiser": 1, "brow_lowerer": 1}, {"eyes_closed": 1, "inner_brow_raiser": 1, "outer_brow_raiser": 1},
        {"lip_pucker": 1, "eyes_closed": 1}, {"jaw_drop": 0.5, "lips_toward": 0.5}, {"eyes_look_down": 1, "eyes_closed": 0.5}, {"eyes_look_up": 1, "eyes_closed": 0.5},
    ):
        out.append(both(d))
        out.append(both(d) * 0.5)
    # The smile, the happy face, the grin and the laugh of the engine, and the muscle that they share. Players see them the most, so each counts several times.
    for d in (
        {"lip_corner_puller": 0.7, "dimpler": 0.1, "cheek_raiser": 0.35, "lip_pressor": 0.12, "chin_raiser_b": 0.12},
        {"lip_corner_puller": 0.97, "dimpler": 0.2, "lip_stretcher": 0.12, "lower_lip_depressor": 0.62, "upper_lip_raiser": 0.13, "jaw_drop": 0.04, "cheek_raiser": 0.55},
        {"lip_corner_puller": 1, "dimpler": 0.3, "lip_stretcher": 0.22, "lower_lip_depressor": 0.63, "upper_lip_raiser": 0.25, "jaw_drop": 0.045, "cheek_raiser": 0.74},
        {"lip_corner_puller": 1, "dimpler": 0.3, "lip_stretcher": 0.15, "lower_lip_depressor": 0.38, "upper_lip_raiser": 0.27, "jaw_drop": 0.3, "cheek_raiser": 0.85},
        {"lip_corner_puller": 1.0},
    ):
        out += [both(d) * t for t in (0.5, 0.75, 0.97, 0.98, 0.99, 1.0)]
    for _ in range(70):
        w = np.zeros(n)
        for p in rng.choice(pairs, rng.integers(2, 5), replace=False):
            a = both({p: 1.0}) * rng.uniform(0.2, 0.8)
            if rng.random() < 0.4:
                a[[i for i in range(n) if names[i].endswith(("_r", "_rb", "_rt"))]] *= rng.uniform(0, 1)
            w = np.maximum(w, a)
        if rng.random() < 0.6:
            w[at["jaw_drop"]] = rng.uniform(0, 0.8)
        for k in ("jaw_sideways_left", "jaw_thrust", "mouth_left"):
            if rng.random() < 0.1:
                w[at[k]] = rng.uniform(0, 0.7)
        out.append(w)
    out = np.asarray(out)
    # The set stays the same when left and right are swapped, so the bones do too.
    swap = [names.index(ex.other_side(x)) for x in names]
    out = np.unique(np.round(np.concatenate([out, out[:, swap]]), 6), axis=0)
    return out[np.abs(out).sum(1) > 0]


class Bones:
    def __init__(self, face: ex.Face, count: int, seed: int = 1) -> None:
        self.face = face
        g = c.gnm()
        self.names = face.names
        self.examples = example_weights(face.names, np.random.default_rng(seed))
        rows = neck.tube_rows()
        skin = g.group("skin")
        drop = np.zeros(len(skin), bool)
        drop[rows[:12]] = True
        self.ids = np.nonzero(skin & ~drop)[0]
        self.rest = face.rest[self.ids]
        # The lower neck belongs to the neck bones, so the face's movement fades out there.
        fade = np.ones(len(skin))
        for r, row in enumerate(rows):
            fade[row] = c.smoothstep(13, 25, np.array(float(r)))
        self.fade = fade[self.ids][:, None]
        self.move = np.stack([(face.pose(w)[self.ids] - self.rest) * self.fade for w in self.examples])
        moving = np.linalg.norm(self.move, axis=2).max(0)
        self.active = moving > 2e-5
        size = np.ones(len(self.ids))
        for name, k in (("hockey_mask", 2.0), ("upper_lip_region", 4.0), ("lower_lip_region", 4.0), ("left_orbital_region", 3.0), ("right_orbital_region", 3.0)):
            size = np.where(g.group(name)[self.ids], np.maximum(size, k), size)
        for s in "lr":
            d = np.linalg.norm(self.rest[:, None] - face.rest[ex.lid_ring(s)][None], axis=2).min(1)
            size = np.maximum(size, 60 * np.exp(-((d / 0.0028) ** 2)) + 10 * np.exp(-((d / 0.007) ** 2)))
        size = np.where(g.group("eye_sockets")[self.ids], np.minimum(size, 6.0), size)
        self.size = np.maximum(size, _lip_edges(self.ids, self.rest))
        idx = np.full(len(skin), -1)
        idx[self.ids] = np.arange(len(self.ids))
        self.mirror = idx[g.mirror[self.ids]]
        q = idx[g.quads]
        q = q[np.all(q >= 0, axis=1)]
        self.near = _neighbours(q, len(self.ids))
        self._start(count, seed)

    def _start(self, count, seed):
        """Groups points that move alike, first on the left side and then mirrored to the right."""
        t = (self.move * np.sqrt(self.size)[None, :, None]).transpose(1, 0, 2).reshape(len(self.ids), -1)
        u, s, _ = np.linalg.svd(t.T @ t)
        f = t @ u[:, :40]
        near = self.rest / 0.040 * np.median(np.linalg.norm(f[self.active], axis=1)) * 0.6
        f = np.c_[f, near]
        left = np.nonzero(self.active & (self.rest[:, 0] >= -1e-5))[0]
        middle = 8
        k = (count - middle) // 2 + middle
        x = f[left]
        rng = np.random.default_rng(seed)
        w = np.linalg.norm(x[:, :40], axis=1) ** 0.7 + 1e-6
        centres = x[rng.choice(len(x), 1, p=w / w.sum())]
        for _ in range(k - 1):
            d = ((x[:, None] - centres[None]) ** 2).sum(2).min(1)
            centres = np.vstack([centres, x[rng.choice(len(x), p=d / d.sum())]])
        for _ in range(40):
            lab = ((x[:, None] - centres[None]) ** 2).sum(2).argmin(1)
            for j in range(k):
                if (lab == j).any():
                    centres[j] = x[lab == j].mean(0)
        inner = np.array([self.rest[left[lab == j]][:, 0].mean() if (lab == j).any() else 1 for j in range(k)])
        on_middle = np.argsort(inner)[:middle]
        label = np.zeros(len(self.ids), int)
        self.twin = [0]
        bone = 1
        for j in range(k):
            m = left[lab == j]
            r = self.mirror[m]
            label[m] = bone
            if j in on_middle:
                label[r] = bone
                self.twin.append(bone)
                bone += 1
            else:
                keep = np.abs(self.rest[r][:, 0]) > 1e-5
                label[r[keep]] = bone + 1
                self.twin += [bone + 1, bone]
                bone += 2
        self.count = bone
        self.twin = np.array(self.twin)
        self.w = np.zeros((len(self.ids), bone))
        self.w[np.arange(len(self.ids)), label] = 1
        self.w[~self.active] = np.eye(bone)[0]
        self.m = np.zeros((bone, 6, len(self.names)))
        self._pivots()

    def _pivots(self):
        """Lid bones turn around the eyeball, jaw bones around the jaw's joint, and all others around their own skin."""
        f = self.face
        at = f.at
        solo = {n: np.linalg.norm(f.basis[at[n]][self.ids], axis=1) for n in ("jaw_drop", "eyes_closed_l", "eyes_closed_r")}
        self.pivot = np.zeros((self.count, 3))
        self.kind = ["head"]
        for b in range(1, self.count):
            w = self.w[:, b] * self.size
            p = (w @ self.rest) / max(w.sum(), 1e-9)
            kind = "skin"
            for s, e in zip("lr", f.eyes):
                if (w @ solo[f"eyes_closed_{s}"]) / max(w.sum(), 1e-9) > 0.0012 and np.linalg.norm(p - e) < 0.024:
                    p, kind = e, f"lid_{s}"
            if kind == "skin" and (w @ solo["jaw_drop"]) / max(w.sum(), 1e-9) > 0.013:
                p, kind = f.hinge, "jaw"
            self.pivot[b] = p
            self.kind.append(kind)

    def turns(self, m=None):
        """The rotation and the offset of every bone in every example face."""
        x = np.einsum("bkc,pc->pbk", self.m if m is None else m, self.examples)
        return ex.rotation(x[..., 3:]), x[..., :3]

    def _moved(self, r, o, b, k):
        """The move of the points `k` when bone `b` carries them alone: (examples, points, 3)."""
        a = self.rest[k] - self.pivot[b]
        return np.matmul(a[None], (r[:, b] - np.eye(3)).transpose(0, 2, 1)) + o[:, b][:, None]

    def fit_bones(self, sweeps=2, ridge=2e-3, toward=None, only=None, cols=None):
        """Finds how the controls move the bones, one bone at a time, with the weights held fixed.

        `toward` are movements that the result should stay close to. `only` and `cols` limit the work to some bones
        and some controls.
        """
        cols = np.arange(len(self.names)) if cols is None else np.asarray(cols)
        n = len(cols)
        ex_c = self.examples[:, cols]
        ww = np.einsum("pc,pd->pcd", ex_c, ex_c).reshape(len(self.examples), -1)
        r, o = self.turns()
        uses = [np.nonzero(self.w[:, b] > 1e-4)[0] for b in range(self.count)]
        left = self.move.copy()
        for b in range(1, self.count):
            k = uses[b]
            left[:, k] -= self.w[k, b][None, :, None] * self._moved(r, o, b, k)
        for _ in range(sweeps):
            for b in range(1, self.count) if only is None else only:
                k = uses[b]
                if not len(k):
                    continue
                w = self.w[k, b]
                a = self.rest[k] - self.pivot[b]
                q = np.matmul(a[None], r[:, b].transpose(0, 2, 1))
                old = q - a + o[:, b][:, None]
                # A small further slide `x` and turn `t` of the bone move a point by `w (x + t cross q)`. The equations need only
                # sums over the points: of the weights, of `q`, of the products of its numbers, and of its products with what is left.
                s = (w * w * self.size[k])[:, None]
                qs = (q * s).transpose(0, 2, 1)
                first, second = qs.sum(2), np.matmul(qs, q)
                jj = np.zeros((len(q), 6, 6))
                jj[:, [0, 1, 2], [0, 1, 2]] = s.sum()
                jj[:, 0, 4], jj[:, 0, 5], jj[:, 1, 5] = first[:, 2], -first[:, 1], first[:, 0]
                jj[:, 1, 3], jj[:, 2, 3], jj[:, 2, 4] = -first[:, 2], first[:, 1], -first[:, 0]
                jj[:, 3:, :3] = jj[:, :3, 3:].transpose(0, 2, 1)
                jj[:, 3:, 3:] = np.trace(second, axis1=1, axis2=2)[:, None, None] * np.eye(3) - second
                y = left[:, k] * (w * self.size[k])[:, None]
                m = np.matmul(q.transpose(0, 2, 1), y)
                jy = np.concatenate([y.sum(1), np.stack([m[:, 1, 2] - m[:, 2, 1], m[:, 2, 0] - m[:, 0, 2], m[:, 0, 1] - m[:, 1, 0]], 1)], 1)
                jj = jj.reshape(len(q), -1)
                lhs = (ww.T @ jj).reshape(n, n, 6, 6).transpose(0, 2, 1, 3).reshape(6 * n, 6 * n)
                rhs = (ex_c.T @ jy).ravel()
                mass = (self.size[k] * w * w).sum()
                # A turn of one radian counts like a slide of 20 mm.
                reg = ridge * mass * np.tile([1, 1, 1, 4e-4, 4e-4, 4e-4], n) * len(self.examples) / 60
                x = self.m[b][:, cols].T.ravel()
                home = 0.0 if toward is None else toward[b][:, cols].T.ravel()
                step = np.linalg.solve(lhs + np.diag(reg + 1e-14), rhs - reg * (x - home))
                self.m[b][:, cols] = (x + step).reshape(n, 6).T
                y = self.examples @ self.m[b].T
                r[:, b], o[:, b] = ex.rotation(y[:, 3:]), y[:, :3]
                left[:, k] -= w[None, :, None] * (self._moved(r, o, b, k) - old)
        self._mirror_bones()

    def _mirror_bones(self):
        """Keeps left and right bones exact mirror images."""
        swap = [self.names.index(ex.other_side(x)) for x in self.names]
        s = np.array([-1, 1, 1, 1, -1, -1.0])
        self.m = 0.5 * (self.m + self.m[self.twin][:, :, swap] * s[None, :, None])

    def fit_weights(self, smooth=0.02, most=4):
        """Finds the best up to four bones for every point, with the bones held fixed."""
        a = np.nonzero(self.active)[0]
        far = np.linalg.norm(self.rest[a][:, None] - self._skin_centres()[None], axis=2)
        soft = self.near @ self.w
        soft = 0.5 * soft + 0.5 * (self.near @ soft)
        r, o = self.turns()
        new, middle = np.zeros_like(self.w), {}
        new[:, 0] = 1
        rt = (r - np.eye(3)).transpose(1, 0, 2, 3).reshape(self.count, -1, 3)
        ot = o.transpose(1, 0, 2).reshape(self.count, 1, -1)
        for part in np.array_split(a, max(1, len(a) // 400)):
            x = self.rest[part][None] - self.pivot[:, None]
            # Every bone's move of every point, as (points, examples * 3, bones).
            t = (np.matmul(x, rt.transpose(0, 2, 1)) + ot).transpose(1, 2, 0)
            y = self.move[:, part].transpose(1, 0, 2).reshape(len(part), -1, 1)
            tt = t.transpose(0, 2, 1)
            gram, to = np.matmul(tt, t), np.matmul(tt, y)[..., 0]
            n = len(self.examples)
            d = far[np.searchsorted(a, part)]
            ok = (d < 0.050) | (soft[part] > 0.01)
            ok[:, 0] = True
            # Smooth weights matter most where the skin hardly moves.
            pull = smooth * n * 1e-6 * (1 + 0 * d)
            gram = gram + np.eye(self.count) * pull[:, :, None]
            to = to + pull * soft[part]
            w = _simplex_fit(gram, to, ok)
            top = np.argsort(-w, axis=1)[:, :most]
            ok2 = np.zeros_like(ok)
            np.put_along_axis(ok2, top, True, 1)
            new[part] = _simplex_fit(gram, to, ok2 & ok)
            for i in np.nonzero(self.mirror[part] == part)[0]:
                middle[part[i]] = self._middle_weights(gram[i], to[i], ok[i], most)
        new = 0.5 * (new + new[self.mirror][:, self.twin])
        self.w = _keep_most(new, most)
        for i, w in middle.items():
            self.w[i] = w

    def _middle_weights(self, gram, to, ok, most):
        """The best bones of a point on the middle line. It uses a left bone and its right twin together, so such a pair takes two of its places."""
        units = [(b, t) for b, t in enumerate(self.twin) if b <= t and ok[b] and ok[t]]
        s = np.zeros((self.count, len(units)))
        for k, (b, t) in enumerate(units):
            s[b, k] += 0.5
            s[t, k] += 0.5
        g, y = s.T @ gram @ s, s.T @ to
        best = np.argsort(-_simplex_fit(g[None], y[None], np.ones((1, len(units)), bool))[0])[:9]
        cost = np.array([1 if units[k][0] == units[k][1] else 2 for k in best])
        sets = np.array([[(n >> k) & 1 for k in range(len(best))] for n in range(1, 1 << len(best))], bool)
        sets = sets[sets @ cost <= most]
        g, y = g[np.ix_(best, best)], y[best]
        w = _simplex_fit(np.repeat(g[None], len(sets), 0), np.repeat(y[None], len(sets), 0), sets)
        w /= np.maximum(w.sum(1, keepdims=True), 1e-9)
        left = np.einsum("ni,ij,nj->n", w, g, w) - 2 * w @ y
        return s[:, best] @ w[left.argmin()]

    def _skin_centres(self):
        w = self.w * self.size[:, None]
        p = (w.T @ self.rest) / np.maximum(w.sum(0), 1e-9)[:, None]
        p[0] = self.rest.mean(0) * [0, 1, 1]
        return p

    def error(self):
        """Distance of every point from its true place in every example face, in millimetres."""
        r, o = self.turns()
        d = -self.move
        for b in range(1, self.count):
            k = np.nonzero(self.w[:, b] > 0)[0]
            d[:, k] += self.w[k, b][None, :, None] * self._moved(r, o, b, k)
        return np.linalg.norm(d, axis=2) * 1000


def _lip_edges(ids, rest):
    """How much the points beside the line where the lips meet count. An error of half a millimetre shows there as a corner in front of the teeth."""
    g = c.gnm()
    up, low = (np.nonzero(g.group(f"{k}_lip_region")[ids])[0] for k in ("upper", "lower"))
    out = np.zeros(len(ids))
    for a, b in ((up, low), (low, up)):
        d = np.linalg.norm(rest[a][:, None] - rest[b][None], axis=2).min(1)
        out[a] = 30 * np.exp(-((d / 0.0030) ** 2))
    return out


def _neighbours(quads, n):
    """A matrix that averages the neighbours of every point."""
    e = np.concatenate([quads[:, [k, (k + 1) % 4]] for k in range(4)])
    a = coo_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
    a.data[:] = 1
    return a.multiply(1 / np.maximum(np.asarray(a.sum(1)).ravel(), 1)[:, None]).tocsr()


def _keep_most(w, most):
    top = np.argsort(-w, axis=1)[:, most:]
    np.put_along_axis(w, top, 0.0, 1)
    w[w < 1e-3] = 0
    return w / w.sum(1, keepdims=True)


def _simplex_fit(gram, to, ok, rounds=60):
    """Least squares with weights that are not negative and sum to one, by dropping negative weights in turn."""
    n = gram.shape[1]
    ok = ok.copy()
    scale = np.maximum(np.einsum("vii->v", gram) / n, 1e-18)
    w = np.zeros_like(to)
    for _ in range(rounds):
        m = ok.astype(float)
        a = gram * m[:, :, None] * m[:, None, :] / scale[:, None, None]
        a[:, np.arange(n), np.arange(n)] += np.where(ok, 1e-9, 1.0)
        full = np.zeros((len(to), n + 1, n + 1))
        full[:, :n, :n] = a
        full[:, n, :n] = m
        full[:, :n, n] = m
        rhs = np.c_[to * m / scale[:, None], np.ones(len(to))]
        w = np.linalg.solve(full, rhs[..., None])[:, :n, 0] * m
        bad = w < -1e-9
        if not bad.any():
            break
        worst = np.where(bad, w, 0).argmin(1)
        many = bad & (w < 0.5 * np.take_along_axis(w, worst[:, None], 1))
        ok &= ~many
    return np.clip(w, 0, None)


def with_more_lids(count: int, each: int = 5) -> Bones:
    """Starts from a solved set and adds `each` bones around every eye, so that the lids close exactly."""
    old = load(count)
    b = Bones(ex.mean_face(), 40)
    b.examples = example_weights(b.names, np.random.default_rng(1))
    k = old.count
    b.count = k + 2 * each
    b.w = np.c_[old.w, np.zeros((len(b.ids), 2 * each))]
    b.m = np.concatenate([old.m, np.zeros((2 * each, 6, len(b.names)))])
    b.twin = np.r_[old.twin, np.stack([k + 2 * np.arange(each) + 1, k + 2 * np.arange(each)], 1).ravel()]
    ring = ex.lid_ring("l")
    p = b.face.rest[ring] - b.face.eyes[0]
    d = np.linalg.norm(b.rest[:, None] - b.face.rest[ring][None], axis=2)
    near = np.nonzero((d.min(1) < 0.006) & (b.rest[:, 0] > 0) & b.active)[0]
    # Three bones along the upper lid and two along the lower lid.
    x = b.rest[near] - b.face.eyes[0]
    along = (x[:, 0] - p[:, 0].min()) / np.ptp(p[:, 0])
    middle = np.interp(x[:, 0], *(np.sort(p[:, 0]), p[np.argsort(p[:, 0]), 1]))
    upper = x[:, 1] > middle
    spots = [(True, 0.2), (True, 0.5), (True, 0.8), (False, 0.33), (False, 0.7)][:each]
    for i, (up, at) in enumerate(spots):
        pull = np.where(upper == up, np.exp(-(((along - at) / 0.22) ** 2)), 0) * (1 - c.smoothstep(0.002, 0.006, d.min(1)[near]))
        left, right = k + 2 * i, k + 2 * i + 1
        # A new bone starts as a copy of the bone that carries its skin now.
        parent = int((b.w[near, :k] * pull[:, None]).sum(0)[1:].argmax()) + 1
        b.m[left], b.m[right] = b.m[parent], b.m[b.twin[parent]]
        for q, bone in ((near, left), (b.mirror[near], right)):
            b.w[q] *= (1 - 0.6 * pull)[:, None]
            b.w[q, bone] += 0.6 * pull
    b.w = _keep_most(b.w, 4)
    b.pivot, b.kind = np.zeros((b.count, 3)), []
    b._pivots()
    b.pivot[:k], b.kind[:k] = old.pivot, old.kind
    for i in range(each):
        for s in (0, 1):
            b.pivot[k + 2 * i + s], b.kind[k + 2 * i + s] = b.face.eyes[s], "lid_" + "lr"[s]
    return b


def solved_before(count: int) -> Bones:
    """A solved set as the start for another one, after the movements of the controls changed."""
    old, b = load(count), Bones(ex.mean_face(), 40)
    for n in ("w", "m", "pivot", "kind", "twin", "count"):
        setattr(b, n, getattr(old, n))
    return b


def solve(count: int, rounds: int, log=True, start: Bones | None = None) -> Bones:
    b = start or Bones(ex.mean_face(), count)
    t0 = time.time()
    if log:
        print(f"{len(b.examples)} example faces, {len(b.ids)} points ({b.active.sum()} move), {b.count} bones, kinds {sorted(set(b.kind))}", flush=True)
    for r in range(rounds):
        b.fit_bones(sweeps=3 if r == 0 else 1)
        t1 = time.time()
        b.fit_weights(smooth=0.05 if start is None and r < rounds // 2 else 0.02)
        if log and r == 0:
            print(f"first round: bones {t1-t0:.0f} s, weights {time.time()-t1:.0f} s", flush=True)
        if start is None and r in (1, 3, 5):
            old = b.pivot.copy()
            b._pivots()
            # Moving a pivot changes what the offset means. The turn part stays the same.
            for k in range(1, b.count):
                b.m[k][:3] += np.cross(b.m[k][3:].T, b.pivot[k] - old[k]).T
        if log and (r % 3 == 2 or r == rounds - 1):
            e = b.error()
            lips = np.isin(b.ids, np.nonzero(c.gnm().group("upper_lip_region") | c.gnm().group("lower_lip_region"))[0])
            print(f"round {r+1}: mean {e[:, b.active].mean():.3f} mm, 99% {np.percentile(e[:, b.active], 99):.2f}, worst {e.max():.2f}, lips 99% {np.percentile(e[:, lips], 99):.2f}, {time.time()-t0:.0f} s", flush=True)
    return b


def tongue(face: ex.Face, count: int = 6) -> Bones:
    """Bones along the tongue. Their weights are even steps from root to tip, so only their movement is solved."""
    g = c.gnm()
    b = Bones.__new__(Bones)
    b.face, b.names = face, face.names
    at = face.at
    n = len(face.names)
    ex_w = [np.eye(n)[at[x]] * t for x in ("tongue_out", "tongue_left", "tongue_right", "tongue_up", "tongue_down", "jaw_drop") for t in (0.35, 0.7, 1.0)]
    ex_w += [ex.both_sides(v, face.names) for k, v in ex.VISEMES[1:]]
    ex_w += [np.eye(n)[at["tongue_up"]] * 0.5 + np.eye(n)[at["jaw_drop"]] * 0.4, np.eye(n)[at["tongue_out"]] * 0.6 + np.eye(n)[at["jaw_drop"]] * 0.5]
    ex_w += [np.eye(n)[at[x]] for x in ("jaw_sideways_left", "jaw_sideways_right", "jaw_thrust")]
    b.examples = np.asarray(ex_w)
    b.ids = np.nonzero(g.group("tongue"))[0]
    b.rest = face.rest[b.ids]
    b.move = np.stack([face.pose(w)[b.ids] - b.rest for w in b.examples])
    b.active = np.ones(len(b.ids), bool)
    b.size = np.ones(len(b.ids))
    idx = np.full(len(g.template), -1)
    idx[b.ids] = np.arange(len(b.ids))
    b.mirror = idx[g.mirror[b.ids]]
    q = idx[g.quads]
    b.near = _neighbours(q[np.all(q >= 0, axis=1)], len(b.ids))
    b.count = count + 1
    b.twin = np.arange(b.count)
    z = b.rest[:, 2]
    x = np.clip((z - z.min()) / (z.max() - z.min()), 0, 1) * (count - 1)
    b.w = np.zeros((len(b.ids), b.count))
    k = np.minimum(np.floor(x).astype(int), count - 2)
    t = x - k
    t = t * t * (3 - 2 * t)
    b.w[np.arange(len(x)), k + 1] = 1 - t
    b.w[np.arange(len(x)), k + 2] += t
    b.m = np.zeros((b.count, 6, n))
    b.pivot = np.zeros((b.count, 3))
    b.pivot[1:] = (b.w[:, 1:].T @ b.rest) / b.w[:, 1:].sum(0)[:, None]
    b.kind = ["head"] + ["tongue"] * count
    for r in range(8):
        b.fit_bones(sweeps=2, ridge=2e-3)
        if r > 1:
            b.fit_weights(smooth=0.02)
    b.fit_bones(sweeps=2, ridge=2e-3)
    return b


def write_rig(b: Bones, path) -> None:
    """Joins the skin's bones, one jaw bone for the lower teeth and the tongue's bones into one rig for all heads."""
    face = b.face
    g = c.gnm()
    points = len(g.template)
    t = tongue(face)
    e = t.error()
    print(f"tongue: mean {e.mean():.2f} mm, worst {e.max():.2f} mm")
    n = b.count + 1 + t.count - 1
    w = np.zeros((points, n))
    w[:, 0] = 1
    w[b.ids] = 0
    w[b.ids, : b.count] = b.w
    jaw = b.count
    low = np.nonzero(g.group("lower_teeth_and_gums"))[0]
    w[low] = 0
    w[low, jaw] = 1
    w[t.ids] = 0
    w[t.ids, jaw + 1 :] = t.w[:, 1:]
    m = np.concatenate([b.m, np.zeros((1, 6, len(b.names))), t.m[1:]])
    for name, (turn, move) in face.jaw.items():
        i = face.at[name]
        m[jaw, 3:, i] = turn
        m[jaw, :3, i] = move + ex.rotation(turn) @ face.hinge - face.hinge
    pivot_from = np.zeros((n, points))
    for k in range(1, b.count):
        x = b.w[:, k] * b.size
        pivot_from[k, b.ids] = x / max(x.sum(), 1e-12)
    for k in range(1, t.count):
        pivot_from[jaw + k, t.ids] = t.w[:, k] / t.w[:, k].sum()
    kind = b.kind + ["jaw"] + ["tongue"] * (t.count - 1)
    np.savez(path, names=np.array(b.names), w=w.astype(np.float32), m=m, pivot_from=pivot_from.astype(np.float32), kind=np.array(kind), examples=b.examples)
    print(f"{n - 1} bones: {b.count - 1} in the skin, 1 for the lower teeth, {t.count - 1} in the tongue")


def root_of_nose(b: Bones) -> None:
    """Gives the points at the root of the nose the same few bones, so that the skin there does not fold.

    The brows push the skin down there and the nose pushes it up. The solver changes from the brows' bones to the nose's bones between two rows
    of points, because a point follows four bones at most. The upper row then slides over the lower one, which looks like a small cut.
    Here every point follows the head, both brows and the upper lid of its own side.
    """
    from scipy.optimize import nnls
    from scipy.sparse import coo_matrix, diags

    rest, at = b.rest * 1000, {n: i for i, n in enumerate(b.names)}
    top = np.nonzero((np.abs(rest[:, 0]) < 0.8) & (rest[:, 2] > np.percentile(rest[:, 2], 80)))[0]
    height = rest[:, 1] - 1000 * b.face.eyes[:, 1].mean()
    root = rest[top[np.argmin(np.abs(height[top] - 0.2))]]
    over = b.w[top[np.argmin(np.abs(height[top] - 1.9))]]
    # Just above the root the skin hangs on one bone of each upper lid and on one of each brow.
    above = np.argsort(-over)[:4]
    brows = [k for k in above if b.kind[k] == "skin"]
    lids = {b.kind[k]: k for k in above if b.kind[k] != "skin"}
    o = rest - root
    zone = np.nonzero((np.abs(o[:, 0]) < 10) & (np.abs(o[:, 1]) < 12) & (o[:, 2] > -9))[0]
    faces = [{"brow_lowerer": 1.0}, {"nose_wrinkler": 1.0}, {"brow_lowerer": 0.6, "nose_wrinkler": 0.4}, {"inner_brow_raiser": 1.0}]
    faces += [{"brow_lowerer": 0.7, "nose_wrinkler": 0.3, "cheek_raiser": 0.7}, {"inner_brow_raiser": 0.6, "brow_lowerer": 0.5}]
    faces = [ex.both_sides(w, list(at)) for w in faces]
    faces += [np.eye(len(at))[at[f"{n}_{s}"]] for n in ("brow_lowerer", "nose_wrinkler", "inner_brow_raiser") for s in "lr"]
    want = np.stack([(b.face.pose(w)[b.ids] - b.rest)[zone] for w in faces], 1)
    moves = []
    for w in faces:
        x = b.m @ w
        turn = ex.rotation(x[:, 3:])
        moves.append(np.stack([(b.rest[zone] - b.pivot[k]) @ turn[k].T + b.pivot[k] + x[k, :3] - b.rest[zone] for k in range(b.count)], 1))
    moves = np.stack(moves, 2) * 1000
    own = np.zeros((len(zone), b.count))
    for i, x in enumerate(o[zone, 0]):
        bones = [0, *brows, lids["lid_l" if x > -0.05 else "lid_r"]]
        a = np.vstack([moves[i, bones].reshape(len(bones), -1).T, 30 * np.ones(len(bones))])
        share = nnls(a, np.r_[want[i].ravel() * 1000, 30])[0]
        own[i, bones] = share / share.sum()
    near = c.smoothstep(-1.25, -0.75, -np.hypot(o[zone, 0] / 7, o[zone, 1] / 8))
    w = b.w.astype(np.float64)
    w[zone] += near[:, None] * (own - w[zone])
    q = np.full(len(c.gnm().template), -1)
    q[b.ids] = np.arange(len(b.ids))
    q = q[c.gnm().quads]
    q = q[(q >= 0).all(1)]
    e = np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)])
    e = np.concatenate([e, e[:, ::-1]])
    left = rest[:, 0] > -0.05
    e = e[left[e[:, 0]] == left[e[:, 1]]]
    beside = coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), shape=(len(w), len(w))).tocsr()
    beside.data[:] = 1
    beside = diags(1 / np.maximum(np.asarray(beside.sum(1)).ravel(), 1)) @ beside
    soft = np.zeros(len(w))
    soft[zone] = 0.5 * np.minimum(1.5 * near, 1)
    for _ in range(3):
        w += soft[:, None] * (beside @ w - w)
    # Without its fifth bone a point would jump. So all of them lose as much as the fifth one has.
    x = np.maximum(w[zone] - np.sort(w[zone], 1)[:, -5][:, None], 0)
    w[zone] = x / x.sum(1, keepdims=True)
    b.w = w.astype(b.w.dtype)


def corners_of_mouth(b: Bones) -> None:
    """Lets the lining of the mouth follow the skin in front of it at the corners, so that it does not come out through that skin.

    A wide smile moves the skin at a corner 12 mm back, but the lining 3 mm behind it only 8 mm. The lining then showed its back as a small
    bright bead. Here the lining near a corner takes its bones from the points around it: they change evenly from the skin in front to the
    lining deep in the cheek. The skin in front keeps its bones.
    """
    from scipy.sparse import coo_matrix, diags
    from scipy.sparse.linalg import spsolve

    g, rest = c.gnm(), b.rest * 1000
    row = np.full(len(g.template), -1)
    row[b.ids] = np.arange(len(b.ids))
    q = row[g.quads]
    q = q[(q >= 0).all(1)]
    n = np.zeros_like(rest)
    np.add.at(n, q.ravel(), np.repeat(np.cross(rest[q[:, 2]] - rest[q[:, 0]], rest[q[:, 3]] - rest[q[:, 1]]), 4, 0))
    n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
    e = np.unique(np.sort(np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)]), 1), axis=0)
    e = np.concatenate([e, e[:, ::-1]])
    near = 1 / np.maximum(np.linalg.norm(rest[e[:, 0]] - rest[e[:, 1]], axis=1), 0.15)
    beside = coo_matrix((near, (e[:, 0], e[:, 1])), shape=(len(rest), len(rest))).tocsr()
    pull = (diags(np.asarray(beside.sum(1)).ravel()) - beside).tocsr()
    # The two lips share a line of points that runs from the corner into the cheek.
    shared = (g.group("upper_lip_region") & g.group("lower_lip_region"))[b.ids]
    w = b.w.astype(np.float64)
    for side in (1, -1):
        line = np.nonzero(shared & (rest[:, 0] * side > 0))[0]
        corner = rest[line[np.argmin(np.abs(rest[line, 0]))]]
        off = rest - corner
        faces_out = n @ [0.55 * side, 0, 0.83] > 0.1
        cleft = np.linalg.norm(off, axis=1) < 3
        lining = (np.linalg.norm(off * [1, 1, 0.8], axis=1) < 14) & (cleft | ~faces_out)
        x = spsolve(pull[lining][:, lining].tocsc(), -(pull[lining][:, ~lining] @ w[~lining]))
        # A point follows four bones. All of them lose as much as the fifth one has, so that nothing jumps.
        x = np.maximum(x - np.sort(x, 1)[:, -5][:, None], 0)
        w[lining] = x / x.sum(1, keepdims=True)
    b.w = w.astype(b.w.dtype)


def load(count: int) -> Bones:
    """A solved set of skin bones from its file."""
    d = np.load(c.HERO / f"face_bones_{count}.npz")
    b = Bones.__new__(Bones)
    b.face = ex.mean_face()
    b.names = b.face.names
    b.examples = example_weights(b.names, np.random.default_rng(1))
    b.ids, b.w, b.m, b.pivot, b.rest = d["ids"], d["w"], d["m"], d["pivot"], d["rest"]
    b.kind, b.count, b.twin = [str(k) for k in d["kind"]], len(d["w"][0]), d["twin"]
    fade = np.ones(len(c.gnm().template))
    for r, row in enumerate(neck.tube_rows()):
        fade[row] = c.smoothstep(13, 25, np.array(float(r)))
    b.fade = fade[b.ids][:, None]
    b.size = d["size"] if "size" in d.files else np.ones(len(b.ids))
    return b


if __name__ == "__main__":
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 66
    if len(sys.argv) > 2 and sys.argv[2] == "rig":
        write_rig(load(n), c.HERO / "face_rig.npz")
        sys.exit()
    # Repairs one place of a solved set: "root" for the root of the nose, "corners" for the corners of the mouth.
    if len(sys.argv) > 2 and sys.argv[2] in ("root", "corners"):
        file = c.HERO / f"face_bones_{n}.npz"
        d, b = dict(np.load(file)), load(n)
        (root_of_nose if sys.argv[2] == "root" else corners_of_mouth)(b)
        np.savez(file, **(d | {"w": b.w}))
        write_rig(b, c.HERO / "face_rig.npz")
        sys.exit()
    if len(sys.argv) > 3 and sys.argv[3] == "lids":
        start = with_more_lids(n)
        b = solve(n, int(sys.argv[2]), start=start)
        n = b.count - 1
    elif len(sys.argv) > 3 and sys.argv[3] == "again":
        b = solve(n, int(sys.argv[2]), start=solved_before(n))
    else:
        b = solve(n, int(sys.argv[2]) if len(sys.argv) > 2 else 12)
    root_of_nose(b)
    corners_of_mouth(b)
    np.savez(c.HERO / f"face_bones_{n}.npz", ids=b.ids, w=b.w, m=b.m, pivot=b.pivot, kind=np.array(b.kind), twin=b.twin, names=np.array(b.names),
             rest=b.rest, size=b.size)
    e = b.error()
    for i in np.argsort(-e.max(1))[:12]:
        w = b.examples[i]
        print(f"{e[i].max():.2f} mm", {b.names[k]: round(float(w[k]), 2) for k in np.nonzero(w)[0]})
