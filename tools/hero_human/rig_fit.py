"""Fits the shared face rig to one face, so that its lids close and its lips meet as on the face it was made for.

The bones' weights stay the same on every head. Only the matrices that turn face controls into bone movements change.
"""
from __future__ import annotations

import copy
from functools import lru_cache

import numpy as np
from scipy.sparse import csr_matrix

import common as c
import expressions as ex
import face_bones as fb
import face_measures as ms
import muscles

RIG = c.HERO / "face_rig.npz"
# The bones place the lid edges with an error of up to half a millimetre. The lids aim to overlap by this much,
# so that the error never leaves an opening.
OVERLAP = 0.00055
# The muscles that make the mouth wider flatten the lower lip, and in a wide smile their effects add up. The lip then kept 71% of
# its height, while the lower lips of 15 filmed women keep 84% and those of 15 men 93%. This share of the flattening is taken away.
FULLER = {"female": 0.8, "male": 1.05}
WIDER = ("lip_corner_puller", "lip_stretcher")
# The places along the line where the lips meet and along the lower edge of the red, from one corner to the other.
WET, RED = ("l60", "l67", "l66", "l65", "l64"), ("l48", "l59", "l58", "l57", "l56", "l55", "l54")
# The skin below the red follows less and less and rests from this far (metres) on.
FOLLOWS = 0.012


class Rig:
    """The face bones, shared by all heads of a gender. Only the lower lip differs between them. All places are in the head model's own space."""

    def __init__(self, gender: str) -> None:
        d = np.load(RIG)
        self.names = [str(n) for n in d["names"]]
        self.w = d["w"].astype(np.float64)  # head points x bones, bone 0 is the head itself
        self.m = d["m"].copy()  # bones x 6 x controls
        for n in ("tongue_left", "tongue_right"):
            # The model's tongue goes so far to the side that it would come out through the cheek.
            self.m[..., self.names.index(n)] *= 0.5
        self.pivot_from = d["pivot_from"].astype(np.float64)  # bones x head points: a pivot is an average of points
        self.kind = [str(k) for k in d["kind"]]
        self.skin_bones = self.kind.index("jaw", 0) if "tongue" not in self.kind else len(self.kind) - self.kind.count("tongue") - 1
        f = ex.mean_face()
        g = c.gnm()
        self.low = np.nonzero(g.group("lower_teeth_and_gums"))[0]
        self.hinge_from_teeth = f.hinge - f.rest[self.low].mean(0)
        self.lid_bones = [b for b in range(1, self.skin_bones) if self.kind[b].startswith("lid")]
        # Bones that carry some of the skin close to the lids must follow a new eye as well.
        near = np.zeros(len(f.rest), bool)
        for s in "lr":
            d2 = np.linalg.norm(f.rest[:, None] - f.rest[ex.lid_ring(s)][None], axis=2).min(1)
            near |= g.group("skin") & (d2 < 0.004)
        share = self.w[near].sum(0)
        self.eye_bones = [b for b in range(1, self.skin_bones) if share[b] > 1.0]
        self._shares = None
        self.m += self._fuller_lip(f, gender)
        self.eye_controls = [self.names.index(n) for s in "lr" for n in ex.LIDS[s]]

    def _fuller_lip(self, f: ex.Face, gender: str) -> np.ndarray:
        """What the bones do besides `m`, so that a wider mouth flattens the lower lip less. The line where the lips meet keeps still."""
        g, out = c.gnm(), np.zeros_like(self.m)
        names, _, _ = ms.places()
        wet, red = ([names.index(n) for n in x] for x in (WET, RED))
        p = ms.place_matrix(f.rest)
        skin = np.nonzero(g.group("skin_exterior"))[0]
        v = f.rest[skin]
        x, half = v[:, 0], p[red[-1], 0]
        high, low = np.interp(x, p[wet, 0], p[wet, 1]), np.interp(x, p[red, 0], p[red, 1])
        # Nothing at the line where the lips meet, everything at the edge of the red, and less and less below it.
        share = c.smoothstep(0, 1, (high - v[:, 1]) / np.maximum(high - low, 1e-4)) * (1 - c.smoothstep(0, FOLLOWS, low - v[:, 1]))
        # The lining of the mouth stays where it is.
        share *= (x > p[red[0], 0]) & (x < half) & (v[:, 2] > np.interp(x, p[red, 0], p[red, 2]) - 0.006)
        at, left = np.linspace(-half, half, 41), muscles.side_share(g.template[:, 0])
        for n in WIDER:
            d = ms.place_matrix(sum(f.basis[f.at[f"{n}_{s}"]] for s in "lr"))[:, 1]
            flat = np.interp(at, p[red, 0], d[red]) - np.interp(at, p[wet, 0], d[wet])
            flat = np.maximum(0.5 * (flat + flat[::-1]), 0) * np.clip((1 - np.abs(at) / half) / 0.25, 0, 1)
            down = np.zeros_like(f.rest)
            down[skin, 1] = -FULLER[gender] * np.interp(x, at, flat) * share
            for s, k in (("l", left), ("r", 1 - left)):
                out[..., self.names.index(f"{n}_{s}")] = self._bones_for(f, down * k[:, None])
        return out

    def _bones_for(self, f: ex.Face, move: np.ndarray) -> np.ndarray:
        """The small movements of the bones that move the points by `move`. Bones that hold teeth keep still."""
        n, hard = self.skin_bones, ~c.gnm().group("skin")
        near = np.linalg.norm(move, axis=1) > 2e-5
        bones = [b for b in range(1, n) if self.w[near, b].sum() > 0.3 and self.w[hard, b].max() < 0.01]
        points = np.nonzero(self.w[:, bones].sum(1) > 1e-3)[0]
        pivot = self.pivots(f.rest, f.eyes)
        a = np.zeros((len(points), 3, len(bones), 6))
        for k, b in enumerate(bones):
            w = self.w[points, b][:, None]
            for i, e in enumerate(np.eye(3)):
                a[:, i, k, i] = w[:, 0]
                # A turn of 0.01 counts as much as a way of one unit.
                a[:, :, k, 3 + i] = 0.01 * w * np.cross(e, f.rest[points] - pivot[b])
        a = a.reshape(3 * len(points), -1)
        x = np.linalg.solve(a.T @ a + 1e-5 * len(points) * np.eye(a.shape[1]), a.T @ move[points].ravel())
        out = np.zeros((len(self.kind), 6))
        out[bones] = x.reshape(-1, 6) * [1, 1, 1, 0.01, 0.01, 0.01]
        return out

    def hinge(self, rest: np.ndarray) -> np.ndarray:
        """The jaw's joint keeps its place in relation to the lower teeth."""
        return rest[self.low].mean(0) + self.hinge_from_teeth

    def pivots(self, rest: np.ndarray, eyes: np.ndarray, hinge: np.ndarray | None = None) -> np.ndarray:
        hinge = self.hinge(rest) if hinge is None else hinge
        p = self.pivot_from @ rest
        for b, k in enumerate(self.kind):
            if k == "lid_l":
                p[b] = eyes[0]
            elif k == "lid_r":
                p[b] = eyes[1]
            elif k == "jaw":
                p[b] = hinge
        return p

    def pose(self, rest, eyes, m, weights) -> np.ndarray:
        """The head's points when the bones move them, as the engine does."""
        p = self.pivots(rest, eyes)
        x = m @ np.asarray(weights)
        if self._shares is None or self._shares[0] is not self.w:
            # A point follows only a few bones, so most of the shares are nothing. A changed `w` is always a new array.
            w = csr_matrix(self.w)
            row = np.repeat(np.arange(len(self.w)), np.diff(w.indptr))
            self._shares = self.w, w, row, (3 * w.indices[:, None] + np.arange(3)).ravel(), 3 * w.indptr
        _, w, row, col, starts = self._shares
        arm = (w.data[:, None] * (rest[row] - p[w.indices])).ravel()
        turn = np.swapaxes(ex.rotation(x[:, 3:]), 1, 2).reshape(-1, 3)
        return csr_matrix((arm, col, starts), (len(self.w), len(turn))) @ turn + w @ (p + x[:, :3])

    @lru_cache(maxsize=1)
    def _bones(self) -> fb.Bones:
        return fb.load(self.skin_bones - 1)

    def _lid_examples(self) -> np.ndarray:
        n = len(self.names)
        out = []
        for s in "lr":
            at = [self.names.index(x) for x in ex.LIDS[s]]
            shut = self.names.index(f"eyes_closed_{s}")
            for t in (0.2, 0.4, 0.6, 0.8, 1.0, 1.0, 1.0):
                w = np.zeros(n)
                w[shut] = t
                out.append(w)
            for a in at:
                if a == shut:
                    continue
                for t in (0.5, 1.0):
                    w = np.zeros(n)
                    w[a] = t
                    out.append(w)
                w = np.zeros(n)
                w[a], w[shut] = 0.5, 0.5
                out.append(w)
        return np.array(out)

    def fit(self, rest: np.ndarray, eyes: np.ndarray, every: bool = False, toward=None, ridge=2e-3) -> np.ndarray:
        """New matrices for the face `rest`. Only the lids are fitted unless `every` is set. A face that was fitted before comes from the disk."""
        key = (*c.code("expressions", "face_bones", "rig_fit"), RIG, self.m, rest, eyes, every, toward, ridge)
        return c.kept("fit", key, lambda: self._fit(rest, eyes, every, toward, ridge))

    def _fit(self, rest, eyes, every, toward, ridge) -> np.ndarray:
        whole = self._bones()
        m = (self.m if toward is None else toward).copy()
        face = ex.Face(rest, eyes, OVERLAP)
        n = self.skin_bones

        def solve(points: np.ndarray, examples: np.ndarray, start: np.ndarray, **how) -> np.ndarray:
            """The bones that repeat the example faces best on these points."""
            b = copy.copy(whole)
            ids, b.w, b.size, b.examples = whole.ids[points], whole.w[points], whole.size[points], examples
            b.rest, b.pivot, b.m = rest[ids], self.pivots(rest, eyes)[:n], start.copy()
            part = face.only(ids)
            b.move = np.stack([part.pose(w) for w in examples]) - b.rest
            b.move *= whole.fade[points]
            b.fit_bones(toward=m[:n], **how)
            return b.m

        now = m[:n]
        if every:
            now = solve(np.arange(len(whole.ids)), whole.examples, now, sweeps=1, ridge=ridge)
        # Only the points that hang on a bone near the eyes matter for the lids.
        near = np.nonzero((whole.w[:, self.eye_bones] > 1e-4).any(1))[0]
        m[:n] = solve(near, self._lid_examples(), now, sweeps=6, ridge=1e-4, only=self.eye_bones, cols=self.eye_controls)
        # The jaw bone turns around the new joint.
        jaw = self.kind.index("jaw")
        for name, (turn, move) in face.jaw.items():
            i = face.at[name]
            m[jaw, 3:, i] = turn
            m[jaw, :3, i] = move + ex.rotation(turn) @ self.hinge(rest) - self.hinge(rest)
        return m


@lru_cache(maxsize=1)
def rig(gender: str = "female") -> Rig:
    return Rig(gender)


def lid_report(r: Rig, rest, eyes, m, label="") -> None:
    f = ex.Face(rest, eyes)
    for t in (0.5, 1.0):
        w = np.zeros(len(r.names))
        w[[r.names.index("eyes_closed_l"), r.names.index("eyes_closed_r")]] = t
        q = r.pose(rest, eyes, m, w)
        gap = f.lid_gap(q, "l")
        k = np.nonzero(c.gnm().group("skin_exterior"))[0]
        k = k[np.linalg.norm(q[k] - eyes[0], axis=1) < 0.022]
        e = q[k] - eyes[0]
        clear = np.linalg.norm(e, axis=1) - ex.EYE_RADIUS - ex.eye_bulge(np.arccos(np.clip(e[:, 2] / np.linalg.norm(e, axis=1), -1, 1)))
        print(f"{label} closed {t}: gap {gap.min():+.2f} to {gap.max():+.2f} mm, lowest skin above the eyeball {clear.min()*1000:+.2f} mm")


if __name__ == "__main__":
    import time

    r = rig()
    f = ex.mean_face()
    print(len(r.lid_bones), "lid bones,", len(r.eye_bones), "bones near the eyes,", len(r.eye_controls), "eye controls")
    lid_report(r, f.rest, f.eyes, r.m, "shared rig on the average face")
    g = c.gnm()
    for gender in c.GENDERS:
        z = np.load(c.HERO / f"base_{gender}.npz")["identity"]
        rest, eyes = g.shape(z), g.joint_places(z)[2:4]
        lid_report(r, rest, eyes, r.m, f"{gender}, shared")
        r, t = rig(gender), time.time()
        m = r.fit(rest, eyes)
        print(f"fit {time.time()-t:.1f} s")
        lid_report(r, rest, eyes, m, f"{gender}, fitted")
