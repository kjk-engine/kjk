"""Settles a face around the shared rig, so that no expression breaks it. `build_head.Head` and `check_emotions.py` use it.

The rig's bones and shares were solved on the average head. This module fits the lids, moves the teeth back where the lips are thin,
tucks the lining of the mouth behind the cheeks, and evens out the bones' shares where the skin of this one face turns over. Where
that is not enough, the control that folds the skin gets a little weaker on this face. A face that has none of these faults keeps the
shared rig and its own shape.
"""
from __future__ import annotations

import copy
from typing import NamedTuple

import numpy as np
from scipy.sparse import coo_matrix, diags
from scipy.sparse.csgraph import connected_components

import check_mouth
import check_smile
import common as c
import expressions as ex
import lids_meet
import teeth_fit
import turned
from rig_fit import RIG, Rig

# How far a point goes towards its neighbours in one round.
STEP = 0.6
# How often neighbours share, how often a fold then becomes one stiff patch, and how often a control loses a tenth of its strength.
SMOOTH, STIFF, WEAKER = 8, 5, 12
# How far behind the skin (mm) a point of the lining goes that has come out.
BEHIND = 0.5


class Settled(NamedTuple):
    rig: Rig
    rest: np.ndarray
    matrices: np.ndarray
    meet: np.ndarray  # the movements `lids_meet.NAMES`
    back: np.ndarray  # how far in metres the upper and the lower teeth moved back
    left: int  # how many triangles still turn over, counted over all emotions


def beside(ids: np.ndarray, rest: np.ndarray):
    """For each point of the skin, how much each neighbour counts. Nearer neighbours count more. `rest` is in millimetres."""
    row = np.full(len(c.gnm().template), -1)
    row[ids] = np.arange(len(ids))
    q = row[c.gnm().quads]
    q = q[(q >= 0).all(1)]
    e = np.unique(np.sort(np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)]), 1), axis=0)
    e = np.concatenate([e, e[:, ::-1]])
    near = 1 / np.maximum(np.linalg.norm(rest[e[:, 0]] - rest[e[:, 1]], axis=1), 0.15)
    return coo_matrix((near, (e[:, 0], e[:, 1])), shape=(len(rest), len(rest))).tocsr()


class Smoother:
    """Moves the shares `w` of some points of the skin towards those of their neighbours."""

    def __init__(self, ids: np.ndarray, rest: np.ndarray) -> None:
        a = beside(ids, rest)
        self.mean, self.touches = diags(1 / np.asarray(a.sum(1)).ravel()) @ a, (a > 0).astype(float)

    def step(self, w: np.ndarray, hit: np.ndarray) -> None:
        near = hit | (self.touches @ hit > 0)
        w[near] = (1 - STEP) * w[near] + STEP * (self.mean @ w)[near]
        # A point follows four bones. All of them lose as much as the fifth one has, so that nothing jumps.
        x = np.maximum(w[near] - np.sort(w[near], 1)[:, -5][:, None], 0)
        w[near] = x / x.sum(1, keepdims=True)


def _emotions(names: list[str]) -> np.ndarray:
    return np.stack([ex.both_sides(w, names) for w in check_smile.emotions().values()])


def settle(rig: Rig, rest: np.ndarray, eyes: np.ndarray) -> Settled:
    """The face `rest` with its rig, in the head model's own space."""
    key = (*c.code("settle", "teeth_fit", "check_mouth", "turned", "lids_meet", "expressions", "face_bones", "rig_fit"), RIG)
    key += (*([c.LINING] if c.LINING.is_file() else []), rest, eyes, _emotions(rig.names))
    own, *found = c.kept("settle", key, lambda: _settle(rig, rest, eyes))
    if own is not None:
        rig = copy.copy(rig)
        rig.w = own
    return Settled(rig, *found)


def _settle(rig: Rig, rest: np.ndarray, eyes: np.ndarray):
    m = rig.fit(rest, eyes)
    back = np.zeros(2)
    # The jaw's joint follows the teeth, so the second round repairs what the first one changed.
    for _ in range(2):
        more = np.asarray(teeth_fit.setback(rig, rest, eyes, m))
        if more.max() < 5e-5:
            break
        back += more
        rest = rest + teeth_fit.moved(rest, more)
        m = rig.fit(rest, eyes)
    rest = _tuck(rig, rest, eyes, m)
    fold = _Folds(rig, rest, eyes, m)
    fold.mend()
    return None if fold.w is rig.w else fold.w, rest, fold.m, fold.meet, back, fold.left


def _tuck(rig: Rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray) -> np.ndarray:
    """`rest` with the lining of the mouth and the gums behind the cheeks in every emotion."""
    k, g = check_mouth.Check(), c.gnm()
    soft = k.sock | (g.group("gums") & ~g.group("teeth"))
    lining, poses = soft[k.inner], _emotions(rig.names)
    q = g.quads[np.all(soft[g.quads], axis=1)]
    e = np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)])
    e = np.concatenate([e, e[:, ::-1]])
    near = coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), shape=(len(rest), len(rest))).tocsr()
    near.data[:] = 1
    count = np.maximum(np.asarray(near.sum(1)).ravel(), 1)
    fixed = ~np.isin(np.arange(len(rest)), k.inner[lining])
    for _ in range(4):
        out = np.max([k.outside(rig.pose(rest, eyes, m, w)) for w in poses], axis=0)
        out = np.where(lining & (out > 0.02), out + BEHIND, 0)
        if not out.any():
            break
        least = np.zeros(len(rest))
        least[k.inner] = out
        amount = least
        # The neighbours follow, so that the lining stays smooth.
        for _ in range(6):
            amount = np.maximum(least, near @ amount / count)
            amount[fixed] = 0
        rest = rest.copy()
        rest[:, 2] -= amount * 1e-3
    return rest


class _Folds:
    """Finds the skin of one face that turns over in an emotion, or in a blink in it, and mends it."""

    def __init__(self, rig: Rig, rest: np.ndarray, eyes: np.ndarray, plain: np.ndarray) -> None:
        self.rig, self.rest, self.eyes, self.plain = copy.copy(rig), rest, eyes, plain
        self.poses = _emotions(rig.names)
        self.ids, self.bones, self.skin = rig._bones().ids, rig.skin_bones, turned.triangles()[1]
        self._take(rig.w, plain)

    def _take(self, w: np.ndarray, plain: np.ndarray) -> None:
        self.w = self.rig.w = w
        self.plain = plain
        self.m, self.meet = lids_meet.fit(self.rig, self.rest, self.eyes, plain)

    def _look(self, some) -> dict[int, np.ndarray]:
        """The turned triangles of the poses `some` that have any. An odd number is the blink in the emotion before it."""
        out = {}
        for i in some:
            w, how = self.poses[i // 2], None
            how = (np.concatenate([self.m, self.meet], 2), np.concatenate(lids_meet.closing(self.rig.names, self.m, w))) if i % 2 else (self.m, w)
            over = turned.turned(self.rig.pose(self.rest, self.eyes, *how), self.rest)
            if over.any():
                out[i] = over
        return out

    def mend(self) -> None:
        every = range(2 * len(self.poses))
        found = self._look(every)
        some, best = set(found), (sum(int(x.sum()) for x in found.values()), self.w, self.plain)
        ways = [self._share] * SMOOTH + [self._stiffen] * STIFF + [self._weaken] * WEAKER
        for way in ways if found else []:
            if way == self._weaken:
                self._take(*best[1:])
                found = self._look(sorted(some))
            way(found)
            found = self._look(sorted(some))
            if not found:
                found = self._look(every)
                some |= set(found)
            n = sum(int(x.sum()) for x in found.values())
            if n < best[0]:
                best = n, self.w, self.plain
            if not n:
                break
        if best[1] is not self.w or best[2] is not self.plain:
            self._take(*best[1:])
        self.left = best[0]

    def _hit(self, found) -> np.ndarray:
        hit = np.zeros(len(self.rest), bool)
        for over in found.values():
            hit[self.skin[over]] = True
        return hit

    def _shares(self, change) -> None:
        w = self.w.copy()
        part = w[self.ids, : self.bones]
        change(part)
        w[self.ids, : self.bones] = part
        self._take(w, self.plain)

    def _share(self, found) -> None:
        smoother = Smoother(self.ids, self.rest[self.ids] * 1000)
        self._shares(lambda w: smoother.step(w, self._hit(found)[self.ids]))

    def _stiffen(self, found) -> None:
        """All points of a fold follow the same bones. Such a patch cannot turn over in itself."""
        tris = self.skin[np.any(list(found.values()), axis=0)]
        e = np.concatenate([tris[:, [0, 1]], tris[:, [1, 2]]])
        n = len(self.rest)
        label = connected_components(coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), shape=(n, n)), directed=False)[1][self.ids]
        hit = self._hit(found)[self.ids]

        def change(w):
            for k in np.unique(label[hit]):
                x = w[label == k].mean(0)
                x = np.maximum(x - np.sort(x)[-5], 0)
                w[label == k] = x / x.sum()

        self._shares(change)

    def _weaken(self, found) -> None:
        """The control that turns most of the skin loses a tenth of its strength on this face, on both sides alike."""
        names = self.rig.names
        groups = {}
        for i, n in enumerate(names):
            groups.setdefault(n.rsplit("_", 1)[0] if n.rsplit("_", 1)[-1] in ("l", "r", "lb", "lt", "rb", "rt") else n, []).append(i)
        m, plain = self.m, self.plain
        used = np.any([self.poses[i // 2] > 0 for i in found], axis=0)
        best = None
        for ids in groups.values():
            if not used[ids].any() or names[ids[0]].startswith(("eyes_closed", "eyes_look")):
                continue
            self.m = m.copy()
            self.m[..., ids] *= 0.8
            n = sum(int(x.sum()) for x in self._look(sorted(found)).values())
            if best is None or n < best[0]:
                best = n, ids
        plain = plain.copy()
        plain[..., best[1]] *= 0.9
        self._take(self.w, plain)
